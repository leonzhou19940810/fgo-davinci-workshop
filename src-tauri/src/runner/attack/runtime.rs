//! Device-facing attack flow orchestration.
//!
//! Selection and condition policies remain in the parent module; this module
//! owns screen reads, taps, retries, and battle-state transitions.

use super::*;

impl Runner {
    pub(super) fn current_attack_requires_np_recognition(&self) -> bool {
        if self.advanced_mode {
            return self
                .advanced_scenes
                .get(self.battle.current_scene_index)
                .map(|scene| {
                    let prepared_turn_count = self
                        .battle
                        .advanced_turn_indices
                        .get(&self.battle.current_scene_index)
                        .copied()
                        .unwrap_or_default();
                    advanced_scene_requires_np_recognition(
                        scene,
                        !self.config.grand_servants.is_empty(),
                        grand_card_strategy_for_attack(
                            scene,
                            prepared_turn_count,
                            &self.config.grand_card_strategy,
                        ),
                    )
                })
                .unwrap_or(!self.config.grand_servants.is_empty());
        }

        if self.is_story_clear_overtime_turn() {
            return true;
        }

        normal_turn_for_current_scene(
            &self.scenes,
            self.battle.current_scene_index,
            self.battle.current_turn_index,
        )
        .is_some_and(battle_turn_requires_np_recognition)
    }

    pub(crate) fn execute_next_grand_turn_skills(
        &mut self,
        scene: &AdvancedBattleScene,
    ) -> AutomationResult<bool> {
        let scene_index = self.battle.current_scene_index;
        if !self.battle.advanced_startup_done.contains(&scene_index) {
            return Ok(true);
        }
        let completed_turn_count = *self
            .battle
            .advanced_turn_indices
            .get(&scene_index)
            .unwrap_or(&0);
        let Some(turn_actions) = advanced_turn_actions(scene, completed_turn_count) else {
            return Ok(true);
        };
        let executed_control_count = *self
            .battle
            .advanced_control_indices
            .get(&scene_index)
            .unwrap_or(&0);
        let startup_control_count = *self
            .battle
            .advanced_startup_control_indices
            .get(&scene_index)
            .unwrap_or(&executed_control_count);
        let active_actions = advanced_startup_flow_actions(
            scene,
            executed_control_count,
            startup_control_count,
            completed_turn_count,
            self.battle.advanced_auto_order_changes.get(&scene_index),
        );
        let (resolved_actions, _) = self.advanced_actions_and_members_after(
            active_actions.into_iter(),
            turn_actions.iter().cloned(),
        );
        let turn_number = completed_turn_count + 1;

        if !resolved_actions.is_empty() {
            self.emit("Battle", &format!("执行 Turn {turn_number} 技能"));
            let turn = BattleTurn {
                id: format!("{}_turn_{turn_number}", scene.id),
                preparation_actions: resolved_actions,
                servant_actions: Vec::new(),
                equipment_actions: Vec::new(),
                command_spell_actions: Vec::new(),
                enemy_target: None,
                attack_priority: Vec::new(),
                attack_mode: AttackMode::Normal,
                critical_strategy: CriticalAttackStrategy::default(),
                advanced_card_strategy: AdvancedCardStrategy::default(),
                card_combo: None,
            };
            if !self.execute_turn_skills(&turn)? {
                return Ok(false);
            }
        }

        self.battle
            .advanced_turn_indices
            .insert(scene_index, turn_number);
        Ok(true)
    }

    pub(crate) fn prepare_grand_startup_before_attack(
        &mut self,
        scene: &AdvancedBattleScene,
    ) -> AutomationResult<bool> {
        let scene_index = self.battle.current_scene_index;
        if self.battle.advanced_startup_done.contains(&scene_index) {
            return Ok(true);
        }
        let executed_control_count = *self
            .battle
            .advanced_control_indices
            .get(&scene_index)
            .unwrap_or(&0);
        let next_control_count = if executed_control_count < scene.control_actions.len() {
            executed_control_count + 1
        } else {
            executed_control_count
        };
        if executed_control_count < scene.control_actions.len() {
            self.emit(
                "Battle",
                &format!("无启动条件，执行本回合控制行动 {next_control_count}"),
            );
        } else {
            self.emit("Battle", "无启动条件，直接执行 Turn 1 技能");
        }
        let first_turn_actions = advanced_turn_actions(scene, 0).unwrap_or_default();
        let pending_actions = scene
            .control_actions
            .iter()
            .skip(executed_control_count)
            .take(next_control_count.saturating_sub(executed_control_count))
            .chain(first_turn_actions.iter())
            .cloned();
        let (startup_actions, _) = self.advanced_actions_and_members_after(
            scene
                .control_actions
                .iter()
                .take(executed_control_count)
                .cloned(),
            pending_actions,
        );
        self.battle
            .advanced_control_indices
            .insert(scene_index, next_control_count);
        self.battle
            .advanced_startup_control_indices
            .insert(scene_index, next_control_count);
        self.battle.advanced_startup_done.insert(scene_index);
        self.battle.advanced_turn_indices.insert(scene_index, 1);

        if startup_actions.is_empty() {
            return Ok(true);
        }
        let prep_turn = BattleTurn {
            id: scene.id.clone(),
            preparation_actions: startup_actions,
            servant_actions: Vec::new(),
            equipment_actions: Vec::new(),
            command_spell_actions: Vec::new(),
            enemy_target: None,
            attack_priority: Vec::new(),
            attack_mode: AttackMode::Normal,
            critical_strategy: CriticalAttackStrategy::default(),
            advanced_card_strategy: AdvancedCardStrategy::default(),
            card_combo: None,
        };
        if !self.execute_turn_skills(&prep_turn)? {
            return Ok(false);
        }
        self.emit("Battle", "Turn 1 技能完成，进入自动战斗");
        Ok(true)
    }

    fn story_overtime_attack_message(&self) -> &'static str {
        if self.config.story_universal_auto {
            "主线通用自动打法：全员可用宝具优先，随后按红>蓝>绿出卡"
        } else {
            "剧情长线兜底：全员可用宝具优先，随后按红>蓝>绿出卡"
        }
    }

    pub(crate) fn handle_attack(&mut self) -> AutomationResult<()> {
        if !battle_step!(
            self,
            "battle.speed_check",
            self.ensure_battle_speed_level_two()
        )? {
            return Ok(());
        }

        if self.advanced_mode {
            let party_ids = self
                .advanced_scenes
                .get(self.battle.current_scene_index)
                .filter(|scene| scene.rules.is_empty() || uses_advanced_strategy_flow(scene))
                .map(|scene| self.advanced_current_party_ids(scene))
                .unwrap_or_else(|| self.build_party_ids());
            let party_supports = self
                .advanced_scenes
                .get(self.battle.current_scene_index)
                .filter(|scene| scene.rules.is_empty() || uses_advanced_strategy_flow(scene))
                .map(|scene| {
                    let scene_index = self.battle.current_scene_index;
                    let executed_control_count = *self
                        .battle
                        .advanced_control_indices
                        .get(&scene_index)
                        .unwrap_or(&0);
                    if self.battle.advanced_startup_done.contains(&scene_index) {
                        let startup_control_count = *self
                            .battle
                            .advanced_startup_control_indices
                            .get(&scene_index)
                            .unwrap_or(&executed_control_count);
                        self.advanced_party_supports_after_startup_flow(
                            scene,
                            executed_control_count,
                            startup_control_count,
                        )
                    } else {
                        self.advanced_party_supports_after_control(scene, executed_control_count)
                    }
                })
                .unwrap_or_else(|| {
                    let (_, supports) = frontline_party_ids_and_supports(&frontline_party_members(
                        &self.build_full_party_members(),
                    ));
                    supports
                });
            let Some((cards, nps)) = self.read_attack_state(&party_ids, true, false)? else {
                return Ok(());
            };
            self.handle_advanced_attack(cards, nps, party_ids, party_supports)?;
            return Ok(());
        }

        let party_members = self.normal_current_party_members();
        let party_ids = std::array::from_fn(|index| {
            party_members[index]
                .as_ref()
                .and_then(|member| member.servant_id)
        });
        let party_supports = std::array::from_fn(|index| {
            party_members[index]
                .as_ref()
                .map(|member| member.is_support)
                .unwrap_or(false)
        });
        let current_turn = normal_turn_for_current_scene(
            &self.scenes,
            self.battle.current_scene_index,
            self.battle.current_turn_index,
        )
        .cloned();
        let combo = self.active_card_combo();
        let recognize_command_cards = normal_scenes_need_command_card_recognition(&self.scenes)
            || combo.is_some()
            || self.config.prefer_higher_critical_chance;
        let tolerate_missing_owners = current_turn
            .as_ref()
            .is_some_and(|turn| turn.attack_mode == AttackMode::Critical)
            || combo.is_some()
            || self.config.prefer_higher_critical_chance;
        let Some((cards, nps)) =
            self.read_attack_state(&party_ids, recognize_command_cards, tolerate_missing_owners)?
        else {
            return Ok(());
        };
        if self.is_story_clear_overtime_turn() {
            let fallback = story_generic_attack_priority("story_overtime");
            self.emit("Attack", self.story_overtime_attack_message());
            self.pick_and_tap_attack_cards(
                &cards,
                &nps,
                &party_ids,
                &party_supports,
                Some(&fallback),
                None,
            )?;
            return Ok(());
        }

        Ok(
            match current_turn
                .as_ref()
                .map(|turn| turn.attack_mode)
                .unwrap_or_default()
            {
                AttackMode::Normal => {
                    if combo.is_none() {
                        self.emit("Attack", "普通模式：按配置的攻击优先级选卡");
                    }
                    self.pick_and_tap_attack_cards(
                        &cards,
                        &nps,
                        &party_ids,
                        &party_supports,
                        None,
                        combo,
                    )?;
                }
                AttackMode::Critical => {
                    let strategy = current_turn
                        .as_ref()
                        .map(|turn| &turn.critical_strategy)
                        .cloned()
                        .unwrap_or_default();
                    let (picks, summary) = battle_step!(
                        self,
                        "battle.card_decision",
                        choose_critical_picks(&cards, &party_members, &strategy)
                    );
                    let selection = match summary.bonus {
                        Some(CriticalBonusType::MightyChain) => "精湛连携 +20% 暴击率",
                        Some(CriticalBonusType::QuickChain) => "迅击连携 +20% 暴击率",
                        Some(CriticalBonusType::QuickFirst) => "首张迅击 +20% 暴击率",
                        None => match summary.chain {
                            Some(CriticalChainType::Buster) => "力击连携",
                            Some(CriticalChainType::Arts) => "技击连携",
                            _ => "无额外暴击率加成",
                        },
                    };
                    self.emit(
                        "Attack",
                        &format!(
                            "暴击模式：{selection}，成员顺序 {}",
                            if summary.owner_labels.is_empty() {
                                "待补位".into()
                            } else {
                                summary.owner_labels.join(" → ")
                            }
                        ),
                    );
                    if summary.relaxed_alternation {
                        self.emit_warn(
                            "Attack",
                            &format!(
                                "暴击模式因{}，放宽相邻成员限制并补足选卡",
                                summary.relaxed_reason.unwrap_or("无法确认可交错的三张卡")
                            ),
                        );
                    }
                    self.tap_picks("Attack", &picks, &cards, &party_ids)?;
                }
                AttackMode::Advanced => {
                    let strategy = current_turn
                        .as_ref()
                        .map(|turn| &turn.advanced_card_strategy)
                        .cloned()
                        .unwrap_or_default();
                    let (picks, matched_rule) = battle_step!(
                        self,
                        "battle.card_decision",
                        choose_ordinary_advanced_picks_with_crit(
                            &cards,
                            &nps,
                            &party_members,
                            &strategy,
                            self.config.prefer_higher_critical_chance,
                        )
                    );
                    if let Some(rule) = matched_rule {
                        self.emit("Attack", &format!("高级模式：命中 {rule}"));
                    } else {
                        self.emit("Attack", "高级模式：无规则命中，按可行动卡从左至右补位");
                    }
                    self.tap_picks("Attack", &picks, &cards, &party_ids)?;
                }
            },
        )
    }

    // A valid Attack label can outlive a frozen card stream. Give each
    // recognition stage its own monotonic deadline, even when the screen
    // classifier never returns Unknown.
    pub(super) fn attack_read_expired(&self, start: Instant, what: &str) -> bool {
        if !self.battle_input_expired(start) {
            return false;
        }
        self.fail_action("Attack", what, "画面长时间未更新，已保留现场".into());
        true
    }

    pub(in crate::runner) fn ensure_battle_speed_level_two(&mut self) -> AutomationResult<bool> {
        const COOLDOWN: Duration = Duration::from_millis(1200);
        const MAX_TAPS: u32 = 3;
        let now = self.clock.now();
        let turn = (
            self.battle.current_scene_index,
            self.battle.current_turn_index,
        );
        let mut check = self
            .battle
            .speed_check
            .filter(|check| check.turn == turn)
            .unwrap_or(SpeedCheck {
                turn,
                started: now,
                next_tap: now,
                attempts: 0,
            });
        self.battle.speed_check = Some(check);
        let started = check.started;
        let deadline = started + self.battle_input_budget();
        let mut after = None;
        let mut unknown_since = None;
        loop {
            if self.is_cancelled() || self.attack_read_expired(started, "检测战斗速度") {
                return Ok(false);
            }
            let sample = match self.observations().speed_frame(after).recoverable()? {
                Ok(sample) => sample,
                Err(err) => {
                    self.fail_action("Attack", "检测战斗速度", err.to_string());
                    return Ok(false);
                }
            };
            if self.is_cancelled() || self.attack_read_expired(started, "检测战斗速度") {
                return Ok(false);
            }
            let now = self.clock.now();
            if let Some((id, screen, two, one)) = sample {
                after = Some(id);
                match screen {
                    Screen::Unknown => {
                        unknown_since.get_or_insert(now);
                    }
                    Screen::Attack if two => return Ok(true),
                    Screen::Attack => {
                        unknown_since = None;
                        if now >= started + COOLDOWN * MAX_TAPS && now >= check.next_tap {
                            self.emit_warn("Attack", "未能确认二倍速，按当前速度继续选卡。");
                            return Ok(true);
                        }
                        if one && check.attempts < MAX_TAPS && now >= check.next_tap {
                            if self.resume_pending() {
                                return Err(checkpoint::UNPROVEN.into());
                            }
                            let mut live = None;
                            let clock = &self.clock;
                            let sent = self.touch.retry_tap_if(
                                self.io.port(),
                                &self.cancel,
                                ATTACK_SCREEN_SPEED_BUTTON,
                                |port| {
                                    live = port.speed_frame(None)?;
                                    Ok(clock.now() < deadline
                                        && matches!(live, Some((_, Screen::Attack, false, true))))
                                },
                            )?;
                            if self.is_cancelled()
                                || self.attack_read_expired(started, "检测战斗速度")
                            {
                                return Ok(false);
                            }
                            if let Some((id, current, two, _)) = live {
                                after = Some(id);
                                match current {
                                    Screen::Attack if two => return Ok(true),
                                    Screen::Attack => {}
                                    Screen::Unknown => {
                                        unknown_since = Some(self.clock.now());
                                    }
                                    _ => return Ok(false),
                                }
                            }
                            if sent {
                                check.attempts += 1;
                                check.next_tap = self.clock.now() + COOLDOWN;
                                self.battle.speed_check = Some(check);
                                self.emit("Attack", "检测到战斗速度为一级，现在切换为二级。");
                            }
                        }
                    }
                    _ => return Ok(false),
                }
            }
            if unknown_since.is_some_and(|since| now >= since + Duration::from_millis(600)) {
                return Ok(false);
            }
            battle_step!(
                self,
                "battle.poll_wait",
                self.clock.sleep(SKILL_POLL_INTERVAL)
            );
        }
    }

    pub(crate) fn advanced_current_party_ids(
        &self,
        scene: &AdvancedBattleScene,
    ) -> [Option<u32>; 3] {
        let scene_index = self.battle.current_scene_index;
        let executed_control_count = *self
            .battle
            .advanced_control_indices
            .get(&scene_index)
            .unwrap_or(&0);
        if self.battle.advanced_startup_done.contains(&scene_index) {
            let startup_control_count = *self
                .battle
                .advanced_startup_control_indices
                .get(&scene_index)
                .unwrap_or(&executed_control_count);
            self.advanced_party_ids_after_startup_flow(
                scene,
                executed_control_count,
                startup_control_count,
            )
        } else {
            self.advanced_party_ids_after_control(scene, executed_control_count)
        }
    }
}

#[test]
fn story_attack_on_turn_two_reports_universal_auto_or_script_fallback() {
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    let mut config = RunConfig::from_project(&project);
    config.story_clear = true;
    config.story_universal_auto = true;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let mut runner = Runner::cancel_on_detection(config, &run);
    runner.scenes = runner.config.story_auto_scenes().unwrap();
    assert!(!runner.is_story_clear_overtime_turn());
    runner.battle.current_turn_index = 1;
    assert!(runner.is_story_clear_overtime_turn());
    assert_eq!(
        runner.story_overtime_attack_message(),
        "主线通用自动打法：全员可用宝具优先，随后按红>蓝>绿出卡"
    );
    runner.config.story_universal_auto = false;
    assert_eq!(
        runner.story_overtime_attack_message(),
        "剧情长线兜底：全员可用宝具优先，随后按红>蓝>绿出卡"
    );
}
