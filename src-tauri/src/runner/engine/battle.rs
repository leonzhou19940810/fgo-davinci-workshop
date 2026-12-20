use super::*;

#[derive(Default)]
pub(super) struct NetworkRetry {
    attempts: u8,
    probe_after_miss: Option<Instant>,
    cooldown_until: Option<Instant>,
}

impl NetworkRetry {
    pub(super) fn cooling_down(&self, now: Instant) -> bool {
        self.cooldown_until.is_some_and(|at| now < at)
    }
}

impl Runner {
    // -- battle screen handlers ----------------------------------------------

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
    /// Keep the normal screen router from treating them as fresh setup pages.
    pub(super) fn handle_battle_load_screen(
        &mut self,
        screen: Screen,
        retry: &mut NetworkRetry,
    ) -> AutomationResult<bool> {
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
                    false
                }
                BattleLoadGate::Waiting => {
                    if matches!(observation, BattleFlowEvent::BattleLoadObserved { elapsed, .. }
                        if elapsed >= Duration::from_secs(3))
                        && self.handle_network_retry(screen, retry)?
                            != click_firewall::NetworkRetryAction::NoMatch
                    {
                        return Ok(true);
                    }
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

    fn opening_actionable(&mut self, raid_opening: bool) -> AutomationResult<bool> {
        if raid_opening {
            // A remaining-kills overlay can leave Attack visible. An already
            // hidden menu cannot prove a subsequent skill tap started casting.
            return Ok(self
                .observations()
                .battle_ready()
                .recoverable()?
                .is_ok_and(|(attack, menu)| attack && menu));
        }
        Ok(self
            .observations()
            .element(BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)
            .recoverable()?
            .is_ok_and(|m| m.found))
    }

    pub(in crate::runner) fn handle_battle(&mut self) -> AutomationResult<()> {
        if self
            .battle
            .first_attack_tap
            .is_some_and(|start| self.battle_input_expired(start))
        {
            return Err("反复点击攻击仍未进入指令卡画面，已保留现场".into());
        }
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
                self.emit_warn("Battle", "等待指令卡画面超时，恢复 Battle 处理");
            }
            AttackScreenWaitGate::NotWaiting => {}
        }

        // Check if the attack button is present (our turn to act)
        let raid_opening = self.server == Server::Cn
            && self.bond_route.as_ref().is_some_and(|r| r.is_raid())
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
            // Keep long NP cinematics within the existing loading allowance.
            let budget = unknown_screen_budget(
                self.config.unknown_screen_timeout_count,
                false,
                self.config.chapter_clear,
            )
            .max(Duration::from_secs(90));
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
            return Ok(());
        }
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
        let requires_initial_scene =
            !self.advanced_mode && !self.scenes.is_empty() && !self.config.story_auto_battle();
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
                self.battle.story_overtime_target_turn_key = Some(turn_key);
                if self.is_cancelled()
                    || matches!(*self.state.lock_or_recover(), RunnerState::Error { .. })
                {
                    return Ok(());
                }
            }
            let should_cast = self
                .config
                .story_cast_on_turn(self.battle.current_turn_index, overtime_offset);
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
