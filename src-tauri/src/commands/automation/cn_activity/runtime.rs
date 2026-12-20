//! Activity ingress receipt, cancellation and device navigation.

use super::*;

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
            let mut need_fresh = false;
            for _ in 0..7 {
                let (size, view) = super::super::cn_nav::observe_with_recovery(
                    &app_for_loop,
                    cv,
                    device,
                    cancel,
                    frame,
                    need_fresh,
                    |cv, frame, size| Ok((size, read(cv, Some(frame), Some(&target))?)),
                )?;
                match raid_preflight(&view, &target)? {
                    RaidList::Target(_) | RaidList::Siblings(_) => return Ok(true),
                    RaidList::NeedsTierEvidence | RaidList::Unreadable => {
                        need_fresh = true;
                        cancel.wait(Duration::from_millis(200));
                        continue;
                    }
                    RaidList::Outside => {}
                    RaidList::WrongAp => return Err("柱子战 AP 与目标不一致，未点击关卡".into()),
                    RaidList::Defeated => return Err(RAID_DEPLETED.into()),
                }
                let Some(point) = view.leave else {
                    return Ok(false);
                };
                tap(cv, device, size, cancel, point)?;
                need_fresh = true;
                cancel.wait(Duration::from_millis(700));
            }
            Err("无法核实柱子战列表或弹窗，请检查当前画面".into())
        },
    )
    .await?;
    if !listed {
        super::super::cn_chapter::locate_cn_raid_spot(app, quest, external_cancel).await?;
    }
    Ok(())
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

/// The command and the battle starter use the very same navigation loop. The
/// starter supplies its already-owned Battle session rather than acquiring a
/// conflicting NavigateMenus lease between selection and battle.
#[allow(clippy::too_many_arguments)]
pub(super) fn drive_travel(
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
        if route.sent.is_some() {
            let arrived = super::super::cn_nav::observe_with_recovery(
                app,
                cv,
                device,
                cancel,
                frame_path,
                need_fresh_frame,
                |cv, path, _| {
                    Ok(cv.detect(Some(path)).map_err(|e| e.to_string())? == Screen::SupportSelect)
                },
            )?;
            need_fresh_frame = true;
            if arrived {
                super::super::cn_bond_workflow::remember_activity_route(app, &quest)?;
                write_json_atomic(receipt_path, &Option::<Receipt>::None, "活动入场回执")?;
                return Ok(ActivityPreview {
                    message: format!("已到达「{}」助战页", quest.title),
                    ..preview(&quest, false)
                });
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
            |cv, path, size| Ok((size, read(cv, Some(path), Some(&quest))?)),
        )?;
        need_fresh_frame = quest.kind == "raid";
        let action = match route.next(&view, &quest, enter) {
            Ok(action) => action,
            Err(err) => {
                crate::operation_log::emit_debug(
                    app,
                    crate::operation_log::DebugSource::App,
                    format!(
                        "[cn-activity] quest={} error={} (terminal={} grand={} grand_list={} leave={} rows={})",
                        quest.quest_id,
                        err,
                        view.terminal,
                        view.grand,
                        grand_difficulty_list(&view.rows),
                        view.leave.is_some(),
                        view.rows.len(),
                    ),
                );
                return Err(err);
            }
        };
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
                // preview token until we actually arrive on SupportSelect.
                if stream_input_size.is_none() || quoted.kind != "raid" || quoted.storm_pods != 0 {
                    super::super::cn_bond_workflow::remember_activity_preview(app, &quoted)?;
                }
                return Ok(p);
            }
            Action::Arrived => {
                super::super::cn_bond_workflow::remember_activity_route(app, &quest)?;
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
) -> Result<ActivityPreview, String> {
    let (path, _lock, prior) = open_entry(app)?;
    drive_travel(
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
    )
}

pub(super) async fn travel(
    app: crate::ProfileApp,
    quest: ActivityQuest,
    enter: bool,
    external_cancel: Option<Arc<AtomicBool>>,
) -> Result<ActivityPreview, String> {
    let (path, lock, prior) = open_entry(&app)?;
    if quest.kind == "raid" && prior.is_none() {
        locate_raid(app.clone(), &quest, external_cancel.clone()).await?;
    }
    with_cn_menu_linked(
        app.clone(),
        external_cancel,
        move |cv, frame, device, cancel| {
            let _lock = lock;
            drive_travel(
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
            )
        },
    )
    .await
}
