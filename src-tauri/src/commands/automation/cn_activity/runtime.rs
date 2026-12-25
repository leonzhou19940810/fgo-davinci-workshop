//! Activity ingress receipt, cancellation and device navigation.

use super::*;
use crate::runner::inventory_full;

pub(super) fn tap(
    cv: &SidecarClient,
    device: &adb::Adb,
    size: (u32, u32),
    cancel: &OperationCancellation,
    p: Point,
) -> Result<(), String> {
    cancel.check()?;
    crate::touch::tap_humanized_with_cv(device, cv, size, p)
}

/// Only a verified row may bypass navigation for a quote/submission.
/// Siblings keep us inside the open list for scrolling, never for a tap.
pub(super) fn raid_preflight(view: &View, quest: &ActivityQuest) -> Result<RaidList, String> {
    if view.support {
        return Err("当前已在助战页，无法核对柱子战身份".into());
    }
    Ok(raid_list(&view.rows, &quest.title, quest.ap))
}

/// The list cannot be reached from a battle, and which quest it belongs to is
/// unknown, so repeating it could spend AP on the wrong one.
const RAID_START_IN_BATTLE: &str = "游戏还在战斗中，请先打完这场，再点开始";

/// Which evidence failed, without repeating the full game screen. It is shown
/// with the error too, since most reports quote the error and carry no log.
pub(super) fn raid_failure_reason(quest: &ActivityQuest, view: &View) -> String {
    raid_obscured_reason(&view.rows).unwrap_or_else(|| {
        let target = view
            .rows
            .iter()
            .find(|r| r.region.x >= 0.47 && canonical(&r.text) == canonical(&quest.title));
        let Some(t) = target else {
            return "target_missing".into();
        };
        let costs: Vec<_> = view
            .rows
            .iter()
            .filter(|r| {
                (0.47..0.94).contains(&r.region.x)
                    && r.region.y > t.region.y
                    && r.region.y < t.region.y + 0.18
                    && canonical(&r.text).starts_with("AP")
            })
            .map(|r| format!("{:.3}", r.ocr_confidence))
            .collect();
        format!(
            "list({:?},title_conf={:.3},ap_conf=[{}])",
            raid_list(&view.rows, &quest.title, quest.ap),
            t.ocr_confidence,
            costs.join(",")
        )
    })
}

fn log_activity_error(app: &crate::ProfileApp, quest: &ActivityQuest, view: &View, err: &str) {
    let raid_reason = if quest.kind == "raid" {
        format!(" raid_reason={}", raid_failure_reason(quest, view))
    } else {
        String::new()
    };
    crate::operation_log::emit_debug(
        app,
        crate::operation_log::DebugSource::App,
        format!(
            "[cn-activity] quest={} error={err} (terminal={} grand={} grand_list={} leave={} rows={}{raid_reason})",
            quest.quest_id,
            view.terminal,
            view.grand,
            grand_difficulty_list(&view.rows),
            view.leave.is_some(),
            view.rows.len(),
        ),
    );
}

#[derive(Clone, Copy)]
pub(super) enum RaidApPolicy {
    Pause,
    NoItems,
    Dismiss,
}

impl RaidApPolicy {
    pub(super) fn for_battle(allow_ap_dismiss: bool, zero_spend: bool) -> Self {
        if zero_spend {
            Self::Pause
        } else if allow_ap_dismiss {
            Self::Dismiss
        } else {
            Self::NoItems
        }
    }

    fn can_dismiss(self, taps: u8) -> bool {
        matches!(self, Self::Dismiss) && taps < 2
    }

    pub(super) fn close_point(self, close: Option<Point>, taps: u8) -> Result<Point, String> {
        match self {
            Self::Pause => Err(RAID_AP_PAUSED.into()),
            Self::NoItems => Err("当前游戏停在「行动力回复」弹窗，且当前队伍未勾选任何回复道具；请在「运行设置 → 行动力恢复」下方勾选苹果，或关闭弹窗后重试".into()),
            Self::Dismiss => close
                .filter(|_| self.can_dismiss(taps))
                .ok_or_else(|| "出现 AP 恢复弹窗且未能自动关闭，请手动关闭后重试".into()),
        }
    }
}

fn raid_list_open(
    app: &crate::ProfileApp,
    quest: &ActivityQuest,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    ap_policy: RaidApPolicy,
) -> Result<bool, String> {
    let mut unverified = String::from("无法核实柱子战列表或弹窗，请检查当前画面");
    let mut need_fresh = false;
    let mut ap_close_taps = 0;
    let mut retries_left = 7;
    let mut pages_left = 0;
    while retries_left > 0 {
        let (size, reading) = super::super::cn_nav::observe_with_recovery(
            app,
            cv,
            device,
            cancel,
            frame,
            need_fresh,
            |cv, frame, size| {
                let inspect_close = ap_policy.can_dismiss(ap_close_taps);
                Ok((size, read(cv, Some(frame), Some(quest), inspect_close)?))
            },
        )?;
        need_fresh = true;
        let view = match reading {
            ActivityReading::Page(view) => view,
            ActivityReading::ApRecovery(close) => {
                // The original quest is unknown. Dismiss only, then start
                // verification on a newer frame without creating a receipt.
                let point = ap_policy.close_point(close, ap_close_taps)?;
                tap(cv, device, size, cancel, point)?;
                ap_close_taps += 1;
                cancel.wait(Duration::from_millis(700));
                continue;
            }
        };
        if pages_left < 3 {
            if let Some(point) = raid_prebattle_leave(&view) {
                tap(cv, device, size, cancel, point)?;
                pages_left += 1;
                retries_left = 7;
                cancel.wait(Duration::from_millis(1500));
                continue;
            }
        }
        retries_left -= 1;
        match raid_preflight(&view, quest)? {
            RaidList::Target(_) | RaidList::Siblings(_) => return Ok(true),
            RaidList::NeedsTierEvidence | RaidList::Unreadable => {
                cancel.wait(Duration::from_millis(200));
            }
            RaidList::Outside => {
                let Some(point) = view.leave else {
                    return Ok(false);
                };
                tap(cv, device, size, cancel, point)?;
                cancel.wait(Duration::from_millis(700));
            }
            RaidList::WrongAp => return Err("柱子战 AP 与目标不一致，未点击关卡".into()),
            RaidList::Defeated => return Err(RAID_DEPLETED.into()),
        }
        if retries_left == 0 {
            log_activity_error(app, quest, &view, &unverified);
            if in_battle(&view.rows) {
                return Err(RAID_START_IN_BATTLE.into());
            }
            unverified += &format!("（诊断：{}）", raid_failure_reason(quest, &view));
        }
    }
    Err(unverified)
}

pub(super) async fn locate_raid(
    app: crate::ProfileApp,
    quest: &ActivityQuest,
    external_cancel: Option<Arc<AtomicBool>>,
) -> Result<(), String> {
    let app_for_loop = app.clone();
    let target = quest.clone();
    let listed = with_cn_menu_linked(
        app.clone(),
        external_cancel.clone(),
        move |cv, frame, device, cancel| {
            raid_list_open(
                &app_for_loop,
                &target,
                cv,
                frame,
                device,
                cancel,
                RaidApPolicy::Pause,
            )
        },
    )
    .await?;
    if !listed {
        super::super::cn_chapter::locate_cn_raid_spot(app, quest, external_cancel).await?;
    }
    Ok(())
}

pub(in crate::commands::automation) fn locate_raid_in_battle_session(
    app: &crate::ProfileApp,
    quest: &ActivityQuest,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    allow_ap_dismiss: bool,
    zero_spend: bool,
) -> Result<(), String> {
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let frame = temp.path().join("raid.png");
    let ap_policy = RaidApPolicy::for_battle(allow_ap_dismiss, zero_spend);
    if raid_list_open(app, quest, cv, &frame, device, cancel, ap_policy)? {
        return Ok(());
    }
    // A frozen scrcpy observation can be memory-only. Chapter navigation
    // reads the PNG header for input sizing before its first observation.
    super::super::cn_nav::observe_file_with_recovery(
        app,
        cv,
        device,
        cancel,
        &frame,
        false,
        |_, _, _| Ok(()),
    )?;
    super::super::cn_chapter::locate_cn_raid_spot_in_session(app, quest, cv, &frame, device, cancel)
}

pub(in crate::commands::automation) fn has_pending_ingress(
    app: &crate::ProfileApp,
) -> Result<bool, String> {
    let path = crate::paths::profile_data_dir(app).join("workflows/activity-entry.json");
    let receipt: Option<Receipt> = read_json_or_default(&path, "活动入场回执")?;
    Ok(receipt.is_some())
}

pub(super) fn open_entry(
    app: &crate::ProfileApp,
) -> Result<(std::path::PathBuf, std::fs::File, Option<Receipt>), String> {
    let receipt_path = crate::paths::profile_data_dir(app).join("workflows/activity-entry.json");
    let lock = open_lock_file(&receipt_path.with_extension("lock")).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "活动关卡定位正在执行")?;
    let prior = read_json_or_default(&receipt_path, "活动入场回执")?;
    Ok((receipt_path, lock, prior))
}

/// A freshly verified cost-dialog quote captured during `cn_activity_start`'s
/// preview phase. The actual confirmation tap coordinate is always re-read from
/// a fresh frame after recovery and TTL verification.
#[derive(Clone, Copy, Debug)]
pub(in crate::commands::automation) struct VerifiedConfirm {
    pub quest_id: u32,
    pub ap: u32,
    pub storm_pods: u32,
    pub verified_at: Instant,
}

const FAST_CONFIRM_MAX_AGE: Duration = Duration::from_secs(8);

pub(super) fn can_fast_confirm(
    verified: VerifiedConfirm,
    quest: &ActivityQuest,
    enter: bool,
    has_prior: bool,
    now: Instant,
) -> bool {
    enter
        && !has_prior
        && verified.quest_id == quest.quest_id
        && verified.ap == quest.ap
        && verified.storm_pods <= quest.storm_pods
        && now.saturating_duration_since(verified.verified_at) <= FAST_CONFIRM_MAX_AGE
}

pub(super) fn needs_fresh_frame(need_fresh_frame: bool, route: &RouteState) -> bool {
    need_fresh_frame
        || route.just_scrolled
        || route.cost_read_retries > 0
        || route.grand_arrow_waits > 0
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum SentScreenOutcome {
    ArrivedSupport,
    HandoffApRecovery,
    FailInsufficientAp { clear_receipt: bool },
    Wait,
}

fn can_clear_inventory_receipt(sent: Sent, pods: u32, kind: inventory_full::Kind) -> bool {
    sent == Sent::Row && pods == 0 && kind != inventory_full::Kind::Uncertain
}
#[test]
fn inventory_receipts_are_retained_for_ambiguous_or_resource_bearing_entries() {
    use inventory_full::Kind::*;
    assert!(can_clear_inventory_receipt(Sent::Row, 0, Servant));
    assert!(can_clear_inventory_receipt(Sent::Row, 0, CraftEssence));
    assert!(!can_clear_inventory_receipt(Sent::Row, 0, Uncertain));
    assert!(!can_clear_inventory_receipt(Sent::Row, 1, Servant));
    assert!(!can_clear_inventory_receipt(Sent::Confirmation, 0, Servant));
    assert!(!can_clear_inventory_receipt(Sent::Confirmation, 1, Servant));
}

pub(super) fn classify_sent_screen(
    screen: Screen,
    allow_ap_recovery_handoff: bool,
    sent: Sent,
    storm_pods: u32,
) -> SentScreenOutcome {
    match screen {
        Screen::SupportSelect => SentScreenOutcome::ArrivedSupport,
        Screen::APRecovery if allow_ap_recovery_handoff => SentScreenOutcome::HandoffApRecovery,
        Screen::APRecovery => SentScreenOutcome::FailInsufficientAp {
            clear_receipt: sent == Sent::Row && storm_pods == 0,
        },
        _ => SentScreenOutcome::Wait,
    }
}

pub(super) fn resolve_sent_screen(
    outcome: SentScreenOutcome,
    quest: &ActivityQuest,
    receipt_path: &Path,
    remember_route: impl FnOnce(&ActivityQuest, bool) -> Result<(), String>,
) -> Result<Option<ActivityPreview>, String> {
    let refill_dialog = matches!(outcome, SentScreenOutcome::HandoffApRecovery);
    let message = match outcome {
        SentScreenOutcome::ArrivedSupport => format!("已到达「{}」助战页", quest.title),
        SentScreenOutcome::HandoffApRecovery => format!(
            "已点选「{}」，检测到 AP 回复弹窗，交由战斗流程按设置处理",
            quest.title
        ),
        SentScreenOutcome::FailInsufficientAp { clear_receipt } => {
            if clear_receipt {
                write_json_atomic(receipt_path, &Option::<Receipt>::None, "活动入场回执")?;
            }
            return Err("当前行动力不足（游戏已弹出「行动力回复」窗口），尚未进入助战页；请先补充体力后重试".into());
        }
        SentScreenOutcome::Wait => return Ok(None),
    };
    remember_route(quest, refill_dialog)?;
    write_json_atomic(receipt_path, &Option::<Receipt>::None, "活动入场回执")?;
    Ok(Some(ActivityPreview {
        message,
        ..preview(quest, false)
    }))
}

/// Scheduler and standalone menu commands have no battle runner to take over AP recovery.
#[allow(clippy::too_many_arguments)]
pub(super) fn drive_travel(
    app: &crate::ProfileApp,
    quest: ActivityQuest,
    enter: bool,
    receipt_path: &Path,
    prior: Option<Receipt>,
    cv: &mut SidecarClient,
    frame: Option<&Path>,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    stream_input_size: Option<(u32, u32)>,
    fast_confirm: Option<VerifiedConfirm>,
) -> Result<ActivityPreview, String> {
    drive_travel_with_handoff(
        app,
        quest,
        enter,
        receipt_path,
        prior,
        cv,
        frame,
        device,
        cancel,
        stream_input_size,
        fast_confirm,
        false,
        false,
    )
}

/// The command and the battle starter use the very same navigation loop. The
/// starter supplies its already-owned Battle session rather than acquiring a
/// conflicting NavigateMenus lease between selection and battle.
#[allow(clippy::too_many_arguments)]
fn drive_travel_with_handoff(
    app: &crate::ProfileApp,
    mut quest: ActivityQuest,
    enter: bool,
    receipt_path: &Path,
    prior: Option<Receipt>,
    cv: &mut SidecarClient,
    frame: Option<&Path>,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    stream_input_size: Option<(u32, u32)>,
    fast_confirm: Option<VerifiedConfirm>,
    allow_ap_recovery_handoff: bool,
    allow_inventory_enhance: bool,
) -> Result<ActivityPreview, String> {
    let _temp_dir = if frame.is_none() {
        Some(tempfile::tempdir().map_err(|e| e.to_string())?)
    } else {
        None
    };
    let owned_frame = _temp_dir.as_ref().map(|dir| dir.path().join("activity.png"));
    let frame_path = frame
        .or(owned_frame.as_deref())
        .ok_or("缺少活动截图路径")?;
    let mut route = RouteState::default();
    let mut need_fresh_frame = quest.kind == "raid" && enter;
    let has_prior = prior.is_some();
    if let Some(prior) = prior {
        if prior.quest_id != quest.quest_id || Some(prior.serial.as_str()) != device.serial() {
            return Err("另一次活动入场结果尚未核对，请先查看游戏".into());
        }
        // A persisted result check must retain the actual (possibly discounted)
        // cost. It must not replace it with a later catalog price.
        let ap = prior.ap.unwrap_or(quest.ap);
        let pods = prior.storm_pods.unwrap_or(quest.storm_pods);
        quest = quest.with_entry_cost(ap, pods)?;
        route.sent = Some(prior.sent);
    }
    let mut sent_deadline = None;
    let mut inventory_candidate: Option<inventory_full::Warning> = None;
    let mut sent_polls = 0;
    if let (Some(verified), Some(_)) = (fast_confirm, stream_input_size) {
        if can_fast_confirm(verified, &quest, enter, has_prior, Instant::now()) {
            cancel.check()?;
            let (fresh_size, rows) = super::super::cn_nav::observe_with_recovery(
                app,
                cv,
                device,
                cancel,
                frame_path,
                true,
                |cv, path, size| {
                    if cv.detect(Some(path))? == Screen::SupportSelect {
                        return Ok((size, Vec::new()));
                    }
                    let rows = cv
                        .ocr_activity(Some(path), CONFIRM_AREA, Some(&quest.title))?
                        .fragments;
                    Ok((size, rows))
                },
            )?;
            // Re-check the TTL *after* observation/recovery and verify
            // the live cost dialog + confirm point from this exact fresh frame
            // (using this frame's tap size) before writing receipt or tapping.
            if can_fast_confirm(verified, &quest, enter, has_prior, Instant::now()) {
                // The preview can already be cheaper than the catalog.
                // cost_checked enforces that lower ceiling on the fresh frame.
                quest.storm_pods = verified.storm_pods;
                let live_quote = match cost_checked(&rows, &quest, enter) {
                    Ok(quote) => quote,
                    Err(CostReadError::ConfirmedMismatch(message)) => return Err(message),
                    Err(CostReadError::Unreadable(_)) => None,
                };
                if let Some(live_quote) = live_quote {
                    if live_quote.ap != verified.ap {
                        return Err("入场费用已变化，请重新核对费用".into());
                    }
                    if live_quote.storm_pods != verified.storm_pods {
                        quest.storm_pods = live_quote.storm_pods;
                    }
                    if let Some(confirm_point) = live_quote.confirm_point {
                        cancel.check()?;
                        let receipt = Receipt {
                            quest_id: quest.quest_id,
                            serial: device.serial().ok_or("ADB设备未连接")?.into(),
                            sent: Sent::Confirmation,
                            ap: Some(quest.ap),
                            storm_pods: Some(quest.storm_pods),
                        };
                        write_json_atomic(receipt_path, &Some(receipt), "活动入场回执")?;
                        route.sent = Some(Sent::Confirmation);
                        sent_deadline = Some(Instant::now() + Duration::from_secs(15));
                        tap(cv, device, fresh_size, cancel, confirm_point)?;
                        need_fresh_frame = true;
                        cancel.wait(Duration::from_millis(220));
                    }
                }
            }
        }
    }
    for _ in 0..100 {
        cancel.check()?;
        if let Some(sent) = route.sent {
            sent_polls += 1;
            let (screen, size, warning) = super::super::cn_nav::observe_with_recovery(
                app,
                cv,
                device,
                cancel,
                frame_path,
                need_fresh_frame,
                |cv, path, size| {
                    let screen = cv.detect(Some(path))?;
                    // The normal fast path is still a single screen check.
                    // Inspect only stalled entry, using the same frozen frame.
                    let warning = if screen == Screen::Unknown && (sent_polls >= 2 || has_prior) {
                        let rows = cv.ocr_region(Some(path), inventory_full::AREA)?;
                        inventory_full::classify(&rows.fragments)
                    } else {
                        None
                    };
                    Ok((screen, size, warning))
                },
            )?;
            need_fresh_frame = true;
            if let Some(warning) = warning {
                if !can_clear_inventory_receipt(sent, quest.storm_pods, warning.kind) {
                    return Err(format!(
                        "{}。入场费用仍待核对，已保留回执，不会重复入场",
                        warning.message()
                    ));
                }
                if warning.close(true).is_err() && warning.kind == inventory_full::Kind::Servant {
                    return Err(warning.message());
                }
                if let Some(previous) = inventory_candidate {
                    if !previous.same(warning) {
                        return Err(format!("{}。弹窗已变化，已保留入场回执", warning.message()));
                    }
                    // A verified zero-pod row was refused, never a paid
                    // confirmation. Clearing this receipt cannot repay a fee.
                    cancel.check()?;
                    let close = warning.close(allow_inventory_enhance && allow_ap_recovery_handoff);
                    if let Ok(point) = &close {
                        tap(
                            cv,
                            device,
                            stream_input_size.unwrap_or(size),
                            cancel,
                            *point,
                        )?;
                        super::super::cn_bond_workflow::remember_activity_preview(app, &quest)?;
                    }
                    write_json_atomic(receipt_path, &Option::<Receipt>::None, "活动入场回执")?;
                    close?;
                    return Ok(ActivityPreview {
                        servant_box_full: true,
                        message: "从者背包已满，未入场，准备按授权强化".into(),
                        ..preview(&quest, false)
                    });
                }
                inventory_candidate = Some(warning);
                cancel.wait(Duration::from_millis(180));
                continue;
            }
            inventory_candidate = None;
            let outcome =
                classify_sent_screen(screen, allow_ap_recovery_handoff, sent, quest.storm_pods);
            if let Some(arrival) = resolve_sent_screen(outcome, &quest, receipt_path, |target, refill| {
                super::super::cn_bond_workflow::remember_activity_route(app, target, refill)
            })? {
                return Ok(arrival);
            }
            let deadline =
                sent_deadline.get_or_insert_with(|| Instant::now() + Duration::from_secs(15));
            if Instant::now() > *deadline {
                return Err(
                    "已发送活动入场操作，未核对到助战页；再次继续只核对结果，不会重复消耗".into(),
                );
            }
            cancel.wait(Duration::from_millis(180));
            continue;
        }
        // Always require a strictly newer frame after taps, drags, while
        // verifying post-scroll target stability, or while waiting for a
        // fading-in cost confirmation dialog to settle.
        let require_newer = needs_fresh_frame(need_fresh_frame, &route);
        let (size, view) = super::super::cn_nav::observe_with_recovery(
            app,
            cv,
            device,
            cancel,
            frame_path,
            require_newer,
            |cv, path, size| {
                let reading = read(cv, Some(path), Some(&quest), false)?;
                Ok((size, reading.into_page()?))
            },
        )?;
        need_fresh_frame = quest.kind == "raid";
        let action = route
            .next(&view, &quest, enter)
            .inspect_err(|err| log_activity_error(app, &quest, &view, err))?;
        if !matches!(action, Action::Wait) || route.unrecognized == 1 || route.cost_read_retries > 0
        {
            let summary = match &action {
                Action::Tap(p) => format!("Tap({:.3},{:.3})", p.x, p.y),
                Action::Scroll(up) => format!("Scroll(up={up},n={})", route.scrolls),
                Action::EnterRow(p) => format!("EnterRow({:.3},{:.3})", p.x, p.y),
                Action::Confirm(p, _) => format!("Confirm({:.3},{:.3})", p.x, p.y),
                Action::Quote(q) => format!("Quote(ap={},pods={})", q.ap, q.storm_pods),
                Action::Arrived => "Arrived".into(),
                Action::Wait if route.cost_read_retries > 0 => {
                    format!("Wait(cost_retry={})", route.cost_read_retries)
                }
                Action::Wait => format!("Wait(unrecognized={})", route.unrecognized),
            };
            crate::operation_log::emit_debug(
                app,
                crate::operation_log::DebugSource::App,
                format!(
                    "[cn-activity] quest={} terminal={} grand={} grand_list={} leave={} -> {}",
                    quest.quest_id,
                    view.terminal,
                    view.grand,
                    grand_difficulty_list(&view.rows),
                    view.leave.is_some(),
                    summary,
                ),
            );
        }
        let wait_ms = match action {
            Action::Quote(p) => {
                let mut quoted = quest.clone();
                quoted.ap = p.ap;
                quoted.storm_pods = p.storm_pods;
                // A battle-session recheck is internal. Keep the user's
                // preview token until support arrival or an AP recovery handoff.
                if stream_input_size.is_none() || quoted.kind != "raid" || quoted.storm_pods != 0 {
                    super::super::cn_bond_workflow::remember_activity_preview(app, &quoted)?;
                }
                return Ok(p);
            }
            Action::Arrived => {
                super::super::cn_bond_workflow::remember_activity_route(app, &quest, false)?;
                write_json_atomic(receipt_path, &Option::<Receipt>::None, "活动入场回执")?;
                return Ok(ActivityPreview {
                    message: format!("已到达「{}」助战页", quest.title),
                    ..preview(&quest, false)
                });
            }
            Action::Tap(p) => {
                tap(cv, device, size, cancel, p)?;
                need_fresh_frame = true;
                400
            }
            Action::EnterRow(p) | Action::Confirm(p, _) => {
                let sent = if let Action::Confirm(_, pods) = action {
                    quest.storm_pods = pods;
                    Sent::Confirmation
                } else {
                    Sent::Row
                };
                let receipt = Receipt {
                    quest_id: quest.quest_id,
                    serial: device.serial().ok_or("ADB设备未连接")?.into(),
                    sent,
                    ap: Some(quest.ap),
                    storm_pods: Some(quest.storm_pods),
                };
                write_json_atomic(receipt_path, &Some(receipt), "活动入场回执")?;
                route.sent = Some(sent);
                sent_deadline = Some(Instant::now() + Duration::from_secs(15));
                tap(cv, device, size, cancel, p)?;
                need_fresh_frame = true;
                220
            }
            Action::Scroll(up) => {
                let top = Point::new(0.75, 0.34).to_physical(size.0, size.1);
                let bottom = Point::new(0.75, 0.72).to_physical(size.0, size.1);
                let (from, to) = if up { (top, bottom) } else { (bottom, top) };
                cancel.check()?;
                // Hold stationary at the drag endpoint before lifting so Android/Unity
                // VelocityTracker computes ~0 px/s and never flings past the target row.
                crate::touch::swipe_settled_with_cv(device, cv, size, from, to, 420, 260)?;
                need_fresh_frame = true;
                550
            }
            Action::Wait => 180,
        };
        cancel.wait(Duration::from_millis(wait_ms));
    }
    Err("活动导航未到达目标，请检查游戏开放进度".into())
}

#[allow(clippy::too_many_arguments)]
pub(in crate::commands::automation) fn travel_in_battle_session(
    app: &crate::ProfileApp,
    quest: ActivityQuest,
    enter: bool,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    input_size: (u32, u32),
    cancel: &OperationCancellation,
    fast_confirm: Option<VerifiedConfirm>,
    allow_ap_recovery_handoff: bool,
    allow_inventory_enhance: bool,
) -> Result<ActivityPreview, String> {
    let (path, _lock, prior) = open_entry(app)?;
    drive_travel_with_handoff(
        app,
        quest,
        enter,
        &path,
        prior,
        cv,
        None,
        device,
        cancel,
        Some(input_size),
        fast_confirm,
        allow_ap_recovery_handoff,
        allow_inventory_enhance,
    )
}

/// An interrupted entry left its receipt behind. The dialog seen now may have
/// been opened since then for another quest, so only a tap sent by this very
/// navigation may pass it on.
pub(super) fn may_hand_over_refill(refill_follows: bool, prior: Option<&Receipt>) -> bool {
    refill_follows && prior.is_none()
}

pub(super) async fn travel(
    app: crate::ProfileApp,
    quest: ActivityQuest,
    enter: bool,
    external_cancel: Option<Arc<AtomicBool>>,
    // A battle that may refill AP starts right after this navigation.
    refill_follows: bool,
) -> Result<ActivityPreview, String> {
    let (path, lock, prior) = open_entry(&app)?;
    if quest.kind == "raid" && prior.is_none() {
        locate_raid(app.clone(), &quest, external_cancel.clone()).await?;
    }
    let refill_follows = may_hand_over_refill(refill_follows, prior.as_ref());
    with_cn_menu_linked(
        app.clone(),
        external_cancel,
        move |cv, frame, device, cancel| {
            let _lock = lock;
            drive_travel_with_handoff(
                &app,
                quest,
                enter,
                &path,
                prior,
                cv,
                Some(frame),
                device,
                cancel,
                None,
                None,
                refill_follows,
                false,
            )
        },
    )
    .await
}
