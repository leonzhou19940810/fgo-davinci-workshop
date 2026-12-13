//! Device adapter and lifecycle coordination for the persisted first-clear & story queue.
use crate::sync_util::MutexExt;
use super::ledger;
use super::story_phase::{
    drive_story_chapter, drive_story_list, find_matching_story_row, validate_story_row_eligible,
    PhaseSegmentOutcome, StoryChapterPort, StoryPhaseAction, StoryPhaseObservation,
    StoryPhaseRoute, StoryPort, StoryStartupCheck,
};
use super::workflow::{drive, pause, refresh_counts, sync_workflow_flags, BattleOutcome, Port};
use super::{path, ChapterClearMode, ChapterClearWorkflowStore, RetreatAuthorization, Saved};
use crate::automation_error::AutomationResultExt;
use crate::device_operation::DeviceOperationCoordinator;
use crate::commands::automation::{
    cn_bond_workflow,
    cn_chapter::{
        enter_cn_chapter_clear_quest, enter_probed_card, locate_cn_story_chapter_quest,
        open_cn_main_interlude_story_list, probe_cn_chapter_quest_typed, ChapterQuestObservation,
        LocatedCard, NavError,
    },
    cn_enhancement_entry::{with_cn_menu_linked, with_cn_menu_session, CnMenuSession},
    input_size_for_taps, start_battle_with_completion, BattleCompletion, BattleStart,
};
use crate::commands::settings::AdbDeviceSettings;
use crate::runner::{
    contains_ap_recovery_prompt, contains_defeat_revive_prompt, RunConfig, RunnerHandle,
    RunnerState,
};
use crate::screen::{
    NormRect, OcrFragment, Point, Screen, SidecarClient, StoryQuestListView, StoryQuestRow,
};
use crate::server::Server;
use crate::storage::write_json_atomic;
use std::path::Path;
use std::sync::{atomic::Ordering, Arc, Mutex};
use std::time::Duration;

struct FailedAttempt {
    attempt_id: String,
    diagnostic_generation: u64,
    selection_revision: u64,
}

struct DevicePort {
    app: crate::ProfileApp,
    id: String,
    generation: u64,
    session: Option<CnMenuSession>,
    card: Option<LocatedCard>,
    returned_to_map: bool,
    failed_attempt: Option<FailedAttempt>,
    pending_retreat: Option<RetreatAuthorization>,
}

impl Drop for DevicePort {
    fn drop(&mut self) {
        self.release_navigation();
    }
}
impl DevicePort {
    fn checked(&self) -> Result<Saved, String> {
        let store = self.app.state::<ChapterClearWorkflowStore>();
        let state = store.0.lock_or_recover();
        if state.generation != self.generation || state.cancel.load(Ordering::Relaxed) {
            return Err("章节清理已停止或被替换".into());
        }
        let saved = state
            .current
            .as_ref()
            .filter(|w| w.workflow.id == self.id)
            .ok_or("章节清理已变化")?;
        if *self.app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn
            || self
                .app
                .state::<Mutex<AdbDeviceSettings>>()
                .lock_or_recover()
                .selected_adb_serial
                != saved.serial
        {
            return Err("游戏区服或设备已变化，请重新核对后继续".into());
        }
        Ok(saved.clone())
    }

    fn cancel_handle(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.app
            .state::<ChapterClearWorkflowStore>()
            .0
            .lock_or_recover()
            .cancel
            .clone()
    }

    async fn run_battle_inner(
        &mut self,
        config: RunConfig,
        attempt: String,
        route_token: Option<String>,
    ) -> Result<BattleOutcome, String> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let done: BattleCompletion = Box::new(move |_, run| {
            let _ = tx.send(run);
        });
        let run_id = start_battle_with_completion(
            &self.app,
            BattleStart::Desktop(config),
            Some(done),
            route_token,
        )?;
        let run = self
            .app
            .state::<Mutex<RunnerHandle>>()
            .lock_or_recover()
            .current
            .clone();
        if run.team_verification.lock_or_recover().run_id() != run_id {
            return Err("运行中的战斗已变化".into());
        }
        {
            let store = self.app.state::<ChapterClearWorkflowStore>();
            let mut state = store.0.lock_or_recover();
            if state.generation != self.generation || state.cancel.load(Ordering::Relaxed) {
                run.cancel.store(true, Ordering::Relaxed);
            }
            state.battle = Some(run);
        }
        let finished = rx
            .await
            .map_err(|_| "本场运行结果未返回，请重新核对游戏画面")?;
        let runner_state = finished.state.lock_or_recover().clone();
        let error_message = match &runner_state {
            RunnerState::Error { message } => Some(message.clone()),
            _ => None,
        };
        let progress = finished.progress.lock_or_recover();
        let outcome = BattleOutcome {
            returned_to_map: progress.returned_to_map,
            reached_settlement: progress.reached_settlement || progress.completed_runs > 0,
            attempt_id: attempt,
            finished: runner_state == RunnerState::Finished,
            completed: progress.completed_runs,
            cancelled: finished.cancel.load(Ordering::Relaxed),
            stop_after: finished.stop_after_current.load(Ordering::Relaxed),
            error_message,
        };
        Ok(outcome)
    }
}
impl Port for DevicePort {
    fn read(&self) -> Result<Saved, String> {
        self.checked()
    }
    fn save(&mut self, mut saved: Saved) -> Result<(), String> {
        if !saved.workflow.stage.active() {
            self.release_navigation();
        }
        self.checked()?;
        let store = self.app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        if state.generation != self.generation
            || state.cancel.load(Ordering::Relaxed)
            || state
                .current
                .as_ref()
                .is_none_or(|s| s.workflow.id != self.id)
        {
            return Err("章节清理已停止或被替换".into());
        }
        refresh_counts(&mut saved.workflow);
        sync_workflow_flags(&mut saved);
        write_json_atomic(&path(&self.app), &Some(&saved), "章节首通流程")?;
        state.current = Some(saved);
        state.retreat_authorization = self.pending_retreat.take();
        let view = state.live_view(&self.app).expect("just stored workflow");
        drop(state);
        let _ = self.app.emit("cn-chapter-clear-workflow", view);
        Ok(())
    }
    fn record_claimed(&mut self, quest_id: u32) {
        if let Ok(saved) = self.checked() {
            ledger::record_claimed_for_app(&self.app, saved.serial.as_deref(), quest_id);
        }
    }
    fn release_navigation(&mut self) {
        self.card = None;
        self.session = None;
    }
    async fn in_battle(&mut self) -> Result<bool, String> {
        let saved = self.checked()?;
        let cancel = self.cancel_handle();
        let failed = self.failed_attempt.take();
        let diagnose = failed.is_some();
        let (screen, serial, fingerprint) = with_cn_menu_session(
            &mut self.session,
            self.app.clone(),
            Some(cancel),
            move |cv, frame, device, cancel| {
                cancel.check()?;
                if diagnose {
                    super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
                }
                let screen = diagnostic_screen(cv.detect(Some(frame)))?;
                let fingerprint = if diagnose && screen == Some(Screen::Battle) {
                    read_battle_fingerprint(cv, frame)?
                } else {
                    None
                };
                Ok((screen, device.serial().map(str::to_owned), fingerprint))
            },
        )
        .await?;
        // While this diagnostic lease is held the only permitted intervening
        // leases since entry were our battle and this very observation.
        let generation = self
            .app
            .state::<DeviceOperationCoordinator>()
            .game_generation();
        if let (Some(attempt), Some(serial), Some(fingerprint), Some(quest_id)) =
            (failed, serial, fingerprint, saved.workflow.current_quest_id)
        {
            if generation == attempt.diagnostic_generation
                && saved.attempt_id.as_ref() == Some(&attempt.attempt_id)
                && saved.serial.as_ref() == Some(&serial)
                && !serial.is_empty()
                && saved
                    .prior
                    .as_ref()
                    .is_some_and(|p| p.quest_id == quest_id && p.ap == Some(0))
            {
                self.pending_retreat = Some(RetreatAuthorization {
                    workflow_id: self.id.clone(),
                    attempt_id: attempt.attempt_id,
                    quest_id,
                    serial,
                    game_generation: generation,
                    selection_revision: attempt.selection_revision,
                    fingerprint,
                });
            }
        }
        Ok(matches!(screen, Some(Screen::Battle | Screen::Attack)))
    }
    async fn probe(
        &mut self,
        quest_id: u32,
        settle: bool,
    ) -> Result<ChapterQuestObservation, NavError> {
        let saved = self.checked()?;
        self.card = None;
        let map_confirmed = std::mem::take(&mut self.returned_to_map);
        if self.session.is_none() && !map_confirmed && self.in_battle().await? {
            return Err(NavError::InBattle);
        }
        let cancel = self.cancel_handle();
        if settle && needs_reward_check(map_confirmed, quest_id, saved.prior.as_ref()) {
            close_clear_reward_in_session(
                &mut self.session,
                self.app.clone(),
                cancel.clone(),
                map_confirmed,
            )
            .await?;
        }
        self.checked()?;
        let card = probe_cn_chapter_quest_typed(
            &mut self.session,
            self.app.clone(),
            quest_id,
            Some(cancel),
            !settle,
        )
        .await?;
        let view = card.view.clone();
        self.card = Some(card);
        Ok(view)
    }
    async fn enter(&mut self, quest_id: u32) -> Result<ChapterQuestObservation, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        if let Some(card) = self
            .card
            .take()
            .filter(|card| self.session.is_some() && card.view.quest_id == quest_id)
        {
            return enter_probed_card(&mut self.session, self.app.clone(), card, cancel).await;
        }
        self.release_navigation();
        enter_cn_chapter_clear_quest(self.app.clone(), quest_id, cancel).await
    }
    async fn battle(
        &mut self,
        config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String> {
        self.release_navigation();
        self.checked()?;
        let route = cn_bond_workflow::get_pending_bond_route(self.app.clone())?
            .ok_or("本次关卡尚未绑定")?;
        let current = self.checked()?;
        if Some(route.quest_id) != current.workflow.current_quest_id || route.ap != 0 {
            return Err("本次首通关卡绑定已变化".into());
        }
        let generation = self
            .app
            .state::<DeviceOperationCoordinator>()
            .game_generation();
        let selection_revision = self
            .app
            .state::<Mutex<AdbDeviceSettings>>()
            .lock_or_recover()
            .selection_revision;
        let outcome = self
            .run_battle_inner(config, attempt, Some(route.token))
            .await?;
        self.failed_attempt = outcome.failed_before_settlement().then(|| FailedAttempt {
            attempt_id: outcome.attempt_id.clone(),
            diagnostic_generation: generation.wrapping_add(2),
            selection_revision,
        });
        self.returned_to_map = outcome.returned_to_map;
        Ok(outcome)
    }
}

fn tap_size(device: &crate::adb::Adb, frame: &Path) -> Result<(u32, u32), String> {
    let bytes = std::fs::read(frame).map_err(|e| e.to_string())?;
    let size = png::Decoder::new(bytes.as_slice())
        .read_info()
        .map_err(|e| e.to_string())?
        .info()
        .size();
    Ok(input_size_for_taps(device.screen_size(), size))
}

fn find_point(
    cv: &mut SidecarClient,
    frame: &Path,
    screen: &str,
    element: &str,
) -> Result<Option<Point>, String> {
    let m = cv
        .find_element_by_name(Some(frame), screen, element)
        .map_err(|e| e.to_string())?;
    Ok(m.found.then_some(Point::new(m.x, m.y)))
}

fn detect_card_reveal_tap(cv: &mut SidecarClient, frame: &Path) -> Result<Option<Point>, String> {
    let bottom = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.30,
                y: 0.82,
                w: 0.40,
                h: 0.18,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    if contains_ap_recovery_prompt(&bottom) || contains_defeat_revive_prompt(&bottom) {
        return Ok(None);
    }
    let prompt_visible = bottom.iter().any(|f| {
        if f.ocr_confidence < 0.88 {
            return false;
        }
        let t = f.text.replace(' ', "");
        t.contains("请点击游戏界面") || t.contains("请点击画面") || t.contains("点击游戏界面")
    });
    Ok(prompt_visible.then_some(Point::new(0.50, 0.50)))
}

fn detect_summon_dialogue_tap(
    cv: &mut SidecarClient,
    frame: &Path,
) -> Result<Option<Point>, String> {
    let terminal_menu_visible = find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some();
    if terminal_menu_visible {
        return Ok(None);
    }
    let lower = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.05,
                y: 0.72,
                w: 0.90,
                h: 0.25,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    Ok(
        crate::runner::is_cn_summon_dialogue_overlay(&lower, terminal_menu_visible)
            .then_some(Point::new(0.50, 0.50)),
    )
}

fn detect_no_skip_dialogue_tap(
    cv: &mut SidecarClient,
    frame: &Path,
) -> Result<Option<Point>, String> {
    let terminal_menu_visible = find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some();
    let controls = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.91,
                y: 0.74,
                w: 0.08,
                h: 0.19,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    if !crate::runner::is_cn_no_skip_dialogue_overlay(&controls, &[], terminal_menu_visible) {
        return Ok(None);
    }
    let center = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.18,
                y: 0.16,
                w: 0.64,
                h: 0.68,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    Ok(
        crate::runner::is_cn_no_skip_dialogue_overlay(&controls, &center, terminal_menu_visible)
            .then_some(Point::new(0.50, 0.50)),
    )
}

fn detect_servant_detail_close_button(
    cv: &mut SidecarClient,
    frame: &Path,
) -> Result<Option<Point>, String> {
    if find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some() {
        return Ok(None);
    }
    let top_left = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.00,
                y: 0.00,
                w: 0.08,
                h: 0.12,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    let Some(close_frag) = top_left
        .iter()
        .find(|f| f.ocr_confidence >= 0.85 && f.text.replace(' ', "").contains("关闭"))
    else {
        return Ok(None);
    };
    let tabs = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.36,
                y: 0.12,
                w: 0.64,
                h: 0.13,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    let joined: String = tabs
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    let tab_hits = ["能力", "资料", "战斗形象", "语音"]
        .iter()
        .filter(|marker| joined.contains(**marker))
        .count();
    if tab_hits >= 2 {
        Ok(Some(Point::new(
            close_frag.region.x + close_frag.region.w * 0.5,
            close_frag.region.y + close_frag.region.h * 0.5,
        )))
    } else {
        Ok(None)
    }
}

fn has_quest_list_chrome(cv: &mut SidecarClient, frame: &Path) -> Result<bool, String> {
    if find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some() {
        return Ok(true);
    }
    let buttons = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.01,
                y: 0.006,
                w: 0.126,
                h: 0.106,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    Ok(buttons.iter().any(|f| {
        f.ocr_confidence >= 0.90 && matches!(f.text.replace(' ', "").as_str(), "关闭" | "返回")
    }))
}

fn observe_story_frame(
    cv: &mut SidecarClient,
    frame: &Path,
    activity_seen: bool,
) -> Result<StoryPhaseObservation, String> {
    let mut screen = cv.detect(Some(frame)).map_err(|e| e.to_string())?;
    let modal = super::super::cn_nav::probe_cn_modal(cv, frame, Some(screen))?;
    let defeat_prompt = match modal {
        super::super::cn_nav::CnModalDecision::PauseDanger {
            kind: super::super::cn_nav::CnDangerKind::ApRecovery,
            ..
        } => {
            screen = Screen::APRecovery;
            false
        }
        super::super::cn_nav::CnModalDecision::PauseDanger {
            kind: super::super::cn_nav::CnDangerKind::DefeatOrRevive,
            ..
        } => true,
        super::super::cn_nav::CnModalDecision::DismissStrategyTip(_) => {
            screen = Screen::TeamConfirm;
            false
        }
        _ => false,
    };

    if defeat_prompt || screen == Screen::APRecovery {
        return Ok(StoryPhaseObservation {
            screen,
            defeat_prompt,
            start_confirm: None,
            story_skip: None,
            story_skip_yes: None,
            completion_tap: None,
            reward_continue_only: None,
            list_visible: false,
        });
    }

    let start_confirm = if let Some(btn) = find_point(cv, frame, "InterludeList", "start_button")? {
        if find_point(cv, frame, "InterludeList", "start_confirm")?.is_some() {
            Some(btn)
        } else {
            let body = cv
                .ocr_region(
                    Some(frame),
                    NormRect {
                        x: 0.20,
                        y: 0.24,
                        w: 0.60,
                        h: 0.48,
                    },
                )
                .map_err(|e| e.to_string())?
                .fragments;
            (crate::runner::is_cn_story_start_confirm_body(&body)
                || crate::runner::is_cn_story_reward_replacement_body(&body))
            .then_some(btn)
        }
    } else {
        let start_btns = cv
            .ocr_region(
                Some(frame),
                NormRect {
                    x: 0.52,
                    y: 0.70,
                    w: 0.28,
                    h: 0.16,
                },
            )
            .map_err(|e| e.to_string())?
            .fragments;
        if start_btns.iter().any(|f| {
            f.ocr_confidence >= 0.90 && f.text.replace(' ', "").contains("开始")
        }) {
            let body = cv
                .ocr_region(
                    Some(frame),
                    NormRect {
                        x: 0.20,
                        y: 0.24,
                        w: 0.60,
                        h: 0.40,
                    },
                )
                .map_err(|e| e.to_string())?
                .fragments;
            crate::runner::story_reward_replacement_start_button(&body, &start_btns)
        } else {
            None
        }
    };

    let (story_skip, story_skip_yes) = if screen == Screen::InterludeStory {
        if find_point(cv, frame, "InterludeStory", "skip_confirm")?.is_some() {
            (None, find_point(cv, frame, "InterludeStory", "skip_yes")?)
        } else {
            (find_point(cv, frame, "InterludeStory", "skip")?, None)
        }
    } else {
        (None, None)
    };

    let mut completion_tap: Option<(Point, &'static str)> = None;
    if screen == Screen::BattleResultFriendRequest {
        completion_tap = Some((crate::runner::BATTLE_RESULT_FRIEND_SKIP, "跳过好友申请"));
    }
    if completion_tap.is_none() && matches!(screen, Screen::InterludeCompletion | Screen::Unknown) {
        if find_point(cv, frame, "InterludeCompletion", "rank_up_unlock_title")?.is_some()
            && find_point(cv, frame, "InterludeCompletion", "rank_up_unlock_open")?.is_some()
        {
            if let Some(pt) = find_point(cv, frame, "InterludeCompletion", "rank_up_unlock_close")?
            {
                completion_tap = Some((pt, "关闭强化关卡开放通知"));
            }
        }
        if completion_tap.is_none() {
            for (title, button, message) in [
                ("profile_update", "profile_close", "关闭从者资料更新通知"),
                ("reward_title", "reward_continue", "关闭通关报酬页"),
                ("power_up_title", "reward_continue", "关闭强化展示"),
            ] {
                if find_point(cv, frame, "InterludeCompletion", title)?.is_some() {
                    if let Some(pt) = find_point(cv, frame, "InterludeCompletion", button)? {
                        completion_tap = Some((pt, message));
                        break;
                    }
                }
            }
        }
        if completion_tap.is_none() {
            if let Some(pt) = find_point(cv, frame, "InterludeCompletion", "tutorial_close")? {
                completion_tap = Some((pt, "关闭教学/机制说明弹窗"));
            }
        }
        if completion_tap.is_none() {
            let forward = cv
                .ocr_region(
                    Some(frame),
                    NormRect {
                        x: 0.78,
                        y: 0.88,
                        w: 0.21,
                        h: 0.11,
                    },
                )
                .map_err(|e| e.to_string())?
                .fragments;
            let terminal_menu_visible =
                find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some();
            if let Some(pt) =
                crate::runner::detect_cn_tutorial_forward_button(&forward, terminal_menu_visible)
            {
                completion_tap = Some((pt, "翻页关闭多页教学说明"));
            }
        }
        if completion_tap.is_none() {
            if let Some(pt) = detect_card_reveal_tap(cv, frame)? {
                completion_tap = Some((pt, "点击推进从者/奖励展示画面"));
            }
        }
        if completion_tap.is_none() {
            if let Some(pt) = detect_no_skip_dialogue_tap(cv, frame)? {
                completion_tap = Some((pt, "点击推进无跳过剧情对话"));
            }
        }
        if completion_tap.is_none() {
            if let Some(pt) = detect_servant_detail_close_button(cv, frame)? {
                completion_tap = Some((pt, "关闭新加入从者详情页"));
            }
        }
        if completion_tap.is_none() && activity_seen && screen == Screen::Unknown {
            if let Some(pt) = detect_summon_dialogue_tap(cv, frame)? {
                completion_tap = Some((pt, "点击推进从者召唤语音"));
            }
        }
    }

    let reward_continue_only = if screen == Screen::Unknown
        && start_confirm.is_none()
        && completion_tap.is_none()
    {
        let continue_btn = find_point(cv, frame, "InterludeCompletion", "reward_continue")?;
        if let Some(pt) = continue_btn {
            Some(pt)
        } else {
            let bot_ocr = cv
                .ocr_region(Some(frame), crate::runner::CN_REWARD_CONTINUE_OCR_AREA)
                .map(|r| r.fragments)
                .unwrap_or_default();
            if let Some(pt) = crate::runner::cn_reward_continue_ocr_point(&bot_ocr) {
                Some(pt)
            } else {
                match modal {
                    super::super::cn_nav::CnModalDecision::DismissInfo {
                        formation_constraint: true,
                        ..
                    } => {
                        screen = Screen::TeamConfirm;
                        None
                    }
                    super::super::cn_nav::CnModalDecision::DismissInfo { point, .. }
                    | super::super::cn_nav::CnModalDecision::DismissOptionalCancel(point) => {
                        Some(point)
                    }
                    _ => {
                        let auto_btn = cv
                            .ocr_region(Some(frame), crate::runner::STORY_AUTO_FORMATION_BUTTON_AREA)
                            .map_err(|e| e.to_string())?
                            .fragments;
                        if auto_btn
                            .iter()
                            .any(|f| f.ocr_confidence >= 0.90 && f.text.contains("自动编"))
                        {
                            let title = cv
                                .ocr_region(Some(frame), crate::runner::STORY_INFO_MODAL_TITLE_AREA)
                                .map_err(|e| e.to_string())?
                                .fragments;
                            if crate::runner::story_auto_formation_confirm_button(&title, &auto_btn)
                                .is_some()
                            {
                                screen = Screen::TeamConfirm;
                            }
                        }
                        None
                    }
                }
            }
        }
    } else {
        None
    };

    let list_visible = start_confirm.is_none()
        && completion_tap.is_none()
        && reward_continue_only.is_none()
        && matches!(
            screen,
            Screen::Unknown | Screen::InterludeList | Screen::InterludeMap
        )
        && has_quest_list_chrome(cv, frame)?;

    Ok(StoryPhaseObservation {
        screen,
        defeat_prompt: false,
        start_confirm,
        story_skip,
        story_skip_yes,
        completion_tap,
        reward_continue_only,
        list_visible,
    })
}

/// Unified startup/resume modal & battle classifier used by `inspect_startup_screen`.
/// Delegates to the shared total-order `cn_nav::arbitrate_cn_modal` decision tree
/// so chapter navigation, startup recovery, and story phase loops share the exact
/// same safety rules and never misclassify safe pre-battle `攻略提示` modals as defeat.
fn evaluate_story_startup_decision(
    screen: Screen,
    modal: super::super::cn_nav::CnModalDecision,
    attack_button_visible: bool,
) -> Result<StoryStartupCheck, String> {
    match modal {
        super::super::cn_nav::CnModalDecision::PauseDanger { reason, .. } => Err(reason),
        super::super::cn_nav::CnModalDecision::DismissStrategyTip(_) => {
            Ok(StoryStartupCheck::SafeStrategyTip)
        }
        _ => match screen {
            Screen::Attack => Ok(StoryStartupCheck::InProgressBattle),
            Screen::Battle if attack_button_visible => Ok(StoryStartupCheck::InProgressBattle),
            _ => Ok(StoryStartupCheck::Clear),
        },
    }
}

#[cfg(test)]
pub(super) fn evaluate_story_startup_screen(
    screen: Screen,
    body_fragments: &[crate::screen::OcrFragment],
    button_fragments: &[crate::screen::OcrFragment],
    attack_button_visible: bool,
) -> Result<StoryStartupCheck, String> {
    let modal = super::super::cn_nav::arbitrate_cn_modal(
        Some(screen),
        body_fragments,
        body_fragments,
        button_fragments,
        &[],
    );
    evaluate_story_startup_decision(screen, modal, attack_button_visible)
}

impl StoryPort for DevicePort {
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
                super::super::cn_nav::observe_with_recovery(
                    &app_for_read,
                    cv,
                    device,
                    cancel,
                    frame,
                    false,
                    |cv, frame, _| {
                        cancel.check()?;
                        let screen = cv.detect(Some(frame)).map_err(|e| e.to_string())?;
                        let modal = super::super::cn_nav::probe_cn_modal(cv, frame, Some(screen))?;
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
    async fn scan_list(&mut self, settle_rewards: bool) -> Result<StoryQuestListView, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        if settle_rewards {
            close_clear_reward(self.app.clone(), cancel.clone()).await?;
        }
        self.checked()?;
        let app_for_read = self.app.clone();
        with_cn_menu_linked(
            self.app.clone(),
            Some(cancel),
            move |cv, frame, device, cancel| {
                super::super::cn_nav::observe_with_recovery(
                    &app_for_read,
                    cv,
                    device,
                    cancel,
                    frame,
                    false,
                    |cv, frame, _| {
                        cancel.check()?;
                        if let super::super::cn_nav::CnModalDecision::PauseDanger {
                            reason, ..
                        } = super::super::cn_nav::probe_cn_modal(cv, frame, None)?
                        {
                            return Err(reason);
                        }
                        cv.read_cn_story_list(frame).map_err(|e| e.to_string())
                    },
                )
            },
        )
        .await
    }
    async fn auto_locate_story_list(&mut self) -> Result<Option<StoryQuestListView>, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        open_cn_main_interlude_story_list(self.app.clone(), cancel).await
    }
    async fn scroll_list_down(&mut self) -> Result<(), String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        with_cn_menu_linked(self.app.clone(), Some(cancel), |_cv, frame, device, cancel| {
            cancel.check()?;
            let (w, h) = tap_size(device, frame)?;
            let from = Point::new(0.74, 0.76).to_physical(w, h);
            let to = Point::new(0.74, 0.28).to_physical(w, h);
            crate::touch::swipe_settled(device, (w, h), from, to, 420, 240)?;
            cancel.wait(Duration::from_millis(750));
            cancel.check()?;
            Ok(())
        })
        .await
    }
    async fn drive_phase_segment(
        &mut self,
        row_to_tap: Option<&StoryQuestRow>,
        route: &mut StoryPhaseRoute,
        _label: &str,
    ) -> Result<PhaseSegmentOutcome, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        let target = row_to_tap.cloned();
        let mut route_state = route.clone();
        let app_for_loop = self.app.clone();
        let (outcome, updated_route) = with_cn_menu_linked(
            self.app.clone(),
            Some(cancel),
            move |cv, frame, device, cancel| {
                let mut need_fresh = false;
                if let Some(ref expected) = target {
                    cancel.check()?;
                    // Re-verify live AP == 0 & eligibility milliseconds before tapping.
                    let (size, fresh) = super::super::cn_nav::observe_with_recovery(
                        &app_for_loop,
                        cv,
                        device,
                        cancel,
                        frame,
                        false,
                        |cv, frame, size| {
                            let live = cv.read_cn_story_list(frame).map_err(|e| e.to_string())?;
                            let fresh = find_matching_story_row(&live.rows, expected)
                                .ok_or("当前剧情列表已变化，请重新核对后继续")?
                                .clone();
                            validate_story_row_eligible(&fresh)?;
                            Ok((size, fresh))
                        },
                    )?;
                    super::super::cn_nav::tap_and_refresh(
                        cv, device, frame, cancel, size, fresh.tap, 650,
                    )?;
                    need_fresh = false;
                }

                loop {
                    cancel.check()?;
                    let (size, obs) = super::super::cn_nav::observe_with_recovery(
                        &app_for_loop,
                        cv,
                        device,
                        cancel,
                        frame,
                        need_fresh,
                        |cv, frame, size| {
                            Ok((size, observe_story_frame(cv, frame, route_state.activity_seen())?))
                        },
                    )?;
                    need_fresh = false;
                    match route_state.next(&obs) {
                        StoryPhaseAction::Tap { point, .. } => {
                            cancel.check()?;
                            crate::touch::tap_humanized(device, size, point)?;
                            need_fresh = true;
                            cancel.wait(Duration::from_millis(550));
                        }
                        StoryPhaseAction::Wait(_) => {
                            cancel.wait(Duration::from_millis(500));
                        }
                        StoryPhaseAction::HandOffBattle { direct_battle } => {
                            return Ok((
                                PhaseSegmentOutcome::HandOffBattle { direct_battle },
                                route_state,
                            ));
                        }
                        StoryPhaseAction::Pause(reason) => {
                            return Ok((PhaseSegmentOutcome::Paused(reason), route_state));
                        }
                        StoryPhaseAction::Settled => {
                            cancel.wait(Duration::from_millis(450));
                            let after = super::super::cn_nav::observe_with_recovery(
                                &app_for_loop,
                                cv,
                                device,
                                cancel,
                                frame,
                                true,
                                |cv, frame, _| {
                                    cv.read_cn_story_list(frame).map_err(|e| e.to_string())
                                },
                            )?;
                            return Ok((PhaseSegmentOutcome::Settled(after), route_state));
                        }
                    }
                }
            },
        )
        .await?;
        *route = updated_route;
        Ok(outcome)
    }
    async fn battle(
        &mut self,
        config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String> {
        self.checked()?;
        self.run_battle_inner(config, attempt, None).await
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
    async fn locate_quest_list(
        &mut self,
        quest_id: u32,
        chapter_quest_titles: &[String],
        settle_rewards: bool,
    ) -> Result<StoryQuestListView, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        if settle_rewards {
            close_clear_reward(self.app.clone(), cancel.clone()).await?;
        }
        self.checked()?;
        locate_cn_story_chapter_quest(
            self.app.clone(),
            quest_id,
            chapter_quest_titles.to_vec(),
            cancel,
        )
        .await
    }
    async fn scan_current_list(&mut self) -> Result<StoryQuestListView, String> {
        <Self as StoryPort>::scan_list(self, false).await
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

async fn close_clear_reward(
    app: crate::ProfileApp,
    cancel: Arc<std::sync::atomic::AtomicBool>,
) -> Result<(), String> {
    close_clear_reward_in_session(&mut None, app, cancel, false).await
}

pub(super) fn needs_reward_check(
    map_confirmed: bool,
    quest_id: u32,
    prior: Option<&ChapterQuestObservation>,
) -> bool {
    !map_confirmed
        || !prior
            .filter(|p| p.quest_id == quest_id)
            .and_then(super::workflow::remaining)
            .is_some_and(|left| left > 1)
}

async fn close_clear_reward_in_session(
    session: &mut Option<CnMenuSession>,
    app: crate::ProfileApp,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    map_confirmed: bool,
) -> Result<(), String> {
    let app_for_loop = app.clone();
    with_cn_menu_session(session, app, Some(cancel), move |cv, frame, device, cancel| {
        // A first-clear reward can appear after the normal continue dialog. Only
        // dismiss the recognized reward title + its own continue control, always
        // guarding through the shared total-order `probe_cn_modal` first.
        if !map_confirmed {
            cancel.wait(Duration::from_millis(500));
        }
        let mut need_fresh = true;
        for _ in 0..8 {
            cancel.check()?;
            enum RewardStep {
                Tap((u32, u32), Point),
                Done,
            }
            let step = super::super::cn_nav::observe_with_recovery(
                &app_for_loop,
                cv,
                device,
                cancel,
                frame,
                need_fresh,
                |cv, frame, size| {
                    if let super::super::cn_nav::CnModalDecision::PauseDanger { reason, .. } =
                        super::super::cn_nav::probe_cn_modal(cv, frame, None)?
                    {
                        return Err(reason);
                    }
                    if let Some(close_pt) = detect_servant_detail_close_button(cv, frame)? {
                        return Ok(RewardStep::Tap(size, close_pt));
                    }
                    let next = cv.find_element_by_name(
                        Some(frame),
                        "InterludeCompletion",
                        "reward_continue",
                    )?;
                    let reward_pt = if next.found {
                        Some(Point::new(next.x, next.y))
                    } else {
                        let bot = cv
                            .ocr_region(Some(frame), crate::runner::CN_REWARD_CONTINUE_OCR_AREA)
                            .map(|r| r.fragments)
                            .unwrap_or_default();
                        crate::runner::cn_reward_continue_ocr_point(&bot)
                    };
                    if let Some(pt) = reward_pt {
                        return Ok(RewardStep::Tap(size, pt));
                    }
                    Ok(RewardStep::Done)
                },
            )?;
            match step {
                RewardStep::Tap(size, pt) => {
                    cancel.check()?;
                    crate::touch::tap_humanized(device, size, pt)?;
                    need_fresh = true;
                    cancel.wait(Duration::from_millis(600));
                }
                RewardStep::Done => return Ok(()),
            }
        }
        Err("首通奖励页未退出，请核对后重试".into())
    })
    .await
}

pub(super) fn diagnostic_screen(
    detection: Result<Screen, crate::screen::CvError>,
) -> Result<Option<Screen>, String> {
    Ok(detection.recoverable().map_err(|err| err.to_string())?.ok())
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct BattleFingerprint {
    enemies: Vec<String>,
    hud: Vec<String>,
}

pub(super) fn battle_fingerprint(rows: &[OcrFragment]) -> Option<BattleFingerprint> {
    let mut enemies = Vec::new();
    let mut hud = Vec::new();
    let mut named = false;
    let mut wave = false;
    for row in rows.iter().filter(|row| row.ocr_confidence >= 0.85) {
        let text: String = row
            .text
            .to_uppercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '/')
            .collect();
        if text.is_empty() {
            continue;
        }
        let center_y = row.region.y + row.region.h / 2.;
        if row.region.x < 0.60 {
            // CN HUD: level is above the name, class and charge are below HP.
            // Those generic labels alone must never qualify as an enemy.
            named |= (0.022..=0.065).contains(&center_y)
                && !text.starts_with("等级")
                && ![
                    "目标",
                    "敌人",
                    "回合",
                    "战斗",
                    "剩余",
                    "充能",
                    "枪兵",
                    "剑士",
                    "弓兵",
                    "骑兵",
                    "术士",
                    "暗匿者",
                    "狂战士",
                ]
                .contains(&text.as_str())
                && text.chars().filter(|c| ('一'..='鿿').contains(c)).count() >= 2;
            enemies.push(text);
        } else {
            let counter = text
                .trim_start_matches("BATTLE")
                .trim_start_matches("战斗场次");
            wave |= center_y <= 0.065
                && counter.split_once('/').is_some_and(|(left, right)| {
                    left.parse::<u32>()
                        .ok()
                        .zip(right.parse::<u32>().ok())
                        .is_some_and(|(current, total)| current > 0 && current <= total)
                });
            hud.push(text);
        }
    }
    if !named || !wave {
        return None;
    }
    enemies.sort_unstable();
    hud.sort_unstable();
    Some(BattleFingerprint { enemies, hud })
}

fn read_battle_fingerprint(
    cv: &mut SidecarClient,
    frame: &Path,
) -> Result<Option<BattleFingerprint>, String> {
    let rows = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.,
                y: 0.,
                w: 0.80,
                h: 0.16,
            },
        )
        .recoverable()
        .map_err(|err| err.to_string())?;
    Ok(rows
        .ok()
        .and_then(|rows| battle_fingerprint(&rows.fragments)))
}

pub(super) fn battle_fingerprint_matches(
    expected: &BattleFingerprint,
    observed: &BattleFingerprint,
) -> bool {
    expected == observed
}

const BATTLE_CHANGED: &str =
    "检测到战斗画面已变化（非原暂停的 0 AP 场次），已取消自动撤退，请手动处理后再点重新核对并继续";

pub(super) fn verify_retreat_screen(
    auth: &RetreatAuthorization,
    serial: Option<&str>,
    selection_revision: u64,
    generation: u64,
    screen: Screen,
    observed: Option<&BattleFingerprint>,
) -> Result<(), String> {
    if serial != Some(auth.serial.as_str())
        || selection_revision != auth.selection_revision
        || generation != auth.game_generation.wrapping_add(1)
        || screen != Screen::Battle
        || !observed.is_some_and(|fp| battle_fingerprint_matches(&auth.fingerprint, fp))
    {
        return Err(BATTLE_CHANGED.into());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RetreatStep {
    Start,
    Retreat,
    Confirm,
    Return,
    WaitMap,
}

fn retreat_button(rows: &[OcrFragment], labels: &[&str]) -> Option<Point> {
    let mut candidates = rows.iter().filter(|row| {
        row.ocr_confidence >= 0.90 && labels.contains(&row.text.replace(' ', "").as_str())
    });
    let r = candidates.next()?.region;
    candidates
        .next()
        .is_none()
        .then(|| Point::new(r.x + r.w / 2., r.y + r.h / 2.))
}

/// Only accept the expected control for this step. Never use a bare yes/close
/// match, and never replay a tap while the previous screen is fading out.
pub(super) fn retreat_control(
    step: RetreatStep,
    rows: &[OcrFragment],
) -> Result<Option<(Point, RetreatStep)>, String> {
    let text = rows
        .iter()
        .map(|r| r.text.replace(' ', ""))
        .collect::<String>();
    if contains_ap_recovery_prompt(rows)
        || contains_defeat_revive_prompt(rows)
        || ["圣晶石", "令咒", "续关", "复活", "继续战斗", "购买", "果实"]
            .iter()
            .any(|word| text.contains(word))
    {
        return Err("撤退时检测到资源或续关提示，已暂停，请手动核对".into());
    }
    // A menu label behind a different dialog must never authorize its Yes button.
    let asks_to_retreat = rows.iter().any(|row| {
        let line = row.text.replace(' ', "");
        row.ocr_confidence >= 0.90
            && line.contains("撤退")
            && (line.contains("是否")
                || line.contains("确定要")
                || line.contains("撤退吗")
                || line.contains("确认撤退")
                || line.contains("要撤退"))
    });
    Ok(match step {
        RetreatStep::Retreat => {
            retreat_button(rows, &["撤退"]).map(|point| (point, RetreatStep::Confirm))
        }
        RetreatStep::Confirm if asks_to_retreat => {
            let cancel = retreat_button(rows, &["取消", "否"]);
            retreat_button(rows, &["决定", "确定", "是"])
                .filter(|yes| {
                    cancel.is_some_and(|no| {
                        no.x < 0.5 && yes.x > 0.5 && yes.y > 0.5 && (no.y - yes.y).abs() < 0.06
                    })
                })
                .map(|point| (point, RetreatStep::Return))
        }
        RetreatStep::Return if !asks_to_retreat && !text.contains("是否") => {
            let buttons: &[&str] = if text.contains("撤退") {
                &["关闭", "返回地图"]
            } else {
                &["返回地图"]
            };
            retreat_button(rows, buttons).map(|point| (point, RetreatStep::WaitMap))
        }
        _ => None,
    })
}

impl DevicePort {
    async fn retreat(&mut self, auth: RetreatAuthorization) -> Result<(), String> {
        use super::super::cn_nav::{probe_cn_modal, tap_and_refresh, CnModalDecision};
        let saved = self.checked()?;
        if !matches!(
            saved.workflow.mode,
            ChapterClearMode::Free | ChapterClearMode::FreeQueue
        ) || !auth.matches_attempt(&saved)
            || self
                .app
                .state::<DeviceOperationCoordinator>()
                .game_generation()
                != auth.game_generation
        {
            return Err("关卡身份或 0 AP 记录已变化，已取消撤退".into());
        }
        let stop = self.cancel_handle();
        let app = self.app.clone();
        with_cn_menu_session(
            &mut self.session,
            self.app.clone(),
            Some(stop.clone()),
            move |cv, frame, device, cancel| {
                super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
                let mut step = RetreatStep::Start;
                let deadline = std::time::Instant::now() + Duration::from_secs(45);
                while std::time::Instant::now() < deadline {
                    cancel.check()?;
                    let screen = cv.detect(Some(frame))?;
                    if step == RetreatStep::Start {
                        let observed = if screen == Screen::Battle {
                            read_battle_fingerprint(cv, frame)?
                        } else {
                            None
                        };
                        let generation =
                            app.state::<DeviceOperationCoordinator>().game_generation();
                        let revision = app
                            .state::<Mutex<AdbDeviceSettings>>()
                            .lock_or_recover()
                            .selection_revision;
                        verify_retreat_screen(
                            &auth,
                            device.serial(),
                            revision,
                            generation,
                            screen,
                            observed.as_ref(),
                        )?;
                    }
                    match probe_cn_modal(cv, frame, Some(screen))? {
                        CnModalDecision::PauseDanger { reason, .. } => return Err(reason),
                        CnModalDecision::None => {}
                        _ => return Err("撤退时出现其他弹窗，请手动核对后继续".into()),
                    }
                    if matches!(step, RetreatStep::Return | RetreatStep::WaitMap)
                        && !matches!(screen, Screen::Battle | Screen::Attack)
                        && find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some()
                    {
                        return Ok(());
                    }
                    let action = match step {
                        RetreatStep::Start => {
                            find_point(cv, frame, "Battle", "battle_action_menu")?
                                .map(|point| (point, RetreatStep::Retreat))
                        }
                        RetreatStep::WaitMap => None,
                        _ => {
                            let rows = cv
                                .ocr_region(
                                    Some(frame),
                                    NormRect {
                                        x: 0.04,
                                        y: 0.05,
                                        w: 0.92,
                                        h: 0.92,
                                    },
                                )?
                                .fragments;
                            retreat_control(step, &rows)?
                        }
                    };
                    if let Some((point, next)) = action {
                        let size = tap_size(device, frame)?;
                        if stop.load(Ordering::Acquire) {
                            return Err("章节清理已停止".into());
                        }
                        tap_and_refresh(cv, device, frame, cancel, size, point, 600)?;
                        step = next;
                    } else {
                        cancel.wait(Duration::from_millis(450));
                        super::super::cn_nav::capture_frame(cv, device, frame, cancel)?;
                    }
                }
                Err("未能确认撤退按钮或返回地图，请手动回到地图后再继续".into())
            },
        )
        .await?;
        self.checked()?;
        self.returned_to_map = true;
        Ok(())
    }
}

pub(super) fn launch(app: crate::ProfileApp, id: String, generation: u64) {
    launch_manual(app, id, generation, None);
}

pub(super) fn launch_manual(
    app: crate::ProfileApp,
    id: String,
    generation: u64,
    retreat: Option<RetreatAuthorization>,
) {
    tauri::async_runtime::spawn(async move {
        let mut port = DevicePort {
            app: app.clone(),
            id: id.clone(),
            generation,
            session: None,
            card: None,
            returned_to_map: false,
            failed_attempt: None,
            pending_retreat: None,
        };
        let mode = port
            .checked()
            .map(|s| s.workflow.mode)
            .unwrap_or(ChapterClearMode::Free);
        let result = match mode {
            ChapterClearMode::Free | ChapterClearMode::FreeQueue => {
                let ready = match retreat {
                    Some(auth) => port.retreat(auth).await,
                    None => Ok(()),
                };
                match ready {
                    Ok(()) => drive(&mut port).await,
                    Err(err) => Err(err),
                }
            }
            ChapterClearMode::StoryList => drive_story_list(&mut port).await,
            ChapterClearMode::StoryChapter => drive_story_chapter(&mut port).await,
        };
        drop(port);
        if let Err(error) = result {
            let store = app.state::<ChapterClearWorkflowStore>();
            let mut state = store.0.lock_or_recover();
            if state.generation == generation && !state.cancel.load(Ordering::Relaxed) {
                if let Some(mut saved) = state.current.clone().filter(|s| s.workflow.id == id) {
                    pause(&mut saved, error);
                    if write_json_atomic(&path(&app), &Some(&saved), "章节首通流程").is_ok() {
                        state.current = Some(saved.clone());
                        let _ = app.emit("cn-chapter-clear-workflow", saved.workflow);
                    }
                }
            }
        }
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        if state.generation == generation
            && state.current.as_ref().is_some_and(|s| s.workflow.id == id)
        {
            state.working = false;
            state.battle = None;
        }
    });
}
