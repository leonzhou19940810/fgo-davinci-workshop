//! Device adapter and lifecycle coordination for the persisted first-clear & story queue.
use super::ledger;
use super::story_phase::{
    drive_story_chapter_with_confirmation, drive_story_list_with_confirmation, find_matching_story_row,
    validate_story_row_eligible, UnreadApPause,
    PhaseSegmentOutcome, StoryChapterLocateOutcome, StoryChapterPort, StoryPhaseAction,
    StoryPhaseObservation, StoryPhaseRoute, StoryPort, StoryStartupCheck,
};
use super::workflow::{drive, pause, refresh_counts, sync_workflow_flags, BattleOutcome, Port};
use super::{attempt_path, path, ChapterClearMode, ChapterClearWorkflowStore, RetreatAuthorization, Saved};
use crate::automation_error::AutomationResultExt;
use crate::commands::automation::{
    battle::start_battle_with_attempt,
    cn_bond_workflow,
    cn_chapter::{
        enter_cn_chapter_clear_quest, enter_probed_card, entry_after_refill, locate_cn_story_chapter_quest, StoryQuestPlace,
        open_cn_main_interlude_story_list, probe_cn_chapter_quest_typed, ChapterQuestObservation,
        CardEntry, LocatedCard, NavError,
    },
    cn_enhancement_entry::{with_cn_menu_linked, with_cn_menu_session, CnMenuSession},
    input_size_for_taps, BattleCompletion, BattleStart,
};
use crate::commands::settings::AdbDeviceSettings;
use crate::device_operation::DeviceOperationCoordinator;
use crate::runner::checkpoint::{AttemptSession, CheckpointStore, UNPROVEN};
use crate::runner::{
    contains_ap_recovery_prompt, contains_defeat_revive_prompt, RunConfig, RunnerHandle,
    RunnerState,
};
use crate::screen::{
    NormRect, OcrFragment, Point, Screen, SidecarClient, StoryQuestListView, StoryQuestRow,
};
use crate::server::Server;
use crate::storage::write_json_atomic;
use crate::sync_util::MutexExt;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

mod retreat;
mod rewards;
mod story_frame;
mod story_port;

pub(super) use retreat::*;
#[cfg(test)]
pub(super) use rewards::{classify_clear_reward_danger, ClearRewardOutcome};
#[cfg(not(test))]
use rewards::ClearRewardOutcome;
pub(super) use rewards::needs_reward_check;
use rewards::{close_clear_reward, close_clear_reward_checked, close_clear_reward_in_session};
#[cfg(test)]
pub(super) use story_frame::evaluate_story_startup_screen;
#[cfg(test)]
pub(super) use story_port::{entry_debit, verified_story_entry};
use story_frame::{evaluate_story_startup_decision, observe_story_frame};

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
    /// The last battle this run fought reached its results. Only then may a
    /// result page still on screen be finished here.
    settled_battle: bool,
    /// This run has entered a quest. The terminal then means a finished chapter,
    /// and the next one waits for the player.
    entered_quest: bool,
    failed_attempt: Option<FailedAttempt>,
    attempt_session: Option<AttemptSession>,
    pending_retreat: Option<RetreatAuthorization>,
    // Per launch, never persisted. A child can be stopped while the
    // chapter's own cancellation flag is still clear.
    paused_by_manual_stop: bool,
}

impl Drop for DevicePort {
    fn drop(&mut self) {
        self.release_navigation();
    }
}
impl DevicePort {
    fn checkpoints(&self) -> CheckpointStore {
        CheckpointStore::File(attempt_path(&path(&self.app)))
    }

    fn selection_revision(&self) -> u64 {
        self.app
            .state::<Mutex<AdbDeviceSettings>>()
            .lock_or_recover()
            .selection_revision
    }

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
        let server = *self.app.state::<Mutex<Server>>().lock_or_recover();
        let settings = self.app.state::<Mutex<AdbDeviceSettings>>();
        let settings = settings.lock_or_recover();
        if server != Server::Cn || settings.selected_adb_serial != saved.serial {
            return Err("游戏区服或设备已变化，请重新核对后继续".into());
        }
        if let Some(expected) = &state.story_device {
            expected.check(&settings, saved.serial.as_deref())?;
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
        self.settled_battle = false;
        self.entered_quest = true;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let done: BattleCompletion = Box::new(move |_, run| {
            let _ = tx.send(run);
        });
        let start = if config.story_clear {
            BattleStart::Desktop(config)
        } else {
            let rotation = self.checked()?.bond_rotation.ok_or("章节队伍已变化")?;
            // Settlement needs the journal even when this outing has no scan.
            let owner = Some(super::ChapterRotationOwner {
                workflow_id: self.id.clone(),
                generation: self.generation,
                attempt_id: attempt.clone(),
                scan_before_start: !self
                    .attempt_session
                    .as_ref()
                    .is_some_and(AttemptSession::is_resume)
                    && rotation.check().is_some(),
            });
            BattleStart::ChapterClear {
                config,
                project: Box::new(rotation.runtime_project),
                owner,
            }
        };
        let run_id = start_battle_with_attempt(
            &self.app,
            start,
            Some(done),
            route_token,
            self.attempt_session.take(),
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
        let binding = self.app.state::<ChapterClearWorkflowStore>().bind_battle(
            &self.id,
            self.generation,
            run,
        );
        let finished = rx
            .await
            .map_err(|_| "本场运行结果未返回，请重新核对游戏画面")?;
        drop(binding);
        let outcome = BattleOutcome::from_run(&finished, attempt);
        self.paused_by_manual_stop = outcome.manually_stopped();
        self.settled_battle = outcome.reached_settlement;
        Ok(outcome)
    }
}

impl BattleOutcome {
    pub(super) fn manually_stopped(&self) -> bool {
        self.cancelled || self.stop_after
    }

    pub(super) fn from_run(finished: &crate::runner::BattleRunHandle, attempt: String) -> Self {
        let runner_state = finished.state.lock_or_recover().clone();
        let error_message = match &runner_state {
            RunnerState::Error { message } => Some(message.clone()),
            _ => None,
        };
        let team_verification_skipped = finished.team_verification.lock_or_recover().is_skipped();
        let progress = finished.progress.lock_or_recover();
        BattleOutcome {
            ap_recovery_usage: progress.ap_recovery_usage.clone(),
            story_ap_recovery: progress.story_ap_recovery.clone(),
            bond_observations: progress.bond_observations.clone(),
            team_verification_skipped,
            returned_to_map: progress.returned_to_map,
            reached_settlement: progress.reached_settlement || progress.completed_runs > 0,
            attempt_id: attempt,
            finished: runner_state == RunnerState::Finished,
            completed: progress.completed_runs,
            cancelled: finished.cancel.load(Ordering::Relaxed),
            stop_after: finished.stop_after_current.load(Ordering::Relaxed),
            error_message,
        }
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
        let rechecking = !diagnose
            && saved.attempt_id.is_some()
            && saved.attempt_id != saved.counted_attempt
            && !saved.awaiting_verification;
        let return_from_team = !diagnose
            && saved
                .bond_rotation
                .as_ref()
                .is_some_and(|r| r.return_from_team);
        let (screen, serial, fingerprint) = with_cn_menu_session(
            &mut self.session,
            self.app.clone(),
            Some(cancel),
            move |cv, frame, device, cancel| {
                cancel.check()?;
                if diagnose || rechecking || return_from_team {
                    super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
                }
                if return_from_team {
                    use super::super::cn_nav::{
                        capture_fresh_frame, input_size_for_frame, probe_cn_modal, rect,
                        tap_and_refresh,
                    };
                    let mut returning = RotationReturn::default();
                    let mut since = std::time::Instant::now();
                    loop {
                        cancel.check()?;
                        let screen = cv.detect(Some(frame))?;
                        let modal = probe_cn_modal(cv, frame, Some(screen))?;
                        let terminal = !rotation_return_page(screen)
                            && !matches!(screen, Screen::Battle | Screen::Attack)
                            && cv
                                .find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?
                                .found;
                        match returning.advance(screen, terminal, modal, since.elapsed())? {
                            RotationReturnAction::Done => break,
                            RotationReturnAction::Wait => {
                                cancel.wait(Duration::from_millis(350));
                                cancel.check()?;
                                capture_fresh_frame(cv, device, frame, cancel)?;
                            }
                            RotationReturnAction::Back => {
                                let rows =
                                    cv.ocr_region(Some(frame), rect(0.01, 0.006, 0.126, 0.106))?;
                                let back = rotation_back_button(&rows.fragments).ok_or(
                                    "未识别到唯一的返回按钮，请返回关卡列表后重新核对并继续",
                                )?;
                                let size = input_size_for_frame(device, frame)?;
                                tap_and_refresh(cv, device, frame, cancel, size, back, 800)?;
                                since = std::time::Instant::now();
                            }
                        }
                    }
                }
                let screen = diagnostic_screen(cv.detect(Some(frame)))?;
                if rechecking
                    && !matches!(screen, Some(Screen::Battle | Screen::Attack))
                    && !cv
                        .find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?
                        .found
                {
                    return Err(UNPROVEN.into());
                }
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
                if let Some(key) =
                    super::workflow::attempt_identity(&saved, attempt.selection_revision)
                {
                    self.checkpoints().seal(&key, generation, &fingerprint)?;
                }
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
    async fn confirm_resume(&mut self, saved: &Saved) -> Result<bool, String> {
        let key =
            super::workflow::attempt_identity(saved, self.selection_revision()).ok_or(UNPROVEN)?;
        if self.session.is_none() {
            return Ok(false);
        }
        let cancel = self.cancel_handle();
        let (serial, fingerprint) = with_cn_menu_session(
            &mut self.session,
            self.app.clone(),
            Some(cancel),
            |cv, frame, device, cancel| {
                super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
                if diagnostic_screen(cv.detect(Some(frame)))? != Some(Screen::Battle) {
                    return Err(UNPROVEN.into());
                }
                Ok((
                    device.serial().map(str::to_owned),
                    read_battle_fingerprint(cv, frame)?,
                ))
            },
        )
        .await?;
        let generation = self
            .app
            .state::<DeviceOperationCoordinator>()
            .game_generation();
        if serial.as_ref() != Some(&key.serial)
            || self.selection_revision() != key.selection_revision
        {
            return Err(UNPROVEN.into());
        }
        self.attempt_session = Some(self.checkpoints().resume(
            &key,
            generation,
            &fingerprint.ok_or(UNPROVEN)?,
        )?);
        Ok(true)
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
                std::mem::take(&mut self.settled_battle),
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
    async fn wait_for_card(&mut self) {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    }
    async fn enter(
        &mut self,
        quest_id: u32,
        expected_ap: u32,
    ) -> Result<(ChapterQuestObservation, CardEntry), String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        if let Some(card) = self
            .card
            .take()
            .filter(|card| self.session.is_some() && card.view.quest_id == quest_id)
        {
            return enter_probed_card(&mut self.session, self.app.clone(), card, expected_ap, cancel).await;
        }
        self.release_navigation();
        enter_cn_chapter_clear_quest(self.app.clone(), quest_id, expected_ap, cancel)
            .await
            .map(|view| (view, CardEntry::Arrived))
    }
    async fn refill(&mut self, config: RunConfig) -> Result<BattleOutcome, String> {
        self.release_navigation();
        self.refill_on_device(config).await
    }
    async fn after_refill(
        &mut self,
        view: &ChapterQuestObservation,
        ap: u32,
    ) -> Result<Option<CardEntry>, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        entry_after_refill(&mut self.session, self.app.clone(), view, ap, cancel).await
    }
    async fn dismiss_ap_prompt(&mut self) -> Result<(), String> {
        self.release_navigation();
        self.dismiss_waiting_ap().await
    }
    async fn battle(
        &mut self,
        config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String> {
        self.release_navigation();
        let current = self.checked()?;
        let generation = self
            .app
            .state::<DeviceOperationCoordinator>()
            .game_generation();
        let selection_revision = self.selection_revision();
        let key =
            super::workflow::attempt_identity(&current, selection_revision).ok_or(UNPROVEN)?;
        if key.attempt != attempt {
            return Err(UNPROVEN.into());
        }
        let route_token = if let Some(session) = &self.attempt_session {
            if !session.matches(&key) {
                return Err(UNPROVEN.into());
            }
            None
        } else {
            let route = cn_bond_workflow::get_pending_bond_route(self.app.clone())?
                .ok_or("本次关卡尚未绑定")?;
            if route.quest_id != key.quest || current.prior.as_ref().and_then(|p| p.ap) != Some(route.ap) {
                return Err("本次首通关卡绑定已变化".into());
            }
            self.attempt_session = Some(self.checkpoints().start(key, generation.wrapping_add(1)));
            Some(route.token)
        };
        let outcome = self.run_battle_inner(config, attempt, route_token).await?;
        self.failed_attempt = outcome.failed_before_settlement().then(|| FailedAttempt {
            attempt_id: outcome.attempt_id.clone(),
            diagnostic_generation: generation.wrapping_add(2),
            selection_revision,
        });
        self.returned_to_map = outcome.returned_to_map;
        Ok(outcome)
    }
}

#[derive(Default)]
struct RotationReturn {
    last_page: Option<Screen>,
    backs: u8,
}

#[derive(Debug, PartialEq, Eq)]
enum RotationReturnAction {
    Back,
    Wait,
    Done,
}

impl RotationReturn {
    fn advance(
        &mut self,
        screen: Screen,
        terminal: bool,
        modal: super::super::cn_nav::CnModalDecision,
        elapsed: Duration,
    ) -> Result<RotationReturnAction, String> {
        use super::super::cn_nav::CnModalDecision;
        match modal {
            CnModalDecision::None => {}
            CnModalDecision::PauseDanger { reason, .. } => return Err(reason),
            _ => return Err("请先处理编队弹窗，再重新核对并继续".into()),
        }
        if terminal || matches!(screen, Screen::Battle | Screen::Attack) {
            return Ok(RotationReturnAction::Done);
        }
        // A black frame or the previous page still fading out never grants
        // a second tap. Each confirmed page change starts a fresh wait.
        if !rotation_return_page(screen) || self.last_page == Some(screen) {
            if elapsed >= Duration::from_millis(3500) {
                return Err("编队返回画面仍未稳定，请确认游戏画面后重新核对并继续".into());
            }
            return Ok(RotationReturnAction::Wait);
        }
        if self.backs >= 4 {
            return Err("尚未返回关卡列表，请手动返回后重新核对并继续".into());
        }
        self.backs += 1;
        self.last_page = Some(screen);
        Ok(RotationReturnAction::Back)
    }
}

fn rotation_return_page(screen: Screen) -> bool {
    matches!(
        screen,
        Screen::ServantSelect | Screen::TeamChange | Screen::TeamConfirm | Screen::SupportSelect
    )
}

fn rotation_back_button(rows: &[OcrFragment]) -> Option<Point> {
    let mut matches = rows
        .iter()
        .filter(|r| r.ocr_confidence >= 0.9 && r.text.trim() == "返回");
    let area = &matches.next()?.region;
    matches
        .next()
        .is_none()
        .then(|| Point::new(area.x + area.w / 2., area.y + area.h / 2.))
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

impl ChapterClearWorkflowStore {
    pub(crate) fn should_defer_terminal_check(&self, scheduler: &Arc<AtomicBool>) -> bool {
        let state = self.0.lock_or_recover();
        state.working
            && !state
                .bound_scheduler()
                .is_some_and(|owner| Arc::ptr_eq(owner, scheduler))
    }
}

// Only clean up a dialog after the driver has already committed the wait.
// A later frame cannot establish why a previous operation failed.
pub(super) fn finish_drive(
    port: &mut impl Port,
    result: Result<(), String>,
) -> Result<bool, String> {
    port.release_navigation();
    result?;
    Ok(port.read().is_ok_and(|saved| {
        saved.workflow.waits_for_ap()
            && saved.workflow.stage == super::ChapterClearStage::WaitingAp
            && !saved.workflow.awaiting_manual_confirmation
    }))
}

pub(super) fn launch(app: crate::ProfileApp, id: String, generation: u64) {
    launch_manual(app, id, generation, None, None);
}

pub(super) fn finish_launch(
    state: &mut super::Control,
    paused_by_manual_stop: bool,
) -> Option<(&'static str, &'static str, String)> {
    state.child_stopped_manually = paused_by_manual_stop;
    state.working = false;
    state.battle = None;
    standalone_notification(state, paused_by_manual_stop)
}

pub(super) fn standalone_notification(
    state: &super::Control,
    paused_by_manual_stop: bool,
) -> Option<(&'static str, &'static str, String)> {
    if paused_by_manual_stop
        || state.scheduler_binding.is_some()
        || state.cancel.load(Ordering::Relaxed)
    {
        return None;
    }
    let saved = state.current.as_ref()?;
    let workflow = &saved.workflow;
    let chapter = &workflow.chapter_name;
    match workflow.stage {
        super::ChapterClearStage::Paused => Some((
            "chapter_clear_paused",
            "推图已暂停",
            format!(
                "{chapter}：{}",
                crate::webhook::error_summary(&workflow.message)
            ),
        )),
        super::ChapterClearStage::WaitingAp => Some((
            "chapter_clear_waiting_ap",
            "推图等待体力",
            format!("{chapter}：等待自然回体，体力充足后可继续"),
        )),
        super::ChapterClearStage::Completed => Some((
            "chapter_clear_completed",
            "推图已完成",
            match workflow.story_chapter_count {
                Some(count) => format!(
                    "主线物语连推 {count} 章完成，累计战斗 {} 场{}",
                    workflow.battle_runs,
                    saved.unconfirmed_note()
                ),
                None => format!(
                    "{chapter} 已完成 {} 关，累计战斗 {} 场{}",
                    workflow.completed_quests,
                    workflow.battle_runs,
                    saved.unconfirmed_note()
                ),
            },
        )),
        _ => None,
    }
}

pub(super) fn launch_manual(
    app: crate::ProfileApp,
    id: String,
    generation: u64,
    retreat: Option<RetreatAuthorization>,
    confirmed: Option<UnreadApPause>,
) {
    tauri::async_runtime::spawn(async move {
        let mut port = DevicePort {
            app: app.clone(),
            id: id.clone(),
            generation,
            session: None,
            card: None,
            returned_to_map: false,
            settled_battle: false,
            entered_quest: false,
            failed_attempt: None,
            attempt_session: None,
            pending_retreat: None,
            paused_by_manual_stop: false,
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
            ChapterClearMode::StoryPush
                if port.checked().is_ok_and(|s| s.workflow.chapter_id == 0) =>
            {
                drive_story_list_with_confirmation(&mut port, confirmed).await
            }
            ChapterClearMode::StoryList => drive_story_list_with_confirmation(&mut port, confirmed).await,
            ChapterClearMode::StoryChapter | ChapterClearMode::StoryPush => {
                drive_story_chapter_with_confirmation(&mut port, confirmed).await
            }
        };
        let paused_by_manual_stop = port.paused_by_manual_stop;
        let result = finish_drive(&mut port, result);
        if !paused_by_manual_stop && matches!(result, Ok(true)) {
            let _ = port.dismiss_waiting_ap().await;
        }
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
        if state.generation != generation
            || !state.current.as_ref().is_some_and(|s| s.workflow.id == id)
        {
            return;
        }
        let notification = finish_launch(&mut state, paused_by_manual_stop);
        let device = app
            .state::<Mutex<crate::AdbDeviceSettings>>()
            .lock_or_recover()
            .selection_revision;
        let game = app.state::<DeviceOperationCoordinator>().game_generation();
        if let Some(ticket) = super::recheck::plan(&mut state, paused_by_manual_stop, device, game) {
            let view = state.live_view(&app);
            drop(state);
            let _ = app.emit("cn-chapter-clear-workflow", view);
            super::recheck::later(app.clone(), id, ticket);
            return;
        }
        drop(state);
        if let Some((event, title, message)) = notification {
            crate::webhook::notify_async(&app, event, title, message);
        }
    });
}

#[test]
fn rotation_recovery_only_backs_out_of_known_prebattle_pages_with_one_confirmed_button() {
    assert!(rotation_return_page(Screen::TeamConfirm));
    assert!(rotation_return_page(Screen::SupportSelect));
    for screen in [
        Screen::Battle,
        Screen::Attack,
        Screen::APRecovery,
        Screen::Unknown,
    ] {
        assert!(!rotation_return_page(screen));
    }
    let mut button = OcrFragment {
        text: "返回".into(),
        region: super::super::cn_nav::rect(0.01, 0.01, 0.1, 0.05),
        ocr_confidence: 0.98,
    };
    assert!(rotation_back_button(&[button.clone()]).is_some());
    assert!(rotation_back_button(&[button.clone(), button.clone()]).is_none());
    button.ocr_confidence = 0.4;
    assert!(rotation_back_button(&[button.clone()]).is_none());
    button.text = "决定".into();
    button.ocr_confidence = 1.;
    assert!(rotation_back_button(&[button]).is_none());
}

#[test]
fn rotation_return_waits_for_each_layer_and_never_taps_a_dangerous_overlay() {
    use super::super::cn_nav::{arbitrate_cn_modal, CnModalDecision};
    use RotationReturnAction::{Back, Done, Wait};
    let mut state = RotationReturn::default();
    for (screen, terminal, expected) in [
        (Screen::Unknown, false, Wait),
        (Screen::TeamConfirm, false, Back),
        (Screen::TeamConfirm, false, Wait),
        (Screen::Unknown, false, Wait),
        (Screen::SupportSelect, false, Back),
        (Screen::Unknown, false, Wait),
        (Screen::Unknown, true, Done),
    ] {
        assert_eq!(
            state
                .advance(screen, terminal, CnModalDecision::None, Duration::ZERO)
                .unwrap(),
            expected
        );
    }
    let danger = arbitrate_cn_modal(Some(Screen::APRecovery), &[], &[], &[], &[]);
    for screen in [Screen::Unknown, Screen::SupportSelect, Screen::APRecovery] {
        let result = state.advance(screen, false, danger.clone(), Duration::ZERO);
        assert!(result.unwrap_err().contains("AP"));
    }
    assert_eq!(state.backs, 2);
    for screen in [Screen::Battle, Screen::Attack] {
        assert_eq!(
            state
                .advance(screen, false, CnModalDecision::None, Duration::ZERO)
                .unwrap(),
            Done
        );
    }
    assert!(state
        .advance(
            Screen::Unknown,
            false,
            CnModalDecision::None,
            Duration::from_millis(3500)
        )
        .is_err());
}
