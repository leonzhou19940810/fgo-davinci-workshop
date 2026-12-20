//! Main battle automation loop and high-level screen routing.
//!
//! This module keeps the polling loop and Battle screen transition logic together.
//! Domain-specific actions are delegated to support, prebattle, battle result, AP,
//! party, and attack modules so screen routing remains the only responsibility here.

use super::*;
use crate::sync_util::MutexExt;

mod battle;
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
        let result = self.run_loop(&mut support_trace);
        self.finish_run(result, &mut support_trace, emit);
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
                    let (screen, message) = completion.unwrap_or(("", "自动化已完成"));
                    emit(self, screen, message);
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
                return Err("未能再次核对主线 AP 回复弹窗，已暂停".into());
            }
            self.handle_ap_recovery()?;
            return Ok(None);
        }

        let mut unknown_count: u32 = 0;
        let mut unknown_since = None;
        let mut support_dismissals = 0;
        let mut network_retry = battle::NetworkRetry::default();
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

            let effective_post_result = screens.previous(last_detected_screen);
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
            self.resolve_pending_ap_recovery(screen);

            // Own the entire Unknown interval, including the wait after a single
            // submission. No popup, animation or network fallback may tap the map.
            match self.poll_raid_return(&mut raid_return, screen)? {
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
                if !self.handle_battle_load_screen(screen, &mut network_retry)? {
                    observe_unknown(&mut unknown_count, &mut unknown_since, self.clock.now());
                } else if matches!(*self.state.lock_or_recover(), RunnerState::Error { .. }) {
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
                self.battle.resume_after_team_verification(self.clock.now());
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
                        self.battle.resume_after_team_verification(self.clock.now());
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
            {
                self.fail_action(
                    "BattleMaintenance",
                    "核对候补轮换",
                    "本轮未经过队伍确认，已暂停；请从原关重新进入队伍确认后继续".into(),
                );
                return Ok(None);
            }

            if self.handle_battle_load_screen(screen, &mut network_retry)? {
                if matches!(*self.state.lock_or_recover(), RunnerState::Error { .. }) {
                    return Ok(None);
                }
                unknown_count = 0;
                unknown_since = None;
                battle_step!(
                    self,
                    "battle.poll_wait",
                    support_trace.wait_for_poll(self.clock.as_ref(), POLL_INTERVAL)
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
            if screen != Screen::BattleResultContinue
                && (screen != Screen::Unknown || self.rank_up_quest_active())
            {
                self.battle_result_continue_handled = false;
            }
            if screen != Screen::BattleResultLoot {
                self.battle_result_loot_handled = false;
            }
            self.friend_request.observe_screen(screen);
            if screen != Screen::BattleResultBond {
                self.battle_result_bond_handled = false;
            }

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
                    self.handle_battle()?;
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
                                self.battle.attack_submission_started_at(),
                                self.clock.now(),
                                ATTACK_SUBMISSION_STUCK_TIMEOUT,
                            ) {
                                AttackSubmissionWaitGate::TimedOut => {
                                    self.recover_stuck_attack_selection()?;
                                }
                                AttackSubmissionWaitGate::Waiting
                                | AttackSubmissionWaitGate::NotWaiting => {
                                    self.emit("Attack", "已提交本轮选卡，等待攻击动画");
                                }
                            }
                        } else {
                            self.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
                            self.handle_attack()?;
                        }
                    }
                },
                Screen::BattleResultBond => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.transition_battle_flow(BattleFlowEvent::BattleResultObserved);
                    self.handle_battle_result_bond()?;
                }
                Screen::BattleResultExp => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.transition_battle_flow(BattleFlowEvent::BattleResultObserved);
                    self.handle_battle_result_exp()?;
                }
                Screen::BattleResultLoot => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.transition_battle_flow(BattleFlowEvent::BattleResultObserved);
                    self.handle_battle_result_loot()?;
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
                    let budget = unknown_screen_budget(
                        self.config.unknown_screen_timeout_count,
                        is_battle_result_screen(effective_post_result),
                        self.config.chapter_clear,
                    );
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
                            stopped.push_str("。若当前在终端主页，单本连刷需先进入助战页或编队界面。自动寻路请使用「推图」或选定戴冠关卡。");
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
                        RankUpCompletionStep::HandledFallback => {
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

            let poll_delay =
                if screen != Screen::Unknown || is_battle_result_screen(last_detected_screen) {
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
