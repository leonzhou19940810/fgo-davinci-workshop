//! Execute a turn preparation sequence in its original order.

use super::*;

impl Runner {
    pub(crate) fn execute_turn_skills(&mut self, turn: &BattleTurn) -> AutomationResult<bool> {
        #[cfg(dev)]
        let _span = battle_span!(self, "battle.skills").entered();
        for action in turn_preparation_actions(turn) {
            if self.is_cancelled() {
                return Ok(false);
            }
            match action {
                Action::Servant {
                    servant,
                    servant_id,
                    skill,
                    skill_selection,
                    target,
                    target_servant_id,
                    ..
                } => {
                    let Some(pos) = skill_position(servant.as_deref(), skill.as_deref()) else {
                        continue;
                    };
                    let Some(skill_index) = skill
                        .as_deref()
                        .and_then(|value| parse_index(value, "skill_"))
                        .map(|index| index as u32)
                    else {
                        continue;
                    };
                    let action_label =
                        servant_skill_failure_label(servant.as_deref(), *servant_id, skill_index);
                    let target_pos = skill_target_position(target.as_deref());
                    let expectation =
                        skill_post_tap_expectation(skill_selection.as_ref(), target_pos, false);

                    self.emit_action(
                        "从者技能",
                        ActionLogMeta::ServantSkill {
                            servant_id: *servant_id,
                            skill_index,
                            target_servant_id: *target_servant_id,
                        },
                    );
                    let mut triggered = false;
                    let mut skipped = false;
                    for attempt in 0..=1 {
                        if attempt > 0 {
                            self.emit_warn("Battle", "技能点击未确认生效，重试一次");
                        }
                        let slot = self.skill_slot_luma(pos).map(|pre| (pos, pre));
                        if self.is_cancelled() {
                            return Ok(false);
                        }
                        self.emit_skill_tap_debug("点击从者技能", pos);
                        if !self.tap_at("Battle", pos) {
                            return Ok(self.fail_skill_execution(&action_label, "点击技能按钮失败"));
                        }
                        battle_step!(self, "battle.poll_wait", thread::sleep(SKILL_TAP_DELAY));
                        if self.is_cancelled() {
                            return Ok(false);
                        }
                        let outcome =
                            self.handle_skill_post_tap(&action_label, expectation, slot)?;
                        if outcome == SkillPostTapOutcome::Cancelled || self.is_cancelled() {
                            return Ok(false);
                        }
                        if outcome == SkillPostTapOutcome::NotObserved {
                            match decide_unavailable_skill_action(
                                self.config.story_clear,
                                attempt,
                                self.config.verify_skill_activation,
                            ) {
                                SkillUnavailableAction::SkipAndContinue => {
                                    skipped = true;
                                    triggered = true;
                                    self.recover_story_clear_unavailable_skill(
                                        &action_label,
                                        false,
                                    )?;
                                    break;
                                }
                                SkillUnavailableAction::RetryTap => continue,
                                SkillUnavailableAction::FailBattle => {
                                    return Ok(self.fail_skill_execution(
                                        &action_label,
                                        SKILL_ACTIVATION_NOT_OBSERVED_MESSAGE,
                                    ));
                                }
                            }
                        };
                        if matches!(outcome, SkillPostTapOutcome::AlreadyUsed) {
                            skipped = true;
                            triggered = true;
                            break;
                        }

                        if let Some(selection) = skill_selection {
                            if !self.execute_skill_selection(selection, &action_label) {
                                if self.config.story_clear {
                                    skipped = true;
                                    triggered = true;
                                    self.recover_story_clear_unavailable_skill(
                                        &action_label,
                                        false,
                                    )?;
                                    break;
                                }
                                return Ok(false);
                            }
                        }

                        if let Some(target_pos) = target_pos {
                            self.emit_debug("Battle", "等待目标选择框出现");
                            match self.wait_for_element_visible(
                                "Battle",
                                SKILL_TARGET_CLOSE_BUTTON_ELEMENT,
                                SKILL_WAIT_TIMEOUT,
                                "等待目标选择框出现…",
                                "等待目标选择框出现超时",
                            )? {
                                SkillWait::Cancelled => return Ok(false),
                                SkillWait::Ready => {}
                                SkillWait::TimedOut => {
                                    match decide_unavailable_skill_action(
                                        self.config.story_clear,
                                        attempt,
                                        self.config.verify_skill_activation,
                                    ) {
                                        SkillUnavailableAction::SkipAndContinue => {
                                            skipped = true;
                                            triggered = true;
                                            self.recover_story_clear_unavailable_skill(
                                                &action_label,
                                                false,
                                            )?;
                                            break;
                                        }
                                        SkillUnavailableAction::RetryTap => continue,
                                        SkillUnavailableAction::FailBattle => {
                                            return Ok(self.fail_skill_execution(
                                                &action_label,
                                                "等待目标选择框出现超时",
                                            ));
                                        }
                                    }
                                }
                            }

                            self.emit_skill_tap_debug("点击技能目标", target_pos);
                            if !self.tap_at("Battle", target_pos) {
                                return Ok(
                                    self.fail_skill_execution(&action_label, "点击技能目标失败")
                                );
                            }
                            self.emit_debug("Battle", "等待目标选择框关闭");
                            match self.wait_for_element_hidden(
                                "Battle",
                                SKILL_TARGET_CLOSE_BUTTON_ELEMENT,
                                SKILL_WAIT_TIMEOUT,
                                "等待目标选择框关闭…",
                                "等待目标选择框关闭超时",
                            )? {
                                SkillWait::Cancelled => return Ok(false),
                                SkillWait::Ready => {}
                                SkillWait::TimedOut => {
                                    if self.config.story_clear {
                                        skipped = true;
                                        triggered = true;
                                        self.recover_story_clear_unavailable_skill(
                                            &action_label,
                                            false,
                                        )?;
                                        break;
                                    }
                                    return Ok(self.fail_skill_execution(
                                        &action_label,
                                        "等待目标选择框关闭超时",
                                    ));
                                }
                            }
                        } else if !(matches!(expectation, SkillPostTapExpectation::ActivationStart)
                            && outcome == SkillPostTapOutcome::ProceedWithoutDialog)
                        {
                            match self.wait_for_skill_activation_start(slot)? {
                                SkillPostTapOutcome::Cancelled => return Ok(false),
                                SkillPostTapOutcome::AlreadyUsed => {
                                    skipped = true;
                                    triggered = true;
                                    break;
                                }
                                SkillPostTapOutcome::NotObserved => {}
                                _ => {
                                    triggered = true;
                                    break;
                                }
                            }
                            if self.config.story_clear {
                                skipped = true;
                                triggered = true;
                                self.recover_story_clear_unavailable_skill(&action_label, false)?;
                                break;
                            }
                            if attempt == 0 {
                                continue;
                            }
                            return Ok(self.fail_skill_execution(
                                &action_label,
                                SKILL_ACTIVATION_NOT_OBSERVED_MESSAGE,
                            ));
                        }
                        triggered = true;
                        break;
                    }
                    if !triggered {
                        return Ok(self.fail_skill_execution(
                            &action_label,
                            SKILL_ACTIVATION_NOT_OBSERVED_MESSAGE,
                        ));
                    }
                    if skipped {
                        continue;
                    }

                    if !self.skip_after_confirmed_skill() {
                        return Ok(self.fail_skill_execution(&action_label, "技能加速失败"));
                    }

                    // Skill animation (cut-in, buff effect, etc.) hides the
                    // attack button. Wait for it to reappear before firing
                    // the next skill, otherwise rapid taps land on nothing
                    // or, worse, on whatever overlay is currently shown.
                    if !self.finish_skill_animation(&action_label)? {
                        return Ok(false);
                    }
                }
                Action::Equipment {
                    skill,
                    target,
                    target_servant_id,
                    order_change,
                    ..
                } => {
                    let Some(pos) = equipment_skill_position(skill.as_deref()) else {
                        continue;
                    };
                    let Some(skill_index) = skill
                        .as_deref()
                        .and_then(|value| parse_index(value, "skill_"))
                        .map(|index| index as u32)
                    else {
                        continue;
                    };
                    let action_label =
                        equipment_skill_failure_label(skill_index, order_change.is_some());

                    self.emit("Battle", "打开御主技能面板");
                    self.emit_skill_tap_debug("点击御主技能面板", EQUIPMENT_BUTTON);
                    if !self.tap_at("Battle", EQUIPMENT_BUTTON) {
                        return Ok(self.fail_skill_execution(&action_label, "打开御主技能面板失败"));
                    }
                    battle_step!(self, "battle.poll_wait", thread::sleep(ACTION_DELAY));
                    if self.is_cancelled() {
                        return Ok(false);
                    }

                    self.emit_action(
                        "御主技能",
                        ActionLogMeta::EquipmentSkill {
                            skill_index,
                            target_servant_id: *target_servant_id,
                        },
                    );
                    if let Some(change) = order_change {
                        self.emit_skill_tap_debug("点击御主技能", pos);
                        if !self.tap_at("Battle", pos) {
                            return Ok(self.fail_skill_execution(&action_label, "点击御主技能失败"));
                        }
                        battle_step!(self, "battle.poll_wait", thread::sleep(SKILL_TAP_DELAY));
                        if self.is_cancelled() {
                            return Ok(false);
                        }
                        let outcome = self.handle_skill_post_tap(
                            &action_label,
                            SkillPostTapExpectation::OrderChange,
                            None,
                        )?;
                        if outcome == SkillPostTapOutcome::Cancelled || self.is_cancelled() {
                            return Ok(false);
                        }
                        if outcome == SkillPostTapOutcome::NotObserved {
                            if self.config.story_clear {
                                self.recover_story_clear_unavailable_skill(&action_label, true)?;
                                self.emit_warn(
                                    "Battle",
                                    "剧情模式换人技能未触发，中止本回合剩余依赖换人的预设指令并切换通用宝具优先打法",
                                );
                                self.enable_story_support_only_mode();
                                break;
                            }
                            return Ok(self.fail_skill_execution(
                                &action_label,
                                SKILL_ACTIVATION_NOT_OBSERVED_MESSAGE,
                            ));
                        };
                        if matches!(outcome, SkillPostTapOutcome::AlreadyUsed) {
                            if self.config.story_clear {
                                self.emit_warn(
                                    "Battle",
                                    "剧情模式换人技能已使用，中止本回合剩余依赖换人的预设指令并切换通用宝具优先打法",
                                );
                                self.enable_story_support_only_mode();
                                break;
                            }
                            continue;
                        }
                        if self.is_cancelled() {
                            return Ok(false);
                        }
                        if !self.execute_order_change(change)? {
                            if self.is_cancelled() {
                                return Ok(false);
                            }
                            if self.config.story_clear {
                                self.recover_story_clear_unavailable_skill(&action_label, true)?;
                                self.emit_warn(
                                    "Battle",
                                    "剧情模式换人执行未完成，中止本回合剩余依赖换人的预设指令并切换通用宝具优先打法",
                                );
                                self.enable_story_support_only_mode();
                                break;
                            }
                            return Ok(
                                self.fail_skill_execution(&action_label, "Order Change 执行失败")
                            );
                        }
                        if !self.finish_skill_animation(&action_label)? {
                            return Ok(false);
                        }
                        battle_step!(
                            self,
                            "battle.poll_wait",
                            thread::sleep(ORDER_CHANGE_EXTRA_SETTLE)
                        );
                    } else {
                        let target_pos = skill_target_position(target.as_deref());
                        let expectation = skill_post_tap_expectation(None, target_pos, false);
                        let mut triggered = false;
                        let mut skipped = false;
                        for attempt in 0..=1 {
                            if self.is_cancelled() {
                                return Ok(false);
                            }
                            if attempt > 0 {
                                self.emit_warn("Battle", "技能点击未确认生效，重试一次");
                            }
                            self.emit_skill_tap_debug("点击御主技能", pos);
                            if !self.tap_at("Battle", pos) {
                                return Ok(
                                    self.fail_skill_execution(&action_label, "点击御主技能失败")
                                );
                            }
                            battle_step!(self, "battle.poll_wait", thread::sleep(SKILL_TAP_DELAY));
                            if self.is_cancelled() {
                                return Ok(false);
                            }
                            let outcome =
                                self.handle_skill_post_tap(&action_label, expectation, None)?;
                            if outcome == SkillPostTapOutcome::Cancelled || self.is_cancelled() {
                                return Ok(false);
                            }
                            if outcome == SkillPostTapOutcome::NotObserved {
                                if self.config.story_clear {
                                    skipped = true;
                                    triggered = true;
                                    self.recover_story_clear_unavailable_skill(
                                        &action_label,
                                        true,
                                    )?;
                                    break;
                                }
                                if attempt == 0 && self.config.verify_skill_activation {
                                    continue;
                                }
                                return Ok(self.fail_skill_execution(
                                    &action_label,
                                    SKILL_ACTIVATION_NOT_OBSERVED_MESSAGE,
                                ));
                            };
                            if matches!(outcome, SkillPostTapOutcome::AlreadyUsed) {
                                skipped = true;
                                triggered = true;
                                break;
                            }

                            if let Some(target_pos) = target_pos {
                                self.emit_debug("Battle", "等待目标选择框出现");
                                match self.wait_for_element_visible(
                                    "Battle",
                                    SKILL_TARGET_CLOSE_BUTTON_ELEMENT,
                                    SKILL_WAIT_TIMEOUT,
                                    "等待目标选择框出现…",
                                    "等待目标选择框出现超时",
                                )? {
                                    SkillWait::Cancelled => return Ok(false),
                                    SkillWait::Ready => {}
                                    SkillWait::TimedOut => {
                                        if self.config.story_clear {
                                            skipped = true;
                                            triggered = true;
                                            self.recover_story_clear_unavailable_skill(
                                                &action_label,
                                                true,
                                            )?;
                                            break;
                                        }
                                        if attempt == 0 && self.config.verify_skill_activation {
                                            continue;
                                        }
                                        return Ok(self.fail_skill_execution(
                                            &action_label,
                                            "等待目标选择框出现超时",
                                        ));
                                    }
                                }

                                self.emit_skill_tap_debug("点击技能目标", target_pos);
                                if !self.tap_at("Battle", target_pos) {
                                    return Ok(self
                                        .fail_skill_execution(&action_label, "点击技能目标失败"));
                                }
                                self.emit_debug("Battle", "等待目标选择框关闭");
                                match self.wait_for_element_hidden(
                                    "Battle",
                                    SKILL_TARGET_CLOSE_BUTTON_ELEMENT,
                                    SKILL_WAIT_TIMEOUT,
                                    "等待目标选择框关闭…",
                                    "等待目标选择框关闭超时",
                                )? {
                                    SkillWait::Cancelled => return Ok(false),
                                    SkillWait::Ready => {}
                                    SkillWait::TimedOut => {
                                        if self.config.story_clear {
                                            skipped = true;
                                            triggered = true;
                                            self.recover_story_clear_unavailable_skill(
                                                &action_label,
                                                true,
                                            )?;
                                            break;
                                        }
                                        return Ok(self.fail_skill_execution(
                                            &action_label,
                                            "等待目标选择框关闭超时",
                                        ));
                                    }
                                }
                            } else if !(matches!(
                                expectation,
                                SkillPostTapExpectation::ActivationStart
                            ) && outcome == SkillPostTapOutcome::ProceedWithoutDialog)
                            {
                                match self.wait_for_skill_activation_start(None)? {
                                    SkillPostTapOutcome::Cancelled => return Ok(false),
                                    SkillPostTapOutcome::NotObserved => {}
                                    _ => {
                                        triggered = true;
                                        break;
                                    }
                                }
                                if self.config.story_clear {
                                    skipped = true;
                                    triggered = true;
                                    self.recover_story_clear_unavailable_skill(
                                        &action_label,
                                        true,
                                    )?;
                                    break;
                                }
                                if attempt == 0 {
                                    continue;
                                }
                                return Ok(self.fail_skill_execution(
                                    &action_label,
                                    SKILL_ACTIVATION_NOT_OBSERVED_MESSAGE,
                                ));
                            }
                            triggered = true;
                            break;
                        }
                        if !triggered {
                            return Ok(self.fail_skill_execution(
                                &action_label,
                                SKILL_ACTIVATION_NOT_OBSERVED_MESSAGE,
                            ));
                        }
                        if skipped {
                            continue;
                        }
                    }

                    if order_change.is_none() {
                        if !self.skip_after_confirmed_skill() {
                            return Ok(self.fail_skill_execution(&action_label, "技能加速失败"));
                        }
                        if !self.finish_skill_animation(&action_label)? {
                            return Ok(false);
                        }
                    }
                }
                // Command Spell (令咒) walks four full-screen modals:
                // button → spell row → 决定 confirm → ally target picker,
                // settling between each step because each tap pops or
                // pushes a modal.
                Action::CommandSpell {
                    spell,
                    target,
                    target_servant_id,
                    ..
                } => {
                    if !command_spell_allowed(&self.config) {
                        self.emit_warn(
                            "Battle",
                            "0 AP 章节/剧情首通模式禁止使用令咒，已跳过该令咒指令",
                        );
                        continue;
                    }
                    let Some(option_idx) = command_spell_index(spell.as_deref()) else {
                        continue;
                    };
                    let Some(target_pos) = skill_target_position(target.as_deref()) else {
                        continue;
                    };
                    let action_label =
                        command_spell_failure_label(spell.as_deref().unwrap_or_default());

                    self.emit_action(
                        "使用令咒",
                        ActionLogMeta::CommandSpell {
                            spell: spell.clone().unwrap_or_default(),
                            target_servant_id: *target_servant_id,
                        },
                    );
                    if !self.tap_at("Battle", COMMAND_SPELL_BUTTON) {
                        return Ok(self.fail_skill_execution(&action_label, "点击令咒按钮失败"));
                    }
                    battle_step!(
                        self,
                        "battle.poll_wait",
                        thread::sleep(COMMAND_SPELL_DIALOG_SETTLE)
                    );

                    if !self.tap_at("Battle", COMMAND_SPELL_OPTIONS[option_idx]) {
                        return Ok(self.fail_skill_execution(&action_label, "选择令咒行动失败"));
                    }
                    battle_step!(
                        self,
                        "battle.poll_wait",
                        thread::sleep(COMMAND_SPELL_DIALOG_SETTLE)
                    );

                    self.emit("Battle", "确认令咒");
                    if !self.tap_at("Battle", COMMAND_SPELL_CONFIRM) {
                        return Ok(self.fail_skill_execution(&action_label, "确认令咒失败"));
                    }
                    battle_step!(
                        self,
                        "battle.poll_wait",
                        thread::sleep(COMMAND_SPELL_DIALOG_SETTLE)
                    );

                    self.emit_debug("Battle", "等待令咒目标选择框出现");
                    match self.wait_for_element_visible(
                        "Battle",
                        COMMAND_SPELL_CLOSE_BUTTON_ELEMENT,
                        SKILL_WAIT_TIMEOUT,
                        "等待令咒目标选择框出现…",
                        "等待令咒目标选择框出现超时",
                    )? {
                        SkillWait::Cancelled => return Ok(false),
                        SkillWait::Ready => {}
                        SkillWait::TimedOut => {
                            return Ok(self.fail_skill_execution(
                                &action_label,
                                "等待令咒目标选择框出现超时",
                            ));
                        }
                    }

                    if !self.tap_at("Battle", target_pos) {
                        return Ok(self.fail_skill_execution(&action_label, "点击令咒目标失败"));
                    }
                    self.emit_debug("Battle", "等待令咒目标选择框关闭");
                    match self.wait_for_element_hidden(
                        "Battle",
                        COMMAND_SPELL_CLOSE_BUTTON_ELEMENT,
                        SKILL_WAIT_TIMEOUT,
                        "等待令咒目标选择框关闭…",
                        "等待令咒目标选择框关闭超时",
                    )? {
                        SkillWait::Cancelled => return Ok(false),
                        SkillWait::Ready => {}
                        SkillWait::TimedOut => {
                            return Ok(self.fail_skill_execution(
                                &action_label,
                                "等待令咒目标选择框关闭超时",
                            ));
                        }
                    }

                    self.skip_after_skill()?;

                    if !self.finish_skill_animation(&action_label)? {
                        return Ok(false);
                    }
                }
                Action::EnemyTarget { target, .. } => {
                    self.select_enemy_target(target.as_deref())?;
                }
            }
        }
        Ok(!self.is_cancelled())
    }
}
