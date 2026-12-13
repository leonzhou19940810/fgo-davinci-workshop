//! Main battle automation loop and high-level screen routing.
//!
//! This module keeps the polling loop and Battle screen transition logic together.
//! Domain-specific actions are delegated to support, prebattle, battle result, AP,
//! party, and attack modules so screen routing remains the only responsibility here.

use crate::sync_util::MutexExt;
use super::*;

/// Minimum fast-poll budget (~65s at 160ms+CV per poll) after battle result
/// screens so slow 3D chapter-map reloads (e.g. OC4 / LB7) do not time out at
/// ~27s when `ACTIVE_SCREEN_POLL_INTERVAL` is active.
pub(super) const POST_RESULT_UNKNOWN_MIN_TIMEOUT_POLLS: u32 = 240;

pub(super) fn unknown_screen_timeout_for_context(
    base_timeout: u32,
    after_battle_result: bool,
    chapter_clear: bool,
) -> u32 {
    if after_battle_result && chapter_clear {
        base_timeout.max(POST_RESULT_UNKNOWN_MIN_TIMEOUT_POLLS)
    } else {
        base_timeout
    }
}

pub(super) fn unknown_screen_wait_message(
    server: Server,
    unknown_count: u32,
    timeout: u32,
) -> String {
    let server_label = server.label();
    format!("等待识别画面[{server_label}]... ({unknown_count}/{timeout})")
}

pub(super) fn support_search_screen_exited(previous: Screen, current: Screen) -> bool {
    previous == Screen::SupportSelect
        && current != Screen::SupportSelect
        && current != Screen::Unknown
}

pub(super) fn support_select_entry_wait(previous: Screen, current: Screen) -> Option<Duration> {
    (current == Screen::SupportSelect && previous != Screen::SupportSelect)
        .then_some(Duration::from_secs(2))
}

pub(super) fn needs_opening_confirmation(
    battle: &BattleState,
    scene: Option<u32>,
    attack_returned_after_submit: bool,
) -> bool {
    !attack_returned_after_submit
        && battle.executed_turn_key.is_none()
        && battle.executed_scene_index.is_none()
        && battle.current_scene_index == 0
        && battle.current_turn_index == 0
        && scene.is_none_or(|wave| wave == 1)
}

impl Runner {
    // -- main loop -----------------------------------------------------------

    pub fn run(mut self) {
        let mut support_trace = SupportSearchTrace::default();
        let result = self.run_loop(&mut support_trace);
        // Every normal/error/cancel return from run_loop preserves this segment's
        // remaining battles and already-used AP recovery allowance.
        let checkpoint = self.maintenance_checkpoint();
        let result = result.and(checkpoint);
        let result = if self.is_cancelled() {
            self.transition_lifecycle(RunnerLifecycleEvent::StopRequested);
            Ok(())
        } else {
            result
        };
        if support_trace.is_active() {
            let failed =
                result.is_err() || matches!(*self.state.lock_or_recover(), RunnerState::Error { .. });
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
            self.emit("CV", &message.to_string());
            self.save_recognition_failure(&message.to_string());
        }
    }

    fn run_loop(&mut self, support_trace: &mut SupportSearchTrace) -> AutomationResult<()> {
        if self.interlude.is_some() || self.config.story_clear {
            self.sidecar().use_interlude_detection();
        } else {
            self.sidecar().use_battle_detection();
        }
        let timeout = self.config.unknown_screen_timeout_count;
        if let Err(error) = self.sidecar().configure_recognition_diagnostics(timeout) {
            self.emit_debug("CV", &error);
        }
        self.transition_lifecycle(RunnerLifecycleEvent::WorkerStarted);
        if let Some(recorder) = &self.run_recorder {
            recorder.mark_running();
        }
        self.emit_run_progress();
        self.emit("", "自动化已启动");

        let mut unknown_count: u32 = 0;
        let mut last_detected_screen = Screen::Unknown;
        let mut post_result_latch: Option<Screen> = None;
        let mut saw_battle_in_story_clear = false;

        loop {
            self.checkpoint_run_statistics_if_due();
            if self.is_cancelled() {
                self.transition_lifecycle(RunnerLifecycleEvent::StopRequested);
                self.emit("", "自动化已停止");
                return Ok(());
            }

            let detection = if support_trace.is_active() {
                support_trace.in_scope(|| {
                    support_phase!("support.detect_screen", self.detect_run_screen())
                })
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
                return Ok(());
            }
            let screen = match detection.recoverable()? {
                Ok(s) => s,
                Err(e) => {
                    self.transition_lifecycle(RunnerLifecycleEvent::Failed {
                        message: e.to_string(),
                    });
                    self.emit("", &format!("画面识别失败: {e}"));
                    self.save_recognition_failure(&e.to_string());
                    return Ok(());
                }
            };

            if !self.maintenance_accept_resume_screen(screen) { return Ok(()); }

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
                if !(screen == Screen::TeamConfirm && self.should_defer_support_ocr_release()) {
                    self.release_support_ocr()?;
                }
                self.support_selected = false;
                self.support_selected_at = None;
                self.support_scroll_count = 0;
                self.support_refresh_count = 0;
                self.support_class_search = SupportClassSearchProgress::default();
                self.support_level_progress = SupportLevelPanelProgress::default();
            }

            self.resolve_pending_ap_recovery(screen);

            if self.handle_interlude_screen(screen)? {
                let finished = matches!(*self.state.lock_or_recover(), RunnerState::Finished);
                if finished {
                    self.emit("", "自动化已完成");
                    return Ok(());
                }
                if self.is_cancelled() || matches!(*self.state.lock_or_recover(), RunnerState::Error { .. }) {
                    return Ok(());
                }
                unknown_count = 0;
                last_detected_screen = screen;
                battle_step!(
                    self,
                    "battle.poll_wait",
                    support_trace.wait_for_poll(POLL_INTERVAL)
                );
                continue;
            }

            let effective_post_result = post_result_latch.unwrap_or(last_detected_screen);

            if story_clear_post_battle_handoff(
                self.config.story_clear,
                self.server,
                effective_post_result,
                screen,
                self.completed_mission_runs,
            ) {
                self.finish_story_clear_post_battle_handoff(
                    "本场剧情战斗已结算，交回主线物语流程处理后续剧情与奖励",
                );
                return Ok(());
            }

            // Scripted / zero-drop story fights can skip BattleResult screens and
            // land directly on InterludeCompletion once battle has taken place.
            if self.config.story_clear
                && self.server == Server::Cn
                && saw_battle_in_story_clear
                && self.completed_mission_runs == 0
                && screen == Screen::InterludeCompletion
            {
                self.finish_story_clear_post_battle_handoff(
                    "本场剧情战斗已进入通关奖励页，交回主线物语流程处理",
                );
                return Ok(());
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
                    return Ok(());
                }
                self.battle.resume_after_team_verification(Instant::now());
                unknown_count = 0;
                battle_step!(
                    self,
                    "battle.poll_wait",
                    support_trace.wait_for_poll(POLL_INTERVAL)
                );
                continue;
            }
            if matches!(screen, Screen::Battle | Screen::Attack) {
                self.battle.story_in_run_steps = 0;
                self.battle.story_in_run_skip_stalls = 0;
            }

            if chapter_clear_reward_probe(
                self.config.chapter_clear && !self.config.story_clear,
                self.server,
                effective_post_result,
                screen,
                self.completed_mission_runs,
            ) && self.handle_chapter_clear_reward()?
            {
                self.emit("", "本场首通奖励已确认，返回核对关卡进度");
                return Ok(());
            }

            if chapter_clear_returned_to_map_probe(
                self.config.chapter_clear,
                self.server,
                effective_post_result,
                screen,
                self.completed_mission_runs,
            ) && self.probe_chapter_clear_map_return()?
            {
                return Ok(());
            }

            if story_clear_returned_to_list_probe(
                self.config.story_clear,
                self.server,
                effective_post_result,
                screen,
                self.completed_mission_runs,
            ) && self.probe_story_clear_list_return()?
            {
                return Ok(());
            }

            if !self.observe_rank_up_quest_screen(screen) {
                return Ok(());
            }

            if matches!(screen, Screen::Battle | Screen::Attack)
                && self.config.maintenance_id.is_some()
                && self.config.bond_rotation.as_ref().is_some_and(|s| s.enabled)
                && !self.maintenance_team_checked
            {
                self.fail_action("BattleMaintenance", "核对候补轮换", "本轮未经过队伍确认，已暂停；请从原关重新进入队伍确认后继续".into());
                return Ok(());
            }

            if self.handle_battle_load_screen(screen)? {
                if matches!(*self.state.lock_or_recover(), RunnerState::Error { .. }) {
                    return Ok(());
                }
                battle_step!(
                    self,
                    "battle.poll_wait",
                    support_trace.wait_for_poll(POLL_INTERVAL)
                );
                continue;
            }

            // Battle needs an attack-button probe first; other observations
            // either keep animation skips running (Unknown) or stop them.
            if screen != Screen::Battle {
                self.battle.battle_not_actionable_polls = 0;
            }
            if screen != Screen::Battle && !self.skip_attack_animation_if_due(screen, false)? {
                return Ok(());
            }

            if screen != Screen::BattleResultContinue {
                self.battle_result_continue_handled = false;
            }
            if screen != Screen::BattleResultLoot {
                self.battle_result_loot_handled = false;
            }
            self.friend_request.observe_screen(screen);
            if screen != Screen::BattleResultBond {
                self.battle_result_bond_handled = false;
            }

            post_result_latch = update_post_result_latch(post_result_latch, screen);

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
                            support_phase!("support.entry_wait", thread::sleep(wait));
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
                Screen::Attack => {
                    unknown_count = 0;
                    saw_battle_in_story_clear = true;
                    last_detected_screen = screen;
                    #[cfg(dev)]
                    self.battle_trace
                        .begin(self.completed_mission_runs.saturating_add(1), "resumed");
                    if self.battle.awaiting_attack_resolution() {
                        match attack_submission_wait_gate(
                            self.battle.attack_submission_started_at(),
                            Instant::now(),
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
                Screen::BattleResultBond => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.handle_battle_result_bond()?;
                }
                Screen::BattleResultExp => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.handle_battle_result_exp()?;
                }
                Screen::BattleResultLoot => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.handle_battle_result_loot()?;
                }
                Screen::BattleResultFriendRequest => {
                    unknown_count = 0;
                    last_detected_screen = screen;
                    self.handle_battle_result_friend_request()?;
                }
                Screen::BattleResultContinue => {
                    unknown_count = 0;
                    last_detected_screen = screen;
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
                    unknown_count += 1;
                    if (self.config.chapter_clear || self.config.story_clear)
                        && self.server == Server::Cn
                        && screen == Screen::Unknown
                        && matches!(last_detected_screen, Screen::Battle | Screen::Attack)
                        && unknown_count >= 2
                        && unknown_count % 6 == 2
                        && self.check_chapter_clear_defeat_guard()?
                    {
                        return Ok(());
                    }
                    if self.config.story_clear
                        && self.server == Server::Cn
                        && screen == Screen::Unknown
                        && unknown_count >= 2
                        && unknown_count % 3 == 2
                        && self.try_dismiss_story_info_modal(None)?
                    {
                        if matches!(*self.state.lock_or_recover(), RunnerState::Error { .. }) {
                            return Ok(());
                        }
                        unknown_count = 0;
                        battle_step!(
                            self,
                            "battle.poll_wait",
                            support_trace.wait_for_poll(POLL_INTERVAL)
                        );
                        continue;
                    }
                    if self.config.story_clear
                        && self.server == Server::Cn
                        && (saw_battle_in_story_clear
                            || is_battle_result_screen(effective_post_result))
                        && self.completed_mission_runs == 0
                        && screen == Screen::Unknown
                        && self.probe_story_clear_post_battle_completion(
                            is_battle_result_screen(effective_post_result),
                            unknown_count,
                        )?
                    {
                        return Ok(());
                    }
                    if self.config.story_clear
                        && self.server == Server::Cn
                        && saw_battle_in_story_clear
                        && self.completed_mission_runs == 0
                        && screen == Screen::Unknown
                        && unknown_count >= 2
                        && self.probe_story_clear_list_return()?
                    {
                        return Ok(());
                    }
                    let timeout = unknown_screen_timeout_for_context(
                        self.config.unknown_screen_timeout_count,
                        is_battle_result_screen(effective_post_result),
                        self.config.chapter_clear,
                    );
                    if unknown_count >= timeout {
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
                        self.transition_lifecycle(RunnerLifecycleEvent::Failed {
                            message: message.clone(),
                        });
                        self.emit(
                            if self.rank_up_quest_transition_message().is_some() {
                                "RankUpQuest"
                            } else {
                                "Unknown"
                            },
                            &format!("{message}，已停止"),
                        );
                        self.save_recognition_failure(&message);
                        return Ok(());
                    }
                    if let Some(message) = self.rank_up_quest_transition_message() {
                        self.emit(
                            "RankUpQuest",
                            &format!("{message} ({unknown_count}/{timeout})"),
                        );
                        if is_battle_result_screen(last_detected_screen) {
                            self.emit_debug(
                                "RankUpQuest",
                                "返回任务列表时可能被结算弹窗遮挡，尝试点击跳过区域",
                            );
                            if self.tap_at("RankUpQuest", BATTLE_RESULT_POPUP_SKIP) {
                                thread::sleep(ACTION_DELAY);
                            }
                        }
                        battle_step!(
                            self,
                            "battle.poll_wait",
                            support_trace.wait_for_poll(POLL_INTERVAL)
                        );
                        continue;
                    }
                    if self.try_continue_interlude_settlement()? {
                        thread::sleep(ACTION_DELAY);
                        continue;
                    }
                    self.emit(
                        "Unknown",
                        &unknown_screen_wait_message(self.server, unknown_count, timeout),
                    );
                    if self.interlude.is_none() && !self.config.chapter_clear && is_battle_result_screen(last_detected_screen) {
                        self.emit_debug("Unknown", "结算页可能被弹窗遮挡，尝试点击跳过区域");
                        if self.tap_at("Unknown", BATTLE_RESULT_POPUP_SKIP) {
                            thread::sleep(ACTION_DELAY);
                        }
                    }
                }
            }

            if self.is_cancelled() || matches!(*self.state.lock_or_recover(), RunnerState::Error { .. }) {
                return Ok(());
            }

            if matches!(*self.state.lock_or_recover(), RunnerState::Finished) {
                self.emit("", "自动化已完成");
                return Ok(());
            }

            let poll_delay = if screen != Screen::Unknown
                || is_battle_result_screen(last_detected_screen)
            {
                ACTIVE_SCREEN_POLL_INTERVAL
            } else {
                POLL_INTERVAL
            };
            battle_step!(
                self,
                "battle.poll_wait",
                support_trace.wait_for_poll(poll_delay)
            );
        }
    }

    pub(crate) fn is_story_clear_overtime_turn(&self) -> bool {
        self.config.story_clear
            && !self.advanced_mode
            && !self.config.story_support_only
            && matches!(
                normal_turn_for_current_state(
                    &self.scenes,
                    self.battle.current_scene_index,
                    self.battle.current_turn_index,
                ),
                None | Some((_, true))
            )
    }

    pub(crate) fn enable_story_support_only_mode(&mut self) {
        self.config.story_support_only = true;
        self.config.noble_phantasm_detection_mode =
            crate::commands::settings::NoblePhantasmDetectionMode::Card;
        self.config.prefer_higher_critical_chance = false;
        self.advanced_mode = false;
        self.scenes = super::story_support_only_scenes();
    }

    pub(crate) fn try_dismiss_story_info_modal(
        &mut self,
        image_path: Option<&Path>,
    ) -> AutomationResult<bool> {
        let title = match self
            .sidecar()
            .ocr_region(image_path, STORY_INFO_MODAL_TITLE_AREA)
            .recoverable()?
        {
            Ok(res) => res.fragments,
            Err(_) => Vec::new(),
        };
        if !title.is_empty() {
            if let Ok(Ok(btn_res)) = self
                .sidecar()
                .ocr_region(image_path, STORY_INFO_MODAL_BUTTON_AREA)
                .recoverable()
            {
                if let Some(point) = story_info_modal_close_button(&title, &btn_res.fragments) {
                    if self.story_info_modal_dismissals >= 4 {
                        self.release_support_ocr()?;
                        self.fail_action(
                            "TeamConfirm",
                            "编成限制",
                            "编成限制弹窗重复出现（编队未满足关卡限制），请调整队伍后重试".into(),
                        );
                        return Ok(true);
                    }
                    self.story_info_modal_dismissals += 1;
                    self.emit(
                        "StoryClear",
                        "检测到剧情关编成限制/提示弹窗，自动点击「关闭」继续",
                    );
                    if !self.tap_at("StoryClear", point) {
                        return Ok(true);
                    }
                    self.release_support_ocr()?;
                    thread::sleep(ACTION_DELAY);
                    return Ok(true);
                }
            }
            if self.story_auto_formation_steps < 4
                && title
                    .iter()
                    .any(|f| f.text.contains("自动编") || f.text.contains("不使用通常编队"))
            {
                if let Ok(Ok(auto_res)) = self
                    .sidecar()
                    .ocr_region(image_path, STORY_AUTO_FORMATION_BUTTON_AREA)
                    .recoverable()
                {
                    if let Some(point) =
                        story_auto_formation_confirm_button(&title, &auto_res.fragments)
                    {
                        self.story_auto_formation_steps += 1;
                        self.enable_story_support_only_mode();
                        self.emit(
                            "StoryClear",
                            "检测到特殊关卡「自动编成执行确认」，自动编队并切换通用宝具优先打法",
                        );
                        if !self.tap_at("StoryClear", point) {
                            return Ok(true);
                        }
                        self.release_support_ocr()?;
                        thread::sleep(Duration::from_millis(900));
                        return Ok(true);
                    }
                }
            }
        }

        if self.story_auto_formation_steps < 4 {
            if let Ok(Ok(hdr_res)) = self
                .sidecar()
                .ocr_region(image_path, STORY_AUTO_FORMATION_HEADER_AREA)
                .recoverable()
            {
                if hdr_res
                    .fragments
                    .iter()
                    .any(|f| f.text.contains("编成限制") || f.text.contains("编成条件"))
                {
                    if let Ok(Ok(apply_res)) = self
                        .sidecar()
                        .ocr_region(image_path, STORY_AUTO_FORMATION_APPLY_AREA)
                        .recoverable()
                    {
                        if let Some(point) = story_auto_formation_apply_button(
                            &hdr_res.fragments,
                            &apply_res.fragments,
                        ) {
                            self.story_auto_formation_steps += 1;
                            self.enable_story_support_only_mode();
                            self.emit(
                                "StoryClear",
                                "检测到特殊编成「队伍编制」预览，自动点击「决定」确认出击编队",
                            );
                            if !self.tap_at("StoryClear", point) {
                                return Ok(true);
                            }
                            self.release_support_ocr()?;
                            thread::sleep(Duration::from_millis(900));
                            return Ok(true);
                        }
                    }
                }
            }
        }
        Ok(false)
    }

    fn auto_cast_story_support_only_skills(&mut self) -> AutomationResult<()> {
        self.emit("Battle", "固定剧情编队：自动施放可用从者技能");
        for slot in 1..=3usize {
            let servant_key = format!("servant_{slot}");
            for skill_idx in 1..=3usize {
                if self.is_cancelled() {
                    return Ok(());
                }
                let skill_key = format!("skill_{skill_idx}");
                let Some(pos) = skill_position(Some(&servant_key), Some(&skill_key)) else {
                    continue;
                };
                if !self.tap_at("Battle", pos) {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(380));
                if self.is_cancelled() {
                    return Ok(());
                }
                // If an ally-target modal opened, target self first then fallback slots,
                // or dismiss cleanly if no valid target accepts the tap.
                if let Ok(close_btn) = self.sidecar().find_element_by_name(
                    None,
                    BATTLE_SCREEN,
                    SKILL_TARGET_CLOSE_BUTTON_ELEMENT,
                ) {
                    if close_btn.found {
                        let preferred = [slot - 1, 0, 1, 2];
                        let mut resolved = false;
                        for idx in preferred {
                            if !self.tap_at("Battle", SKILL_TARGETS[idx]) {
                                return Ok(());
                            }
                            thread::sleep(Duration::from_millis(380));
                            let still_open = self
                                .sidecar()
                                .find_element_by_name(
                                    None,
                                    BATTLE_SCREEN,
                                    SKILL_TARGET_CLOSE_BUTTON_ELEMENT,
                                )
                                .is_ok_and(|m| m.found);
                            if !still_open {
                                resolved = true;
                                break;
                            }
                        }
                        if !resolved {
                            let _ = self.tap_at("Battle", Point::new(close_btn.x, close_btn.y));
                            thread::sleep(Duration::from_millis(350));
                        }
                    }
                }
                // Wait briefly for skill animation to finish and Attack button to return.
                let wait_start = Instant::now();
                let mut last_skip = Instant::now();
                while wait_start.elapsed() < Duration::from_secs(6) {
                    if self.is_cancelled() {
                        return Ok(());
                    }
                    let attack_back = self
                        .sidecar()
                        .find_element_by_name(None, BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)
                        .is_ok_and(|m| m.found);
                    if attack_back {
                        break;
                    }
                    if let Ok(close_btn) = self.sidecar().find_element_by_name(
                        None,
                        BATTLE_SCREEN,
                        SKILL_TARGET_CLOSE_BUTTON_ELEMENT,
                    ) {
                        if close_btn.found {
                            let _ = self.tap_at("Battle", Point::new(close_btn.x, close_btn.y));
                            thread::sleep(Duration::from_millis(350));
                            continue;
                        }
                    }
                    if last_skip.elapsed() >= Duration::from_millis(900) {
                        let _ = self.tap_skip_animation_button("自动技能动画跳过");
                        last_skip = Instant::now();
                    }
                    thread::sleep(Duration::from_millis(250));
                }
            }
        }
        // Also cast Master / story-special Mystic Code skills 1 & 2 (e.g. OC3
        // `飞龙奋迅` ATK +20% / NP +30% / 5000 Damage Cut). Skip skill 3 to avoid
        // accidental Order Change modals on plugsuit mystic codes.
        for ms_key in ["skill_1", "skill_2"] {
            if self.is_cancelled() {
                return Ok(());
            }
            let Some(pos) = equipment_skill_position(Some(ms_key)) else {
                continue;
            };
            if !self.tap_at("Battle", EQUIPMENT_BUTTON) {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(450));
            if self.is_cancelled() {
                return Ok(());
            }
            if !self.tap_at("Battle", pos) {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(380));
            if self.is_cancelled() {
                return Ok(());
            }
            let mut cast_triggered = false;
            if let Ok(close_btn) = self.sidecar().find_element_by_name(
                None,
                BATTLE_SCREEN,
                SKILL_TARGET_CLOSE_BUTTON_ELEMENT,
            ) {
                if close_btn.found {
                    cast_triggered = true;
                    let mut resolved = false;
                    for idx in 0..3 {
                        if !self.tap_at("Battle", SKILL_TARGETS[idx]) {
                            return Ok(());
                        }
                        thread::sleep(Duration::from_millis(380));
                        let still_open = self
                            .sidecar()
                            .find_element_by_name(
                                None,
                                BATTLE_SCREEN,
                                SKILL_TARGET_CLOSE_BUTTON_ELEMENT,
                            )
                            .is_ok_and(|m| m.found);
                        if !still_open {
                            resolved = true;
                            break;
                        }
                    }
                    if !resolved {
                        let _ = self.tap_at("Battle", Point::new(close_btn.x, close_btn.y));
                        thread::sleep(Duration::from_millis(350));
                    }
                }
            }
            if let Ok(oc_close) = self.sidecar().find_element_by_name(
                None,
                BATTLE_SCREEN,
                ORDER_CHANGE_CLOSE_BUTTON_ELEMENT,
            ) {
                if oc_close.found {
                    let _ = self.tap_at("Battle", Point::new(oc_close.x, oc_close.y));
                    thread::sleep(Duration::from_millis(350));
                }
            }
            let attack_still_visible = self
                .sidecar()
                .find_element_by_name(None, BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)
                .is_ok_and(|m| m.found);
            if !attack_still_visible {
                cast_triggered = true;
            }
            if cast_triggered {
                let wait_start = Instant::now();
                let mut last_skip = Instant::now();
                while wait_start.elapsed() < Duration::from_secs(6) {
                    if self.is_cancelled() {
                        return Ok(());
                    }
                    if self
                        .sidecar()
                        .find_element_by_name(None, BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)
                        .is_ok_and(|m| m.found)
                    {
                        break;
                    }
                    if last_skip.elapsed() >= Duration::from_millis(900) {
                        let _ = self.tap_skip_animation_button("自动御主技能动画跳过");
                        last_skip = Instant::now();
                    }
                    thread::sleep(Duration::from_millis(250));
                }
            } else {
                // Skill was on cooldown or absent; close the Master Skill drawer cleanly.
                let _ = self.tap_at("Battle", EQUIPMENT_BUTTON);
                thread::sleep(Duration::from_millis(350));
            }
        }
        Ok(())
    }

    fn handle_story_clear_in_run_story(&mut self) -> AutomationResult<bool> {
        const MAX_IN_RUN_STORY_STEPS: u32 = 24;
        const MAX_IN_RUN_SKIP_STALLS: u32 = 4;

        self.battle.story_in_run_steps = self.battle.story_in_run_steps.saturating_add(1);
        if self.battle.story_in_run_steps > MAX_IN_RUN_STORY_STEPS {
            self.fail_action(
                "StoryClear",
                "跳过战前剧情",
                "战前剧情连续跳过超过上限仍未结束（可能存在特殊分支或演出），已安全暂停".into(),
            );
            return Ok(true);
        }

        if let Ok(confirm) = self
            .sidecar()
            .find_element_by_name(None, "InterludeStory", "skip_confirm")
            .recoverable()?
        {
            if confirm.found {
                self.battle.story_in_run_skip_stalls = 0;
                if let Ok(yes) = self
                    .sidecar()
                    .find_element_by_name(None, "InterludeStory", "skip_yes")
                    .recoverable()?
                {
                    if yes.found {
                        self.emit("StoryClear", "确认跳过战斗前/中段剧情");
                        let _ = self.tap_at("StoryClear", Point::new(yes.x, yes.y));
                        thread::sleep(ACTION_DELAY);
                        return Ok(false);
                    }
                }
            }
        }
        if let Ok(skip) = self
            .sidecar()
            .find_element_by_name(None, "InterludeStory", "skip")
            .recoverable()?
        {
            if skip.found {
                self.battle.story_in_run_skip_stalls =
                    self.battle.story_in_run_skip_stalls.saturating_add(1);
                if self.battle.story_in_run_skip_stalls > MAX_IN_RUN_SKIP_STALLS {
                    self.fail_action(
                        "StoryClear",
                        "跳过战前剧情",
                        "战前剧情跳过按钮连续点击未弹出确认框（可能为分支选项），已安全暂停".into(),
                    );
                    return Ok(true);
                }
                self.emit("StoryClear", "跳过战斗前/中段剧情");
                let _ = self.tap_at("StoryClear", Point::new(skip.x, skip.y));
                thread::sleep(ACTION_DELAY);
                return Ok(false);
            }
        }
        self.emit("StoryClear", "等待剧情跳过按钮就绪…");
        Ok(false)
    }

    // -- battle screen handlers ----------------------------------------------

    pub(super) fn transition_battle_flow(
        &mut self,
        event: BattleFlowEvent,
    ) -> BattleFlowTransition {
        let transition = self.battle.transition(event);
        #[cfg(dev)]
        self.battle_trace
            .on_transition(transition, self.completed_mission_runs.saturating_add(1));
        transition
    }

    fn skip_attack_animation_if_due(
        &mut self,
        screen: Screen,
        actionable: bool,
    ) -> AutomationResult<bool> {
        if !self
            .battle
            .attack_animation_skip_due(screen, actionable, Instant::now())
        {
            return Ok(true);
        }
        // In CN story/chapter-clear mode, ALWAYS verify no defeat/continue/AP-recovery
        // modal is obscuring the screen BEFORE sending any skip tap; if OCR fails,
        // observe without tapping.
        if (self.config.chapter_clear || self.config.story_clear) && self.server == Server::Cn {
            match self.check_chapter_clear_defeat_guard().recoverable()? {
                Ok(true) => return Ok(false),
                Ok(false) => {}
                Err(err) => {
                    self.emit_debug(
                        "Battle",
                        &format!("跳过动画前败北守卫识别失败，本拍仅观察不点击: {err}"),
                    );
                    return Ok(true);
                }
            }
        }
        Ok(battle_step!(
            self,
            "battle.skip_animation",
            self.tap_skip_animation_button("出卡后等待战斗动作")
        ))
    }

    /// Consume transient screen observations after a successful start tap.
    /// Keep the normal screen router from treating them as fresh setup pages.
    fn handle_battle_load_screen(&mut self, screen: Screen) -> AutomationResult<bool> {
        Ok(
            match self
                .transition_battle_flow(BattleFlowEvent::BattleLoadObserved {
                    screen,
                    at: Instant::now(),
                    timeout_count: battle_load_timeout_count(
                        self.config.unknown_screen_timeout_count,
                    ),
                })
                .battle_load_gate
                .unwrap_or(BattleLoadGate::NotWaiting)
            {
                BattleLoadGate::NotWaiting => false,
                BattleLoadGate::Waiting => {
                    self.emit("TeamConfirm", "等待进入战斗页面…");
                    true
                }
                BattleLoadGate::RetryStart { attempt } => {
                    battle_step!(self, "battle.start_retry", self.retry_quest_start(attempt))?;
                    true
                }
                gate @ (BattleLoadGate::TimedOut | BattleLoadGate::StartRetriesExhausted) => {
                    let message = if gate == BattleLoadGate::TimedOut {
                        "等待进入战斗超时"
                    } else {
                        "开始任务点击后仍停留在队伍确认页，已达到重试上限"
                    };
                    self.transition_lifecycle(RunnerLifecycleEvent::Failed {
                        message: message.into(),
                    });
                    self.emit("TeamConfirm", &format!("{message}，已停止"));
                    self.save_recognition_failure(message);
                    true
                }
            },
        )
    }

    fn handle_battle(&mut self) -> AutomationResult<()> {
        match attack_screen_wait_gate(
            self.battle.attack_screen_wait_started_at(),
            Instant::now(),
            ATTACK_SCREEN_WAIT_TIMEOUT,
        ) {
            AttackScreenWaitGate::Waiting => {
                self.emit("Battle", "已点击攻击按钮，等待指令卡画面…");
                return Ok(());
            }
            AttackScreenWaitGate::TimedOut => {
                self.transition_battle_flow(BattleFlowEvent::AttackScreenWaitTimedOut);
                self.emit_warn("Battle", "等待指令卡画面超时，恢复 Battle 处理");
            }
            AttackScreenWaitGate::NotWaiting => {}
        }

        // Check if the attack button is present (our turn to act)
        let attack_present = battle_step!(
            self,
            "battle.actionable_probe",
            self.sidecar()
                .find_element_by_name(None, BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)
        )
        .recoverable()?
        .map(|m| m.found)
        .unwrap_or(false);

        if !self.skip_attack_animation_if_due(Screen::Battle, attack_present)? {
            return Ok(());
        }

        if !attack_present {
            self.battle.battle_not_actionable_polls =
                self.battle.battle_not_actionable_polls.saturating_add(1);
            if (self.config.chapter_clear || self.config.story_clear)
                && self.server == Server::Cn
                && self.battle.battle_not_actionable_polls >= 4
                && self.battle.battle_not_actionable_polls % 6 == 4
                && self.check_chapter_clear_defeat_guard()?
            {
                return Ok(());
            }
            self.emit("Battle", "等待战斗动作…");
            return Ok(());
        }
        self.battle.battle_not_actionable_polls = 0;

        let attack_returned_after_submit = self.battle.awaiting_attack_resolution();
        if !attack_returned_after_submit {
            self.transition_battle_flow(BattleFlowEvent::BattleActionable);
        }
        #[cfg(dev)]
        if attack_returned_after_submit {
            self.battle_trace.begin_hud_wait();
        }

        // Read the current battle scene (m of n) from the BATTLE label HUD.
        let screen_scene = match battle_step!(
            self,
            "battle.read_hud",
            self.sidecar().read_battle_scene(None, BATTLE_SCENE_REGION)
        )
        .recoverable()?
        {
            Ok(scene) => scene,
            Err(error) => {
                self.fail_action("Battle", "读取战斗场次", error.to_string());
                return Ok(());
            }
        };
        let now = Instant::now();
        let requires_initial_scene =
            !self.advanced_mode && !self.scenes.is_empty() && !self.config.story_support_only;
        match self
            .battle
            .initial_hud_read_gate(requires_initial_scene, screen_scene, now)
        {
            HudReadGate::Ready => {}
            HudReadGate::Waiting { .. } => {
                self.emit("Battle", "等待识别当前战斗场次…");
                return Ok(());
            }
            HudReadGate::TimedOut => {
                return Err("战斗场次识别超时，自动化已停止。".into());
            }
        }
        match post_attack_hud_read_gate(
            self.advanced_mode,
            attack_returned_after_submit,
            screen_scene,
            self.battle.post_attack_hud_wait_started_at(),
            now,
            BATTLE_HUD_READ_TIMEOUT,
        ) {
            HudReadGate::Ready => {
                if attack_returned_after_submit {
                    self.transition_battle_flow(BattleFlowEvent::PostAttackHudResolved);
                }
            }
            HudReadGate::Waiting { started_at } => {
                self.transition_battle_flow(BattleFlowEvent::PostAttackHudWaitStarted {
                    at: started_at,
                });
                self.emit("Battle", "等待读取 Battle HUD…");
                return Ok(());
            }
            HudReadGate::TimedOut => {
                #[cfg(dev)]
                self.battle_trace.hud_timed_out();
                self.transition_battle_flow(BattleFlowEvent::PostAttackHudResolved);
                self.emit("Battle", "Battle HUD 读取超时，沿用当前 Turn 推进逻辑");
            }
        }
        #[cfg(dev)]
        self.battle_trace.record_scene(screen_scene);
        let scene_m = screen_scene.map(|(m, _)| m);

        // Decide what to do based on (prior scene, fresh read). See
        // `tick_scene_state` for the full state-transition rules; the
        // key invariant is that a failed CV read (`scene_m == None`)
        // never advances the index, never re-locks `last_screen_scene`,
        // and never re-fires skills for an already-executed scene.
        // The first actionable HUD may appear while the wave intro still absorbs input.
        // Recheck before mutating the turn indices or recording any executed action.
        if needs_opening_confirmation(&self.battle, scene_m, attack_returned_after_submit) {
            battle_step!(
                self,
                "battle.poll_wait",
                thread::sleep(Duration::from_millis(180))
            );
            if self.is_cancelled()
                || self.detect_run_screen().recoverable()?.ok() != Some(Screen::Battle)
                || !self
                    .sidecar()
                    .find_element_by_name(None, BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)
                    .recoverable()?
                    .is_ok_and(|m| m.found)
            {
                return Ok(());
            }
        }
        if self.is_cancelled() {
            return Ok(());
        }
        let tick = tick_scene_state(
            self.battle.last_screen_scene,
            self.battle.current_scene_index,
            self.battle.executed_scene_index,
            scene_m,
        );
        let previous_scene_index = self.battle.current_scene_index;
        self.battle.current_scene_index = tick.current_scene_index;
        self.battle.last_screen_scene = tick.last_screen_scene;
        let scene_changed = self.battle.current_scene_index != previous_scene_index;
        if !self.advanced_mode {
            if scene_changed {
                self.battle.current_turn_index = 0;
            } else if attack_returned_after_submit {
                self.battle.current_turn_index = self.battle.current_turn_index.saturating_add(1);
            }
        }

        if self.advanced_mode && tick.needs_exec {
            self.battle.scene_config_used = false;
            let scene_str = match screen_scene {
                Some((m, n)) => format!("{m}/{n}"),
                None => "?".into(),
            };
            self.emit(
                "Battle",
                &format!(
                    "执行第 {} 组指令 (画面场景: {})",
                    self.battle.current_scene_index + 1,
                    scene_str,
                ),
            );
            self.battle.scene_config_used = self
                .advanced_scenes
                .get(self.battle.current_scene_index)
                .is_some();
            self.battle.executed_scene_index = Some(self.battle.current_scene_index);
        } else if self.advanced_mode {
            self.emit("Battle", "场景未变更，直接攻击");
        } else {
            self.battle.scene_config_used = false;
            let turn_key = (
                self.battle.current_scene_index,
                self.battle.current_turn_index,
            );
            if let Some((turn_cfg, over_configured_turns)) = normal_turn_for_current_state(
                &self.scenes,
                self.battle.current_scene_index,
                self.battle.current_turn_index,
            ) {
                let scene_str = match screen_scene {
                    Some((m, n)) => format!("{m}/{n}"),
                    None => "?".into(),
                };
                if over_configured_turns {
                    self.emit(
                        "Battle",
                        &format!(
                            "Battle {} Turn {} 超出配置，沿用最后 Turn 的攻击配置 (画面场景: {})",
                            self.battle.current_scene_index + 1,
                            self.battle.current_turn_index + 1,
                            scene_str,
                        ),
                    );
                } else if self.battle.executed_turn_key != Some(turn_key) {
                    self.emit(
                        "Battle",
                        &format!(
                            "执行 Battle {} Turn {} 指令 (画面场景: {})",
                            self.battle.current_scene_index + 1,
                            self.battle.current_turn_index + 1,
                            scene_str,
                        ),
                    );
                    let resolved_turn = self.resolve_normal_turn_for_current_members(&turn_cfg);
                    if !self.execute_turn_skills(&resolved_turn)? {
                        return Ok(());
                    }
                    self.battle.executed_turn_key = Some(turn_key);
                    self.battle.scene_config_used = true;
                } else {
                    self.emit("Battle", "Turn 未变更，直接攻击");
                    self.battle.scene_config_used = true;
                }
            } else {
                self.emit(
                    "Battle",
                    &format!(
                        "无第 {} 组 Battle 配置，直接攻击",
                        self.battle.current_scene_index + 1
                    ),
                );
            }
        }

        if !self.advanced_mode {
            if let Some((turn_cfg, over_configured_turns)) = normal_turn_for_current_state(
                &self.scenes,
                self.battle.current_scene_index,
                self.battle.current_turn_index,
            ) {
                if !over_configured_turns {
                    self.select_enemy_target(turn_cfg.enemy_target.as_deref())?;
                }
            }
        }

        let story_overtime = self.is_story_clear_overtime_turn();
        if (self.config.story_support_only || story_overtime) && !self.advanced_mode {
            let turn_key = (
                self.battle.current_scene_index,
                self.battle.current_turn_index,
            );
            if self.battle.current_turn_index > 0
                && self.battle.story_overtime_target_turn_key != Some(turn_key)
            {
                let rotated = match self.battle.current_turn_index % 3 {
                    1 => "enemy_2",
                    2 => "enemy_3",
                    _ => "enemy_1",
                };
                self.select_enemy_target(Some(rotated))?;
                self.battle.story_overtime_target_turn_key = Some(turn_key);
                if self.is_cancelled()
                    || matches!(*self.state.lock_or_recover(), RunnerState::Error { .. })
                {
                    return Ok(());
                }
            }
            let should_cast = if self.config.story_support_only {
                self.battle.current_turn_index % 2 == 0
            } else {
                self.battle.current_turn_index % 2 == 1
            };
            if should_cast && self.battle.story_auto_skill_turn_key != Some(turn_key) {
                self.auto_cast_story_support_only_skills()?;
                self.battle.story_auto_skill_turn_key = Some(turn_key);
                if self.is_cancelled()
                    || matches!(*self.state.lock_or_recover(), RunnerState::Error { .. })
                {
                    return Ok(());
                }
            }
        }

        if self.advanced_mode && attack_returned_after_submit {
            if let Some(scene) = self
                .advanced_scenes
                .get(self.battle.current_scene_index)
                .cloned()
            {
                if !self.execute_next_grand_turn_skills(&scene)? {
                    return Ok(());
                }
            }
        }

        if self.advanced_mode {
            if let Some(scene) = self
                .advanced_scenes
                .get(self.battle.current_scene_index)
                .cloned()
            {
                let grand_servants = self.grand_servant_runtime_configs();
                if grand_startup_can_run_before_attack(&scene, &grand_servants) {
                    if !self.prepare_grand_startup_before_attack(&scene)? {
                        return Ok(());
                    }
                }
            }
        }

        if self.advanced_mode {
            let target = advanced_enemy_target_for_current_scene(
                &self.advanced_scenes,
                self.battle.current_scene_index,
                tick.needs_exec,
            )
            .map(str::to_owned);
            self.select_enemy_target(target.as_deref())?;
        }

        // Click the attack button
        self.emit("Battle", "点击攻击按钮");
        if !self.tap_attack_button()? {
            return Ok(());
        }
        battle_step!(self, "battle.poll_wait", thread::sleep(ACTION_DELAY));
        Ok(())
    }
}
