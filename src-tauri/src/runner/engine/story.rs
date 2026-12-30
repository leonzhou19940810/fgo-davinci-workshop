use super::*;
use crate::screen::ocr_text::canonical_alnum;
use crate::screen::OcrFragment;

const SKILL_NOTICE_AREA: NormRect = NormRect {
    x: 0.14,
    y: 0.12,
    w: 0.72,
    h: 0.78,
};

#[derive(Debug, PartialEq)]
enum SkillNotice {
    Clear,
    Other,
    Unverified,
    Close(Point),
}

/// A translucent notice does not hide the Attack template. Read the whole
/// dialog in one pass, keeping faint text for vetoes but never for permission.
fn cn_skill_notice(fragments: &[OcrFragment]) -> SkillNotice {
    let mut rows: Vec<_> = fragments.iter().collect();
    rows.sort_by_key(|f| {
        (
            (f.region.y * 25.).round() as i32,
            (f.region.x * 1000.) as i32,
        )
    });
    let mut dialog = String::new();
    let mut body = String::new();
    let mut button = None;
    let mut extra_label = false;
    for f in rows {
        let r = f.region;
        let (x, y) = (r.x + r.w / 2., r.y + r.h / 2.);
        if !(0.14..=0.86).contains(&x) || !(0.12..=0.90).contains(&y) {
            continue;
        }
        let text = canonical_alnum(&f.text).to_ascii_uppercase();
        dialog.push_str(&text);
        if f.ocr_confidence >= 0.90 {
            if (0.16..=0.84).contains(&x) && (0.25..=0.66).contains(&y) {
                body.push_str(&text);
            }
            if (0.34..=0.66).contains(&x) && (0.68..=0.89).contains(&y) {
                if text == "关闭" {
                    button = Some(Point::new(x, y));
                } else if !f.text.trim().is_empty() {
                    extra_label = true;
                }
            }
        }
    }
    // A button fragment can sort between two halves of a split warning.
    let warning = dialog.replace("关闭", "");
    let veto = [
        "撤退",
        "令咒",
        "圣晶石",
        "续关",
        "恢复",
        "体力",
        "AP",
        "放弃",
        "退出",
        "确认",
        "确定",
        "决定",
        "取消",
        "是",
        "否",
        "重试",
        "再试一次",
        "果实",
        "苹果",
        "行动力",
        "连接",
        "网络",
        "通信",
        "返回",
        "跳过",
    ]
    .iter()
    .any(|word| warning.contains(word));
    let unavailable = |s: &str| s.contains("无法使用技能") || s.contains("无法发动技能");
    if unavailable(&body) {
        if !veto && !extra_label && dialog.matches("关闭").count() == 1 {
            if let Some(point) = button {
                return SkillNotice::Close(point);
            }
        }
        return SkillNotice::Unverified;
    }
    if dialog.is_empty() || veto || unavailable(&dialog) || dialog.contains("关闭") {
        SkillNotice::Other
    } else {
        SkillNotice::Clear
    }
}

// A fresh editor wave and a normalized legacy empty wave both have turns.
// Ignore generated IDs and empty card slots, but retain the whole timeline
// (including intentional plain attacks) as soon as any turn is configured.
pub(super) fn has_story_command(turn: &crate::BattleTurn) -> bool {
    !turn.preparation_actions.is_empty()
        || !turn.servant_actions.is_empty()
        || !turn.equipment_actions.is_empty()
        || !turn.command_spell_actions.is_empty()
        || turn.enemy_target.is_some()
        || turn.attack_priority.iter().any(|slot| slot.card.is_some())
        || turn.attack_mode != crate::AttackMode::Normal
        || turn.card_combo.is_some()
        || !turn.critical_strategy.member_priority.is_empty()
        || turn.critical_strategy.chain_priority != crate::models::default_critical_chain_priority()
        || turn.advanced_card_strategy.avoid_adjacent_same_servant
        || !turn.advanced_card_strategy.custom_rules.is_empty()
}

impl Runner {
    pub(crate) fn story_overtime_offset(&self) -> Option<usize> {
        if !self.config.story_clear || self.advanced_mode || self.config.story_support_only {
            return None;
        }
        let configured = self
            .scenes
            .get(self.battle.current_scene_index)
            .filter(|scene| scene.turns.iter().any(has_story_command))
            .map_or(0, |scene| scene.turns.len());
        self.battle.current_turn_index.checked_sub(configured)
    }

    pub(crate) fn is_story_clear_overtime_turn(&self) -> bool {
        self.story_overtime_offset().is_some()
    }

    pub(crate) fn enable_story_support_only_mode(&mut self) {
        self.config.story_support_only = true;
        self.config.story_universal_auto = false;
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
                    self.emit(
                        "StoryClear",
                        "检测到剧情关编成限制/提示弹窗，自动点击「关闭」继续",
                    );
                    if !self.tap_at("StoryClear", point) {
                        return Ok(true);
                    }
                    self.story_info_modal_dismissals += 1;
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
                        self.emit(
                            "StoryClear",
                            "检测到特殊关卡「自动编成执行确认」，自动编队并切换通用宝具优先打法",
                        );
                        if !self.tap_at("StoryClear", point) {
                            return Ok(true);
                        }
                        self.story_auto_formation_steps += 1;
                        self.enable_story_support_only_mode();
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
                            self.emit(
                                "StoryClear",
                                "检测到特殊编成「队伍编制」预览，自动点击「决定」确认出击编队",
                            );
                            if !self.tap_at("StoryClear", point) {
                                return Ok(true);
                            }
                            self.story_auto_formation_steps += 1;
                            self.enable_story_support_only_mode();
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

    fn read_skill_notice(&mut self) -> AutomationResult<SkillNotice> {
        let reading = self
            .observations()
            .ocr_with_min_score(SKILL_NOTICE_AREA, SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE);
        let result = self.recoverable_probe(reading)?;
        self.check_attack_retry_time()?;
        Ok(match result {
            Ok(ocr) => cn_skill_notice(&ocr.fragments),
            Err(_) => SkillNotice::Other,
        })
    }

    pub(super) fn try_dismiss_skill_notice(&mut self) -> AutomationResult<bool> {
        if self.server != Server::Cn || self.is_cancelled() {
            return Ok(false);
        }
        let result = self.dismiss_skill_notice_if_verified();
        // Live streams share the idle-bounded worker. Release standalone OCR
        // on every exit, including a failed tap or inconclusive recheck.
        if self.io.app().is_some() && self.sidecar().is_healthy() {
            let release = self.release_support_ocr();
            if result.is_ok() {
                release?;
            }
        }
        result
    }

    fn dismiss_skill_notice_if_verified(&mut self) -> AutomationResult<bool> {
        let point = match self.read_skill_notice()? {
            SkillNotice::Close(point) => point,
            SkillNotice::Unverified => {
                return Err("技能不可用提示未能核实唯一安全关闭按钮，已保留现场".into())
            }
            SkillNotice::Clear | SkillNotice::Other => return Ok(false),
        };
        // OCR in the click firewall may take long enough for the game to
        // replace the prompt. The original tap must still land on 关闭.
        let sent = self.tap_with_attack_deadline(point, |port| {
            let live =
                port.ocr_with_min_score(SKILL_NOTICE_AREA, SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE)?;
            Ok(
                matches!(cn_skill_notice(&live.fragments), SkillNotice::Close(_))
                    && live.fragments.iter().any(|f| {
                        let r = f.region;
                        canonical_alnum(&f.text) == "关闭"
                            && (r.x..=r.x + r.w).contains(&point.x)
                            && (r.y..=r.y + r.h).contains(&point.y)
                    }),
            )
        })?;
        if !sent {
            return Err("技能提示在点击前发生变化，已保留现场".into());
        }
        for _ in 0..3 {
            self.clock.sleep(Duration::from_millis(350));
            if self.is_cancelled() {
                return Ok(false);
            }
            if self.read_skill_notice()? == SkillNotice::Clear && self.opening_actionable(false)? {
                self.emit("Battle", "技能当前不满足发动条件，已关闭提示并跳过");
                return Ok(true);
            }
        }
        Err("无法确认技能不可用提示已关闭，已保留现场".into())
    }

    fn wait_for_story_auto_skill(&mut self, servant: bool) -> AutomationResult<bool> {
        let result = self.wait_for_story_auto_skill_loop(servant);
        let release = self.touch.release_hold();
        let ready = result?;
        release?;
        Ok(ready)
    }

    fn wait_for_story_auto_skill_loop(&mut self, servant: bool) -> AutomationResult<bool> {
        let start = self.clock.now();
        let mut last_skip = start;
        let continuous = self.touch.supports_continuous_hold();
        let mut hold_started_at = None;
        while self.clock.elapsed(start) < Duration::from_secs(6) {
            if self.is_cancelled() {
                return Ok(false);
            }
            let hidden = if continuous {
                match self.observations().battle_ready().recoverable()? {
                    Ok((true, true)) => break,
                    Ok((attack, menu)) => !attack && !menu,
                    Err(_) => {
                        self.touch.release_hold()?;
                        hold_started_at = None;
                        self.clock.sleep(SKILL_POLL_INTERVAL);
                        continue;
                    }
                }
            } else {
                if self.battle_element(ATTACK_BUTTON_ELEMENT)?.is_some() {
                    break;
                }
                true
            };
            if self.is_cancelled() {
                return Ok(false);
            }
            if servant {
                if let Some(close) = self.battle_element(SKILL_TARGET_CLOSE_BUTTON_ELEMENT)? {
                    self.touch.release_hold()?;
                    hold_started_at = None;
                    if !self.tap_at("Battle", Point::new(close.x, close.y)) {
                        return Ok(false);
                    }
                    self.clock.sleep(Duration::from_millis(350));
                    continue;
                }
            }
            if continuous {
                if !self.poll_skill_animation_hold(&mut hold_started_at, hidden)? {
                    return Ok(false);
                }
                continue;
            }
            if self.clock.elapsed(last_skip) >= Duration::from_millis(900) {
                let reason = if servant {
                    "自动技能动画跳过"
                } else {
                    "自动御主技能动画跳过"
                };
                if !self.tap_skip_animation_button(reason) {
                    return Ok(false);
                }
                last_skip = self.clock.now();
            }
            self.clock.sleep(Duration::from_millis(250));
        }
        Ok(!self.is_cancelled())
    }

    pub(super) fn auto_cast_story_support_only_skills(&mut self) -> AutomationResult<()> {
        self.emit("Battle", "剧情战斗自动施放可用从者技能");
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
                if self.servant_skill_locked(pos)? {
                    self.emit_debug("Battle", &format!("{servant_key} {skill_key} 未开放，跳过"));
                    continue;
                }
                if !self.tap_at("Battle", pos) {
                    return Ok(());
                }
                self.clock.sleep(Duration::from_millis(380));
                if self.is_cancelled() {
                    return Ok(());
                }
                // If an ally-target modal opened, target self first then fallback slots,
                // or dismiss cleanly if no valid target accepts the tap.
                if let Some(close_btn) = self.battle_element(SKILL_TARGET_CLOSE_BUTTON_ELEMENT)? {
                    let preferred = [slot - 1, 0, 1, 2];
                    let mut resolved = false;
                    for idx in preferred {
                        if !self.tap_at("Battle", SKILL_TARGETS[idx]) {
                            return Ok(());
                        }
                        self.clock.sleep(Duration::from_millis(380));
                        let still_open = self
                            .battle_element(SKILL_TARGET_CLOSE_BUTTON_ELEMENT)?
                            .is_some();
                        if !still_open {
                            resolved = true;
                            break;
                        }
                    }
                    if !resolved {
                        if !self.tap_at("Battle", Point::new(close_btn.x, close_btn.y)) {
                            return Ok(());
                        }
                        self.clock.sleep(Duration::from_millis(350));
                    }
                }
                if self.try_dismiss_skill_notice()? {
                    continue;
                }
                if !self.wait_for_story_auto_skill(true)? {
                    return Ok(());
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
            if let Some(close_btn) = self.battle_element(SKILL_TARGET_CLOSE_BUTTON_ELEMENT)? {
                cast_triggered = true;
                let mut resolved = false;
                for idx in 0..3 {
                    if !self.tap_at("Battle", SKILL_TARGETS[idx]) {
                        return Ok(());
                    }
                    self.clock.sleep(Duration::from_millis(380));
                    let still_open = self
                        .battle_element(SKILL_TARGET_CLOSE_BUTTON_ELEMENT)?
                        .is_some();
                    if !still_open {
                        resolved = true;
                        break;
                    }
                }
                if !resolved {
                    if !self.tap_at("Battle", Point::new(close_btn.x, close_btn.y)) {
                        return Ok(());
                    }
                    self.clock.sleep(Duration::from_millis(350));
                }
            }
            if self.try_dismiss_skill_notice()? {
                continue;
            }
            if let Some(oc_close) = self.battle_element(ORDER_CHANGE_CLOSE_BUTTON_ELEMENT)? {
                if !self.tap_at("Battle", Point::new(oc_close.x, oc_close.y)) {
                    return Ok(());
                }
                self.clock.sleep(Duration::from_millis(350));
            }
            let attack_still_visible = self.battle_element(ATTACK_BUTTON_ELEMENT)?.is_some();
            if !attack_still_visible {
                cast_triggered = true;
            }
            if cast_triggered {
                if !self.wait_for_story_auto_skill(false)? {
                    return Ok(());
                }
            } else {
                // Skill was on cooldown or absent; close the Master Skill drawer cleanly.
                if !self.tap_at("Battle", EQUIPMENT_BUTTON) {
                    return Ok(());
                }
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
                if let Ok(yes) = self
                    .observations()
                    .element("InterludeStory", "skip_yes")
                    .recoverable()?
                {
                    if yes.found {
                        self.emit("StoryClear", "确认跳过战斗前/中段剧情");
                        if self.tap_at("StoryClear", Point::new(yes.x, yes.y)) {
                            self.battle.story_in_run_skip_stalls = 0;
                            self.battle.story_in_run_choice_taps = 0;
                        }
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
                        let ocr_frags = self
                            .observations()
                            .ocr_with_min_score(
                                STORY_SKIP_CONFIRM_BODY_AREA,
                                SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE,
                            )
                            .recoverable()?
                            .map(|r| r.fragments)
                            .unwrap_or_default();
                        if contains_ap_recovery_prompt(&ocr_frags)
                            && !contains_defeat_revive_prompt(&ocr_frags)
                        {
                            return Ok(self.guard_ap_prompt() == GuardedPoll::Stop(None));
                        }
                        match classify_in_run_story_skip_yes_prompt(
                            &ocr_frags,
                            self.config.story_free_prebattle_support,
                        ) {
                            InRunStoryYesPrompt::SkipCutscene => {
                                self.emit("StoryClear", "确认跳过战斗前/中段剧情");
                                if self.tap_at("StoryClear", Point::new(yes.x, yes.y)) {
                                    self.battle.story_in_run_skip_stalls = 0;
                                    self.battle.story_in_run_choice_taps = 0;
                                }
                                self.clock.sleep(ACTION_DELAY);
                            }
                            InRunStoryYesPrompt::ZeroCostSupportConfirm => {
                                self.emit("StoryClear", "确认战前无消耗支援/援护选项");
                                if self.tap_at("StoryClear", Point::new(yes.x, yes.y)) {
                                    self.battle.story_in_run_skip_stalls = 0;
                                    self.battle.story_in_run_choice_taps = 0;
                                }
                                self.clock.sleep(ACTION_DELAY);
                            }
                            InRunStoryYesPrompt::Blocked => {
                                self.emit("StoryClear", "剧情中出现未确认免费的确认框，等待画面稳定…");
                            }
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
                    self.emit("StoryClear", "检测到战前剧情分支选项，自动选择后继续跳过");
                    if self.tap_at("StoryClear", option) {
                        self.battle.story_in_run_choice_taps += 1;
                        self.battle.story_in_run_skip_stalls = 0;
                    }
                    self.clock.sleep(ACTION_DELAY);
                    return Ok(false);
                }
                self.emit("StoryClear", "跳过战斗前/中段剧情");
                if self.tap_at("StoryClear", Point::new(skip.x, skip.y)) {
                    self.battle.story_in_run_skip_stalls =
                        self.battle.story_in_run_skip_stalls.saturating_add(1);
                }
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
        if contains_ap_recovery_prompt(&body.fragments)
            && !contains_defeat_revive_prompt(&body.fragments)
        {
            self.guard_ap_prompt();
            return Ok(true);
        }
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
        self.emit("StoryClear", "推进无跳过按钮的剧情对话");
        if self.tap_at("StoryClear", STORY_DIALOGUE_ADVANCE) {
            self.battle.story_in_run_dialogue_taps += 1;
        }
        self.clock.sleep(ACTION_DELAY);
        Ok(true)
    }

    /// Handle zero-cost CN Main Interlude pre-battle support-buff modals
    /// (such as 虚数大海战 「支援请求」) that appear on `Screen::Unknown` after
    /// tapping Start Quest on `TeamConfirm` and before `Battle` loads.
    pub(in crate::runner) fn handle_story_clear_prebattle_support_modal(
        &mut self,
    ) -> AutomationResult<bool> {
        const MAX_IN_RUN_SUPPORT_MODAL_TAPS: u32 = 4;
        const MODAL_SCAN_AREA: crate::screen::NormRect = crate::screen::NormRect {
            x: 0.14,
            y: 0.06,
            w: 0.72,
            h: 0.86,
        };

        let Ok(ocr) = self
            .observations()
            .ocr_with_min_score(MODAL_SCAN_AREA, SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE)
            .recoverable()?
        else {
            return Ok(false);
        };
        let button_frags: Vec<crate::screen::OcrFragment> = ocr
            .fragments
            .iter()
            .filter(|f| {
                let cx = f.region.x + f.region.w / 2.0;
                let cy = f.region.y + f.region.h / 2.0;
                cx >= STORY_INFO_MODAL_BUTTON_AREA.x
                    && cx <= STORY_INFO_MODAL_BUTTON_AREA.x + STORY_INFO_MODAL_BUTTON_AREA.w
                    && cy >= STORY_INFO_MODAL_BUTTON_AREA.y
                    && cy <= STORY_INFO_MODAL_BUTTON_AREA.y + STORY_INFO_MODAL_BUTTON_AREA.h
            })
            .cloned()
            .collect();
        match classify_cn_story_modal(&ocr.fragments, &ocr.fragments, &button_frags) {
            CnStoryModalVerdict::DangerousPrompt => {
                if contains_ap_recovery_prompt(&ocr.fragments)
                    && !contains_defeat_revive_prompt(&ocr.fragments)
                {
                    self.guard_ap_prompt();
                } else {
                    self.fail_action(
                        "StoryClear",
                        "战前支援请求检查",
                        "检测到战斗败北或续关提示，已安全暂停，绝不消耗圣晶石或令咒".into(),
                    );
                }
                return Ok(true);
            }
            CnStoryModalVerdict::SafeStrategyTipClose(_)
            | CnStoryModalVerdict::SafeInfoClose(_) => {
                // Safe single-`关闭` gimmick/info notice (which may mention `视为败北`
                // in rule text) is not a defeat or pre-battle support modal.
                return Ok(false);
            }
            CnStoryModalVerdict::None => {}
        }
        let Some(decision) = story_prebattle_support_modal_decision(
            &ocr.fragments,
            PrebattleSupportModalContext {
                verified_free_support_context: self.config.story_free_prebattle_support,
                selection_state: self.battle.story_in_run_support_modal_state,
            },
        )
        .or_else(|| {
            // Spend guards can reject all controls even on a confirmed request.
            (is_support_request_header(&ocr.fragments)
                && !ocr.fragments.iter().any(|f| f.text.contains("推荐")))
            .then_some(PrebattleSupportModalDecision::WaitForOptions)
        }) else {
            self.battle.story_support_waits = 0;
            return Ok(false);
        };
        let decision = decision.bounded(&mut self.battle.story_support_waits);
        if decision == PrebattleSupportModalDecision::WaitForOptions {
            self.emit("StoryClear", decision.message());
            return Ok(true);
        }
        if let PrebattleSupportModalDecision::Pause(reason) = decision {
            self.fail_action("StoryClear", "处理战前支援请求弹窗", reason.into());
            return Ok(true);
        }
        if self.battle.story_in_run_support_modal_taps >= MAX_IN_RUN_SUPPORT_MODAL_TAPS {
            self.fail_action(
                "StoryClear",
                "处理战前支援请求弹窗",
                "战前「支援请求」弹窗自动选择后仍未进入战斗，已安全暂停，请手动确认".into(),
            );
            return Ok(true);
        }
        let Some(point) = decision.point() else {
            return Ok(false);
        };
        self.emit("StoryClear", decision.message());
        if self.tap_at("StoryClear", point) {
            self.battle.story_in_run_support_modal_taps += 1;
            self.battle
                .story_in_run_support_modal_state
                .record_decision(&decision);
        }
        self.clock.sleep(ACTION_DELAY);
        Ok(true)
    }
}

#[cfg(test)]
mod skill_notice_tests {
    use super::*;

    fn fragment(text: &str, x: f64, y: f64) -> OcrFragment {
        OcrFragment {
            text: text.into(),
            ocr_confidence: 0.98,
            region: NormRect {
                x: x - 0.04,
                y: y - 0.02,
                w: 0.08,
                h: 0.04,
            },
        }
    }

    fn body() -> OcrFragment {
        fragment("由于能量不足，无法使用技能", 0.5, 0.45)
    }

    fn close() -> OcrFragment {
        fragment("关闭", 0.51, 0.78)
    }

    #[test]
    fn cn_resource_notices_require_body_and_one_centered_close() {
        for text in [
            "由于能量不足，无法使用技能",
            "由于暴击星不足，无法使用技能",
            "由于NP不足，无法使用技能",
            "由于HP不足，无法发动技能",
            "無 法　使 用 技 能。",
        ] {
            assert_eq!(
                cn_skill_notice(&[fragment(text, 0.5, 0.4), close()]),
                SkillNotice::Close(Point::new(0.51, 0.78)),
                "{text}"
            );
        }
        assert_eq!(
            cn_skill_notice(&[
                fragment("发动技能", 0.55, 0.4),
                close(),
                fragment("无法", 0.41, 0.4)
            ]),
            SkillNotice::Close(Point::new(0.51, 0.78))
        );
    }

    #[test]
    fn real_split_energy_notice_requires_close_as_the_only_confident_label() {
        let mut rows = vec![
            fragment("由于能量不足，", 0.50, 0.38),
            fragment("无法使用技能", 0.50, 0.46),
            fragment("关闭", 0.50, 0.782),
        ];
        for row in &mut rows {
            row.ocr_confidence = 0.9998;
        }
        assert_eq!(
            cn_skill_notice(&rows),
            SkillNotice::Close(Point::new(0.50, 0.782))
        );
        let mut extra = fragment("继续", 0.63, 0.78);
        extra.ocr_confidence = 0.90;
        rows.push(extra);
        assert_eq!(cn_skill_notice(&rows), SkillNotice::Unverified);
        rows.reverse();
        assert_eq!(cn_skill_notice(&rows), SkillNotice::Unverified);
        rows[0].ocr_confidence = 0.70;
        assert!(matches!(cn_skill_notice(&rows), SkillNotice::Close(_)));
    }

    #[test]
    fn danger_anywhere_in_the_dialog_vetoes_even_faint_or_split_text() {
        for word in [
            "撤退",
            "令咒",
            "圣晶石",
            "续关",
            "恢复",
            "体力",
            "AP",
            "ａ　ｐ",
            "放弃",
            "退出",
            "确认",
            "确定",
            "决定",
            "取消",
            "是",
            "否",
            "重试",
            "再试一次",
            "果实",
            "苹果",
            "行动力",
            "连接",
            "网络",
            "通信",
            "返回",
            "跳过",
        ] {
            let mut veto = fragment(word, 0.82, 0.16);
            veto.ocr_confidence = 0.35;
            assert_eq!(
                cn_skill_notice(&[body(), close(), veto]),
                SkillNotice::Unverified,
                "{word}"
            );
        }
        for pair in [["取消", "确定"], ["圣晶", "石"], ["恢", "复AP"]] {
            assert_eq!(
                cn_skill_notice(&[
                    body(),
                    close(),
                    fragment(pair[1], 0.7, 0.78),
                    fragment(pair[0], 0.3, 0.78)
                ]),
                SkillNotice::Unverified
            );
        }
    }

    #[test]
    fn ambiguous_buttons_or_wrong_body_never_authorize_input() {
        let mut faint = close();
        faint.ocr_confidence = 0.62;
        let mut weak_body = body();
        weak_body.ocr_confidence = 0.65;
        for rows in [
            vec![],
            vec![body()],
            vec![close()],
            vec![weak_body, close()],
            vec![body(), close(), close()],
            vec![body(), close(), faint.clone()],
            vec![body(), faint],
            vec![body(), fragment("关闭", 0.27, 0.78)],
            vec![body(), fragment("关闭", 0.5, 0.62)],
            vec![body(), fragment("关闭窗口", 0.5, 0.78)],
            vec![fragment("无法使用技能", 0.5, 0.19), close()],
            vec![fragment("无法使用技能", 0.15, 0.45), close()],
            vec![fragment("无法使用宝具", 0.5, 0.45), close()],
        ] {
            assert!(
                !matches!(cn_skill_notice(&rows), SkillNotice::Close(_)),
                "{rows:?}"
            );
        }
    }
}
