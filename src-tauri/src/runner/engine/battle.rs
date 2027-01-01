use super::*;
use crate::runner::click_firewall::{Gesture, Intent};

const RAID_INTRO_SKIP_INTERVAL: Duration = Duration::from_millis(450);
const RAID_OPENING_HOLD: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(super) struct NetworkRetry {
    attempts: u8,
    probe_after_miss: Option<Instant>,
    cooldown_until: Option<Instant>,
    pub(super) support_gone_probe_at: Option<Instant>,
}

impl NetworkRetry {
    pub(super) fn cooling_down(&self, now: Instant) -> bool {
        self.cooldown_until.is_some_and(|at| now < at)
    }
}

impl Runner {
    // -- battle screen handlers ----------------------------------------------

    pub(super) fn try_raid_intro_skip_tap(
        &mut self,
        screen_label: &str,
        reason: &str,
    ) -> AutomationResult<bool> {
        self.try_raid_intro_skip(screen_label, reason, Gesture::Tap(SKIP_ANIMATION_BUTTON))
    }

    /// The tree casts its opening skills before the first turn. Like any skill
    /// they play faster under a held finger, and letting go also counts as a tap.
    pub(super) fn speed_up_raid_opening(&mut self) -> AutomationResult<()> {
        let reason = "柱子战开场动画跳过";
        if !self.touch.supports_continuous_hold() {
            self.try_raid_intro_skip_tap("Battle", reason)?;
            return Ok(());
        }
        // The sidecar lets go by itself even if a slow read blocks the loop below.
        let hold = Gesture::HoldStart(
            SKIP_ANIMATION_BUTTON,
            RAID_OPENING_HOLD.as_millis() as u32,
        );
        if !self.try_raid_intro_skip("Battle", reason, hold)? {
            return Ok(());
        }
        let start = self.clock.now();
        let mut result = Ok(());
        while !self.is_cancelled() && self.clock.elapsed(start) < RAID_OPENING_HOLD {
            match self.observations().battle_ready().recoverable() {
                Ok(Ok((attack, menu))) if !(attack && menu) => {
                    self.clock.sleep(SKILL_HOLD_POLL_INTERVAL)
                }
                Ok(_) => break,
                Err(err) => {
                    result = Err(err);
                    break;
                }
            }
        }
        // The main loop looks at the whole page again before the next hold.
        let released = self.touch.release_hold();
        result?;
        Ok(released?)
    }

    fn try_raid_intro_skip(
        &mut self,
        screen_label: &str,
        reason: &str,
        gesture: Gesture,
    ) -> AutomationResult<bool> {
        if self.is_cancelled()
            || self
                .battle
                .raid_intro_skip_at
                .is_some_and(|at| self.clock.elapsed(at) < RAID_INTRO_SKIP_INTERVAL)
        {
            return Ok(false);
        }
        // After the first support pick, TeamConfirm may render during OCR.
        // The loading gate and a confirmed repeat have no pending team page.
        let recheck_support_transition =
            screen_label == "Unknown" && !self.battle.expect_direct_battle_after_support;
        let tapped = if recheck_support_transition {
            if self.resume_pending() {
                return Err(checkpoint::UNPROVEN.into());
            }
            self.touch
                .retry_tap_if(
                    self.io.port(),
                    &self.cancel,
                    SKIP_ANIMATION_BUTTON,
                    |port| Ok(port.screen().recoverable()?.ok() == Some(Screen::Unknown)),
                )
                .recoverable()?
                .map_err(|err| err.to_string())
        } else {
            self.try_gesture(gesture, Intent::Ordinary).map(|_| true)
        };
        match tapped {
            Ok(true) => {
                self.battle.raid_intro_skip_at = Some(self.clock.now());
                self.emit_local_debug(screen_label, reason);
                return Ok(true);
            }
            Ok(false) => {}
            Err(_) if self.is_cancelled() => {}
            Err(err) if err == click_firewall::AP_VETO => {
                self.guard_ap_prompt();
            }
            Err(err) if err.contains("未能核对资源弹窗") => {
                self.emit_local_debug(screen_label, &format!("{reason}，等待重新识别：{err}"));
            }
            // No turn has been played yet, so this cannot be a defeat. The random
            // 小贴士 on loading pages show such words. Never tap, keep waiting. The
            // loading deadline still ends a page that does not move on.
            Err(err)
                if err == click_firewall::REVIVE_VETO || err == click_firewall::BARE_DEFEAT =>
            {
                self.battle.raid_intro_skip_at = Some(self.clock.now());
                self.emit_debug(
                    screen_label,
                    "战斗尚未开始，画面上有续关或战败字样，本次不点跳过，继续等待",
                );
            }
            Err(err) => self.fail_action(screen_label, "点击", err),
        }
        Ok(false)
    }

    pub(in crate::runner) fn transition_battle_flow(
        &mut self,
        event: BattleFlowEvent,
    ) -> BattleFlowTransition {
        let transition = self.battle.transition(event);
        #[cfg(dev)]
        self.battle_trace
            .on_transition(transition, self.completed_mission_runs.saturating_add(1));
        transition
    }

    pub(in crate::runner) fn skip_attack_animation_if_due(
        &mut self,
        screen: Screen,
        actionable: bool,
    ) -> AutomationResult<GuardedPoll> {
        if !self
            .battle
            .attack_animation_skip_due(screen, actionable, self.clock.now())
        {
            return Ok(GuardedPoll::Proceed);
        }
        let guarded =
            (self.config.chapter_clear || self.config.story_clear) && self.server == Server::Cn;
        if guarded {
            let decision = self.check_chapter_clear_defeat_guard(screen)?;
            if decision != GuardedPoll::Proceed {
                return Ok(decision);
            }
        }
        // The live firewall may see a subtitle that appeared *after* the
        // guard. Preserve its veto without failing on a single new frame.
        self.emit_local_debug("Battle", "点击战斗跳过区: 出卡后等待战斗动作");
        battle_step!(
            self,
            "battle.skip_animation",
            self.tap_with_defeat_guard(screen, "Battle", SKIP_ANIMATION_BUTTON)
        )
    }

    /// Both routes share one budget. A miss neither spends a retry nor
    /// extends the existing recognition deadline.
    pub(super) fn handle_network_retry(
        &mut self,
        screen: Screen,
        retry: &mut NetworkRetry,
    ) -> AutomationResult<click_firewall::NetworkRetryAction> {
        use click_firewall::NetworkRetryAction;
        const LIMIT: u8 = 6;
        if self.server != Server::Cn
            || screen != Screen::Unknown
            || self.is_cancelled()
            || self.resume_pending()
            || retry.cooling_down(self.clock.now())
            || retry
                .probe_after_miss
                .is_some_and(|at| self.clock.now() < at)
        {
            return Ok(NetworkRetryAction::NoMatch);
        }
        let action =
            self.touch
                .try_network_retry(self.io.port(), &self.cancel, retry.attempts >= LIMIT)?;
        let now = self.clock.now();
        match action {
            NetworkRetryAction::NoMatch => {
                retry.probe_after_miss = Some(now + 3 * POLL_INTERVAL);
            }
            NetworkRetryAction::Reobserve => {}
            NetworkRetryAction::Tapped => {
                retry.attempts += 1;
                let cooldown = if retry.attempts <= 3 { 3 } else { 5 };
                retry.cooldown_until = Some(now + Duration::from_secs(cooldown));
                self.battle.resume_after_team_verification(now);
                self.emit(
                    "Unknown",
                    &format!(
                        "检测到网络连接失败弹窗，自动点击「重试」（第 {}/{LIMIT} 次）",
                        retry.attempts
                    ),
                );
            }
            // finish_run publishes Failed and saves recognition diagnostics once.
            NetworkRetryAction::Exhausted => {
                return Err(format!(
                    "连续检测到网络连接失败弹窗（已自动重试 {LIMIT} 次仍未恢复），请检查网络后继续"
                )
                .into())
            }
        }
        Ok(action)
    }

    /// Consume transient screen observations after a successful start tap.
    /// A delay means the load gate consumed this poll. Its timeout always
    /// uses the start timestamp, independent of this polling interval.
    pub(super) fn handle_battle_load_screen(
        &mut self,
        screen: Screen,
        retry: &mut NetworkRetry,
    ) -> AutomationResult<Option<Duration>> {
        let observation = self.battle.battle_load_observation(
            screen,
            self.clock.now(),
            self.config.unknown_screen_timeout_count,
        );
        Ok(
            match self
                .transition_battle_flow(observation)
                .battle_load_gate
                .unwrap_or(BattleLoadGate::NotWaiting)
            {
                BattleLoadGate::NotWaiting => {
                    // Setup labels swallowed by Waiting/RetryStart cannot
                    // establish recovery, even if they alternate with Unknown.
                    if screen != Screen::Unknown {
                        *retry = NetworkRetry::default();
                    }
                    None
                }
                BattleLoadGate::Waiting => {
                    let raid_intro = screen == Screen::Unknown
                        && self.bound_cn_raid()
                        && matches!(self.battle.flow, BattleFlowState::AwaitingBattleLoad { wait, .. }
                            if wait.raid_intro_ready(self.clock.now()));
                    if (raid_intro
                        || matches!(observation, BattleFlowEvent::BattleLoadObserved { elapsed, .. }
                        if elapsed >= Duration::from_secs(3)))
                        && self.handle_network_retry(screen, retry)?
                            != click_firewall::NetworkRetryAction::NoMatch
                    {
                        return Ok(Some(POLL_INTERVAL));
                    }
                    if matches!(observation, BattleFlowEvent::BattleLoadObserved { elapsed, .. }
                        if elapsed >= Duration::from_secs(3))
                        && !retry.cooling_down(self.clock.now())
                        && self.handle_support_gone(screen, &mut retry.support_gone_probe_at)?
                            != click_firewall::NetworkRetryAction::NoMatch
                    {
                        return Ok(Some(POLL_INTERVAL));
                    }
                    if raid_intro && !retry.cooling_down(self.clock.now()) {
                        self.try_raid_intro_skip_tap("TeamConfirm", "柱子战黑屏/过场跳过")?;
                        return Ok(Some(ACTIVE_SCREEN_POLL_INTERVAL));
                    }
                    self.emit("TeamConfirm", "等待进入战斗页面…");
                    Some(POLL_INTERVAL)
                }
                BattleLoadGate::RetryStart { attempt } => {
                    battle_step!(self, "battle.start_retry", self.retry_quest_start(attempt))?;
                    Some(POLL_INTERVAL)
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
                    Some(POLL_INTERVAL)
                }
            },
        )
    }

    pub(super) fn opening_actionable(&mut self, raid_opening: bool) -> AutomationResult<bool> {
        if raid_opening {
            // A remaining-kills overlay can leave Attack visible. An already
            // hidden menu cannot prove a subsequent skill tap started casting.
            return Ok(self
                .observations()
                .battle_ready()
                .recoverable()?
                .is_ok_and(|(attack, menu)| attack && menu));
        }
        Ok(self.battle_element(ATTACK_BUTTON_ELEMENT)?.is_some())
    }

    pub(super) fn battle_element(
        &mut self,
        name: &str,
    ) -> AutomationResult<Option<crate::screen::ElementMatch>> {
        let reading = self.observations().element(BATTLE_SCREEN, name);
        Ok(self.recoverable_probe(reading)?.ok().filter(|m| m.found))
    }

    fn over_configured_turn_message(&self, scene: &str) -> String {
        let strategy = if self.config.story_auto_battle() {
            if self.config.story_support_only {
                "继续按仅限助战通用打法出击"
            } else {
                "继续按主线通用自动打法出击"
            }
        } else if self.story_overtime_offset().is_some() {
            "超出配置，切换剧情兜底自动打法（自动开技能 + 宝具优先）"
        } else {
            "超出配置，沿用最后 Turn 的攻击配置"
        };
        format!(
            "Battle {} Turn {} {strategy} (画面场景: {scene})",
            self.battle.current_scene_index + 1,
            self.battle.current_turn_index + 1,
        )
    }

    pub(in crate::runner) fn handle_battle(&mut self) -> AutomationResult<()> {
        self.check_attack_retry_time()?;
        match attack_screen_wait_gate(
            self.battle.attack_screen_wait_started_at(),
            self.clock.now(),
            ATTACK_SCREEN_WAIT_TIMEOUT,
        ) {
            AttackScreenWaitGate::Waiting => {
                self.emit("Battle", "已点击攻击按钮，等待指令卡画面…");
                return Ok(());
            }
            AttackScreenWaitGate::TimedOut => {
                self.transition_battle_flow(BattleFlowEvent::AttackScreenWaitTimedOut);
                let dismissed = self.server == Server::Cn && self.try_dismiss_skill_notice()?;
                self.check_attack_retry_time()?;
                if dismissed {
                    // Reobserve Battle before retrying. Preserve first_attack_tap
                    // and the executed turn keys so no recovery renews the budget.
                    return Ok(());
                }
                self.emit_warn("Battle", "等待指令卡画面超时，恢复 Battle 处理");
            }
            AttackScreenWaitGate::NotWaiting => {}
        }

        // Check if the attack button is present (our turn to act)
        let raid_opening = self.bound_cn_raid()
            && needs_opening_confirmation(
                &self.battle,
                None,
                self.battle.awaiting_attack_resolution(),
            );
        let attack_present = battle_step!(
            self,
            "battle.actionable_probe",
            self.opening_actionable(raid_opening)
        )?;

        if self.resume_pending() && !attack_present {
            return Err(checkpoint::UNPROVEN.into());
        }
        // Start and check the deadline before a guard can discard this poll.
        // An intermittent overlay can hide the menu only on every recheck.
        // Keep the normal deadline until both opening probes have passed.
        if !attack_present || raid_opening {
            let since = *self
                .battle
                .inactive_since
                .get_or_insert_with(|| self.clock.now());
            let budget = unknown_screen_budget(
                self.config.unknown_screen_timeout_count,
                false,
                self.config.chapter_clear,
            )
            .max(if self.battle.awaiting_attack_resolution() {
                ATTACK_ANIMATION_ALLOWANCE
            } else {
                Duration::from_secs(90)
            });
            if self.clock.elapsed(since) >= budget {
                self.fail_action(
                    "Battle",
                    "等待战斗动作",
                    "战斗画面长时间未恢复，已保留现场".into(),
                );
                return Ok(());
            }
        }
        if self.skip_attack_animation_if_due(Screen::Battle, attack_present)?
            != GuardedPoll::Proceed
        {
            return Ok(());
        }
        if !attack_present {
            self.battle.battle_not_actionable_polls =
                self.battle.battle_not_actionable_polls.saturating_add(1);
            if (self.config.chapter_clear || self.config.story_clear)
                && self.server == Server::Cn
                && self.battle.battle_not_actionable_polls >= 4
                && self.battle.battle_not_actionable_polls % 6 == 4
                && self.check_chapter_clear_defeat_guard(Screen::Battle)? != GuardedPoll::Proceed
            {
                return Ok(());
            }
            self.emit("Battle", "等待战斗动作…");
            if raid_opening
                && self
                    .battle
                    .inactive_since
                    .is_some_and(|since| self.clock.elapsed(since) >= RAID_INTRO_SKIP_INTERVAL)
            {
                self.speed_up_raid_opening()?;
            }
            return Ok(());
        }
        self.battle.raid_intro_skip_at = None;
        if !raid_opening {
            self.battle.inactive_since = None;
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
        let screen_scene = match battle_step!(self, "battle.read_hud", self.observations().scene())
            .recoverable()?
        {
            Ok(scene) => scene,
            Err(error) => {
                self.fail_action("Battle", "读取战斗场次", error.to_string());
                return Ok(());
            }
        };
        let now = self.clock.now();
        let Some(screen_scene) = self.battle.settle_wave_jump(screen_scene, now) else {
            self.emit("Battle", "等待读取 Battle HUD…");
            return Ok(());
        };
        let requires_initial_scene = !self.advanced_mode
            && !self.scenes.is_empty()
            && !self.config.story_auto_battle()
            && (!self.config.story_clear
                || self
                    .scenes
                    .iter()
                    .flat_map(|scene| &scene.turns)
                    .any(super::story::has_story_command));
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
        if self.resume_pending() && scene_m != self.battle.last_screen_scene {
            return Err(checkpoint::UNPROVEN.into());
        }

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
                self.clock.sleep(Duration::from_millis(180))
            );
            if self.is_cancelled()
                || self.detect_run_screen().recoverable()?.ok() != Some(Screen::Battle)
                || !self.opening_actionable(raid_opening)?
            {
                return Ok(());
            }
        }
        if self.is_cancelled() {
            return Ok(());
        }
        // A Battle background behind Continue/AP recovery is not a new turn.
        // Only release the prior settlement after the actionable HUD checks.
        self.battle_result_continue_accounted = false;
        self.battle_result_continue_handled = false;
        self.battle_result_continue_waiting_since = None;
        self.battle.inactive_since = None;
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

        // A card screen misread while the battle was loading started the clock of
        // the speed check. A long skill chain then used it up before the cards were
        // opened. Once per turn, so a stuck card screen still runs out of time.
        let turn = (
            self.battle.current_scene_index,
            self.battle.current_turn_index,
        );
        if self.battle.actionable_turn.replace(turn) != Some(turn) {
            self.battle.speed_check = None;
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
                    self.emit("Battle", &self.over_configured_turn_message(&scene_str));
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
                    if let Some(turn) = self.battle.known_turn() {
                        self.battle.fought.begin(turn);
                    }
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

        let overtime_offset = self.story_overtime_offset();
        if (self.config.story_auto_battle() || overtime_offset.is_some()) && !self.advanced_mode {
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
                if self.input_interrupted() {
                    return Ok(());
                }
                self.battle.story_overtime_target_turn_key = Some(turn_key);
            }
            let should_cast = self
                .config
                .story_cast_on_turn(self.battle.current_turn_index, overtime_offset);
            if should_cast && self.battle.story_auto_skill_turn_key != Some(turn_key) {
                self.auto_cast_story_support_only_skills()?;
                if self.input_interrupted() {
                    return Ok(());
                }
                self.battle.story_auto_skill_turn_key = Some(turn_key);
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
            if self.input_interrupted() {
                return Ok(());
            }
        }

        if self.resume_pending() {
            return Err(checkpoint::UNPROVEN.into());
        }
        // Click the attack button
        self.emit("Battle", "点击攻击按钮");
        if !self.tap_attack_button()? {
            return Ok(());
        }
        battle_step!(self, "battle.poll_wait", self.clock.sleep(ACTION_DELAY));
        Ok(())
    }
}

#[cfg(test)]
mod skill_recovery_tests {
    use super::*;
    use crate::runner::io::{ObservationPort, Reading, SkillSample};
    use crate::screen::{ElementMatch, OcrFragment, OcrRegionResult};
    use std::collections::VecDeque;

    struct Camera {
        frames: VecDeque<&'static str>,
        scene_reads: VecDeque<Option<(u32, u32)>>,
        clock: Arc<dyn clock::Clock>,
        sample_id: u64,
        locked: Vec<Point>,
    }
    impl ObservationPort for Camera {
        fn skill_icon_edges(&mut self, points: &[Point]) -> Reading<Vec<f64>> {
            Ok(points
                .iter()
                .map(|p| if self.locked.contains(p) { 0.4 } else { 1.0 })
                .collect())
        }
        fn screen(&mut self) -> Reading<Screen> {
            Ok(Screen::Battle)
        }
        fn element(&mut self, screen: &str, name: &str) -> Reading<ElementMatch> {
            assert_eq!(screen, BATTLE_SCREEN);
            // Attack still matches behind the notice.
            Ok(ElementMatch {
                found: name == ATTACK_BUTTON_ELEMENT,
                x: 0.5,
                y: 0.5,
                score: 1.,
                region: None,
            })
        }
        fn scene(&mut self) -> Reading<Option<(u32, u32)>> {
            Ok(self.scene_reads.pop_front().unwrap_or(Some((1, 1))))
        }
        fn ocr(&mut self, _: NormRect) -> Reading<OcrRegionResult> {
            // Independent live resource check by ClickFirewall.
            if self.frames.front() == Some(&"slow-firewall") {
                self.frames.pop_front();
                self.clock.sleep(Duration::from_secs(600));
            }
            Ok(OcrRegionResult {
                fragments: vec![],
                full_text: String::new(),
            })
        }
        fn ocr_with_min_score(&mut self, _: NormRect, _: f64) -> Reading<OcrRegionResult> {
            let frame = self
                .frames
                .pop_front()
                .expect("unexpected skill notice OCR");
            let frame = if let Some(text) = frame.strip_prefix("slow:") {
                self.clock.sleep(Duration::from_secs(600));
                text
            } else {
                frame
            };
            if frame == "error" {
                return Err("OCR unavailable".into());
            }
            let fragments = frame
                .split('|')
                .filter(|s| !s.is_empty())
                .map(|text| OcrFragment {
                    text: text.into(),
                    region: NormRect {
                        x: 0.45,
                        y: if text == "关闭" { 0.76 } else { 0.42 },
                        w: 0.1,
                        h: 0.04,
                    },
                    ocr_confidence: 0.98,
                })
                .collect();
            Ok(OcrRegionResult {
                fragments,
                full_text: frame.into(),
            })
        }
        fn battle_frame(&mut self, _: &[Point]) -> Reading<checkpoint::BattleFrame> {
            unreachable!()
        }
        fn label(&mut self) -> Reading<(String, f64)> {
            unreachable!()
        }
        fn slot_luma(&mut self, _: Point) -> Reading<f64> {
            Ok(120.)
        }
        fn skill_frame(
            &mut self,
            slot: Option<Point>,
            _: &mut Option<tempfile::TempDir>,
        ) -> AutomationResult<io::SkillFrame> {
            assert_eq!(slot, Some(SERVANT_SKILLS[0][0]));
            self.sample_id += 1;
            Ok(io::SkillFrame {
                sample: SkillSample {
                    frame_id: Some(self.sample_id),
                    core: Some(80.),
                    menu: Some(true),
                    slot: Some(42.),
                    ..Default::default()
                },
                dialog_probe: Some(SkillUseDialogProbe {
                    found: false,
                    score: 0.,
                    mean_luma: 0.,
                    region: None,
                    error: None,
                }),
            })
        }
        fn skill_sample(
            &mut self,
            _: Option<Point>,
            _: &mut Option<tempfile::TempDir>,
        ) -> AutomationResult<SkillSample> {
            unreachable!()
        }
        fn skill_dialog(&mut self, _: Option<&Path>) -> Reading<SkillUseDialogProbe> {
            unreachable!()
        }
        fn cards(
            &mut self,
            _: &[u32],
            _: Option<&Path>,
            _: bool,
            _: bool,
        ) -> Reading<Vec<CommandCardMatch>> {
            unreachable!()
        }
    }

    type Taps = Arc<Mutex<Vec<(u32, u32)>>>;
    struct Recorder(Taps);
    impl TouchBackend for Recorder {
        fn name(&self) -> &'static str {
            "record"
        }
        fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
            self.0.lock_or_recover().push((x, y));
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
            unreachable!()
        }
    }

    const NOTICE: &str = "由于能量不足，无法使用技能|关闭";
    const HUD: &str = "玛修|赫拉克勒斯";
    const CLOSE: Point = Point::new(0.50, 0.78);

    fn runner(story: bool, frames: Vec<&'static str>) -> (Runner, Taps) {
        runner_with_hud(story, frames, VecDeque::new())
    }

    fn runner_with_hud(
        story: bool,
        frames: Vec<&'static str>,
        scene_reads: VecDeque<Option<(u32, u32)>>,
    ) -> (Runner, Taps) {
        build_runner(story, frames, scene_reads, Vec::new())
    }

    fn runner_with_locked(frames: Vec<&'static str>, locked: Vec<Point>) -> (Runner, Taps) {
        build_runner(true, frames, VecDeque::new(), locked)
    }

    fn build_runner(
        story: bool,
        frames: Vec<&'static str>,
        scene_reads: VecDeque<Option<(u32, u32)>>,
        locked: Vec<Point>,
    ) -> (Runner, Taps) {
        let project =
            crate::commands::projects::new_project("test".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.story_clear = story;
        config.story_universal_auto = story;
        config.noble_phantasm_detection_mode =
            crate::commands::settings::NoblePhantasmDetectionMode::Card;
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let taps = Taps::default();
        let clock = Arc::new(clock::VirtualClock::default());
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            clock.clone(),
            Box::new(Camera {
                frames: frames.into(),
                scene_reads,
                clock,
                sample_id: 0,
                locked,
            }),
            Box::new(Recorder(taps.clone())),
        );
        runner.touch.observe(Screen::Battle);
        (runner, taps)
    }

    fn near(tap: (u32, u32), point: Point) -> bool {
        let (x, y) = point.to_physical(1920, 1080);
        tap.0.abs_diff(x) <= 12 && tap.1.abs_diff(y) <= 12
    }

    #[test]
    fn blank_story_team_starts_overtime_on_turn_one_without_initial_hud() {
        let (mut r, taps) = runner_with_hud(false, vec![HUD; 11], [None].into());
        r.config.story_clear = true;
        assert!(!r.config.story_universal_auto);
        r.scenes = crate::commands::projects::load_test_editor_waves();
        r.scenes.truncate(2); // Only the legacy and editor-generated blank waves.
        r.handle_battle().unwrap();
        assert_eq!(r.story_overtime_offset(), Some(0));
        assert_eq!(r.battle.story_auto_skill_turn_key, Some((0, 0)));
        let taps = taps.lock_or_recover();
        assert!(near(taps[0], SERVANT_SKILLS[0][0]));
        assert!(near(*taps.last().unwrap(), ATTACK_BUTTON));
    }

    #[test]
    fn a_jump_over_a_wave_waits_for_the_same_number_even_through_an_unreadable_hud() {
        for advanced in [false, true] {
            let (mut r, taps) = runner_with_hud(
                false,
                vec![HUD; 11],
                [Some((3, 3)), None, None, Some((3, 3))].into(),
            );
            r.advanced_mode = advanced;
            r.scenes = crate::commands::projects::load_test_editor_waves();
            r.battle.last_screen_scene = Some(1);
            r.battle.executed_scene_index = Some(0);
            for _ in 0..3 {
                r.handle_battle().unwrap();
                assert!(taps.lock_or_recover().is_empty(), "advanced: {advanced}");
                assert_eq!(r.battle.current_scene_index, 0);
            }
            r.handle_battle().unwrap();
            assert_eq!(r.battle.current_scene_index, 2, "advanced: {advanced}");
        }
    }

    #[test]
    fn story_command_in_later_wave_requires_hud_and_preserves_the_scripted_turns() {
        let (mut r, taps) =
            runner_with_hud(false, vec![], [None, Some((3, 3)), Some((3, 3))].into());
        r.config.story_clear = true;
        r.config.servant_selections = vec![ServantSlotConfig {
            member_id: None,
            slot_index: 0,
            servant_id: 123,
        }];
        r.scenes = crate::commands::projects::load_test_editor_waves();
        r.handle_battle().unwrap();
        assert!(taps.lock_or_recover().is_empty());

        // Wave 3 begins with an intentional plain attack, then one skill on turn 2.
        r.handle_battle().unwrap();
        assert_eq!(r.battle.executed_turn_key, Some((2, 0)));
        r.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
        r.transition_battle_flow(BattleFlowEvent::AttackCardsSubmitted { at: r.clock.now() });
        r.handle_battle().unwrap();
        assert_eq!(r.battle.executed_turn_key, Some((2, 1)));
        assert_eq!(r.battle.story_auto_skill_turn_key, None);
        let taps = taps.lock_or_recover();
        let expected = [ATTACK_BUTTON, SERVANT_SKILLS[0][0], ATTACK_BUTTON];
        assert_eq!(taps.len(), expected.len());
        assert!(taps
            .iter()
            .zip(expected)
            .all(|(&tap, point)| near(tap, point)));
    }

    #[test]
    fn story_auto_second_turn_logs_the_continuing_strategy() {
        let (mut r, _) = runner(true, vec![]);
        r.scenes = r.config.story_auto_scenes().unwrap();
        r.battle.current_turn_index = 1;
        assert!(normal_turn_for_current_state(&r.scenes, 0, 1).is_some_and(|(_, over)| over));
        assert_eq!(
            r.over_configured_turn_message("1/3"),
            "Battle 1 Turn 2 继续按主线通用自动打法出击 (画面场景: 1/3)"
        );
        r.enable_story_support_only_mode();
        assert_eq!(
            r.over_configured_turn_message("1/3"),
            "Battle 1 Turn 2 继续按仅限助战通用打法出击 (画面场景: 1/3)"
        );
    }

    #[test]
    fn overtime_log_distinguishes_story_fallback_from_normal_repeated_priority() {
        let (mut r, _) = runner(false, vec![]);
        r.scenes = crate::commands::projects::load_test_editor_waves();
        r.battle.current_scene_index = 2;
        r.battle.current_turn_index = 2;
        assert_eq!(
            r.over_configured_turn_message("3/3"),
            "Battle 3 Turn 3 超出配置，沿用最后 Turn 的攻击配置 (画面场景: 3/3)"
        );
        r.config.story_clear = true;
        assert_eq!(
            r.over_configured_turn_message("3/3"),
            "Battle 3 Turn 3 超出配置，切换剧情兜底自动打法（自动开技能 + 宝具优先） (画面场景: 3/3)"
        );
    }

    #[test]
    fn stuck_plain_story_turn_resubmits_cards_without_pre_attack_gauge() {
        use crate::commands::settings::NoblePhantasmDetectionMode::GaugeBeforeAttack;
        use serde_json::json;

        let (mut r, taps) = runner(false, vec![]);
        r.config.story_clear = true;
        r.config.noble_phantasm_detection_mode = GaugeBeforeAttack;
        r.scenes = crate::commands::projects::load_test_editor_waves();
        r.battle.current_scene_index = 2; // Intentional plain attack before the skill on turn 2.
        let sent = taps.clone();
        r.io = io::RunnerIo::Scripted(Box::new(SidecarClient::scripted(move |req| {
            match req["cmd"].as_str().unwrap() {
                "ocr_region" => Ok(json!({"fragments": []})),
                "probe_battle_ready" => {
                    Ok(json!({"ok": true, "attackFound": true, "menuFound": true}))
                }
                // The second set of cards is the one the game takes.
                "detect" if sent.lock_or_recover().len() < 8 => Ok(json!({"screen": "Attack"})),
                "detect" => Ok(json!({"screen": "Battle"})),
                "read_region_luma" => Ok(json!({"ok": true, "meanLuma": 120.0})),
                cmd => panic!("unexpected request {cmd}"),
            }
        })));
        r.touch.observe(Screen::Attack);
        r.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
        let picks = [0, 1, 2].map(|slot| Pick::Card {
            slot,
            point: Point::new(0.1 + f64::from(slot) * 0.2, 0.7),
            servant_id: None,
            suit: Some("a".into()),
            from_priority: None,
        });
        r.tap_picks("Attack", &picks, &[], &[None; 3]).unwrap();
        r.clock.sleep(ATTACK_SUBMISSION_STUCK_TIMEOUT);
        assert!(r.battle.pre_attack_nps.is_none());
        r.recover_stuck_attack_selection().unwrap();
        assert_eq!(*r.state.lock_or_recover(), RunnerState::Running);
        assert!(r.battle.awaiting_attack_resolution());
        // The retry was seen to leave the cards, so a stray frame starts anew.
        assert_eq!(r.battle.submitted_cards_stuck_since(), None);
        let taps = taps.lock_or_recover();
        assert_eq!(taps.len(), 8);
        assert!(near(taps[3], ATTACK_SCREEN_RETURN));
        assert!(near(taps[4], ATTACK_BUTTON));
        for (tap, pick) in taps[5..].iter().zip(picks) {
            assert!(matches!(pick, Pick::Card { point, .. } if near(*tap, point)));
        }
    }

    /// The game refuses the noble phantasm in seat 1 and takes the one in seat 2.
    #[test]
    fn only_noble_phantasms_the_game_took_are_remembered() {
        use serde_json::json;

        for wave in [Some(1), None] {
            let (mut r, _taps) = runner(false, vec![]);
            let mut refused = [true, false].into_iter();
            r.io = io::RunnerIo::Scripted(Box::new(SidecarClient::scripted(move |req| {
                match req["cmd"].as_str().unwrap() {
                    "ocr_region" => Ok(json!({"fragments": []})),
                    "detect" => Ok(json!({"screen": "Attack"})),
                    "read_region_luma" => Ok(json!({"ok": true, "meanLuma": 120.0})),
                    _ => Ok(json!({"ok": true, "found": refused.next().unwrap(), "x": 0.5, "y": 0.5,
                        "score": 1.0, "region": {"x": 0.4, "y": 0.4, "w": 0.2, "h": 0.2}})),
                }
            })));
            r.touch.observe(Screen::Attack);
            r.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
            let np = |slot| Pick::Np {
                slot,
                point: Point::new(0.3 + f64::from(slot) * 0.2, 0.3),
                from_priority: "np".into(),
            };
            let cards: Vec<CommandCardMatch> = serde_json::from_value(json!([0, 1].map(|slot| json!({
                "slot": slot, "suit": "a", "x": 0.2, "y": 0.7, "isStunned": false,
                "cardRegion": {"x": 0.1, "y": 0.6, "w": 0.1, "h": 0.2},
                "faceRegion": {"x": 0.1, "y": 0.6, "w": 0.1, "h": 0.1}
            }))))
            .unwrap();
            r.battle.last_screen_scene = wave;
            r.tap_picks("Attack", &[np(0), np(1)], &cards, &[None; 3]).unwrap();
            // Taken over on the card screen, the wave is not known yet.
            assert_eq!(r.battle.fought.pressed((0, 0)), wave.map(|_| [1].as_slice()));
        }
    }

    #[test]
    fn story_skips_unavailable_servant_and_mystic_skills_even_with_visible_attack() {
        let mut frames = vec![NOTICE, NOTICE, NOTICE, HUD];
        frames.extend([HUD; 8]);
        frames.extend([NOTICE, NOTICE, HUD, HUD]);
        let (mut r, taps) = runner(true, frames);
        r.auto_cast_story_support_only_skills().unwrap();
        let taps = taps.lock_or_recover();
        assert!(near(taps[0], SERVANT_SKILLS[0][0]));
        assert!(near(taps[1], CLOSE));
        assert!(near(taps[2], SERVANT_SKILLS[0][1]));
        assert!(near(
            taps[11],
            equipment_skill_position(Some("skill_1")).unwrap()
        ));
        assert!(near(taps[12], CLOSE));
        assert!(near(taps[13], EQUIPMENT_BUTTON));
        assert!(near(
            taps[14],
            equipment_skill_position(Some("skill_2")).unwrap()
        ));
        assert_eq!(taps.iter().filter(|&&p| near(p, CLOSE)).count(), 2);
    }

    #[test]
    fn story_never_taps_a_skill_the_servant_has_not_unlocked() {
        let locked = SERVANT_SKILLS[1][2];
        let (mut r, taps) = runner_with_locked(vec![HUD; 10], vec![locked]);
        r.auto_cast_story_support_only_skills().unwrap();
        let tapped = |point| taps.lock_or_recover().iter().any(|&tap| near(tap, point));
        assert!(!tapped(locked));
        for row in SERVANT_SKILLS {
            for skill in row.into_iter().filter(|&skill| skill != locked) {
                assert!(tapped(skill));
            }
        }

        // A first skill that cannot be read says nothing about the others.
        let row = SERVANT_SKILLS[1];
        let (mut r, taps) = runner_with_locked(vec![HUD; 11], row.to_vec());
        r.auto_cast_story_support_only_skills().unwrap();
        let tapped = |point| taps.lock_or_recover().iter().any(|&tap| near(tap, point));
        assert!(row.into_iter().all(tapped));
    }

    #[test]
    fn a_configured_story_skill_that_is_not_unlocked_is_skipped() {
        let turn: crate::BattleTurn = serde_json::from_value(serde_json::json!({
            "id": "t", "preparationActions": [
                {"id": "a", "type": "servant", "servant": "servant_1", "skill": "skill_3",
                    "target": "servant_2"},
                {"id": "b", "type": "servant", "servant": "servant_1", "skill": "skill_1"}
            ]
        }))
        .unwrap();
        let locked = SERVANT_SKILLS[0][2];
        let (mut r, taps) = runner_with_locked(vec![], vec![locked]);
        r.execute_turn_skills(&turn).unwrap();
        let taps = taps.lock_or_recover();
        assert!(near(taps[0], SERVANT_SKILLS[0][0]), "{taps:?}");
        assert!(!taps.iter().any(|&tap| near(tap, locked) || near(tap, SKILL_TARGETS[1])));
    }

    #[test]
    fn a_dead_recognition_process_does_not_count_a_skill_as_unlocked() {
        let (mut r, taps) = runner(true, vec![]);
        let cv = SidecarClient::scripted(|_| Err("broken pipe".into()));
        r.io = io::RunnerIo::Scripted(Box::new(cv));
        let error = r.servant_skill_locked(SERVANT_SKILLS[0][2]).unwrap_err();
        assert!(error.to_string().contains("broken pipe"));
        assert!(taps.lock_or_recover().is_empty());
    }

    #[test]
    fn story_stops_at_the_first_fatal_skill_probe_without_further_taps() {
        use crate::{automation_error::AutomationError, screen::CvError};
        use serde_json::json;
        for template in [true, false] {
            let (mut r, taps) = runner(true, vec![]);
            let cv = SidecarClient::scripted(move |req| match req["cmd"].as_str().unwrap() {
                "ocr_region" => Ok(json!({"fragments":[]})),
                "find_element_by_name" if template => Ok(json!({
                    "errorCode":"template_load_failed", "error":"broken template",
                    "templateKey":SKILL_TARGET_CLOSE_BUTTON_ELEMENT, "templatePath":"close.png"
                })),
                "find_element_by_name" => Err("broken pipe".into()),
                cmd => panic!("unexpected request {cmd}"),
            });
            r.io = io::RunnerIo::Scripted(Box::new(cv));
            let error = r.auto_cast_story_support_only_skills().unwrap_err();
            if template {
                assert!(matches!(
                    error,
                    AutomationError::Cv(CvError::TemplateLoad { .. })
                ));
            } else {
                assert!(error.to_string().contains("broken pipe"));
            }
            assert!(!r.sidecar().is_healthy());
            let taps = taps.lock_or_recover();
            assert_eq!(taps.len(), 1);
            assert!(near(taps[0], SERVANT_SKILLS[0][0]));
        }
    }

    #[test]
    fn slow_timeout_ocr_cannot_authorize_close_or_another_attack_after_deadline() {
        for frames in [
            vec!["slow:由于能量不足，无法使用技能|关闭"],
            vec!["slow:玛修"],
            vec![NOTICE, "slow:由于能量不足，无法使用技能|关闭"],
            vec![NOTICE, "slow-firewall"],
            vec![HUD, "slow-firewall"],
        ] {
            let (mut r, taps) = runner(false, frames.clone());
            r.handle_battle().unwrap();
            r.clock.sleep(ATTACK_SCREEN_WAIT_TIMEOUT);
            let error = r.handle_battle().unwrap_err();
            assert_eq!(
                error.to_string(),
                "反复点击攻击仍未进入指令卡画面，已保留现场",
                "{frames:?}"
            );
            assert!(r.battle_input_expired(r.battle.first_attack_tap.unwrap()));
            let taps = taps.lock_or_recover();
            assert_eq!(taps.len(), 1, "{frames:?}");
            assert!(near(taps[0], ATTACK_BUTTON));
        }
    }

    #[test]
    fn scripted_turn_does_not_recast_its_skill_after_timeout_recovery() {
        let (mut r, taps) = runner(false, vec![NOTICE, NOTICE, HUD]);
        r.config.servant_selections = vec![ServantSlotConfig {
            member_id: None,
            slot_index: 0,
            servant_id: 123,
        }];
        r.scenes = serde_json::from_value(serde_json::json!([{
            "id":"wave1", "turns":[{
                "id":"first",
                "preparationActions":[{"id":"skill","type":"servant","servant":"servant_1","skill":"skill_1"}],
                "attackPriority":[{"id":"np","card":"servant_1_np"}]
            }]
        }])).unwrap();
        r.handle_battle().unwrap();
        assert_eq!(r.battle.executed_turn_key, Some((0, 0)));
        r.clock.sleep(ATTACK_SCREEN_WAIT_TIMEOUT);
        r.handle_battle().unwrap();
        r.handle_battle().unwrap();
        let taps = taps.lock_or_recover();
        let expected = [SERVANT_SKILLS[0][0], ATTACK_BUTTON, CLOSE, ATTACK_BUTTON];
        assert_eq!(taps.len(), expected.len());
        assert!(taps
            .iter()
            .zip(expected)
            .all(|(&tap, point)| near(tap, point)));
        assert_eq!(r.battle.executed_turn_key, Some((0, 0)));
    }

    #[test]
    fn regular_battle_only_probes_on_timeout_and_reobserves_without_renewing_deadline() {
        let (mut r, taps) = runner(false, vec![NOTICE, NOTICE, HUD]);
        r.handle_battle().unwrap();
        let first = r.battle.first_attack_tap.unwrap();
        r.handle_battle().unwrap();
        assert_eq!(taps.lock_or_recover().len(), 1);
        r.clock.sleep(ATTACK_SCREEN_WAIT_TIMEOUT);
        r.handle_battle().unwrap();
        assert_eq!(r.battle.attack_screen_wait_started_at(), None);
        assert_eq!(r.battle.first_attack_tap, Some(first));
        assert_eq!(taps.lock_or_recover().len(), 2);
        assert!(near(taps.lock_or_recover()[1], CLOSE));
        r.handle_battle().unwrap();
        assert!(near(taps.lock_or_recover()[2], ATTACK_BUTTON));
        assert_eq!(r.battle.first_attack_tap, Some(first));
        r.clock.sleep(r.battle_input_budget());
        assert!(r
            .handle_battle()
            .unwrap_err()
            .to_string()
            .contains("反复点击攻击"));
        assert_eq!(taps.lock_or_recover().len(), 3);
    }

    #[test]
    fn timeout_without_a_notice_keeps_the_normal_retry_and_non_cn_skips_ocr() {
        for (server, frames) in [(Server::Cn, vec![HUD]), (Server::Jp, vec![])] {
            let (mut r, taps) = runner(false, frames);
            r.server = server;
            r.handle_battle().unwrap();
            r.clock.sleep(ATTACK_SCREEN_WAIT_TIMEOUT);
            r.handle_battle().unwrap();
            let taps = taps.lock_or_recover();
            assert_eq!(taps.len(), 2);
            assert!(taps.iter().all(|&p| near(p, ATTACK_BUTTON)));
        }
    }

    #[test]
    fn late_story_notice_does_not_replay_the_turn_after_recovery() {
        let mut frames = vec![HUD; 11];
        frames.extend([NOTICE, NOTICE, HUD]);
        let (mut r, taps) = runner(true, frames);
        r.handle_battle().unwrap();
        assert_eq!(r.battle.story_auto_skill_turn_key, Some((0, 0)));
        let before = taps.lock_or_recover().len();
        r.clock.sleep(ATTACK_SCREEN_WAIT_TIMEOUT);
        r.handle_battle().unwrap();
        r.handle_battle().unwrap();
        let taps = taps.lock_or_recover();
        assert_eq!(taps.len(), before + 2);
        assert!(near(taps[before], CLOSE));
        assert!(near(taps[before + 1], ATTACK_BUTTON));
        assert_eq!(r.battle.current_turn_index, 0);
    }

    #[test]
    fn unsafe_or_unconfirmed_notice_never_triggers_an_attack_or_second_close() {
        for (frames, closes) in [
            (vec!["无法使用技能|确定|关闭"], 0),
            (vec![NOTICE, "无法使用技能|取消|确定|关闭"], 0),
            (vec![NOTICE, HUD], 0),
            (vec![NOTICE; 5], 1),
            (vec![NOTICE, NOTICE, "error", "", "关闭"], 1),
        ] {
            let (mut r, taps) = runner(false, frames);
            r.handle_battle().unwrap();
            r.clock.sleep(ATTACK_SCREEN_WAIT_TIMEOUT);
            assert!(r.handle_battle().is_err());
            assert_eq!(taps.lock_or_recover().len(), 1 + closes);
        }
    }
}
