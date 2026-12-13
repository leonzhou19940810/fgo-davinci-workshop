use super::*;

impl Runner {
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
        self.scenes = crate::runner::story_support_only_scenes();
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
                    self.clock.sleep(ACTION_DELAY);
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
                        self.clock.sleep(Duration::from_millis(900));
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
                            self.clock.sleep(Duration::from_millis(900));
                            return Ok(true);
                        }
                    }
                }
            }
        }
        Ok(false)
    }

    pub(super) fn auto_cast_story_support_only_skills(&mut self) -> AutomationResult<()> {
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
                self.clock.sleep(Duration::from_millis(380));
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
                            self.clock.sleep(Duration::from_millis(380));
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
                            self.clock.sleep(Duration::from_millis(350));
                        }
                    }
                }
                // Wait briefly for skill animation to finish and Attack button to return.
                let wait_start = self.clock.now();
                let mut last_skip = self.clock.now();
                while self.clock.elapsed(wait_start) < Duration::from_secs(6) {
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
                            self.clock.sleep(Duration::from_millis(350));
                            continue;
                        }
                    }
                    if self.clock.elapsed(last_skip) >= Duration::from_millis(900) {
                        let _ = self.tap_skip_animation_button("自动技能动画跳过");
                        last_skip = self.clock.now();
                    }
                    self.clock.sleep(Duration::from_millis(250));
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
            self.clock.sleep(Duration::from_millis(450));
            if self.is_cancelled() {
                return Ok(());
            }
            if !self.tap_at("Battle", pos) {
                return Ok(());
            }
            self.clock.sleep(Duration::from_millis(380));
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
                        self.clock.sleep(Duration::from_millis(380));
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
                        self.clock.sleep(Duration::from_millis(350));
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
                    self.clock.sleep(Duration::from_millis(350));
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
                let wait_start = self.clock.now();
                let mut last_skip = self.clock.now();
                while self.clock.elapsed(wait_start) < Duration::from_secs(6) {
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
                    if self.clock.elapsed(last_skip) >= Duration::from_millis(900) {
                        let _ = self.tap_skip_animation_button("自动御主技能动画跳过");
                        last_skip = self.clock.now();
                    }
                    self.clock.sleep(Duration::from_millis(250));
                }
            } else {
                // Skill was on cooldown or absent; close the Master Skill drawer cleanly.
                let _ = self.tap_at("Battle", EQUIPMENT_BUTTON);
                self.clock.sleep(Duration::from_millis(350));
            }
        }
        Ok(())
    }

    pub(in crate::runner) fn handle_story_clear_in_run_story(&mut self) -> AutomationResult<bool> {
        const MAX_IN_RUN_STORY_STEPS: u32 = 32;
        // Same threshold as the chapter-clear story phase before it picks an option.
        const IN_RUN_SKIPS_BEFORE_CHOICE: u32 = 3;
        // Try all 3 option positions (2-option and 3-option prompts) twice within cap.
        const MAX_IN_RUN_CHOICE_TAPS: u32 = 6;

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
            .observations()
            .element("InterludeStory", "skip_confirm")
            .recoverable()?
        {
            if confirm.found {
                self.battle.story_in_run_skip_stalls = 0;
                self.battle.story_in_run_choice_taps = 0;
                if let Ok(yes) = self
                    .observations()
                    .element("InterludeStory", "skip_yes")
                    .recoverable()?
                {
                    if yes.found {
                        self.emit("StoryClear", "确认跳过战斗前/中段剧情");
                        let _ = self.tap_at("StoryClear", Point::new(yes.x, yes.y));
                        self.clock.sleep(ACTION_DELAY);
                        return Ok(false);
                    }
                }
            }
        }
        if let Ok(skip) = self
            .observations()
            .element("InterludeStory", "skip")
            .recoverable()?
        {
            if skip.found {
                // Skip stops responding while a branch choice (such as a pre-battle
                // buff pick) waits for an answer. Pick an option the way the
                // story phase does, and pause only if picking does not help either.
                if self.battle.story_in_run_skip_stalls >= IN_RUN_SKIPS_BEFORE_CHOICE {
                    // At some resolutions the confirm title is missed while its
                    // `是` button still matches. Never mistake that dialog for a
                    // choice: answer it once its text proves it is the skip prompt
                    // or a zero-cost pre-battle support/buff confirmation.
                    let yes = self
                        .observations()
                        .element("InterludeStory", "skip_yes")
                        .recoverable()?
                        .ok()
                        .filter(|m| m.found);
                    if let Some(yes) = yes {
                        let prompt = self
                            .observations()
                            .ocr(STORY_SKIP_CONFIRM_BODY_AREA)
                            .recoverable()?
                            .map(|r| r.full_text.replace(' ', ""))
                            .unwrap_or_default();
                        let upper = prompt.to_uppercase();
                        let has_forbidden_resource_or_danger = [
                            "圣晶石",
                            "令咒",
                            "苹果",
                            "果实",
                            "行动力",
                            "体力",
                            "AP",
                            "消耗",
                            "消费",
                            "购买",
                            "撤退",
                            "续关",
                            "败北",
                        ]
                        .iter()
                        .any(|w| upper.contains(w));
                        let safe_skip_confirm =
                            !has_forbidden_resource_or_danger && prompt.contains("跳过");
                        let safe_support_confirm = !has_forbidden_resource_or_danger
                            && (prompt.contains("援护")
                                || prompt.contains("支援")
                                || prompt.contains("强化"));
                        if safe_skip_confirm || safe_support_confirm {
                            self.battle.story_in_run_skip_stalls = 0;
                            self.battle.story_in_run_choice_taps = 0;
                            self.emit(
                                "StoryClear",
                                if safe_skip_confirm {
                                    "确认跳过战斗前/中段剧情"
                                } else {
                                    "确认战前无消耗支援/援护选项"
                                },
                            );
                            let _ = self.tap_at("StoryClear", Point::new(yes.x, yes.y));
                            self.clock.sleep(ACTION_DELAY);
                        } else {
                            self.emit("StoryClear", "剧情中出现未识别的确认框，等待画面稳定…");
                        }
                        return Ok(false);
                    }
                    if self.battle.story_in_run_choice_taps >= MAX_IN_RUN_CHOICE_TAPS {
                        self.fail_action(
                            "StoryClear",
                            "跳过战前剧情",
                            "战前剧情的分支选项自动选择后仍未继续，已安全暂停".into(),
                        );
                        return Ok(true);
                    }
                    let option = STORY_CHOICE_POINTS[self.battle.story_in_run_choice_taps as usize
                        % STORY_CHOICE_POINTS.len()];
                    self.battle.story_in_run_choice_taps += 1;
                    self.battle.story_in_run_skip_stalls = 0;
                    self.emit("StoryClear", "检测到战前剧情分支选项，自动选择后继续跳过");
                    let _ = self.tap_at("StoryClear", option);
                    self.clock.sleep(ACTION_DELAY);
                    return Ok(false);
                }
                self.battle.story_in_run_skip_stalls =
                    self.battle.story_in_run_skip_stalls.saturating_add(1);
                self.emit("StoryClear", "跳过战斗前/中段剧情");
                let _ = self.tap_at("StoryClear", Point::new(skip.x, skip.y));
                self.clock.sleep(ACTION_DELAY);
                return Ok(false);
            }
        }
        self.emit("StoryClear", "等待剧情跳过按钮就绪…");
        Ok(false)
    }

    /// Advance one line of a story dialogue box that has no top-right `跳过`.
    /// Checks the cheap control-column template first (`InterludeStory/dialogue`),
    /// with an optional right-column OCR fallback (`记录`+`自动`) when non-standard
    /// emulator scaling lowers template score, and always rules out modals/prompts.
    pub(in crate::runner) fn advance_story_clear_dialogue(&mut self) -> AutomationResult<bool> {
        self.advance_story_clear_dialogue_inner(true)
    }

    pub(in crate::runner) fn advance_story_clear_dialogue_with_ocr_fallback(
        &mut self,
        allow_ocr_fallback: bool,
    ) -> AutomationResult<bool> {
        self.advance_story_clear_dialogue_inner(allow_ocr_fallback)
    }

    fn advance_story_clear_dialogue_inner(
        &mut self,
        allow_ocr_fallback: bool,
    ) -> AutomationResult<bool> {
        const MAX_IN_RUN_DIALOGUE_TAPS: u32 = 40;
        const RIGHT_CONTROLS_AREA: crate::screen::NormRect = crate::screen::NormRect {
            x: 0.91,
            y: 0.74,
            w: 0.08,
            h: 0.19,
        };

        let dialogue = self
            .observations()
            .element("InterludeStory", "dialogue")
            .recoverable()?;
        let template_found = dialogue.is_ok_and(|m| m.found);
        if !template_found && !allow_ocr_fallback {
            return Ok(false);
        }
        let terminal_menu = self
            .observations()
            .element("Enhancement", "terminalMenu")
            .recoverable()?;
        let Ok(terminal_menu) = terminal_menu else {
            return Ok(false);
        };
        if !template_found {
            let Ok(controls) = self
                .observations()
                .ocr(RIGHT_CONTROLS_AREA)
                .recoverable()?
            else {
                return Ok(false);
            };
            if !is_cn_no_skip_dialogue_overlay(&controls.fragments, &[], terminal_menu.found) {
                return Ok(false);
            }
        }
        let Ok(body) = self
            .observations()
            .ocr(STORY_DIALOGUE_BODY_AREA)
            .recoverable()?
        else {
            return Ok(false);
        };
        if !is_cn_dialogue_body_clear_to_advance(&body.fragments, terminal_menu.found) {
            return Ok(false);
        }
        if self.battle.story_in_run_dialogue_taps >= MAX_IN_RUN_DIALOGUE_TAPS {
            self.fail_action(
                "StoryClear",
                "推进剧情对话",
                "无跳过按钮的剧情对话连续推进后仍未结束（可能存在分支选项），已安全暂停".into(),
            );
            return Ok(true);
        }
        self.battle.story_in_run_dialogue_taps += 1;
        self.emit("StoryClear", "推进无跳过按钮的剧情对话");
        let _ = self.tap_at("StoryClear", STORY_DIALOGUE_ADVANCE);
        self.clock.sleep(ACTION_DELAY);
        Ok(true)
    }
}
