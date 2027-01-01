use super::super::story_phase::{map_target, verified_map_tap, StoryListScan};
use super::*;
use super::super::{StoryApPolicy, StoryDevice};
use crate::screen::{StoryMapAction, StoryMapKind};

fn submit_on_story_device(
    expected: &StoryDevice,
    settings: &Mutex<AdbDeviceSettings>,
    lease: &crate::device_operation::OperationCancellation,
    submit: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    // Keep selection stable from the last comparison through this single input.
    let settings = settings.lock_or_recover();
    expected.check(&settings, lease.device().as_deref())?;
    lease.check()?;
    submit()
}

// The device lease is also linked by a polling adapter. Serialize the last
// check and submission with scheduler stop so that polling is never authority.
fn chapter_input(
    app: &crate::ProfileApp,
    chapter: &Arc<std::sync::atomic::AtomicBool>,
    lease: &crate::device_operation::OperationCancellation,
    submit: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let (owner, expected) = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let state = store.0.lock_or_recover();
        if !Arc::ptr_eq(chapter, &state.cancel) {
            return Err("章节清理已变化".into());
        }
        (state.bound_scheduler().cloned(), state.story_device.clone())
    };
    let checked = || {
        lease.check()?;
        if chapter.load(Ordering::Acquire) {
            return Err("操作已停止".into());
        }
        if let Some(expected) = &expected {
            let settings = app.state::<Mutex<AdbDeviceSettings>>();
            submit_on_story_device(expected, &settings, lease, submit)
        } else {
            submit()
        }
    };
    if let Some(stop) = owner {
        app.state::<crate::scheduler::SchedulerStore>()
            .input_if_active(&stop, lease, checked)
    } else {
        checked()
    }
}

fn read_map_frame(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &crate::adb::Adb,
    cancel: &crate::device_operation::OperationCancellation,
) -> Result<((u32, u32), StoryQuestListView), String> {
    use crate::commands::automation::cn_nav::{
        observe_with_recovery, probe_cn_modal, CnModalDecision,
    };
    observe_with_recovery(app, cv, device, cancel, frame, true, |cv, frame, size| {
        match probe_cn_modal(cv, frame, None)? {
            CnModalDecision::None => {}
            CnModalDecision::PauseDanger { reason, .. } => return Err(reason),
            _ => return Err("地图出现其他弹窗，请手动核对".into()),
        }
        Ok((
            size,
            cv.read_cn_story_list(frame).map_err(|e| e.to_string())?,
        ))
    })
}

pub(in crate::commands::automation::cn_chapter_clear) fn verified_story_tap(
    expected: &StoryQuestRow,
    live: &StoryQuestListView,
    policy: StoryApPolicy,
    catalog_ap: Option<u32>,
) -> Result<(Point, u32), String> {
    if policy != StoryApPolicy::ZeroOnly
        && super::super::story_phase::blocked_story_push_view(
            live,
            matches!(
                policy,
                StoryApPolicy::NaturalAp {
                    max_ap_per_phase: Some(_),
                    ..
                }
            ),
        )
    {
        validate_story_row_eligible(expected, policy, catalog_ap)?;
        return Err("当前地图标题不清或涉及机关、非主线关卡、LB7，未点击剧情关卡".into());
    }
    verified_row_tap(expected, live, policy, catalog_ap)
}

/// Main Interlude maps carry gates and mechanisms of their own, so only the row counts.
fn verified_row_tap(
    expected: &StoryQuestRow,
    live: &StoryQuestListView,
    policy: StoryApPolicy,
    catalog_ap: Option<u32>,
) -> Result<(Point, u32), String> {
    validate_story_row_eligible(expected, policy, catalog_ap)?;
    if let Some(action) = &live.map_action {
        return Err(format!(
            "地图状态已变化（{}），未点击剧情关卡",
            action.label
        ));
    }
    let fresh = find_matching_story_row(&live.rows, expected)
        .ok_or("当前剧情列表已变化，请重新核对后继续")?;
    validate_story_row_eligible(fresh, policy, catalog_ap)?;
    if policy != StoryApPolicy::ZeroOnly
        && (fresh.progress != expected.progress || fresh.total != expected.total)
    {
        return Err("主线阶段已变化，请重新核对后继续".into());
    }
    Ok((fresh.tap, fresh.ap.ok_or("未能核实关卡 AP")?))
}

pub(in crate::commands::automation::cn_chapter_clear) fn verified_story_entry(
    expected: &StoryQuestRow,
    live: &StoryQuestListView,
    workflow: &super::super::ChapterClearWorkflow,
    catalog_ap: Option<u32>,
    confirmed: Option<&UnreadApPause>,
) -> Result<(Point, Option<u32>), PhaseSegmentOutcome> {
    if let Some(offer) = confirmed {
        let fresh = offer
            .verify_bound(live, workflow, catalog_ap)
            .map_err(PhaseSegmentOutcome::Paused)?;
        return Ok((fresh.tap, fresh.ap));
    }
    let policy = workflow.story_policy();
    let verified = if workflow.mode == ChapterClearMode::StoryPush {
        verified_story_tap(expected, live, policy, catalog_ap)
    } else {
        verified_row_tap(expected, live, policy, catalog_ap)
    };
    verified
        .map(|(tap, ap)| (tap, Some(ap)))
        .map_err(|reason| {
            if let Some(offer) = find_matching_story_row(&live.rows, expected)
                .filter(|row| row.progress == expected.progress && row.total == expected.total
                    && !expected.restricted && !expected.item_cost
                    && validate_story_row_eligible(expected, policy, catalog_ap).is_ok())
                .and_then(|row| UnreadApPause::for_row(row, live, policy, catalog_ap))
            {
                PhaseSegmentOutcome::UnreadableAp(offer, reason)
            } else {
                PhaseSegmentOutcome::Paused(reason)
            }
        })
}

fn entry_modal(
    modal: crate::commands::automation::cn_nav::CnModalDecision,
    confirming: bool,
) -> Option<PhaseSegmentOutcome> {
    use crate::commands::automation::cn_nav::{CnDangerKind, CnModalDecision};
    match modal {
        CnModalDecision::PauseDanger {
            kind: CnDangerKind::ApRecovery,
            ..
        } if !confirming => Some(PhaseSegmentOutcome::ApRecovery),
        CnModalDecision::PauseDanger { reason, .. } => Some(PhaseSegmentOutcome::Paused(reason)),
        CnModalDecision::None => None,
        _ if confirming => Some(PhaseSegmentOutcome::Paused(
            "当前有弹窗，已取消本次确认".into(),
        )),
        _ => None,
    }
}

// Called once outside the read-only retry boundary. Consuming the offer
// here keeps it out of the submission and every subsequent battle segment.
pub(in crate::commands::automation::cn_chapter_clear) fn entry_debit(
    actual: Option<u32>,
    confirmed: Option<UnreadApPause>,
    policy: StoryApPolicy,
    catalog_ap: Option<u32>,
) -> Result<u32, PhaseSegmentOutcome> {
    match (actual, confirmed, policy) {
        (Some(ap), _, _) => Ok(ap),
        (None, Some(_), StoryApPolicy::NaturalAp { .. }) => {
            let ceiling = super::super::story_phase::story_ap_ceiling(policy, catalog_ap);
            if ceiling == 0 {
                return Err(PhaseSegmentOutcome::Paused("上限为 0 AP，必须读清实际费用".into()));
            }
            Ok(ceiling)
        }
        _ => Err(PhaseSegmentOutcome::Paused("未能核实关卡 AP".into())),
    }
}

// Keep the input outside observe_with_recovery so a tap error cannot replay it.
fn submit_story_tap(
    decision: Result<Point, PhaseSegmentOutcome>,
    tap: impl FnOnce(Point) -> Result<(), String>,
) -> Result<Option<PhaseSegmentOutcome>, String> {
    match decision {
        Ok(point) => tap(point).map(|()| None),
        Err(outcome) => Ok(Some(outcome)),
    }
}

fn recovery_exit(fragments: &[OcrFragment]) -> Option<Point> {
    let mut exits = fragments.iter().filter_map(|f| {
        let p = Point::new(f.region.x + f.region.w / 2., f.region.y + f.region.h / 2.);
        let label = f.text.replace(' ', "");
        (f.ocr_confidence >= 0.92
            && matches!(label.as_str(), "关闭" | "取消")
            && (0.20..=0.58).contains(&p.x)
            && (0.68..=0.98).contains(&p.y))
        .then_some(p)
    });
    let point = exits.next()?;
    exits.next().is_none().then_some(point)
}

impl DevicePort {
    // Also handles APRecovery observed by the battle runner or at startup.
    // A missed close is harmless. Never fall back to a coordinate or affirmative action.
    pub(super) async fn dismiss_waiting_ap(&self) -> Result<(), String> {
        use crate::commands::automation::cn_nav::{probe_cn_modal, CnModalDecision, CnDangerKind};
        self.checked()?;
        let chapter = self.cancel_handle();
        let app = self.app.clone();
        with_cn_menu_linked(
            self.app.clone(),
            Some(chapter.clone()),
            move |cv, frame, device, cancel| {
                if !matches!(
                    probe_cn_modal(cv, frame, None)?,
                    CnModalDecision::PauseDanger {
                        kind: CnDangerKind::ApRecovery,
                        ..
                    }
                ) {
                    return Ok(());
                }
                let area = NormRect {
                    x: 0.15,
                    y: 0.66,
                    w: 0.50,
                    h: 0.34,
                };
                if let Some(exit) = cv
                    .ocr_region(Some(frame), area)
                    .ok()
                    .and_then(|ocr| recovery_exit(&ocr.fragments))
                {
                    cancel.check()?;
                    if let Ok(size) = tap_size(device, frame) {
                        let _ = chapter_input(&app, &chapter, cancel, || {
                            crate::touch::tap_humanized_with_cv(device, cv, size, exit)
                        });
                        cancel.wait(Duration::from_millis(650));
                    }
                }
                Ok(())
            },
        )
        .await
    }
}

impl StoryPort for DevicePort {
    async fn unique_main_story_id(&self, title: &str) -> Option<u32> {
        use crate::commands::quest_guide::{
            get_cn_main_story_plan, list_cn_main_story_chapters, QuestGuideCache,
        };
        let cache = tauri::Manager::state::<QuestGuideCache>(self.app.global());
        let catalog = list_cn_main_story_chapters(self.app.clone(), cache.clone(), None).await.ok()?;
        let mut quests = Vec::new();
        for chapter in catalog.chapters {
            let plan = get_cn_main_story_plan(self.app.clone(), cache.clone(), chapter.id).await.ok()?;
            quests.extend(plan.quests.into_iter().map(|q| (q.quest.quest_id, q.quest.name)));
        }
        super::super::story_phase::unique_story_id(
            title,
            quests.iter().map(|(id, name)| (*id, name.as_str())),
        )
    }

    fn read(&self) -> Result<Saved, String> {
        self.checked()
    }
    fn save(&mut self, saved: Saved) -> Result<(), String> {
        <Self as Port>::save(self, saved)
    }
    async fn inspect_startup_screen(&mut self) -> Result<StoryStartupCheck, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        let app_for_read = self.app.clone();
        with_cn_menu_linked(
            self.app.clone(),
            Some(cancel),
            move |cv, frame, device, cancel| {
                crate::commands::automation::cn_nav::observe_with_recovery(
                    &app_for_read,
                    cv,
                    device,
                    cancel,
                    frame,
                    false,
                    |cv, frame, _| {
                        cancel.check()?;
                        let screen = cv.detect(Some(frame)).map_err(|e| e.to_string())?;
                        let modal = crate::commands::automation::cn_nav::probe_cn_modal(
                            cv,
                            frame,
                            Some(screen),
                        )?;
                        let attack_button_visible = if screen == Screen::Battle {
                            find_point(cv, frame, "Battle", "attack_button")?.is_some()
                        } else {
                            false
                        };
                        evaluate_story_startup_decision(screen, modal, attack_button_visible)
                    },
                )
            },
        )
        .await
    }
    async fn scan_list(&mut self, scan: StoryListScan) -> Result<StoryQuestListView, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        if scan == StoryListScan::SettleRewards {
            let after_battle = std::mem::take(&mut self.settled_battle);
            close_clear_reward(self.app.clone(), cancel.clone(), after_battle).await?;
        }
        self.checked()?;
        let app_for_read = self.app.clone();
        with_cn_menu_linked(
            self.app.clone(),
            Some(cancel),
            move |cv, frame, device, cancel| {
                let mut again = false;
                // Every look freezes, reads and releases a frame of its own.
                super::super::story_phase::read_until_priced(|| {
                    let newer = std::mem::replace(&mut again, true);
                    if newer {
                        cancel.wait(Duration::from_millis(450));
                        cancel.check()?;
                    }
                    crate::commands::automation::cn_nav::observe_with_recovery(
                        &app_for_read,
                        cv,
                        device,
                        cancel,
                        frame,
                        newer || scan == StoryListScan::ConfirmUnreadAp,
                        |cv, frame, _| {
                            cancel.check()?;
                            if let crate::commands::automation::cn_nav::CnModalDecision::PauseDanger {
                                reason,
                                ..
                            } = crate::commands::automation::cn_nav::probe_cn_modal(cv, frame, None)?
                            {
                                return Err(reason);
                            }
                            cv.read_cn_story_list(frame).map_err(|e| e.to_string())
                        },
                    )
                })
            },
        )
        .await
    }
    async fn advance_map(&mut self, target: &StoryMapAction) -> Result<StoryQuestListView, String> {
        self.checked()?;
        let target = target.clone();
        let chapter = self.cancel_handle();
        let app = self.app.clone();
        with_cn_menu_linked(
            self.app.clone(),
            Some(chapter.clone()),
            move |cv, frame, device, cancel| {
                let (size, live) = read_map_frame(&app, cv, frame, device, cancel)?;
                let point = verified_map_tap(&target, &live)?;
                chapter_input(&app, &chapter, cancel, || {
                    crate::touch::tap_humanized_with_cv(device, cv, size, point)
                })?;
                cancel.wait(Duration::from_millis(950));
                let (_, mut after) = read_map_frame(&app, cv, frame, device, cancel)?;
                if target.kind == StoryMapKind::SonarCell
                    && after
                        .map_action
                        .as_ref()
                        .is_some_and(|a| a.kind == StoryMapKind::SonarConfirm)
                {
                    let confirm = map_target(&after, true)?;
                    let (size, fresh) = read_map_frame(&app, cv, frame, device, cancel)?;
                    let point = verified_map_tap(confirm, &fresh)?;
                    chapter_input(&app, &chapter, cancel, || {
                        crate::touch::tap_humanized_with_cv(device, cv, size, point)
                    })?;
                    cancel.wait(Duration::from_millis(950));
                    after = read_map_frame(&app, cv, frame, device, cancel)?.1;
                }
                Ok(after)
            },
        )
        .await
    }
    async fn auto_locate_story_list(&mut self) -> Result<Option<StoryQuestListView>, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        let workflow = self.checked()?.workflow;
        if workflow.mode == ChapterClearMode::StoryPush {
            return crate::commands::automation::cn_chapter::open_current_story_map(
                self.app.clone(),
                !self.entered_quest,
                cancel,
            )
            .await;
        }
        open_cn_main_interlude_story_list(
            self.app.clone(),
            workflow.interlude_ap_ceiling(),
            cancel,
        )
        .await
    }
    async fn scroll_list_down(&mut self) -> Result<(), String> {
        self.checked()?;
        let chapter = self.cancel_handle();
        let app = self.app.clone();
        with_cn_menu_linked(
            self.app.clone(),
            Some(chapter.clone()),
            move |cv, frame, device, cancel| {
                cancel.check()?;
                let (w, h) = tap_size(device, frame)?;
                use crate::commands::automation::cn_nav::{probe_cn_modal, CnModalDecision};
                if let CnModalDecision::PauseDanger { reason, .. } =
                    probe_cn_modal(cv, frame, None)?
                {
                    return Err(reason);
                }
                let from = Point::new(0.74, 0.76).to_physical(w, h);
                let to = Point::new(0.74, 0.28).to_physical(w, h);
                chapter_input(&app, &chapter, cancel, || {
                    crate::touch::swipe_settled_with_cv(device, cv, (w, h), from, to, 420, 240)
                })?;
                cancel.wait(Duration::from_millis(750));
                cancel.check()?;
                Ok(())
            },
        )
        .await
    }
    async fn drive_phase_segment(
        &mut self,
        row_to_tap: Option<&StoryQuestRow>,
        route: &mut StoryPhaseRoute,
        _label: &str,
    ) -> Result<PhaseSegmentOutcome, String> {
        self.checked()?;
        self.entered_quest |= row_to_tap.is_some();
        let cancel = self.cancel_handle();
        let mut saved = self.checked()?;
        let policy = saved.workflow.story_policy();
        let catalog_ap = saved
            .workflow
            .quests
            .iter()
            .find(|q| Some(q.quest_id) == saved.workflow.current_quest_id)
            .and_then(|q| q.catalog_ap);
        let target = row_to_tap.cloned();
        // Do not copy the one-shot confirmation into any later segment.
        let confirmed = route.confirmed_unread_ap.take();
        let mut route_state = route.clone();
        if target.is_some() {
            route_state.begin_entry();
        }
        let app_for_loop = self.app.clone();
        let chapter = cancel.clone();
        let (outcome, updated_route, repriced) = with_cn_menu_linked(
            self.app.clone(),
            Some(cancel),
            move |cv, frame, device, cancel| {
                let mut need_fresh = false;
                let mut repriced = None;
                if let Some(ref expected) = target {
                    cancel.check()?;
                    // A live item price overrides AP 0. Return the decision separately
                    // from CV errors so a rejected row pauses without another probe.
                    let (size, decision) = crate::commands::automation::cn_nav::observe_with_recovery(
                        &app_for_loop,
                        cv,
                        device,
                        cancel,
                        frame,
                        confirmed.is_some(),
                        |cv, frame, size| {
                            let modal = crate::commands::automation::cn_nav::probe_cn_modal(cv, frame, None)?;
                            if let Some(outcome) = entry_modal(modal, confirmed.is_some()) {
                                return Ok((size, Err(outcome)));
                            }
                            let live = cv.read_cn_story_list(frame).map_err(|e| e.to_string())?;
                            let tap = verified_story_entry(expected, &live, &saved.workflow, catalog_ap, confirmed.as_ref());
                            Ok((size, tap))
                        },
                    )?;
                    let decision = decision.and_then(|(point, actual)| {
                        let debit = entry_debit(actual, confirmed, policy, catalog_ap)?;
                        if expected.ap != Some(debit) {
                            let ready = saved.reprice_story_entry(debit);
                            repriced = Some(saved);
                            if !ready {
                                return Err(PhaseSegmentOutcome::Paused(
                                    "实测体力不足，等待自然恢复".into(),
                                ));
                            }
                        }
                        Ok(point)
                    });
                    if let Some(paused) = submit_story_tap(decision, |tap| {
                        chapter_input(&app_for_loop, &chapter, cancel, || {
                            crate::touch::tap_humanized_with_cv(device, cv, size, tap)
                        })
                    })? {
                        return Ok((paused, route_state, repriced));
                    }
                    cancel.wait(Duration::from_millis(650));
                    need_fresh = true;
                }

                loop {
                    cancel.check()?;
                    let (size, (obs, support_modal)) =
                        crate::commands::automation::cn_nav::observe_with_recovery(
                            &app_for_loop,
                            cv,
                            device,
                            cancel,
                            frame,
                            need_fresh,
                            |cv, frame, size| {
                                Ok((
                                    size,
                                    observe_story_frame(
                                        cv,
                                        frame,
                                        route_state.activity_seen(),
                                        route_state.battle_completed(),
                                        route_state.allow_prebattle_support_modal(),
                                        route_state.support_modal_context(),
                                    )?,
                                ))
                            },
                        )?;
                    need_fresh = false;
                    let action = if let Some(modal_action) = support_modal {
                        route_state.advance_support_modal(modal_action)
                    } else {
                        route_state.next(&obs)
                    };
                    match action {
                        StoryPhaseAction::Tap { point, .. } => {
                            chapter_input(&app_for_loop, &chapter, cancel, || {
                                crate::touch::tap_humanized_with_cv(device, cv, size, point)
                            })?;
                            need_fresh = true;
                            cancel.wait(Duration::from_millis(550));
                        }
                        StoryPhaseAction::Wait(_) => {
                            cancel.wait(Duration::from_millis(500));
                        }
                        StoryPhaseAction::ApRecovery => {
                            return Ok((PhaseSegmentOutcome::ApRecovery, route_state, repriced));
                        }
                        StoryPhaseAction::RecoverApWithApples => {
                            chapter_input(&app_for_loop, &chapter, cancel, || Ok(()))?;
                            return Ok((
                                PhaseSegmentOutcome::RecoverApWithApples,
                                route_state,
                                repriced,
                            ));
                        }
                        StoryPhaseAction::EnterAgain => {
                            return Ok((PhaseSegmentOutcome::EnterAgain, route_state, repriced));
                        }
                        StoryPhaseAction::HandOffBattle { direct_battle } => {
                            // Check the actual navigation lease before releasing it.
                            chapter_input(&app_for_loop, &chapter, cancel, || Ok(()))?;
                            return Ok((
                                PhaseSegmentOutcome::HandOffBattle { direct_battle },
                                route_state,
                                repriced,
                            ));
                        }
                        StoryPhaseAction::Pause(reason) => {
                            return Ok((
                                PhaseSegmentOutcome::Paused(reason),
                                route_state,
                                repriced,
                            ));
                        }
                        StoryPhaseAction::Settled => {
                            cancel.wait(Duration::from_millis(450));
                            let after = crate::commands::automation::cn_nav::observe_with_recovery(
                                &app_for_loop,
                                cv,
                                device,
                                cancel,
                                frame,
                                true,
                                |cv, frame, _| {
                                    if policy != StoryApPolicy::ZeroOnly {
                                        use crate::commands::automation::cn_nav::{
                                            probe_cn_modal, CnModalDecision,
                                        };
                                        if let CnModalDecision::PauseDanger { reason, .. } =
                                            probe_cn_modal(cv, frame, None)?
                                        {
                                            return Err(reason);
                                        }
                                    }
                                    cv.read_cn_story_list(frame).map_err(|e| e.to_string())
                                },
                            )?;
                            return Ok((
                                PhaseSegmentOutcome::Settled(after),
                                route_state,
                                repriced,
                            ));
                        }
                    }
                }
            },
        )
        .await?;
        if let Some(updated) = repriced {
            Port::save(self, updated)?;
        }
        *route = updated_route;
        Ok(outcome)
    }
    async fn battle(
        &mut self,
        config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String> {
        let expected = {
            let store = self.app.state::<ChapterClearWorkflowStore>();
            let state = store.0.lock_or_recover();
            state.story_device.clone()
        };
        let Some(expected) = expected else {
            self.checked()?;
            return self.run_battle_inner(config, attempt, None).await;
        };
        self.battle_on_device(config, attempt, expected).await
    }
}

impl DevicePort {
    /// The free queue binds no device for its whole run. An apple must still be
    /// eaten on the device whose dialog was read.
    pub(super) async fn refill_on_device(
        &mut self,
        config: RunConfig,
    ) -> Result<BattleOutcome, String> {
        let saved = self.checked()?;
        let expected = {
            let settings = self.app.state::<Mutex<AdbDeviceSettings>>();
            let settings = settings.lock_or_recover();
            super::super::StoryDevice::manual(&saved, settings.selection_revision, &settings)?
        };
        let app = self.app.clone();
        let store = app.state::<ChapterClearWorkflowStore>();
        store.0.lock_or_recover().bind_refill_device(self.generation, Some(expected.clone()));
        let outcome = self
            .battle_on_device(config, uuid::Uuid::new_v4().to_string(), expected)
            .await;
        store.0.lock_or_recover().bind_refill_device(self.generation, None);
        outcome
    }

    async fn battle_on_device(
        &mut self,
        config: RunConfig,
        attempt: String,
        expected: super::super::StoryDevice,
    ) -> Result<BattleOutcome, String> {
        use std::future::{poll_fn, Future};
        let saved = self.checked()?;
        let app = self.app.clone();
        let store = app.state::<ChapterClearWorkflowStore>();
        let chapter = self.cancel_handle();
        let mut battle = std::pin::pin!(self.run_battle_inner(config, attempt, None));
        // The launcher captures the selected serial and installs the battle handle
        // synchronously, then awaits completion. Never hold the gate while waiting.
        poll_fn(|cx| {
            let _handoff = store.1.lock_or_recover();
            let settings = app.state::<Mutex<AdbDeviceSettings>>();
            expected.check(&settings.lock_or_recover(), saved.serial.as_deref())?;
            if chapter.load(Ordering::Acquire) {
                return std::task::Poll::Ready(Err("章节清理已停止".into()));
            }
            battle.as_mut().poll(cx)
        })
        .await
    }
}

impl StoryChapterPort for DevicePort {
    fn read(&self) -> Result<Saved, String> {
        self.checked()
    }
    fn save(&mut self, saved: Saved) -> Result<(), String> {
        <Self as Port>::save(self, saved)
    }
    fn resolve_project_config(&self, project_id: &str) -> Result<RunConfig, String> {
        let project = crate::commands::projects::read_projects(&self.app)?
            .into_iter()
            .find(|p| p.id == project_id)
            .ok_or_else(|| format!("特殊关卡自选队伍已不存在（{project_id}），请重新选择"))?;
        if project.advanced_mode {
            return Err(format!("特殊关卡自选队伍「{}」需为普通队伍", project.name));
        }
        Ok(RunConfig::from_project(&project))
    }
    async fn inspect_startup_screen(&mut self) -> Result<StoryStartupCheck, String> {
        <Self as StoryPort>::inspect_startup_screen(self).await
    }
    async fn locate_quest_list(
        &mut self,
        quest_id: u32,
        chapter_quest_titles: &[String],
        settle_rewards: bool,
    ) -> Result<StoryChapterLocateOutcome, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        if settle_rewards
            && close_clear_reward_checked(
                self.app.clone(),
                cancel.clone(),
                std::mem::take(&mut self.settled_battle),
            )
            .await?
                == ClearRewardOutcome::ApRecovery
        {
            return Ok(StoryChapterLocateOutcome::ApRecovery);
        }
        self.checked()?;
        locate_cn_story_chapter_quest(
            self.app.clone(),
            quest_id,
            chapter_quest_titles.to_vec(),
            self.checked()?.workflow.mode == ChapterClearMode::StoryPush,
            cancel,
        )
        .await
        .map(|place| match place {
            StoryQuestPlace::List(view) => StoryChapterLocateOutcome::List(view),
            StoryQuestPlace::NothingNext => StoryChapterLocateOutcome::NothingNext,
            StoryQuestPlace::ChapterCleared(message) => StoryChapterLocateOutcome::ChapterCleared(message),
        })
    }
    async fn scan_current_list(&mut self, scan: StoryListScan) -> Result<StoryQuestListView, String> {
        <Self as StoryPort>::scan_list(self, scan).await
    }
    async fn scroll_list_down(&mut self) -> Result<(), String> {
        <Self as StoryPort>::scroll_list_down(self).await
    }
    async fn drive_phase_segment(
        &mut self,
        row_to_tap: Option<&StoryQuestRow>,
        route: &mut StoryPhaseRoute,
        label: &str,
    ) -> Result<PhaseSegmentOutcome, String> {
        <Self as StoryPort>::drive_phase_segment(self, row_to_tap, route, label).await
    }
    async fn battle(
        &mut self,
        config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String> {
        <Self as StoryPort>::battle(self, config, attempt).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_story_without_ap_reserve_rejects_device_changes_before_start_and_input() {
        use super::super::super::{workflow, Control, DEVICE_CHANGED};
        let project =
            crate::commands::projects::new_project("主线".into(), false, Default::default());
        let mut saved = workflow::new_story_list_saved(
            RunConfig::from_project(&project),
            0,
            "当前主线地图".into(),
            Some("A".into()),
        );
        saved.enable_story_push(None, None);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("chapter.json");
        let settings = Mutex::new(AdbDeviceSettings {
            selected_adb_serial: Some("A".into()),
            selection_revision: 7,
            ..Default::default()
        });
        let mut control = Control::default();
        control
            .begin_manual_story(saved.clone(), &file, 7, &settings)
            .unwrap();
        assert!(control.working && control.bound_scheduler().is_none());
        let expected = control.story_device.as_ref().unwrap();
        let lease = crate::device_operation::OperationCancellation::default();
        lease.bind_device("A").unwrap();
        let mut taps = 0;
        submit_on_story_device(expected, &settings, &lease, || {
            taps += 1;
            Ok(())
        })
        .unwrap();
        for (serial, revision) in [("B", 8), ("A", 9)] {
            {
                let mut settings = settings.lock_or_recover();
                settings.selected_adb_serial = Some(serial.into());
                settings.selection_revision = revision;
            }
            let result = submit_on_story_device(expected, &settings, &lease, || {
                taps += 1;
                Ok(())
            });
            assert_eq!(result.unwrap_err(), DEVICE_CHANGED);
            assert_eq!(taps, 1);
            let mut pending = Control::default();
            assert_eq!(
                pending
                    .begin_manual_story(saved.clone(), &file, 7, &settings)
                    .unwrap_err(),
                DEVICE_CHANGED
            );
            assert!(!pending.working);
        }
        // An explicit new manual run can pin the newly confirmed selection.
        assert!(StoryDevice::manual(&saved, 9, &settings.lock_or_recover()).is_ok());
    }

    #[test]
    fn manual_story_reselection_synchronously_stops_only_the_bound_menu() {
        use super::super::super::{workflow, Control};
        let project =
            crate::commands::projects::new_project("主线".into(), false, Default::default());
        let saved = workflow::new_story_list_saved(
            RunConfig::from_project(&project),
            0,
            "主线".into(),
            Some("A".into()),
        );
        let dir = tempfile::tempdir().unwrap();
        let settings = Mutex::new(AdbDeviceSettings {
            selected_adb_serial: Some("A".into()),
            selection_revision: 7,
            ..Default::default()
        });
        let mut control = Control::default();
        control
            .begin_manual_story(saved, &dir.path().join("story.json"), 7, &settings)
            .unwrap();
        let chapter = control.cancel.clone();
        let coordinator = DeviceOperationCoordinator::default();
        let reserve = || {
            coordinator
                .reserve(crate::device_operation::DeviceOperation::NavigateMenus)
                .unwrap()
        };
        let first = reserve();
        first.bind_device("A").unwrap();
        let menu = first.cancellation();
        control
            .bind_story_navigation(&chapter, &menu, &settings)
            .unwrap();
        assert!(!control.cancel_changed_story_device(&settings));
        assert!(!menu.is_cancelled());
        settings.lock_or_recover().selection_revision = 9;
        assert!(control.cancel_changed_story_device(&settings));
        assert!(chapter.load(Ordering::Acquire) && menu.is_cancelled());
        drop(first);
        let unrelated = reserve();
        control
            .bind_story_navigation(&Arc::default(), &unrelated.cancellation(), &settings)
            .unwrap();
        assert!(control.cancel_changed_story_device(&settings));
        assert!(!unrelated.cancellation().is_cancelled());
    }

    #[test]
    fn selecting_another_device_cancels_a_free_quest_refill() {
        use super::super::super::{workflow, Control};
        use crate::runner::{BattleRunHandle, RunnerState};
        let project =
            crate::commands::projects::new_project("首通".into(), false, Default::default());
        let saved = workflow::new_story_list_saved(
            RunConfig::from_project(&project),
            0,
            "首通".into(),
            Some("A".into()),
        );
        let settings = Mutex::new(AdbDeviceSettings {
            selected_adb_serial: Some("A".into()),
            selection_revision: 7,
            ..Default::default()
        });
        let device = StoryDevice::manual(&saved, 7, &settings.lock_or_recover()).unwrap();
        for bound in [true, false] {
            settings.lock_or_recover().selected_adb_serial = Some("A".into());
            settings.lock_or_recover().selection_revision = 7;
            let run = Arc::new(BattleRunHandle::new(
                uuid::Uuid::nil(),
                RunnerState::Running,
                Some(1),
            ));
            let mut control = Control {
                working: true,
                generation: 3,
                current: Some(saved.clone()),
                battle: Some(run.clone()),
                ..Default::default()
            };
            control.bind_refill_device(3, Some(device.clone()));
            // A late clean-up of an older run must not unbind this one.
            control.bind_refill_device(if bound { 2 } else { 3 }, None);
            settings.lock_or_recover().selected_adb_serial = Some("B".into());
            settings.lock_or_recover().selection_revision = 8;
            assert_eq!(control.cancel_changed_story_device(&settings), bound);
            assert_eq!(run.cancel.load(Ordering::Acquire), bound);
            assert_eq!(control.cancel.load(Ordering::Acquire), bound);
        }
    }

    #[test]
    fn dispatched_story_checks_budget_lease_and_selection_at_submission() {
        use super::super::super::{workflow, ChapterDispatch, Control, DEVICE_CHANGED};
        let project =
            crate::commands::projects::new_project("主线".into(), false, Default::default());
        let mut saved = workflow::new_story_list_saved(
            RunConfig::from_project(&project),
            108,
            "终局".into(),
            Some("A".into()),
        );
        saved.enable_story_push(None, Some((80, 5)));
        let dispatch = ChapterDispatch {
            serial: saved.serial.clone(),
            revision: 7,
            cancel: Default::default(),
            own_id: None,
            peer_id: None,
        };
        let dir = tempfile::tempdir().unwrap();
        let mut control = Control::default();
        control
            .begin_bound(
                saved,
                &dir.path().join("chapter.json"),
                Some(&dispatch),
                false,
            )
            .unwrap();
        let expected = control.story_device.as_ref().unwrap();
        let mut taps = 0;
        for (selected, revision, transport) in [
            ("B", 8, "B"),
            ("B", 8, "A"),
            ("A", 9, "A"),
            ("A", 7, "B"),
            ("A", 7, "A"),
        ] {
            let lease = crate::device_operation::OperationCancellation::default();
            lease.bind_device(transport).unwrap();
            let settings = Mutex::new(AdbDeviceSettings {
                selected_adb_serial: Some(selected.into()),
                selection_revision: revision,
                ..Default::default()
            });
            let result = submit_on_story_device(expected, &settings, &lease, || {
                taps += 1;
                Ok(())
            });
            if (selected, revision, transport) == ("A", 7, "A") {
                result.unwrap();
                assert_eq!(taps, 1);
            } else {
                assert_eq!(result.unwrap_err(), DEVICE_CHANGED);
                assert_eq!(taps, 0);
            }
        }
    }

    #[test]
    fn story_push_rechecks_live_price_and_only_recognizes_safe_recovery_exits() {
        let fragment = |text: &str| OcrFragment {
            text: text.into(),
            ocr_confidence: 0.99,
            region: NormRect {
                x: 0.4,
                y: 0.8,
                w: 0.1,
                h: 0.05,
            },
        };
        for label in [
            "苹果",
            "圣晶石",
            "令咒",
            "确认",
            "恢复",
            "续关",
            "是",
            "取消并恢复",
        ] {
            assert!(recovery_exit(&[fragment(label)]).is_none());
        }
        assert!(recovery_exit(&[fragment("关闭")]).is_some());
        assert!(recovery_exit(&[fragment("取消"), fragment("关闭")]).is_none());
        let mut row: StoryQuestRow = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../sidecar/cv-code/tests/test_data/cn_story_mixed_item_cost_row.json"
        )))
        .unwrap();
        row.item_cost = false;
        row.ap_observed.clear();
        row.ap = Some(10);
        let policy = StoryApPolicy::NaturalAp {
            max_ap_per_phase: None,
            reserve: 0,
        };
        let mut view = StoryQuestListView {
            rows: vec![row.clone()],
            at_top: true,
            at_bottom: true,
            chapter_header: String::new(),
            point_gate_text: String::new(),
            map_action: None,
        };
        assert!(verified_story_tap(&row, &view, policy, Some(20)).is_ok());
        view.rows[0].ap = Some(20);
        assert_eq!(
            verified_story_tap(&row, &view, policy, Some(20)).unwrap().1,
            20
        );
        for cost in [None, Some(21), Some(999)] {
            view.rows[0].ap = cost;
            assert!(verified_story_tap(&row, &view, policy, Some(20)).is_err());
        }
        view.rows[0].ap = Some(0);
        assert!(verified_story_tap(&row, &view, policy, Some(20)).is_ok());
        view.chapter_header = "黄金树海纪行".into();
        assert!(verified_story_tap(&row, &view, policy, Some(20)).is_err());
        view.chapter_header.clear();
        let quick = StoryApPolicy::NaturalAp {
            max_ap_per_phase: Some(40),
            reserve: 0,
        };
        assert!(verified_story_tap(&row, &view, quick, None).is_err());
        view.chapter_header = "终局特异点".into();
        assert!(verified_story_tap(&row, &view, quick, None).is_ok());
        view.chapter_header = "米克特".into();
        assert!(verified_story_tap(&row, &view, quick, None).is_err());
        view.chapter_header.clear();
        view.rows[0].item_cost = true;
        assert!(verified_story_tap(&row, &view, policy, Some(20)).is_err());
    }

    #[test]
    fn unread_ap_live_modal_vetoes_submission_before_any_tap() {
        use crate::commands::automation::cn_nav::arbitrate_cn_modal;
        for (screen, text) in [
            (Some(Screen::APRecovery), ""),
            (None, "是否续关"),
            (None, "使用圣晶石继续战斗"),
            (None, "使用令咒继续战斗"),
        ] {
            let body = [OcrFragment {
                text: text.into(),
                ocr_confidence: 0.99,
                region: NormRect {
                    x: 0.4,
                    y: 0.4,
                    w: 0.2,
                    h: 0.1,
                },
            }];
            let modal = arbitrate_cn_modal(screen, &body, &[], &[], &[]);
            let decision = match entry_modal(modal, true) {
                Some(outcome) => Err(outcome),
                None => Ok(Point::new(0.7, 0.3)),
            };
            let outcome = submit_story_tap(decision, |_| panic!("unsafe tap: {text}")).unwrap();
            assert!(matches!(outcome, Some(PhaseSegmentOutcome::Paused(_))));
        }
    }

    #[test]
    fn pre_tap_checks_both_prices_and_only_returns_a_verified_live_point() {
        let verified_story_tap = |expected: &StoryQuestRow, live: &StoryQuestListView| {
            super::verified_story_tap(expected, live, StoryApPolicy::ZeroOnly, None)
                .map(|(point, _)| point)
        };
        let mut rows: Vec<StoryQuestRow> = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../sidecar/cv-code/tests/test_data/cn_story_item_cost_rows.json"
        )))
        .unwrap();
        // Real mixed-list OCR with 任务进行度 above the split 入场券 / 2 price.
        rows.push(
            serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../sidecar/cv-code/tests/test_data/cn_story_mixed_item_cost_row.json"
            )))
            .unwrap(),
        );
        let view = |row: &StoryQuestRow| StoryQuestListView {
            map_action: None,
            rows: vec![row.clone()],
            at_top: true,
            at_bottom: true,
            chapter_header: String::new(),
            point_gate_text: String::new(),
        };
        for item in rows {
            let mut ordinary = item.clone();
            ordinary.item_cost = false;
            ordinary.ap = Some(0);
            let mut taps = Vec::new();
            let outcome = submit_story_tap(
                verified_story_tap(&ordinary, &view(&item)).map_err(PhaseSegmentOutcome::Paused),
                |point| {
                    taps.push(point);
                    Ok(())
                },
            )
            .unwrap();
            assert!(matches!(outcome, Some(PhaseSegmentOutcome::Paused(reason))
                if reason.contains("活动专属道具") && reason.contains(&item.title)));
            assert!(taps.is_empty(), "复核发现道具费用时不能点击");
            for (expected, fresh) in [(&ordinary, &item), (&item, &ordinary)] {
                let reason = verified_story_tap(expected, &view(fresh)).unwrap_err();
                assert!(reason.contains("活动专属道具") && reason.contains(&item.title));
            }
            let mut moved = ordinary.clone();
            moved.tap.y = 0.7;
            let mut live = view(&moved);
            assert!(submit_story_tap(
                verified_story_tap(&ordinary, &live).map_err(PhaseSegmentOutcome::Paused),
                |point| {
                    taps.push(point);
                    Ok(())
                }
            )
            .unwrap()
            .is_none());
            assert_eq!(taps.len(), 1);
            assert_eq!(taps[0].y, 0.7);
            live.map_action = Some(StoryMapAction {
                kind: StoryMapKind::Blocked,
                label: "御铃行灯".into(),
                tap: None,
                ap: None,
                no_item_cost: false,
            });
            assert!(verified_story_tap(&ordinary, &live)
                .unwrap_err()
                .contains("御铃行灯"));
        }
    }
}
