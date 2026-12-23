//! Command Spell button, row, confirmation and ally target. Only this path
//! can declare a spell intent to the input firewall.
use super::*;
use crate::runner::click_firewall::{Gesture, Intent};

impl Runner {
    pub(super) fn execute_command_spell(
        &mut self,
        spell: Option<&str>,
        target: Option<&str>,
        target_servant_id: Option<u32>,
    ) -> AutomationResult<bool> {
        if !command_spell_allowed(&self.config) {
            self.emit_warn(
                "Battle",
                "当前任务禁止使用令咒，已跳过该令咒指令",
            );
            return Ok(true);
        }
        let Some(option_idx) = command_spell_index(spell) else {
            return Ok(true);
        };
        let Some(target_pos) = skill_target_position(target) else {
            return Ok(true);
        };
        let action_label = command_spell_failure_label(spell.unwrap_or_default());

        self.emit_action(
            "使用令咒",
            ActionLogMeta::CommandSpell {
                spell: spell.unwrap_or_default().to_owned(),
                target_servant_id,
            },
        );
        if !self.send_gesture(
            "Battle",
            "点击",
            Gesture::Tap(COMMAND_SPELL_BUTTON),
            Intent::Spell,
        ) {
            return Ok(self.fail_skill_execution(&action_label, "点击令咒按钮失败"));
        }
        battle_step!(
            self,
            "battle.poll_wait",
            self.clock.sleep(COMMAND_SPELL_DIALOG_SETTLE)
        );

        if !self.send_gesture(
            "Battle",
            "点击",
            Gesture::Tap(COMMAND_SPELL_OPTIONS[option_idx]),
            Intent::Spell,
        ) {
            return Ok(self.fail_skill_execution(&action_label, "选择令咒行动失败"));
        }
        battle_step!(
            self,
            "battle.poll_wait",
            self.clock.sleep(COMMAND_SPELL_DIALOG_SETTLE)
        );

        self.emit("Battle", "确认令咒");
        if !self.send_gesture(
            "Battle",
            "点击",
            Gesture::Tap(COMMAND_SPELL_CONFIRM),
            Intent::Spell,
        ) {
            return Ok(self.fail_skill_execution(&action_label, "确认令咒失败"));
        }
        battle_step!(
            self,
            "battle.poll_wait",
            self.clock.sleep(COMMAND_SPELL_DIALOG_SETTLE)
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
                return Ok(self.fail_skill_execution(&action_label, "等待令咒目标选择框出现超时"));
            }
        }

        if !self.send_gesture("Battle", "点击", Gesture::Tap(target_pos), Intent::Spell) {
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
                return Ok(self.fail_skill_execution(&action_label, "等待令咒目标选择框关闭超时"));
            }
        }

        if !self.skip_after_confirmed_skill() {
            return Ok(self.fail_skill_execution(&action_label, "令咒加速失败"));
        }
        if !self.finish_skill_animation(&action_label)? {
            return Ok(false);
        }
        Ok(!self.is_cancelled())
    }
}
