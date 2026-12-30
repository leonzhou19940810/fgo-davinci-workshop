//! Main battle automation loop and high-level screen routing.
//!
//! This module keeps the polling loop and Battle screen transition logic together.
//! Domain-specific actions are delegated to support, prebattle, battle result, AP,
//! party, and attack modules so screen routing remains the only responsibility here.

use super::*;
use crate::sync_util::MutexExt;

mod battle;
mod download;
mod routing;
mod story;

#[cfg(test)]
#[path = "tests/cancellation.rs"]
mod cancellation;

pub(super) use routing::*;

/// A handoff supplies the final status text instead of the generic completion log.
pub(super) type CompletionMessage = (&'static str, &'static str);

fn black_screen_hint(duration_ms: u64) -> Option<&'static str> {
    (duration_ms >= 8000).then_some("检测到模拟器游戏画面为纯黑屏：MuMu 请在设置中切换显卡渲染模式（优先 DirectX/兼容模式、关闭 Vulkan）并在右下角「选择模拟器」指定安装目录，开了后台保活请先启动 FGO 再重连；雷电请切换显卡渲染模式/关闭高帧率后重启模拟器并确认 1920×1080 横屏。")
}

#[test]
fn unknown_timeout_only_explains_sustained_black_frames() {
    assert!(black_screen_hint(7999).is_none());
    let hint = black_screen_hint(8000).unwrap();
    assert!(hint.contains("MuMu") && hint.contains("雷电") && hint.contains("1920×1080"));
}

impl Runner {
    // A veto discards all fallback actions for this poll, but cannot renew
    // the recognition deadline, even when OCR itself took a long time.
    fn wait_for_unknown_recheck(&self, since: Instant, budget: Duration) -> AutomationResult<()> {
        let remaining = budget.saturating_sub(self.clock.elapsed(since));
        self.clock.sleep(POLL_INTERVAL.min(remaining));
        if self.clock.elapsed(since) >= budget {
            return Err("无法识别当前画面".into());
        }
        Ok(())
    }

    // -- main loop -----------------------------------------------------------

    pub fn run(self) {
        self.run_with_terminal_status(Self::emit);
    }

    pub(super) fn run_with_terminal_status(mut self, emit: impl FnMut(&Self, &str, &str)) {
        let mut support_trace = SupportSearchTrace::default();
        self.start_ocr_metrics();
        let result = self.run_loop(&mut support_trace);
        self.report_ocr_metrics();
        self.finish_run(result, &mut support_trace, emit);
    }

    /// New parties run once by default, which reads as a stall to anyone who
    /// expected farming. Say which setting ended the run.
    pub(super) fn completed_message(&self) -> &'static str {
        let c = &self.config;
        let ordinary = !c.chapter_clear
            && !c.story_clear
            && !c.scheduler_zero_spend
            && !self.should_stop_after_current()
            && c.rank_up_quest.is_none()
            && self.interlude.is_none();
        if ordinary && !c.repeat_mission && c.max_mission_runs.is_none() && self.completed_mission_runs == 1 {
            "已打完 1 场：「重复任务」当前是「不重复」。要连刷请改为「无限」或「设置次数」"
        } else {
            "自动化已完成"
        }
    }

    fn finish_run(
        &mut self,
        result: AutomationResult<Option<CompletionMessage>>,
        support_trace: &mut SupportSearchTrace,
        mut emit: impl FnMut(&Self, &str, &str),
    ) {
        // Checkpoint every segment, even when cancel races with a completed run.
        let checkpoint = self.maintenance_checkpoint();
        let completion = result.as_ref().ok().copied().flatten();
        let result = if self.is_cancelled() {
            Ok(())
        } else {
            result.and(checkpoint)
        };
        if result.is_ok() {
            // StopRequested only changes active states. A rejected stop can
            // mean the last action already finished, even on a cancelled loop.
            match self
                .transition_lifecycle(RunnerLifecycleEvent::StopRequested)
                .next
            {
                RunnerState::Idle => {
                    self.clear_team_verification_report();
                    emit(self, "", "自动化已停止");
                }
                RunnerState::Finished => {
                    let stop_reason = self.progress.lock_or_recover().stop_reason;
                    match (completion, stop_reason) {
                        (Some((screen, message)), _) => emit(self, screen, message),
                        (None, Some(reason)) => emit(
                            self,
                            "",
                            &format!(
                                "自动化已停止：{reason}，本次完成 {} 场",
                                self.completed_mission_runs
                            ),
                        ),
                        (None, None) => emit(self, "", self.completed_message()),
                    }
                }
                // Failed actions publish their own specific error at the failure site.
                RunnerState::Error { .. } => {}
                _ => unreachable!("StopRequested resolves all active states"),
            }
        }
        if support_trace.is_active() {
            let failed = result.is_err()
                || matches!(*self.state.lock_or_recover(), RunnerState::Error { .. });
            support_trace.finish(SearchOutcome::on_runner_exit(failed, self.is_cancelled()));
        }
        #[cfg(dev)]
        if self.battle_trace.is_active() {
            let outcome = if result.is_err()
                || matches!(*self.state.lock_or_recover(), RunnerState::Error { .. })
            {
                "failed"
            } else if self.is_cancelled() {
                "cancelled"
            } else {
                "interrupted"
            };
            self.battle_trace.finish(outcome);
        }
        if let Err(message) = result {
            self.transition_lifecycle(RunnerLifecycleEvent::Failed {
                message: message.to_string(),
            });
            emit(self, "CV", &message.to_string());
            self.save_recognition_failure(&message.to_string());
        }
    }

    pub(super) fn run_loop(
        &mut self,
        support_trace: &mut SupportSearchTrace,
    ) -> AutomationResult<Option<CompletionMessage>> {
        if let Some(host) = self.io.desktop() {
            let cv = host.cv.as_mut().expect("runner sidecar missing");
            if self.interlude.is_some() || self.config.story_clear {
                cv.use_interlude_detection();
            } else {
                cv.use_battle_detection();
            }
            if let Err(error) =
                cv.configure_recognition_diagnostics(self.config.unknown_screen_timeout_count)
            {
                self.emit_debug("CV", &error);
            }
        }
        self.transition_lifecycle(RunnerLifecycleEvent::WorkerStarted);
        if let Some(recorder) = &self.run_recorder {
            recorder.mark_running();
        }
        self.emit_run_progress();
        self.emit("", "自动化已启动");

        if self.config.story_recovery_only {
            // Quest entry hands off a single verified refill, never the next screen.
            if self.detect_run_screen()? != Screen::APRecovery {
                return Err("未能再次核对 AP 回复弹窗，已暂停".into());
            }
            self.handle_ap_recovery()?;
            return Ok(None);
        }

        let mut unknown_count: u32 = 0;
        let mut unknown_since = None;
        let mut support_dismissals = 0;
        let mut network_retry = battle::NetworkRetry::default();
        let mut download = download::DownloadWatch::default();
        let mut last_detected_screen = Screen::Unknown;
        let mut screens = debouncer::ScreenDebouncer::default();
        let mut raid_return = RaidReturn::default();
        let single_chapter = self.config.chapter_clear && self.config.max_mission_runs == Some(1);
        let settlement_budget = unknown_screen_budget(
            self.config.unknown_screen_timeout_count,
            true,
            self.config.chapter_clear,
        );
        let mut saw_battle_in_story_clear = false;
        let mut story_dialogue_unknown_probes: u32 = 0;

        loop {
            if self.is_cancelled() {
                return Ok(None);
            }

            self.checkpoint_run_statistics_if_due();
            let detection = if support_trace.is_active() {
                support_trace
                    .in_scope(|| support_phase!("support.detect_screen", self.detect_run_screen()))
            } else {
                #[cfg(dev)]
                let span =
                    battle_span!(self, "battle.detect_screen", screen = tracing::field::Empty);
                #[cfg(dev)]
                let _entered = span.enter();
                let detection = self.detect_run_screen();
                #[cfg(dev)]
                if let Ok(screen) = &detection {
                    span.record("screen", tracing::field::display(screen));
                }
                detection
            };
            if self.is_cancelled() {
                return Ok(None);
            }
            let screen = match detection.recoverable()? {
                Ok(s) => s,
                Err(e) => {
                    self.transition_lifecycle(RunnerLifecycleEvent::Failed {
                        message: e.to_string(),
                    });
                    self.emit("", &format!("画面识别失败: {e}"));
                    self.save_recognition_failure(&e.to_string());
                    return Ok(None);
                }
            };

            match self.recheck_ap_prompt(screen)? {
                GuardedPoll::Stop(message) => return Ok(message),
                GuardedPoll::Reobserve => {
                    self.clock.sleep(POLL_INTERVAL);
                    continue;
                }
                GuardedPoll::Proceed => {}
            }
            let effective_post_result = screens.previous(last_detected_screen);
            // A fading result page can pass for the card screen. No cards can be
            // open before the next battle starts, so do not touch its controls.
            // Rank Up Quests count these frames themselves.
            let screen = if screen == Screen::Attack
                && self.battle.flow == BattleFlowState::PreBattle
                && is_battle_result_screen(effective_post_result)
                && self.rank_up_quest.is_none()
            {
                Screen::Unknown
            } else {
                screen
            };
            let screen =
                screens.observe(screen, single_chapter, self.clock.now(), settlement_budget)?;
            if !self.maintenance_accept_resume_screen(screen) {
                return Ok(None);
            }

            #[cfg(dev)]
            self.battle_trace.observe_exit(screen, self.is_cancelled());

            if support_search_screen_exited(last_detected_screen, screen) {
                if support_trace.is_active() {
                    let outcome = if self.is_cancelled() {
                        SearchOutcome::Cancelled
                    } else {
                        SearchOutcome::on_screen_exit(screen, self.support_selected)
                    };
                    support_trace.finish(outcome);
                }
                if self.io.app().is_some()
                    && !(screen == Screen::TeamConfirm && self.should_defer_support_ocr_release())
                {
                    self.release_support_ocr()?;
                }
                self.support_selected = false;
                self.support_selected_at = None;
                self.support_scroll_count = 0;
                self.support_refresh_count = 0;
                self.support_class_search = SupportClassSearchProgress::default();
                self.support_level_progress = SupportLevelPanelProgress::default();
            }

            if screen == Screen::Battle {
                support_dismissals = 0;
            }
            if matches!(
                screen,
                Screen::TeamConfirm | Screen::Battle | Screen::Attack
            ) {
                self.battle.expect_direct_battle_after_support = false;
            }
            if !matches!(screen, Screen::Unknown | Screen::Battle) {
                self.battle.raid_intro_skip_at = None;
            }
            self.resolve_pending_ap_recovery(screen);

            // A sent repeat or raid click may open a capacity warning over
            // the previous page. Resolve it before any fallback can tap.
            match self.input_step(|r| r.poll_inventory_check(screen), |guard| guard)? {
                GuardedPoll::Proceed => {}
                GuardedPoll::Stop(message) => return Ok(message),
                GuardedPoll::Reobserve => {
                    self.clock.sleep(ACTION_DELAY);
                    continue;
                }
            }

            // Own the entire Unknown interval, including the wait after a single
            // submission. No popup, animation or network fallback may tap the map.
            match self.input_step(
                |r| r.poll_raid_return(&mut raid_return, screen),
                |guard| guard,
            )? {
                GuardedPoll::Proceed => {}
                GuardedPoll::Stop(message) => return Ok(message),
                GuardedPoll::Reobserve => {
                    unknown_count = 0;
                    unknown_since = None;
                    last_detected_screen = Screen::Unknown;
                    self.clock.sleep(Duration::from_millis(350));
                    continue;
                }
            }

            // Keep detecting recovery, but don't send story, animation or
            // settlement fallback taps through a confirmed connection dialog.
            if screen == Screen::Unknown && network_retry.cooling_down(self.clock.now()) {
                // Even during cooldown an Unknown breaks consecutive
                // TeamConfirm observations in the load gate.
                if self
                    .handle_battle_load_screen(screen, &mut network_retry)?
                    .is_none()
                {
                    observe_unknown(&mut unknown_count, &mut unknown_since, self.clock.now());
                } else if matches!(
                    *self.state.lock_or_recover(),
                    RunnerState::Finished | RunnerState::Error { .. }
                ) {
                    return Ok(None);
                }
                battle_step!(
                    self,
                    "battle.poll_wait",
                    support_trace.wait_for_poll(self.clock.as_ref(), POLL_INTERVAL)
                );
                continue;
            }

            if self.handle_interlude_screen(screen)? {
                if self.is_cancelled()
                    || matches!(
                        *self.state.lock_or_recover(),
                        RunnerState::Finished | RunnerState::Error { .. }
                    )
                {
                    return Ok(None);
                }
                unknown_count = 0;
                last_detected_screen = screen;
                battle_step!(
                    self,
                    "battle.poll_wait",
                    support_trace.wait_for_poll(self.clock.as_ref(), POLL_INTERVAL)
                );
                continue;
            }

            if story_clear_post_battle_handoff(
                self.config.story_clear,
                self.server,
                effective_post_result,
                screen,
                self.completed_mission_runs,
            ) {
                return Ok(Some(self.finish_story_clear_post_battle_handoff(
                    "本场剧情战斗已结算，交回主线物语流程处理后续剧情与奖励",
                )));
            }

            // Scripted / zero-drop story fights can skip BattleResult screens and
            // land directly on InterludeCompletion once battle has taken place.
            if self.config.story_clear
                && self.server == Server::Cn
                && saw_battle_in_story_clear
                && self.completed_mission_runs == 0
                && screen == Screen::InterludeCompletion
            {
                return Ok(Some(self.finish_story_clear_post_battle_handoff(
                    "本场剧情战斗已进入通关奖励页，交回主线物语流程处理",
                )));
            }

            // `战斗前编队` story quests play an InterludeStory cutscene AFTER
            // tapping Start Quest on TeamConfirm and BEFORE Wave 1 loads. Skip
            // it right here and keep the battle-load timeout fresh.
            if self.config.story_clear
                && self.server == Server::Cn
                && screen == Screen::InterludeStory
            {
                let paused = self.handle_story_clear_in_run_story()?;
                if paused || matches!(*self.state.lock_or_recover(), RunnerState::Error { .. }) {
                    return Ok(None);
                }
                if self.touch.ap_rechecks == 0 {
                    self.battle.resume_after_team_verification(self.clock.now());
                }
                unknown_count = 0;
                battle_step!(
                    self,
                    "battle.poll_wait",
                    support_trace.wait_for_poll(self.clock.as_ref(), POLL_INTERVAL)
                );
                continue;
            }
            // Some story lines (e.g. the 大奥 maze monologues) show only the bottom
            // dialogue box, without the top-right `跳过`. They classify as Unknown,
            // so the battle-load wait would sit on them until it timed out.
            if self.config.story_clear && self.server == Server::Cn {
                if screen == Screen::Unknown {
                    story_dialogue_unknown_probes =
                        story_dialogue_unknown_probes.saturating_add(1);
                    let run_ocr_fallback = story_dialogue_unknown_probes % 3 == 0;
                    let handled = self
                        .advance_story_clear_dialogue_with_ocr_fallback(run_ocr_fallback)?
                        || (run_ocr_fallback
                            && !saw_battle_in_story_clear
                            && self.handle_story_clear_prebattle_support_modal()?);
                    if handled {
                        if self.is_cancelled()
                            || matches!(*self.state.lock_or_recover(), RunnerState::Error { .. })
                        {
                            return Ok(None);
                        }
                        if self.touch.ap_rechecks == 0 {
                            self.battle.resume_after_team_verification(self.clock.now());
                        }
                        unknown_count = 0;
                        story_dialogue_unknown_probes = 0;
                        battle_step!(
                            self,
                            "battle.poll_wait",
                            support_trace.wait_for_poll(self.clock.as_ref(), POLL_INTERVAL)
                        );
                        continue;
                    }
                } else {
                    story_dialogue_unknown_probes = 0;
                }
            }
            if matches!(screen, Screen::Battle | Screen::Attack) {
                self.battle.story_in_run_steps = 0;
                self.battle.story_in_run_skip_stalls = 0;
                self.battle.story_in_run_choice_taps = 0;
                self.battle.story_in_run_dialogue_taps = 0;
                self.battle.story_in_run_support_modal_taps = 0;
                self.battle.story_support_waits = 0;
                self.battle.story_in_run_support_modal_state = PrebattleSupportSelectionState::Idle;
            }

            if chapter_clear_reward_probe(
                self.config.chapter_clear && !self.config.story_clear,
                self.server,
                effective_post_result,
                screen,
                self.completed_mission_runs,
            ) {
                let poll_start = self.clock.now();
                match self.handle_chapter_clear_reward(screen)? {
                    GuardedPoll::Stop(message) => return Ok(message),
                    GuardedPoll::Reobserve => {
                        observe_unknown(&mut unknown_count, &mut unknown_since, poll_start);
                        self.wait_for_unknown_recheck(
                            unknown_since.expect("first unknown observed"),
                            settlement_budget,
                        )?;
                        continue;
                    }
                    GuardedPoll::Proceed => {}
                }
            }

            if chapter_clear_returned_to_map_probe(
                self.config.chapter_clear && !self.config.story_clear,
                self.server,
                effective_post_result,
                screen,
                self.completed_mission_runs,
            ) {
                if let Some(message) = self.probe_chapter_clear_map_return()? {
                    return Ok(Some(message));
                }
            }

            if story_clear_returned_to_list_probe(
                self.config.story_clear,
                self.server,
                effective_post_result,
                screen,
                self.completed_mission_runs,
            ) {
                if let Some(message) = self.probe_story_clear_list_return()? {
                    return Ok(Some(message));
                }
            }

            if matches!(screen, Screen::Battle | Screen::Attack)
                && self.config.maintenance_id.is_some()
                && self.config.rotates_bond_slots()
                && !self.maintenance_team_checked
                && !self.battle.team_check_waived
                && !self.accept_battle_without_team_check()?
            {
                self.fail_action(
                    "BattleMaintenance",
                    "核对候补轮换",
                    "本轮未经过队伍确认，已暂停；请从原关重新进入队伍确认后继续".into(),
                );
                return Ok(None);
            }

            if self.wait_for_download(screen, &mut download)? {
                unknown_count = 0;
                unknown_since = None;
                battle_step!(
                    self,
                    "battle.poll_wait",
                    support_trace.wait_for_poll(self.clock.as_ref(), POLL_INTERVAL)
                );
                continue;
            }

            if let Some(delay) = self.handle_battle_load_screen(screen, &mut network_retry)? {
                if self.is_cancelled()
                    || matches!(
                        *self.state.lock_or_recover(),
                        RunnerState::Finished | RunnerState::Error { .. }
                    )
                {
                    return Ok(None);
                }
                unknown_count = 0;
                unknown_since = None;
                battle_step!(
                    self,
                    "battle.poll_wait",
                    support_trace.wait_for_poll(self.clock.as_ref(), delay)
                );
                continue;
            }

            // Update RankUpQuest settlement state AFTER the battle-load guard so a
            // transient loading frame mis-detected as BattleResult* can never arm
            // `post_result_settlement_seen` before the battle starts.
            if !self.observe_rank_up_quest_screen(screen) {
                return Ok(None);
            }

            // Battle needs an attack-button probe first. On Unknown, give
            // the network dialog priority over a due animation skip below.
            if !matches!(screen, Screen::Battle | Screen::Unknown) {
                self.battle.inactive_since = None;
            }
            if screen != Screen::Battle {
                self.battle.battle_not_actionable_polls = 0;
            }
            self.battle.observe_submitted_cards(screen, self.clock.now());
            if !matches!(screen, Screen::Battle | Screen::Unknown) {
                // Only Battle and Unknown can send skips. Other screens
                // update or disarm the timer without issuing any input.
                self.battle
                    .attack_animation_skip_due(screen, false, self.clock.now());
            }

            // Only accepted results can arm manual re-entry. A spurious result
            // during the quest-start loading guard must not count a battle.
            if let GuardedPoll::Stop(message) = self.observe_regular_reentry(screen)? {
                return Ok(message);
            }
            // AP recovery can expose the old Continue dialog again. Keep it
            // accounted until setup, actionable battle or a new settlement.
            // Rank-up retains its retry on every departure from Continue.
            if screen != Screen::BattleResultContinue
                && (self.rank_up_quest_active()
                    || is_battle_result_screen(screen)
                    || matches!(
                        screen,
                        Screen::SupportSelect
                            | Screen::TeamConfirm
                            | Screen::TeamChange
                            | Screen::OwnedGrandCePopup
                            | Screen::Attack
                            | Screen::RankUpQuest
                    ))
            {
                self.battle_result_continue_accounted = false;
                self.battle_result_continue_handled = false;
                self.battle_result_continue_waiting_since = None;
            }
            if screen != Screen::BattleResultLoot {
                self.battle_result_loot_handled = false;
            }
            self.friend_request.observe_screen(screen);
            if screen != Screen::BattleResultBond {
                self.battle_result_bond_handled = false;
            }

            let mut raid_support_intro = false;
            match screen {
                Screen::RankUpQuest => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.handle_rank_up_quest()?;
                }
                Screen::TeamConfirm => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.handle_team_confirm()?;
                }
                Screen::TeamChange => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.handle_team_change();
                }
                Screen::OwnedGrandCePopup => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.handle_owned_grand_ce_popup();
                }
                Screen::SupportSelect => {
                    unknown_count = 0;
                    let entry_wait = support_select_entry_wait(last_detected_screen, screen);
                    last_detected_screen = screen;
                    if let Some(wait) = entry_wait {
                        self.support_selected = false;
                        self.support_selected_at = None;
                        self.support_scroll_count = 0;
                        self.support_refresh_count = 0;
                        self.support_class_search = SupportClassSearchProgress::default();
                        self.support_level_progress = SupportLevelPanelProgress::default();
                        support_trace.begin();
                        #[cfg(dev)]
                        support_trace.record_quest(
                            self.battle_trace.run_id(),
                            self.completed_mission_runs.saturating_add(1),
                        );
                        self.emit("SupportSelect", "等待助战页面就绪…");
                        support_trace.in_scope(|| {
                            support_phase!("support.entry_wait", self.clock.sleep(wait));
                        });
                        // Detect again after the entry animation before any
                        // class-filter, CE-only, or first-row selection tap.
                        continue;
                    }
                    support_trace.in_scope(|| self.handle_support_select())?;
                }
                Screen::ServantSelect => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.handle_servant_select()?;
                }
                Screen::Battle => {
                    unknown_count = 0;
                    saw_battle_in_story_clear = true;
                    last_detected_screen = screen;
                    #[cfg(dev)]
                    self.battle_trace
                        .begin(self.completed_mission_runs.saturating_add(1), "resumed");
                    self.input_step(Self::handle_battle, |_| ())?;
                }
                Screen::Attack => match self.classify_post_result_rank_up_attack() {
                    PostResultAttackDecision::IgnoreAndProbeCompletion => {
                        // A final-phase Rank Up Quest skill/NP power-up animation
                        // right after BattleResultLoot can briefly false-match
                        // `Attack`. Never run card selection or stuck-attack
                        // recovery once settlement has already started; probe
                        // completion buttons instead (bounded to 8 frames).
                        self.emit_debug(
                            "RankUpQuest",
                            "强化任务战后过渡帧忽略瞬时指令卡误判，等待奖励画面稳定…",
                        );
                        if matches!(
                            self.try_continue_rank_up_quest_completion(
                                Screen::Unknown,
                                1,
                                last_detected_screen,
                                false,
                            )?,
                            RankUpCompletionStep::Stopped
                        ) {
                            return Ok(None);
                        }
                    }
                    PostResultAttackDecision::PauseSafely => {
                        self.fail_action(
                            "RankUpQuest",
                            "强化任务战后画面核对",
                            "战后结算期间连续识别到指令卡画面，无法确认是否进入新战斗，已安全暂停，请核对游戏画面"
                                .into(),
                        );
                        return Ok(None);
                    }
                    PostResultAttackDecision::ProceedNormal => {
                        unknown_count = 0;
                        saw_battle_in_story_clear = true;
                        last_detected_screen = screen;
                        #[cfg(dev)]
                        self.battle_trace
                            .begin(self.completed_mission_runs.saturating_add(1), "resumed");
                        if self.battle.awaiting_attack_resolution() {
                            match attack_submission_wait_gate(
                                self.battle.submitted_cards_stuck_since(),
                                self.clock.now(),
                                ATTACK_SUBMISSION_STUCK_TIMEOUT,
                            ) {
                                AttackSubmissionWaitGate::TimedOut => {
                                    self.input_step(Self::recover_stuck_attack_selection, |_| ())?;
                                }
                                AttackSubmissionWaitGate::Waiting
                                | AttackSubmissionWaitGate::NotWaiting => {
                                    self.emit("Attack", "已提交本轮选卡，等待攻击动画");
                                }
                            }
                        } else {
                            self.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
                            self.input_step(Self::handle_attack, |_| ())?;
                        }
                    }
                },
                Screen::BattleResultBond => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.transition_battle_flow(BattleFlowEvent::BattleResultObserved);
                    self.input_step(Self::handle_battle_result_bond, |_| ())?;
                }
                Screen::BattleResultExp => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.transition_battle_flow(BattleFlowEvent::BattleResultObserved);
                    self.input_step(Self::handle_battle_result_exp, |_| ())?;
                }
                Screen::BattleResultLoot => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.transition_battle_flow(BattleFlowEvent::BattleResultObserved);
                    self.input_step(Self::handle_battle_result_loot, |_| ())?;
                }
                Screen::BattleResultFriendRequest => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.transition_battle_flow(BattleFlowEvent::BattleResultObserved);
                    self.handle_battle_result_friend_request()?;
                }
                Screen::BattleResultContinue => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.transition_battle_flow(BattleFlowEvent::BattleResultObserved);
                    self.handle_battle_result_continue()?;
                }
                Screen::APRecovery => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.handle_ap_recovery()?;
                }
                Screen::Unknown
                | Screen::InterludeList
                | Screen::InterludeMap
                | Screen::InterludeStory
                | Screen::InterludeCompletion => {
                    use click_firewall::NetworkRetryAction;
                    observe_unknown(&mut unknown_count, &mut unknown_since, self.clock.now());
                    let since = unknown_since.expect("first unknown observed");
                    let mut budget = unknown_screen_budget(
                        self.config.unknown_screen_timeout_count,
                        is_battle_result_screen(effective_post_result),
                        self.config.chapter_clear,
                    );
                    if self.battle.awaiting_attack_resolution() {
                        budget = budget.max(ATTACK_ANIMATION_ALLOWANCE);
                    }
                    // A repeat or a raid goes from the support page straight into
                    // the battle. It loads as long as one started from the team page.
                    if self.support_selected {
                        budget = budget.max(BATTLE_LOAD_ALLOWANCE);
                    }
                    if unknown_count >= 2 {
                        let mut action = self.handle_network_retry(screen, &mut network_retry)?;
                        if action == NetworkRetryAction::NoMatch {
                            action = self.handle_support_unavailable(
                                screen,
                                last_detected_screen,
                                unknown_count,
                                &mut support_dismissals,
                            )?;
                        }
                        if action == NetworkRetryAction::NoMatch
                            && self.support_selected
                            && !network_retry.cooling_down(self.clock.now())
                        {
                            action = self.handle_support_gone(
                                screen,
                                &mut network_retry.support_gone_probe_at,
                            )?;
                            if action == NetworkRetryAction::Tapped {
                                return Ok(None);
                            }
                        }
                        if action != NetworkRetryAction::NoMatch {
                            if action == NetworkRetryAction::Tapped {
                                unknown_count = 0;
                                unknown_since = None;
                            } else if self.clock.elapsed(since) >= budget {
                                // Repeated stale candidates cannot extend the deadline.
                                return Err("无法识别当前画面".into());
                            }
                            // Reobserve discards this poll, including every fallback tap.
                            battle_step!(
                                self,
                                "battle.poll_wait",
                                support_trace.wait_for_poll(self.clock.as_ref(), POLL_INTERVAL)
                            );
                            continue;
                        }
                    }
                    if self.is_cancelled() {
                        return Ok(None);
                    }
                    // A raid looks for this page on its own way back. Whatever follows
                    // it is a new page, so nothing else may be tapped in this poll.
                    // Only repeated farming sets `settlement_pending`. An interlude knows
                    // by itself when its quest is over and rewards may follow. A first
                    // clear goes by its last result page. Strengthening quests close
                    // the page under their own tap limit further down.
                    if screen == Screen::Unknown
                        && self.server == Server::Cn
                        && (self.battle.settlement_pending
                            || self
                                .interlude
                                .as_ref()
                                .is_some_and(InterludeRuntime::settling)
                            || ((self.config.chapter_clear || self.config.story_clear)
                                && is_battle_result_screen(effective_post_result)))
                        && !self.bound_cn_raid()
                        && self.close_new_essence_page()?
                    {
                        self.wait_for_unknown_recheck(since, budget)?;
                        continue;
                    }
                    if screen == Screen::Unknown {
                        match self.skip_attack_animation_if_due(screen, false)? {
                            GuardedPoll::Stop(message) => return Ok(message),
                            GuardedPoll::Reobserve => {
                                self.wait_for_unknown_recheck(since, budget)?;
                                continue;
                            }
                            GuardedPoll::Proceed => {}
                        }
                    }
                    if (self.config.chapter_clear || self.config.story_clear)
                        && self.server == Server::Cn
                        && screen == Screen::Unknown
                        && matches!(last_detected_screen, Screen::Battle | Screen::Attack)
                        && unknown_count >= 2
                        && unknown_count % 6 == 2
                    {
                        match self.check_chapter_clear_defeat_guard(screen)? {
                            GuardedPoll::Stop(message) => return Ok(message),
                            GuardedPoll::Reobserve => {
                                self.wait_for_unknown_recheck(since, budget)?;
                                continue;
                            }
                            GuardedPoll::Proceed => {}
                        }
                    }
                    if self.config.story_clear
                        && self.server == Server::Cn
                        && screen == Screen::Unknown
                        && unknown_count >= 2
                        && unknown_count % 3 == 2
                        && self.try_dismiss_story_info_modal(None)?
                    {
                        if matches!(*self.state.lock_or_recover(), RunnerState::Error { .. }) {
                            return Ok(None);
                        }
                        unknown_count = 0;
                        battle_step!(
                            self,
                            "battle.poll_wait",
                            support_trace.wait_for_poll(self.clock.as_ref(), POLL_INTERVAL)
                        );
                        continue;
                    }
                    if self.config.story_clear
                        && self.server == Server::Cn
                        && (saw_battle_in_story_clear
                            || is_battle_result_screen(effective_post_result))
                        && self.completed_mission_runs == 0
                        && screen == Screen::Unknown
                    {
                        match self.probe_story_clear_post_battle_completion(
                            screen,
                            is_battle_result_screen(effective_post_result),
                            unknown_count,
                        )? {
                            GuardedPoll::Stop(message) => return Ok(message),
                            GuardedPoll::Reobserve => {
                                self.wait_for_unknown_recheck(since, budget)?;
                                continue;
                            }
                            GuardedPoll::Proceed => {}
                        }
                    }
                    if self.config.story_clear
                        && self.server == Server::Cn
                        && saw_battle_in_story_clear
                        && self.completed_mission_runs == 0
                        && screen == Screen::Unknown
                        && unknown_count >= 2
                    {
                        if let Some(message) = self.probe_story_clear_list_return()? {
                            return Ok(Some(message));
                        }
                    }
                    let elapsed = self.clock.elapsed(since);
                    let timeout = budget
                        .as_secs()
                        .saturating_add(u64::from(budget.subsec_nanos() != 0))
                        as u32;
                    let seconds = elapsed.as_secs() as u32;
                    if elapsed >= budget {
                        #[cfg(dev)]
                        self.battle_trace
                            .finish_with_reason("timed_out", "screen_detection");
                        if screen == Screen::Unknown {
                            self.save_interlude_settlement_timeout_sample();
                        }
                        let message = if let Some(guidance) = self
                            .interlude
                            .as_ref()
                            .and_then(InterludeRuntime::pending_start_guidance)
                        {
                            format!("无法识别当前画面。{guidance}")
                        } else if self.rank_up_quest_transition_message().is_some() {
                            "等待强化任务页面切换超时".into()
                        } else {
                            "无法识别当前画面".into()
                        };
                        let mut stopped = format!("{message}，已停止");
                        let single_quest_start = self.server == Server::Cn
                            && !self.config.chapter_clear
                            && !self.config.story_clear
                            && !self.config.scheduler_zero_spend
                            && self.interlude.is_none()
                            && self.config.rank_up_quest.is_none()
                            && self.config.activity_quest.is_none()
                            && last_detected_screen == Screen::Unknown
                            && self.completed_mission_runs == 0;
                        let hint = self
                            .io
                            .desktop()
                            .and_then(|d| d.cv.as_ref())
                            .and_then(|cv| black_screen_hint(cv.black_frame_duration_ms))
                            .filter(|_| screen == Screen::Unknown);
                        if let Some(hint) = hint {
                            stopped.push('。');
                            stopped.push_str(hint);
                        } else if single_quest_start {
                            stopped.push_str("。若当前在终端主页，单本连刷需先进入助战页或编队界面。自动寻路请使用「推图」，或在运行设置里选好关卡。");
                        }
                        let message = if single_quest_start || hint.is_some() {
                            stopped.clone()
                        } else {
                            message
                        };
                        self.transition_lifecycle(RunnerLifecycleEvent::Failed {
                            message: message.clone(),
                        });
                        self.emit(
                            if self.rank_up_quest_transition_message().is_some() {
                                "RankUpQuest"
                            } else {
                                "Unknown"
                            },
                            &stopped,
                        );
                        self.save_recognition_failure(&message);
                        return Ok(None);
                    }
                    // Single unified post-result exit for RankUpQuest (covers both
                    // `InQuest` direct rewards and `AwaitingReturn` post-continue
                    // transitions). Always runs BEFORE `rank_up_quest_transition_message`
                    // so every tap passes CN dialog-body safety OCR and the unified cap.
                    match self.try_continue_rank_up_quest_completion(
                        screen,
                        unknown_count,
                        last_detected_screen,
                        true,
                    )? {
                        RankUpCompletionStep::Stopped => return Ok(None),
                        RankUpCompletionStep::HandledConfirmed => {
                            unknown_count = 0;
                            unknown_since = None;
                            battle_step!(
                                self,
                                "battle.poll_wait",
                                support_trace.wait_for_poll(self.clock.as_ref(), POLL_INTERVAL)
                            );
                            continue;
                        }
                        RankUpCompletionStep::Reobserve | RankUpCompletionStep::HandledFallback => {
                            battle_step!(
                                self,
                                "battle.poll_wait",
                                support_trace.wait_for_poll(self.clock.as_ref(), POLL_INTERVAL)
                            );
                            continue;
                        }
                        RankUpCompletionStep::NotHandled => {}
                    }
                    if let Some(message) = self.rank_up_quest_transition_message() {
                        self.emit(
                            "RankUpQuest",
                            &format!("{message} ({seconds}/{timeout} 秒)"),
                        );
                        battle_step!(
                            self,
                            "battle.poll_wait",
                            support_trace.wait_for_poll(self.clock.as_ref(), POLL_INTERVAL)
                        );
                        continue;
                    }
                    if apply_interlude_settlement_step(
                        self.try_continue_interlude_settlement()?,
                        &mut unknown_count,
                        &mut unknown_since,
                    ) {
                        if matches!(*self.state.lock_or_recover(), RunnerState::Error { .. }) {
                            return Ok(None);
                        }
                        self.clock.sleep(ACTION_DELAY);
                        continue;
                    }
                    self.emit(
                        "Unknown",
                        &unknown_screen_wait_message(self.server, seconds, timeout),
                    );
                    if screen == Screen::Unknown
                        && unknown_count >= 2
                        && self.support_selected
                        && self.bound_cn_raid()
                        && !network_retry.cooling_down(self.clock.now())
                        && !self.battle.settlement_pending
                        && self.inventory_check.is_none()
                    {
                        let grace_ms = if self.battle.expect_direct_battle_after_support {
                            1500
                        } else {
                            2500
                        };
                        raid_support_intro = self.support_selected_at.is_some_and(|at| {
                            self.clock.elapsed(at) >= Duration::from_millis(grace_ms)
                        });
                        if raid_support_intro {
                            self.try_raid_intro_skip_tap(
                                "Unknown",
                                "柱子战连刷黑屏/过场跳过",
                            )?;
                        }
                    }
                    if self.interlude.is_none()
                        && !self.rank_up_quest_active()
                        && !self.config.chapter_clear
                        && !self.bound_cn_raid()
                        && is_battle_result_screen(last_detected_screen)
                    {
                        self.emit_debug("Unknown", "结算页可能被弹窗遮挡，尝试点击跳过区域");
                        if self.tap_at("Unknown", BATTLE_RESULT_POPUP_SKIP) {
                            self.clock.sleep(ACTION_DELAY);
                        }
                    }
                }
            }

            if self.is_cancelled()
                || matches!(
                    *self.state.lock_or_recover(),
                    RunnerState::Finished | RunnerState::Error { .. }
                )
            {
                return Ok(None);
            }

            let poll_delay = if raid_support_intro
                || screen != Screen::Unknown
                || is_battle_result_screen(last_detected_screen)
            {
                ACTIVE_SCREEN_POLL_INTERVAL
            } else {
                POLL_INTERVAL
            };
            battle_step!(
                self,
                "battle.poll_wait",
                support_trace.wait_for_poll(self.clock.as_ref(), poll_delay)
            );
        }
    }
}

fn observe_unknown(count: &mut u32, since: &mut Option<Instant>, now: Instant) {
    if *count == 0 {
        *since = Some(now);
    }
    *count = count.saturating_add(1);
}

fn apply_interlude_settlement_step(
    step: super::interlude::InterludeSettlementStep,
    unknown_count: &mut u32,
    unknown_since: &mut Option<Instant>,
) -> bool {
    match step {
        super::interlude::InterludeSettlementStep::NotHandled => false,
        super::interlude::InterludeSettlementStep::PromptTapped => true,
        super::interlude::InterludeSettlementStep::DialogueAdvanced => {
            *unknown_count = 0;
            *unknown_since = None;
            true
        }
    }
}

#[cfg(test)]
mod continue_tests {
    use super::*;
    use serde_json::json;
    use ApRecoveryItem::{Bronze, Copper, Gold};
    use Screen::*;

    #[derive(Clone, Default)]
    struct Taps(Arc<Mutex<Vec<(u32, u32)>>>);

    impl TouchBackend for Taps {
        fn name(&self) -> &'static str {
            "continue test"
        }
        fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
            self.0.lock_or_recover().push((x, y));
            Ok(())
        }
        fn swipe(&mut self, from: (u32, u32), to: (u32, u32), _: u32) -> Result<(), String> {
            assert_eq!(from, AP_RECOVERY_SCROLL_FROM.to_physical(1920, 1080));
            assert_eq!(to, AP_RECOVERY_SCROLL_TO.to_physical(1920, 1080));
            Ok(())
        }
        fn swipe_with_settle(
            &mut self,
            _: (u32, u32),
            _: (u32, u32),
            _: u32,
            _: u32,
        ) -> Result<(), String> {
            unreachable!()
        }
    }

    fn bind_test_raid(r: &mut Runner) {
        r.set_bond_route(Some(
            serde_json::from_value(json!({
                "questId":701,"ap":40,"title":"测试","token":"bound","ember":false,
                "serial":"sim","enteredAt":1,"activity":{"stormPods":0,"kind":"raid"}
            }))
            .unwrap(),
        ));
    }

    // Run the production router with a virtual clock. Record only ordinary
    // firewall checks during the intro, separate from network/support scans.
    fn intro_replay(
        entry: Screen,
        raid: bool,
        dialog: &'static str,
    ) -> (Runner, Vec<(u32, u32)>, Vec<Duration>) {
        let project =
            crate::commands::projects::new_project("intro".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.max_mission_runs = Some(2);
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(2));
        let mut r = Runner::cancel_on_detection(config, &run);
        let taps = Taps::default();
        r.touch = click_firewall::ClickFirewall::new(
            Box::new(taps.clone()),
            (1920, 1080),
            Server::Cn,
            &r.config,
        );
        if raid {
            bind_test_raid(&mut r);
        }
        let clock = r.clock.clone();
        let mut start = clock.now();
        let mut setup = match entry {
            TeamConfirm => {
                r.transition_battle_flow(BattleFlowEvent::QuestStartTapped {
                    source: BattleLoadSource::TeamConfirm,
                    at: start,
                });
                vec![]
            }
            BattleResultContinue => vec![
                BattleResultContinue,
                BattleResultContinue,
                SupportSelect,
                SupportSelect,
            ],
            SupportSelect => vec![SupportSelect, SupportSelect],
            Battle => vec![],
            _ => unreachable!(),
        }
        .into_iter();
        let checks = Arc::new(Mutex::new(Vec::new()));
        let times = checks.clone();
        let mut current = Unknown;
        let mut frozen = false;
        let mut team_rendered_at = None;
        let cancel = run.cancel.clone();
        let cv = SidecarClient::scripted_stream(move |req| match req["cmd"].as_str().unwrap() {
            "detect" if frozen => Ok(json!({"screen":"Unknown"})),
            "detect" => {
                if let Some(at) = team_rendered_at {
                    // The firewall's immediate recheck sees TeamConfirm. End
                    // the replay only on the next main-loop poll.
                    if clock.now() > at {
                        cancel.store(true, Ordering::Release);
                    }
                    return Ok(json!({"screen":"TeamConfirm"}));
                }
                current = setup
                    .next()
                    .unwrap_or(if entry == Battle { Battle } else { Unknown });
                if current == SupportSelect {
                    start = clock.now();
                } else if clock.elapsed(start) >= Duration::from_millis(3600) {
                    cancel.store(true, Ordering::Release);
                }
                Ok(json!({"screen":current.to_string()}))
            }
            "read_quest_items" => Ok(json!({"frameId":1,
                "teapot":{"state":"off","point":{"x":0.61,"y":0.65}},
                "stormPod":{"state":"off","point":{"x":0.39,"y":0.65}}})),
            "probe_battle_ready" => Ok(json!({"ok":true,"attackFound":true,"menuFound":false})),
            "find_element_by_name" => Ok(json!({"found":false})),
            "freeze_stream_frame" if req["requireNewer"] == true => {
                Ok(json!({"ok":false,"streamAlive":true,"error":"no newer frame available yet"}))
            }
            "freeze_stream_frame" => {
                frozen = true;
                Ok(json!({"ok":true,"streamAlive":true,"frameId":1,"width":1920,"height":1080}))
            }
            "clear_frozen_frame" => {
                frozen = false;
                Ok(json!({"ok":true}))
            }
            "read_region_luma" => Ok(json!({"ok":true,"meanLuma":110})),
            "ocr_region" if frozen && dialog == "network" => Ok(json!({"fragments":[
                {"text":"网络连接失败","region":{"x":0.4,"y":0.3,"w":0.2,"h":0.04},"ocrConfidence":1.0},
                {"text":"重试","region":{"x":0.6,"y":0.7,"w":0.1,"h":0.04},"ocrConfidence":1.0}
            ]})),
            "ocr_region" if req["compactDialog"] == true && matches!(current, Battle | Unknown) => {
                times.lock_or_recover().push(clock.elapsed(start));
                match dialog {
                    "error" => return Ok(json!({"error":"OCR unavailable"})),
                    "cancel" => cancel.store(true, Ordering::Release),
                    "late-team" => team_rendered_at = Some(clock.now()),
                    _ => {}
                }
                Ok(
                    json!({"fragments":[{"text":dialog,"region":req["region"],"ocrConfidence":1.0}]}),
                )
            }
            "ocr_region" => Ok(json!({"fragments":[]})),
            "stop_stream" => Ok(json!({"ok":true})),
            other => panic!("unexpected intro request {other}"),
        });
        r.io = io::RunnerIo::Scripted(Box::new(cv));
        r.run_loop(&mut SupportSearchTrace::default()).unwrap();
        let events = taps.0.lock_or_recover().clone();
        let times = checks.lock_or_recover().clone();
        (r, events, times)
    }

    #[test]
    fn raid_intro_skips_loading_direct_repeat_and_banner_only_after_grace() {
        for (entry, grace, setup) in [
            (TeamConfirm, 1500, 0),
            (BattleResultContinue, 1500, 2),
            (SupportSelect, 2500, 1),
            (Battle, 450, 0),
        ] {
            let (_, taps, checks) = intro_replay(entry, true, "");
            let grace = Duration::from_millis(grace);
            assert!(
                (grace..grace + POLL_INTERVAL).contains(&checks[0]),
                "{entry:?} {checks:?}"
            );
            assert!(checks.len() >= 2);
            assert!(checks
                .windows(2)
                .all(|t| t[1] - t[0] == 3 * ACTIVE_SCREEN_POLL_INTERVAL));
            assert_eq!(
                taps[setup..],
                vec![SKIP_ANIMATION_BUTTON.to_physical(1920, 1080); checks.len()]
            );
            let (_, taps, checks) = intro_replay(entry, false, "");
            assert!(checks.is_empty() && taps.len() == setup, "{entry:?}");
        }
    }

    #[test]
    fn raid_intro_abandons_first_support_skip_if_team_confirm_renders_during_ocr() {
        let (r, taps, checks) = intro_replay(SupportSelect, true, "late-team");
        assert_eq!(checks.len(), 1);
        assert!(checks[0] >= Duration::from_millis(2500));
        assert_eq!(taps, [Point::new(0.50, 0.35).to_physical(1920, 1080)]);
        assert!(r.battle.raid_intro_skip_at.is_none());
        assert!(!matches!(
            *r.state.lock_or_recover(),
            RunnerState::Error { .. }
        ));
    }

    #[test]
    fn raid_intro_prioritizes_network_retry_and_suppresses_skips_during_cooldown() {
        for (entry, setup) in [(TeamConfirm, 0), (BattleResultContinue, 2)] {
            let (_, taps, checks) = intro_replay(entry, true, "network");
            assert_eq!(
                taps[setup..],
                [Point::new(0.65, 0.72).to_physical(1920, 1080)]
            );
            assert!(checks.is_empty());
        }
    }

    #[test]
    fn raid_intro_start_retry_delays_skips_without_renewing_the_load_deadline() {
        let project =
            crate::commands::projects::new_project("load".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.unknown_screen_timeout_count = 1;
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let taps = Taps::default();
        let cv = SidecarClient::scripted(|req| {
            assert_eq!(req["cmd"], "ocr_region");
            assert_eq!(req["compactDialog"], true);
            Ok(json!({"fragments":[]}))
        });
        let mut r = Runner::offline(
            config,
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(cv),
            Box::new(taps.clone()),
        );
        bind_test_raid(&mut r);
        r.touch.observe(Unknown);
        let mut retry = battle::NetworkRetry::default();
        let start = r.clock.now();
        for delay in [0, 3500] {
            r.clock.sleep(Duration::from_millis(delay));
            r.transition_battle_flow(BattleFlowEvent::QuestStartTapped {
                source: BattleLoadSource::TeamConfirm,
                at: r.clock.now(),
            });
        }
        r.clock.sleep(Duration::from_millis(1499));
        assert_eq!(
            r.handle_battle_load_screen(Unknown, &mut retry).unwrap(),
            Some(POLL_INTERVAL)
        );
        assert!(taps.0.lock_or_recover().is_empty());
        r.clock.sleep(Duration::from_millis(1));
        while r.clock.elapsed(start) < BATTLE_LOAD_ALLOWANCE {
            assert_eq!(
                r.handle_battle_load_screen(Unknown, &mut retry).unwrap(),
                Some(ACTIVE_SCREEN_POLL_INTERVAL)
            );
            r.clock.sleep(ACTIVE_SCREEN_POLL_INTERVAL);
        }
        let n = taps.0.lock_or_recover().len();
        assert!(n > 1);
        r.handle_battle_load_screen(Unknown, &mut retry).unwrap();
        assert!(
            matches!(&*r.state.lock_or_recover(), RunnerState::Error { message } if message.contains("等待进入战斗超时"))
        );
        assert_eq!(taps.0.lock_or_recover().len(), n);
    }

    #[test]
    fn raid_intro_defers_ocr_misses_and_revive_words_but_stops_on_unauthorized_ap_or_cancellation() {
        for dialog in ["行动力回复", "error", "cancel", "消耗圣晶石续关", "战败"] {
            let (r, taps, checks) = intro_replay(TeamConfirm, true, dialog);
            assert!(taps.is_empty(), "{dialog}");
            let fatal = dialog == "行动力回复";
            assert_eq!(
                matches!(*r.state.lock_or_recover(), RunnerState::Error { .. }),
                fatal
            );
            assert_eq!(checks.len() == 1, fatal || dialog == "cancel");
        }
        // 2026-12-24 14:39: a repeat stopped while its battle was still loading.
        // The page may never be tapped through, yet the run must survive it.
        for entry in [TeamConfirm, BattleResultContinue, SupportSelect, Battle] {
            let clear = intro_replay(entry, true, "").1.len();
            for dialog in ["使用3划令咒或1个圣晶石续关", "消耗圣晶石续关", "战败"] {
                let (r, taps, checks) = intro_replay(entry, true, dialog);
                assert!(
                    !matches!(*r.state.lock_or_recover(), RunnerState::Error { .. }),
                    "{entry:?} {dialog}"
                );
                assert!(checks.len() >= 2, "{entry:?} {dialog} {checks:?}");
                assert_eq!(taps.len(), clear - checks.len(), "{entry:?} {dialog}");
            }
        }
        let (r, taps, _) = intro_replay(Battle, true, "行动力回复");
        assert!(taps.is_empty() && matches!(*r.state.lock_or_recover(), RunnerState::Error { .. }));
    }

    #[test]
    fn settled_continue_cannot_start_ap_recovery_without_another_run() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Stop {
            RepeatDisabled,
            Capped,
            Requested,
            AfterVeto,
            DuringListRead,
        }
        for stop in [
            Stop::RepeatDisabled,
            Stop::Capped,
            Stop::Requested,
            Stop::AfterVeto,
            Stop::DuringListRead,
        ] {
            let project =
                crate::commands::projects::new_project("AP".into(), false, Default::default());
            let mut config = RunConfig::from_project(&project);
            config.ap_recovery_items = vec![Gold];
            config.repeat_mission = stop != Stop::RepeatDisabled;
            config.max_mission_runs = match stop {
                Stop::RepeatDisabled => None,
                Stop::Capped => Some(1),
                _ => Some(2),
            };
            let run = BattleRunHandle::new(
                uuid::Uuid::nil(),
                RunnerState::Starting,
                config.max_mission_runs,
            );
            let mut r = Runner::cancel_on_detection(config, &run);
            let taps = Taps::default();
            r.touch = click_firewall::ClickFirewall::new(
                Box::new(taps.clone()),
                (1920, 1080),
                Server::Cn,
                &r.config,
            );
            let flag = run.stop_after_current.clone();
            flag.store(stop == Stop::Requested, Ordering::Release);
            let progress = run.progress.clone();
            let mut vetoed = false;
            let cv = SidecarClient::scripted_stream(move |req| {
                match req["cmd"].as_str().unwrap() {
                    "detect" if !vetoed => Ok(json!({"screen":"BattleResultContinue"})),
                    "read_quest_items" => Ok(json!({"frameId":1,
                    "teapot":{"state":"off","point":{"x":0.61,"y":0.65}},
                    "stormPod":{"state":"off","point":{"x":0.39,"y":0.65}}})),
                    "ocr_region" => {
                        assert!(!vetoed, "{stop:?}: unexpected recovery input");
                        assert_eq!(progress.lock_or_recover().completed_runs, 1);
                        vetoed = true;
                        Ok(
                            json!({"fragments":[{"text":"行动力回复","region":req["region"],"ocrConfidence":0.99}]}),
                        )
                    }
                    "detect" => {
                        assert!(
                            matches!(stop, Stop::AfterVeto | Stop::DuringListRead),
                            "{stop:?}: no repeat due at the veto"
                        );
                        if stop == Stop::AfterVeto {
                            flag.store(true, Ordering::Release);
                        }
                        Ok(json!({"screen":"APRecovery"}))
                    }
                    "find_element" if stop == Stop::DuringListRead => {
                        flag.store(true, Ordering::Release);
                        Ok(json!({"found":true,"x":0.3,"y":0.4}))
                    }
                    "stop_stream" => Ok(json!({"ok":true})),
                    cmd => panic!("{stop:?}: unexpected {cmd}"),
                }
            });
            r.io = io::RunnerIo::Scripted(Box::new(cv));
            r.run_loop(&mut SupportSearchTrace::default()).unwrap();
            assert_eq!(
                *run.state.lock_or_recover(),
                RunnerState::Finished,
                "{stop:?}"
            );
            assert!(taps.0.lock_or_recover().is_empty(), "{stop:?}");
            assert_eq!(r.completed_mission_runs, 1);
            assert!(!r.battle_result_continue_handled);
            assert_eq!(r.touch.ap_rechecks, 0);
            assert_eq!(r.ap_recovery_usage.gold, 0);
            assert!(r.pending_ap_recovery_item.is_none());
        }
    }

    #[test]
    fn rank_up_departure_is_bounded_when_ap_closes_back_to_the_list() {
        for (show_ap, reach_support) in [(true, false), (false, false), (true, true)] {
            let project = crate::commands::projects::new_project(
                "强化任务".into(),
                false,
                Default::default(),
            );
            let mut config = RunConfig::from_project(&project);
            config.rank_up_quest = Some(RankUpQuestWorkflowConfig::all());
            config.ap_recovery_items = vec![Gold];
            let budget = unknown_screen_budget(config.unknown_screen_timeout_count, false, false);
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, None);
            let mut r = Runner::cancel_on_detection(config, &run);
            let taps = Taps::default();
            r.touch = click_firewall::ClickFirewall::new(
                Box::new(taps.clone()),
                (1920, 1080),
                Server::Cn,
                &r.config,
            );
            let log = taps.clone();
            let clock = r.clock.clone();
            let cancel = run.cancel.clone();
            let mut reads = 0;
            let mut list_reads = 0;
            let mut returned = None;
            let mut at_support = false;
            let cv =
                SidecarClient::scripted_stream(move |req| match req["cmd"].as_str().unwrap() {
                    "detect" => {
                        reads += 1;
                        let screen = if reads <= 2 {
                            RankUpQuest
                        } else if reads == 3 && show_ap {
                            APRecovery
                        } else {
                            assert_eq!(log.0.lock_or_recover().len(), 1);
                            let since = *returned.get_or_insert(clock.now());
                            let elapsed = clock.elapsed(since);
                            assert!(
                                elapsed < budget + Duration::from_secs(2),
                                "stuck waiting for support"
                            );
                            if reach_support && elapsed >= budget / 2 {
                                if at_support {
                                    cancel.store(true, Ordering::Release);
                                }
                                at_support = true;
                                SupportSelect
                            } else {
                                RankUpQuest
                            }
                        };
                        Ok(json!({"screen":screen.to_string()}))
                    }
                    "find_element_by_name" => Ok(json!({"found":true})),
                    "find_rank_up_quest_rows" => {
                        list_reads += 1;
                        assert!(
                            list_reads <= 2,
                            "must not reselect the quest after departure"
                        );
                        Ok(json!({"rows":[{
                            "candidateId":"one","region":{"x":0.4,"y":0.3,"w":0.5,"h":0.2},
                            "costAnchor":{"x":0.4,"y":0.3,"w":0.1,"h":0.1,"score":0.99},
                            "signatureRegions":[],"actionable":true,"anchorScore":0.99,
                            "meanLuma":180.0,"meanSaturation":120.0,"meanValue":200.0
                        }]}))
                    }
                    "ocr_region" => Ok(json!({"fragments":[]})),
                    // The AP popup disappears while the runner waits for its labels.
                    "find_element" if show_ap => Ok(json!({"found":false})),
                    "stop_stream" => Ok(json!({"ok":true})),
                    cmd => panic!("unexpected {cmd}"),
                });
            r.io = io::RunnerIo::Scripted(Box::new(cv));
            let start = r.clock.now();
            r.run_loop(&mut SupportSearchTrace::default()).unwrap();
            assert_eq!(
                *taps.0.lock_or_recover(),
                vec![Point::new(0.69, 0.4).to_physical(1920, 1080)]
            );
            assert_eq!(r.ap_recovery_usage.gold, 0);
            assert_eq!(r.completed_mission_runs, 0);
            if reach_support {
                assert_eq!(
                    r.rank_up_quest.as_ref().unwrap().phase,
                    RankUpQuestPhase::InQuest
                );
                assert_eq!(*run.state.lock_or_recover(), RunnerState::Running);
            } else {
                assert!(r.clock.elapsed(start) >= budget);
                assert!(
                    matches!(&*run.state.lock_or_recover(), RunnerState::Error { message }
                    if message.contains("强化任务") && message.contains("助战") && message.contains("核对"))
                );
            }
        }
    }

    #[test]
    fn delayed_item_label_cannot_authorize_a_tap_after_leaving_ap() {
        let project =
            crate::commands::projects::new_project("AP".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.ap_recovery_items = vec![Gold];
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let mut r = Runner::cancel_on_detection(config, &run);
        let taps = Taps::default();
        r.touch = click_firewall::ClickFirewall::new(
            Box::new(taps.clone()),
            (1920, 1080),
            Server::Cn,
            &r.config,
        );
        r.touch.observe(APRecovery);
        let mut probes = 0;
        let cv = SidecarClient::scripted_stream(move |req| match req["cmd"].as_str().unwrap() {
            "find_element" => {
                probes += 1;
                assert!(probes <= 3, "must not search for an item on the next page");
                Ok(json!({"found":probes == 3,"x":0.3,"y":0.4}))
            }
            "detect" => {
                assert_eq!(probes, 3);
                Ok(json!({"screen":"TeamConfirm"}))
            }
            "stop_stream" => Ok(json!({"ok":true})),
            cmd => panic!("unexpected {cmd}"),
        });
        r.io = io::RunnerIo::Scripted(Box::new(cv));
        r.handle_ap_recovery().unwrap();
        assert!(taps.0.lock_or_recover().is_empty());
        assert_eq!(*r.state.lock_or_recover(), RunnerState::Running);
        assert_eq!(r.ap_recovery_usage.gold, 0);
    }

    /// From a report of 29 December: 18 seconds after the cards were submitted, one
    /// frame of the next wave looked like the card screen.
    #[test]
    fn a_stray_card_frame_after_the_attack_never_replays_the_old_cards() {
        let project = crate::commands::projects::new_project("JP".into(), false, Default::default());
        let config = RunConfig::from_project(&project);
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
        let mut r = Runner::cancel_on_detection(config, &run);
        let taps = Taps::default();
        r.touch = click_firewall::ClickFirewall::new(
            Box::new(taps.clone()),
            (1920, 1080),
            Server::Jp,
            &r.config,
        );
        r.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
        r.transition_battle_flow(BattleFlowEvent::AttackCardsSubmitted { at: r.clock.now() });
        r.last_attack_plan = Some(AttackRetryPlan {
            picks: vec![],
            cards: vec![],
            party_ids: [None; 3],
        });
        let cancel = run.cancel.clone();
        let mut reads = 0;
        let cv = SidecarClient::scripted_stream(move |req| {
            match req["cmd"].as_str().unwrap() {
                "detect" => {
                    reads += 1;
                    if reads == 42 {
                        cancel.store(true, Ordering::Release);
                    }
                    let screen = if matches!(reads, 1 | 2 | 40) { Attack } else { Screen::Unknown };
                    Ok(json!({"screen":screen.to_string()}))
                }
                "ocr_region" => Ok(json!({"fragments":[]})),
                "find_element" | "find_element_by_name" => Ok(json!({"found":false})),
                "stop_stream" => Ok(json!({"ok":true})),
                cmd => panic!("unexpected {cmd}"),
            }
        });
        r.io = io::RunnerIo::Scripted(Box::new(cv));
        r.run_loop(&mut SupportSearchTrace::default()).unwrap();
        let (x, y) = ATTACK_SCREEN_RETURN.to_physical(1920, 1080);
        let taps = taps.0.lock_or_recover();
        assert!(!taps.is_empty(), "the animation was never skipped");
        assert!(
            taps.iter().all(|t| t.0.abs_diff(x) > 40 || t.1.abs_diff(y) > 40),
            "went back from the card screen: {taps:?}"
        );
        assert!(r.battle.awaiting_attack_resolution());
    }

    #[test]
    fn persistent_ap_veto_or_hidden_list_stops_without_any_input() {
        for screen in [Battle, APRecovery] {
            let project =
                crate::commands::projects::new_project("AP".into(), false, Default::default());
            let mut config = RunConfig::from_project(&project);
            config.ap_recovery_items = vec![Gold];
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
            let mut r = Runner::cancel_on_detection(config, &run);
            let taps = Taps::default();
            r.touch = click_firewall::ClickFirewall::new(
                Box::new(taps.clone()),
                (1920, 1080),
                Server::Cn,
                &r.config,
            );
            if screen == Battle {
                r.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
                r.transition_battle_flow(BattleFlowEvent::AttackCardsSubmitted {
                    at: r.clock.now(),
                });
                r.clock.sleep(Duration::from_secs(1));
            }
            let mut detections = 0;
            let cv = SidecarClient::scripted_stream(move |req| {
                match req["cmd"].as_str().unwrap() {
                    "detect" => {
                        detections += 1;
                        assert!(detections <= 10, "did not stop on {screen:?}");
                        Ok(json!({"screen":screen.to_string()}))
                    }
                    "find_element" | "find_element_by_name" => Ok(json!({"found":false})),
                    "ocr_region" => Ok(
                        json!({"fragments":[{"text":"行动力回复","region":req["region"],"ocrConfidence":0.99}]}),
                    ),
                    "stop_stream" => Ok(json!({"ok":true})),
                    cmd => panic!("unexpected {cmd} on {screen:?}"),
                }
            });
            r.io = io::RunnerIo::Scripted(Box::new(cv));
            r.run_loop(&mut SupportSearchTrace::default()).unwrap();
            let reason = if screen == Battle {
                "无法确认回复页面"
            } else {
                "回复列表"
            };
            assert!(
                matches!(&*r.state.lock_or_recover(), RunnerState::Error { message } if message.contains(reason))
            );
            assert!(taps.0.lock_or_recover().is_empty());
            assert_eq!(r.ap_recovery_usage.gold, 0);
        }
    }

    #[test]
    fn ap_race_discards_ordinary_input_then_refills_once_and_resumes_farming() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Race {
            Repeat,
            DirectSetup,
            ItemCheck,
            Start,
            RaidIntro,
            Animation,
            Speed,
        }
        for race in [
            Race::Repeat,
            Race::DirectSetup,
            Race::ItemCheck,
            Race::Start,
            Race::RaidIntro,
            Race::Animation,
            Race::Speed,
        ] {
            let project =
                crate::commands::projects::new_project("AP".into(), false, Default::default());
            let mut config = RunConfig::from_project(&project);
            config.ap_recovery_items = vec![Gold];
            config.repeat_mission = true;
            config.max_mission_runs = Some(2);
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(2));
            let mut r = Runner::cancel_on_detection(config, &run);
            let taps = Taps::default();
            r.touch = click_firewall::ClickFirewall::new(
                Box::new(taps.clone()),
                (1920, 1080),
                Server::Cn,
                &r.config,
            );
            let base = match race {
                Race::Repeat | Race::DirectSetup | Race::ItemCheck => {
                    r.team_changed = true;
                    BattleResultContinue
                }
                Race::Start => TeamConfirm,
                Race::Speed => Attack,
                Race::RaidIntro => {
                    bind_test_raid(&mut r);
                    Battle
                }
                Race::Animation => {
                    r.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
                    r.transition_battle_flow(BattleFlowEvent::AttackCardsSubmitted {
                        at: r.clock.now(),
                    });
                    r.clock.sleep(Duration::from_secs(1));
                    Battle
                }
            };
            let returns_to_continue = base == BattleResultContinue && race != Race::DirectSetup;
            let log = taps.clone();
            let cancel = run.cancel.clone();
            let mut frozen = false;
            let mut interrupted = false;
            let mut checks = 0;
            let mut reads = 0;
            let mut screen = base;
            let cv = SidecarClient::scripted_stream(move |req| {
                match req["cmd"].as_str().unwrap() {
                    "detect" => {
                        reads += 1;
                        assert!(reads < 24, "{race:?}: stalled on {screen:?}");
                        let count = log.0.lock_or_recover().len();
                        if race == Race::ItemCheck && reads == 2 {
                            interrupted = true;
                        }
                        if interrupted {
                            screen = match count {
                                0 | 1 => APRecovery,
                                2 if returns_to_continue => BattleResultContinue,
                                _ => SupportSelect,
                            };
                            if count == 3 + usize::from(returns_to_continue) {
                                cancel.store(true, Ordering::Release);
                            }
                        }
                        Ok(json!({"screen":screen.to_string()}))
                    }
                    "get_frame" => Ok(
                        json!({"ok":true,"streamAlive":true,"written":true,"width":1920,"height":1080}),
                    ),
                    "read_quest_items" => Ok(json!({"frameId":reads,
                    "teapot":{"state":"off","point":{"x":0.61,"y":0.65}},
                    "stormPod":{"state":"off","point":{"x":0.39,"y":0.65}}})),
                    "find_element_by_name" => {
                        Ok(json!({"found":req["element"] == ATTACK_SCREEN_SPEED_1_ELEMENT}))
                    }
                    "probe_battle_ready" => {
                        Ok(json!({"ok":true,"attackFound":true,"menuFound":false}))
                    }
                    "find_element" if screen == APRecovery => {
                        Ok(json!({"found":true,"x":0.3,"y":0.4}))
                    }
                    "freeze_stream_frame" => {
                        frozen = true;
                        Ok(
                            json!({"ok":true,"streamAlive":true,"frameId":10,"width":1920,"height":1080}),
                        )
                    }
                    "clear_frozen_frame" => {
                        frozen = false;
                        Ok(json!({"ok":true}))
                    }
                    "ocr_region" => {
                        let text = if !interrupted {
                            assert_eq!(req["compactDialog"], true);
                            assert_eq!(screen, base);
                            assert!(log.0.lock_or_recover().is_empty());
                            interrupted = true;
                            "行动力回复"
                        } else if screen == APRecovery && frozen {
                            "圣晶石 1,400个持有 消耗1个黄金果实 回复行动力100% 是否执行？取消 決定"
                        } else if screen == APRecovery {
                            assert!(
                                log.0.lock_or_recover().is_empty(),
                                "ordinary tap leaked on {race:?}"
                            );
                            "行动力回复"
                        } else {
                            assert_eq!(
                                checks, 2,
                                "{race:?}: resumed before both confirmation checks"
                            );
                            ""
                        };
                        Ok(
                            json!({"fragments":[{"text":text,"region":req["region"],"ocrConfidence":0.99}]}),
                        )
                    }
                    "read_region_luma" => Ok(json!({"ok":true,"meanLuma":110})),
                    "verify_confirmation" => {
                        assert_eq!(req["screen"], "APRecovery");
                        assert!(req["apSliderTemplate"].is_null());
                        checks += 1;
                        Ok(json!({"ok":true,"frameId":req["afterFrameId"].as_u64().unwrap()+1}))
                    }
                    "stop_stream" => Ok(json!({"ok":true})),
                    cmd => panic!("{race:?}: unexpected {cmd} on {screen:?}"),
                }
            });
            r.io = io::RunnerIo::Scripted(Box::new(cv));
            r.run_loop(&mut SupportSearchTrace::default()).unwrap();
            let mut expected = vec![Point::new(0.3, 0.4), AP_RECOVERY_CONFIRM_UPPER];
            assert!(!r.team_changed);
            if returns_to_continue {
                expected.push(BATTLE_RESULT_CONTINUE_REPEAT);
            }
            expected.push(Point::new(0.50, 0.35));
            assert_eq!(
                *taps.0.lock_or_recover(),
                expected
                    .into_iter()
                    .map(|p| p.to_physical(1920, 1080))
                    .collect::<Vec<_>>(),
                "{race:?}"
            );
            assert_eq!(
                r.completed_mission_runs,
                u32::from(base == BattleResultContinue)
            );
            assert_eq!(
                (r.ap_recovery_usage.gold, r.ap_recovery_usage.rainbow),
                (1, 0)
            );
            assert_eq!(r.touch.ap_rechecks, 0);
            assert_eq!(*r.state.lock_or_recover(), RunnerState::Running);
        }
    }

    fn replay(item: Option<ApRecoveryItem>, next: &[Screen]) {
        let repeat = !next.is_empty();
        let mut screens = vec![BattleResultContinue];
        let mut expected = vec![];
        if repeat {
            screens.push(BattleResultContinue); // item sync
            expected.push(BATTLE_RESULT_CONTINUE_REPEAT);
        }
        let refills = match item {
            Some(Gold) => 1,
            Some(Bronze | Copper) => 2,
            None => 0,
            _ => unreachable!(),
        };
        if let Some(apple) = item {
            if apple == Gold {
                screens.push(Battle); // #86: no actionable Attack button
            }
            for _ in 0..refills {
                screens.push(APRecovery);
                if apple != Gold {
                    screens.extend([APRecovery, APRecovery]); // swipe guard, still open
                }
                // The close wait consumes the first read. Copper also exercises
                // a pending receipt through an unclassified transition frame.
                if apple == Copper {
                    screens.extend([Unknown, Unknown]);
                } else {
                    screens.push(BattleResultContinue);
                }
                screens.extend([BattleResultContinue; 2]);
                expected.extend([Point::new(0.3, 0.4), ap_recovery_confirm_point(apple)]);
            }
        }
        screens.extend_from_slice(next);
        if next.contains(&SupportSelect) {
            expected.push(Point::new(0.50, 0.35));
        }
        if next.contains(&Battle) {
            expected.push(ATTACK_BUTTON);
        }
        if next.contains(&BattleResultExp) {
            expected.push(BATTLE_RESULT_EXP_NEXT);
        }
        expected.push(BATTLE_RESULT_CONTINUE_STOP);
        let (r, _) = run_script(item, repeat, screens, expected);
        assert_eq!(*r.state.lock_or_recover(), RunnerState::Finished);
        assert_eq!(r.battle_result_continue_waiting_since, None);
        assert_eq!(r.completed_mission_runs, if repeat { 2 } else { 1 });
        if let Some(apple) = item {
            assert_eq!(r.ap_recovery_usage.get(apple), refills);
        }
    }

    // Drive the production loop, including the CN resource firewall and the
    // separate reads made by item sync, AP close and opening HUD confirmation.
    fn run_script(
        item: Option<ApRecoveryItem>,
        repeat: bool,
        screens: Vec<Screen>,
        expected: Vec<Point>,
    ) -> (Runner, Vec<Instant>) {
        let project =
            crate::commands::projects::new_project("repeat".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.repeat_mission = repeat;
        config.max_mission_runs = (repeat && item != Some(Gold)).then_some(2);
        config.ap_recovery_items = item.into_iter().collect();
        config.noble_phantasm_detection_mode =
            crate::commands::settings::NoblePhantasmDetectionMode::Card;
        let run = BattleRunHandle::new(
            uuid::Uuid::nil(),
            RunnerState::Starting,
            config.max_mission_runs,
        );
        let mut r = Runner::cancel_on_detection(config, &run);
        let taps = Taps::default();
        r.touch = click_firewall::ClickFirewall::new(
            Box::new(taps.clone()),
            (1920, 1080),
            Server::Cn,
            &r.config,
        );
        let clock = r.clock.clone();
        let reads = Arc::new(Mutex::new(Vec::new()));
        let times = reads.clone();
        let progress = run.progress.clone();
        let stop = run.stop_after_current.clone();
        let mut screens = screens.into_iter();
        let mut screen = Unknown;
        let mut flash = item == Some(Gold);
        let mut frozen = false;
        let mut attempt = 0;
        let mut checked_items = false;
        let cv = SidecarClient::scripted_stream(move |req| match req["cmd"].as_str().unwrap() {
            "detect" if frozen => {
                let slider = item
                    .filter(|&i| i != Gold)
                    .map(|i| ap_recovery_template(i).template_key);
                Ok(json!({"screen":"APRecovery","apSliderTemplate":slider}))
            }
            "detect" => {
                screen = screens.next().expect("unexpected extra screen read");
                times.lock_or_recover().push(clock.now());
                if matches!(screen, APRecovery | SupportSelect | Battle) {
                    assert!(checked_items, "missing initial CN repeat check");
                }
                if screen == SupportSelect {
                    assert_eq!(progress.lock_or_recover().completed_runs, 1);
                    if item == Some(Gold) {
                        assert_eq!(attempt, 2, "one stale confirmation, then success");
                        stop.store(true, Ordering::Release);
                    }
                }
                Ok(json!({"screen":screen.to_string()}))
            }
            "read_quest_items" => {
                assert_eq!(req["repeat"], true);
                assert!(
                    !checked_items,
                    "rechecked items on the fading Continue dialog"
                );
                checked_items = true;
                Ok(json!({"frameId":1,
                    "teapot":{"state":"off","point":{"x":0.61,"y":0.65}},
                    "stormPod":{"state":"off","point":{"x":0.39,"y":0.65}}}))
            }
            "find_element_by_name" => {
                assert_eq!(req["element"], ATTACK_BUTTON_ELEMENT);
                let actionable = !flash;
                flash = false;
                Ok(json!({"found":actionable}))
            }
            "read_battle_scene" => Ok(json!({"scene":1,"total":1})),
            "find_element" if screen == APRecovery => Ok(json!({"found":true,"x":0.3,"y":0.4})),
            "freeze_stream_frame" => {
                frozen = true;
                attempt += 1;
                Ok(
                    json!({"ok":true,"streamAlive":true,"frameId":attempt*10,"width":1920,"height":1080}),
                )
            }
            "clear_frozen_frame" => {
                frozen = false;
                Ok(json!({"ok":true}))
            }
            "ocr_region" if screen == APRecovery => {
                let text = match (frozen, item) {
                    (false, _) => "行动力回复",
                    (_, Some(Gold)) => "消耗1个黄金果实，回复行动力，是否执行？决定",
                    (_, Some(Bronze)) => {
                        "青铜果实的消耗数：1个，是否执行消耗青铜果实来回复行动力？决定"
                    }
                    (_, Some(Copper)) => {
                        "赤铜果实的消耗数：1个，是否执行消耗赤铜果实来回复行动力？决定"
                    }
                    _ => unreachable!(),
                };
                Ok(json!({"fragments":[{"text":text,"region":req["region"],"ocrConfidence":0.99}]}))
            }
            "ocr_region" => Ok(json!({"fragments":[]})),
            "read_region_luma" => Ok(json!({"ok":true,"meanLuma":110})),
            "verify_confirmation" if item == Some(Gold) && attempt == 1 => {
                Ok(json!({"ok":false,"error":"stale confirmation","reason":"frame_unstable"}))
            }
            "verify_confirmation" => {
                Ok(json!({"ok":true,"frameId":req["afterFrameId"].as_u64().unwrap()+1}))
            }
            "stop_stream" => Ok(json!({"ok":true})),
            cmd => panic!("unexpected command {cmd} on {screen:?}"),
        });
        r.io = io::RunnerIo::Scripted(Box::new(cv));
        r.run_loop(&mut SupportSearchTrace::default()).unwrap();
        assert_eq!(
            *taps.0.lock_or_recover(),
            expected
                .into_iter()
                .map(|p| p.to_physical(1920, 1080))
                .collect::<Vec<_>>()
        );
        let times = reads.lock_or_recover().clone();
        (r, times)
    }

    fn assert_continue_timeout(r: &Runner, first_repeat: Instant) {
        assert!(
            matches!(&*r.state.lock_or_recover(), RunnerState::Error { message }
            if message.contains("等待结算页切换") && message.contains("核对当前游戏画面后重试"))
        );
        let elapsed = r.clock.elapsed(first_repeat);
        let timeout = Duration::from_secs(10);
        assert!(
            (timeout..timeout + ACTION_DELAY + ACTIVE_SCREEN_POLL_INTERVAL).contains(&elapsed),
            "Continue wait lasted {elapsed:?}"
        );
        assert_eq!(r.completed_mission_runs, 1);
        assert!(r.battle_result_continue_handled);
    }

    #[test]
    fn stale_recovery_list_does_not_restart_the_continue_timeout() {
        let mut screens = vec![BattleResultContinue; 2]; // result and CN item sync
        let first_repeat = screens.len();
        screens.extend([BattleResultContinue; 2]);
        // The list disappears at the firewall's live check before scrolling.
        screens.extend([APRecovery, BattleResultContinue]);
        screens.extend([BattleResultContinue; 64]); // finite so a missing timeout fails the test
        let (r, reads) = run_script(
            Some(Bronze),
            true,
            screens,
            vec![BATTLE_RESULT_CONTINUE_REPEAT],
        );
        assert_eq!(r.ap_recovery_usage.get(Bronze), 0);
        assert_continue_timeout(&r, reads[first_repeat]);
    }

    #[test]
    fn stalled_continue_after_refill_gets_a_fresh_timeout() {
        for apple in [Gold, Copper] {
            let mut screens = vec![BattleResultContinue; 2]; // result and CN item sync
            screens.extend([BattleResultContinue; 2]); // start waiting before AP opens
            screens.push(APRecovery);
            if apple == Copper {
                screens.extend([APRecovery, APRecovery, Unknown, Unknown]); // swipe and pending receipt
            } else {
                screens.push(BattleResultContinue); // confirmed close
            }
            let first_repeat = screens.len();
            screens.extend([BattleResultContinue; 64]);
            let expected = vec![
                BATTLE_RESULT_CONTINUE_REPEAT,
                Point::new(0.3, 0.4),
                ap_recovery_confirm_point(apple),
            ];
            let (r, reads) = run_script(Some(apple), true, screens, expected);
            assert_eq!(r.ap_recovery_usage.get(apple), 1);
            assert_continue_timeout(&r, reads[first_repeat]);
        }
    }

    #[test]
    fn fading_continue_frames_allow_support_and_the_next_settlement() {
        replay(
            None,
            &[
                BattleResultContinue,
                BattleResultContinue,
                SupportSelect,
                SupportSelect,
                BattleResultContinue,
            ],
        );
    }

    #[test]
    fn repeated_continue_after_apple_waits_for_support_then_settles_the_next_battle() {
        for apple in [Gold, Bronze, Copper] {
            replay(
                Some(apple),
                &[
                    SupportSelect,
                    SupportSelect,
                    Battle,
                    Battle,
                    BattleResultExp,
                    BattleResultContinue,
                    BattleResultContinue,
                ],
            );
        }
    }

    #[test]
    fn support_or_actionable_battle_independently_allows_a_new_continue() {
        replay(None, &[SupportSelect, SupportSelect, BattleResultContinue]);
        replay(None, &[Battle, Battle, BattleResultContinue]);
        replay(
            None,
            &[BattleResultExp, BattleResultContinue, BattleResultContinue],
        );
        replay(None, &[]); // repeat disabled
    }
}

#[cfg(test)]
mod interlude_settlement_budget_tests {
    use super::*;
    use crate::runner::interlude::InterludeSettlementStep;

    #[test]
    fn static_interlude_prompt_taps_preserve_unknown_screen_timeout_budget() {
        let start = Instant::now();
        let mut unknown_count = 5;
        let mut unknown_since = Some(start);
        for _ in 0..10 {
            assert!(apply_interlude_settlement_step(
                InterludeSettlementStep::PromptTapped,
                &mut unknown_count,
                &mut unknown_since,
            ));
            assert_eq!(unknown_count, 5);
            assert_eq!(unknown_since, Some(start));
        }
        assert!(!apply_interlude_settlement_step(
            InterludeSettlementStep::NotHandled,
            &mut unknown_count,
            &mut unknown_since,
        ));
        assert_eq!(unknown_since, Some(start));
        assert!(apply_interlude_settlement_step(
            InterludeSettlementStep::DialogueAdvanced,
            &mut unknown_count,
            &mut unknown_since,
        ));
        assert_eq!(unknown_count, 0);
        assert_eq!(unknown_since, None);
    }
}

#[cfg(test)]
mod continuous_hold_tests {
    use super::*;
    use serde_json::json;

    #[derive(Clone, Default)]
    struct Log {
        events: Arc<Mutex<Vec<&'static str>>>,
        fail_next_up: Arc<AtomicBool>,
        max_hold_ms: Arc<std::sync::atomic::AtomicU32>,
    }

    impl Log {
        fn push(&self, event: &'static str) {
            self.events.lock_or_recover().push(event);
        }
        fn events(&self) -> Vec<&'static str> {
            self.events.lock_or_recover().clone()
        }
    }

    impl TouchBackend for Log {
        fn name(&self) -> &'static str {
            "continuous test"
        }
        fn supports_continuous_hold(&self) -> bool {
            true
        }
        fn hold_start(&mut self, x: u32, y: u32, max_ms: u32) -> Result<(), String> {
            assert_eq!((x, y), SKIP_ANIMATION_BUTTON.to_physical(1920, 1080));
            self.max_hold_ms.store(max_ms, Ordering::Release);
            self.push("down");
            Ok(())
        }
        fn hold_end(&mut self) -> Result<(), String> {
            self.push("up");
            if self.fail_next_up.swap(false, Ordering::AcqRel) {
                return Err("test UP failed".into());
            }
            Ok(())
        }
        fn tap(&mut self, _: u32, _: u32) -> Result<(), String> {
            self.push("tap");
            Ok(())
        }
        fn swipe(&mut self, _: (u32, u32), _: (u32, u32), _: u32) -> Result<(), String> {
            unreachable!()
        }
        fn swipe_with_settle(
            &mut self,
            _: (u32, u32),
            _: (u32, u32),
            _: u32,
            _: u32,
        ) -> Result<(), String> {
            panic!("continuous contact must not use 420ms bursts")
        }
    }

    fn simulation(probes: Vec<&'static str>, dialogs: Vec<&'static str>) -> (Runner, Log) {
        let project =
            crate::commands::projects::new_project("hold".into(), false, Default::default());
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let cancel = run.cancel.clone();
        let log = Log::default();
        let checks = log.clone();
        let mut probes = probes.into_iter();
        let mut dialogs = dialogs.into_iter();
        let mut spell_open = true;
        let mut late_target = false;
        let cv = SidecarClient::scripted(move |req| match req["cmd"].as_str().unwrap() {
            "ocr_region" if req["compactDialog"] == true => {
                checks.push("ocr");
                let text = dialogs.next().unwrap_or("");
                Ok(json!({"fragments":[{"text":text,"region":req["region"],"ocrConfidence":1.0}]}))
            }
            "ocr_region" => Ok(json!({"fragments":[]})),
            "find_element_by_name" => {
                let found = match req["element"].as_str().unwrap() {
                    COMMAND_SPELL_CLOSE_BUTTON_ELEMENT => std::mem::take(&mut spell_open),
                    SKILL_TARGET_CLOSE_BUTTON_ELEMENT => std::mem::take(&mut late_target),
                    ATTACK_BUTTON_ELEMENT | ORDER_CHANGE_CLOSE_BUTTON_ELEMENT => false,
                    other => panic!("unexpected element {other}"),
                };
                Ok(json!({"found":found,"x":0.5,"y":0.7}))
            }
            "probe_battle_ready" => {
                let step = probes.next().unwrap_or("hidden");
                match step {
                    "cancel" => cancel.store(true, Ordering::Release),
                    "miss" => return Ok(json!({"error":"transient CV failure"})),
                    "fatal" => {
                        return Ok(json!({"errorCode":"template_load_failed",
                        "error":"bad template","templateKey":"attack","templatePath":"attack.png"}))
                    }
                    "late-target" => late_target = true,
                    _ => {}
                }
                Ok(
                    json!({"ok":true,"attackFound":matches!(step, "ready" | "partial"),
                    "menuFound":step == "ready"}),
                )
            }
            "read_skill_icon_edges" => Ok(json!({"ok":true,"edges":[1.0, 1.0]})),
            cmd => panic!("unexpected hold request {cmd}"),
        });
        let mut r = Runner::offline(
            RunConfig::from_project(&project),
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(cv),
            Box::new(log.clone()),
        );
        r.touch.observe(Screen::Battle);
        (r, log)
    }

    #[test]
    fn confirmed_skill_inherits_one_guarded_hold_until_both_controls_return() {
        let (mut r, log) = simulation(vec!["hidden", "partial", "hidden", "ready"], vec![]);
        let start = r.clock.now();
        assert!(r.skip_after_confirmed_skill());
        assert!(r.touch.is_holding());
        assert_eq!(
            r.wait_for_skill_animation_finish("Battle", SKILL_WAIT_TIMEOUT)
                .unwrap(),
            SkillWait::Ready
        );
        assert_eq!(r.clock.elapsed(start), Duration::from_millis(180));
        assert_eq!(log.events(), ["ocr", "down", "up"]);
        assert_eq!(log.max_hold_ms.load(Ordering::Acquire), 3500);
        assert!(!r.touch.is_holding());
    }

    #[test]
    fn raid_opening_is_held_until_ready_and_let_go_for_a_fresh_look() {
        let (mut r, log) = simulation(vec!["hidden", "partial", "ready"], vec![]);
        let start = r.clock.now();
        r.speed_up_raid_opening().unwrap();
        assert_eq!(log.events(), ["ocr", "down", "up"]);
        assert_eq!(r.clock.elapsed(start), Duration::from_millis(120));
        // The backend releases it by then even while a slow read blocks us.
        assert_eq!(log.max_hold_ms.load(Ordering::Acquire), 1500);

        // A long opening is held in pieces, so the page is looked at in between.
        let (mut r, log) = simulation(vec!["hidden"; 60], vec![]);
        let start = r.clock.now();
        r.speed_up_raid_opening().unwrap();
        assert_eq!(log.events(), ["ocr", "down", "up"]);
        assert_eq!(r.clock.elapsed(start), Duration::from_millis(1500));

        for step in ["cancel", "miss", "fatal"] {
            let (mut r, log) = simulation(vec![step, "hidden"], vec![]);
            assert_eq!(r.speed_up_raid_opening().is_err(), step == "fatal");
            assert_eq!(log.events(), ["ocr", "down", "up"], "{step}");
        }
        for danger in ["消耗圣晶石续关", "战败"] {
            let (mut r, log) = simulation(vec!["hidden"], vec![danger]);
            r.speed_up_raid_opening().unwrap();
            assert_eq!(log.events(), ["ocr"], "{danger}");
            assert_eq!(*r.state.lock_or_recover(), RunnerState::Running);
        }
    }

    #[test]
    fn long_skill_rechecks_hud_and_firewall_before_renewal() {
        for danger in ["", "消耗圣晶石续关"] {
            let mut probes = vec!["hidden"; 44];
            probes.push("ready");
            let (mut r, log) = simulation(probes, vec!["", danger]);
            let start = r.clock.now();
            let _ = r
                .wait_for_skill_animation_finish("Battle", SKILL_WAIT_TIMEOUT)
                .unwrap();
            if danger.is_empty() {
                assert_eq!(log.events(), ["ocr", "down", "up", "ocr", "down", "up"]);
                assert_eq!(r.clock.elapsed(start), Duration::from_millis(2560));
            } else {
                assert_eq!(log.events(), ["ocr", "down", "up", "ocr"]);
                assert_eq!(r.clock.elapsed(start), Duration::from_millis(2500));
                assert!(matches!(
                    *r.state.lock_or_recover(),
                    RunnerState::Error { .. }
                ));
            }
        }
    }

    #[test]
    fn skill_hold_releases_on_cancel_timeout_and_cv_errors() {
        for step in ["cancel", "hidden", "miss", "fatal"] {
            let (mut r, log) = simulation(vec![step, "hidden", "ready"], vec![]);
            assert!(r.skip_after_confirmed_skill());
            let timeout = if step == "hidden" {
                Duration::ZERO
            } else {
                SKILL_WAIT_TIMEOUT
            };
            let outcome = r.wait_for_skill_animation_finish("Battle", timeout);
            match step {
                "cancel" => assert_eq!(outcome.unwrap(), SkillWait::Cancelled),
                "hidden" => assert_eq!(outcome.unwrap(), SkillWait::TimedOut),
                "miss" => assert_eq!(outcome.unwrap(), SkillWait::Ready),
                _ => assert!(outcome.is_err()),
            }
            let mut expected = vec!["ocr", "down", "up"];
            if step == "miss" {
                expected.extend(["ocr", "down", "up"]);
            }
            assert_eq!(log.events(), expected, "{step}");
            assert!(!r.touch.is_holding());
        }
    }

    #[test]
    fn skill_and_story_waits_preserve_cv_errors_and_report_failed_release() {
        use crate::{automation_error::AutomationError, screen::CvError};
        for story in [false, true] {
            for step in ["ready", "fatal"] {
                let (mut r, log) = simulation(vec!["hidden", step], vec![]);
                log.fail_next_up.store(true, Ordering::Release);
                let err = if story {
                    r.config.story_clear = true;
                    r.auto_cast_story_support_only_skills().unwrap_err()
                } else {
                    r.wait_for_skill_animation_finish("Battle", SKILL_WAIT_TIMEOUT)
                        .unwrap_err()
                };
                if step == "fatal" {
                    assert!(matches!(
                        err,
                        AutomationError::Cv(CvError::TemplateLoad { .. })
                    ));
                } else {
                    assert_eq!(err.to_string(), "test UP failed");
                }
                assert!(r.touch.is_holding());
                drop(r);
                assert!(log.events().ends_with(&["down", "up", "up"]));
            }
        }
    }

    #[test]
    fn skill_hold_firewall_veto_next_gesture_and_drop_are_safe() {
        for text in ["行动力回复", "使用令咒", "消耗圣晶石续关", "战败"] {
            let (mut r, log) = simulation(vec![], vec![text]);
            assert!(!r.skip_after_confirmed_skill(), "{text}");
            assert_eq!(log.events(), ["ocr"]);
        }
        let (mut r, log) = simulation(vec![], vec![]);
        assert!(r.skip_after_confirmed_skill());
        assert!(r.tap_at("Battle", ATTACK_BUTTON));
        assert!(r.skip_after_confirmed_skill());
        r.cancel.store(true, Ordering::Release);
        drop(r);
        assert_eq!(
            log.events(),
            ["ocr", "down", "ocr", "up", "tap", "ocr", "down", "up"]
        );
    }

    #[test]
    fn command_spell_holds_after_the_target_dialog_closes() {
        let (mut r, log) = simulation(vec!["hidden", "ready"], vec![]);
        let turn = serde_json::from_value(json!({"id":"test","preparationActions":[
            {"id":"spell","type":"commandSpell","spell":"restore","target":"servant_1"}
        ]}))
        .unwrap();
        assert!(r.execute_turn_skills(&turn).unwrap());
        assert_eq!(
            log.events(),
            ["tap", "tap", "tap", "tap", "ocr", "down", "up"]
        );
    }

    #[test]
    fn story_servant_and_master_holds_release_before_late_target_and_completion() {
        let mut probes = vec!["hidden", "late-target", "ready"];
        for _ in 0..10 {
            probes.extend(["hidden", "ready"]);
        }
        let (mut r, log) = simulation(probes, vec![]);
        r.config.story_clear = true;
        r.auto_cast_story_support_only_skills().unwrap();
        let events = log.events();
        assert_eq!(
            &events[..7],
            ["ocr", "tap", "ocr", "down", "up", "ocr", "tap"]
        );
        assert_eq!(events.iter().filter(|&&e| e == "down").count(), 11);
        assert_eq!(events.iter().filter(|&&e| e == "up").count(), 11);
        assert_eq!(events.last(), Some(&"up"));
    }
}
