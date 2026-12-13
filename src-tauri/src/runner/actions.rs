//! Battle action execution helpers.
//!
//! This module owns servant skills, master skills, command spells, order
//! change execution, and target-position resolution for battle actions.

use super::*;

const SKILL_ACTIVATION_NOT_OBSERVED_MESSAGE: &str =
    "技能点击未观察到状态变化（请检查该技能目标选择是否正确，无目标请选择无目标）";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkillUseDialogState {
    Confirm,
    AlreadyUsed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkillPostTapOutcome {
    Cancelled,
    NotObserved,
    Confirmed,
    AlreadyUsed,
    ProceedWithoutDialog,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum SkillPostTapExpectation {
    ActivationStart,
    TargetPicker,
    OrderChange,
    SelectionDialog(SelectionDialogKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelectionDialogKind {
    AddInfo,
    TreasureDevice,
    SelfTreasureDevice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkillUnavailableAction {
    SkipAndContinue,
    RetryTap,
    FailBattle,
}

/// Return whether turn preparation may execute `Action::CommandSpell`.
/// Both CN 0-AP free-quest first-clear (`chapter_clear`) and story-clear
/// (`story_clear`) strictly prohibit spending Command Spells.
pub(crate) fn command_spell_allowed(config: &RunConfig) -> bool {
    !config.story_clear && !config.chapter_clear
}

/// Strip `Action::CommandSpell` entries from saved normal-team battle scenes
/// when the run config forbids Command Spells (`chapter_clear` / `story_clear`).
pub(crate) fn sanitize_scenes_for_run_config(
    config: &RunConfig,
    mut scenes: Vec<BattleScene>,
) -> Vec<BattleScene> {
    if command_spell_allowed(config) {
        return scenes;
    }
    for scene in &mut scenes {
        scene
            .preparation_actions
            .retain(|action| !matches!(action, Action::CommandSpell { .. }));
        scene.command_spell_actions.clear();
        for turn in &mut scene.turns {
            turn.preparation_actions
                .retain(|action| !matches!(action, Action::CommandSpell { .. }));
            turn.command_spell_actions.clear();
        }
    }
    scenes
}

/// Decide how the battle runner handles an unconfirmed or unavailable skill tap.
/// In CN `story_clear` mode (where forced guests/debuffs can lock skills), skip
/// and continue the battle; in normal/Grand farming runs, retry once when
/// verification is enabled and otherwise fail strictly.
pub(crate) fn decide_unavailable_skill_action(
    story_clear: bool,
    attempt: u32,
    verify_skill_activation: bool,
) -> SkillUnavailableAction {
    if story_clear {
        SkillUnavailableAction::SkipAndContinue
    } else if attempt == 0 && verify_skill_activation {
        SkillUnavailableAction::RetryTap
    } else {
        SkillUnavailableAction::FailBattle
    }
}

pub(crate) fn skill_slot_luma_region(pos: Point) -> NormRect {
    NormRect {
        x: pos.x - 0.022,
        y: pos.y - 0.036,
        w: 0.044,
        h: 0.050,
    }
}

pub(crate) fn skill_luma_indicates_cooldown(pre: f64, post: f64) -> bool {
    pre >= 35.0 && post <= pre * 0.72 && pre - post >= 18.0
}

pub(crate) fn skill_poll_outcome(
    cancelled: bool,
    expectation_reached: bool,
    menu_visible: Option<bool>,
    cooldown: bool,
    timed_out: bool,
) -> Option<SkillPostTapOutcome> {
    if cancelled {
        Some(SkillPostTapOutcome::Cancelled)
    } else if expectation_reached {
        Some(SkillPostTapOutcome::ProceedWithoutDialog)
    } else if menu_visible == Some(true) && cooldown {
        Some(SkillPostTapOutcome::AlreadyUsed)
    } else if timed_out {
        Some(SkillPostTapOutcome::NotObserved)
    } else {
        None
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SkillWait {
    Ready,
    TimedOut,
    Cancelled,
}

impl SkillWait {
    pub(crate) fn after_poll(ready: bool, cancelled: bool) -> Self {
        if cancelled {
            Self::Cancelled
        } else if ready {
            Self::Ready
        } else {
            Self::TimedOut
        }
    }

    pub(crate) fn finish(self, on_timeout: impl FnOnce()) -> bool {
        match self {
            Self::Ready => true,
            Self::Cancelled => false,
            Self::TimedOut => {
                on_timeout();
                false
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct SkillActivationProbe {
    previous_hidden: bool,
}

#[derive(Default)]
pub(crate) struct SkillEvidence {
    lit: bool,
    pub(crate) hidden_twice: bool,
    pub(crate) menu_visible: Option<bool>,
    pub(crate) cooldown: bool,
}

impl SkillActivationProbe {
    pub(crate) fn observe(
        &mut self,
        luma: Option<f64>,
        menu: Option<bool>,
        slot: Option<(f64, f64)>,
    ) -> SkillEvidence {
        let lit = luma.is_some_and(|value| value >= 12.0);
        let menu_visible = menu.filter(|_| lit);
        let hidden = menu_visible == Some(false);
        let hidden_twice = hidden && self.previous_hidden;
        self.previous_hidden = hidden;
        SkillEvidence {
            lit,
            hidden_twice,
            menu_visible,
            cooldown: menu_visible == Some(true)
                && slot.is_some_and(|(pre, post)| skill_luma_indicates_cooldown(pre, post)),
        }
    }
}

impl Runner {
    fn skill_slot_luma(&mut self, pos: Point) -> Option<f64> {
        self.sidecar()
            .read_region_luma(None, skill_slot_luma_region(pos))
            .ok()
    }

    // The core, HUD and skill slot must all describe the same decoded frame.
    // Never reuse a previous PNG after a stalled stream or failed capture.
    fn skill_evidence(
        &mut self,
        tracker: &mut SkillActivationProbe,
        frame: &Path,
        slot: Option<(Point, f64)>,
    ) -> AutomationResult<SkillEvidence> {
        let captured = self
            .sidecar()
            .save_stream_frame_png_checked(frame, 0.06, true)
            .recoverable()?;
        if !matches!(
            captured,
            Ok(crate::screen::StreamFrameSaveOutcome::Saved { .. })
        ) {
            return Ok(tracker.observe(None, None, None));
        }
        let core = NormRect {
            x: 0.1,
            y: 0.1,
            w: 0.8,
            h: 0.8,
        };
        let luma = self
            .sidecar()
            .read_region_luma(Some(frame), core)
            .recoverable()?
            .ok();
        if !luma.is_some_and(|value| value >= 12.0) {
            return Ok(tracker.observe(luma, None, None));
        }
        let menu = self
            .sidecar()
            .find_element_by_name(Some(frame), BATTLE_SCREEN, BATTLE_ACTION_MENU_ELEMENT)
            .recoverable()?
            .ok()
            .map(|m| m.found);
        let sample = if let (Some(true), Some((pos, pre))) = (menu, slot) {
            self.sidecar()
                .read_region_luma(Some(frame), skill_slot_luma_region(pos))
                .recoverable()?
                .ok()
                .map(|post| (pre, post))
        } else {
            None
        };
        Ok(tracker.observe(luma, menu, sample))
    }

    fn fail_skill_execution(&self, action_label: &str, reason: &str) -> bool {
        if self.is_cancelled() {
            return false;
        }
        let message = format!("{action_label} 执行失败: {reason}");
        self.transition_lifecycle(RunnerLifecycleEvent::Failed {
            message: message.clone(),
        });
        self.emit_warn("Battle", &message);
        false
    }

    fn finish_skill_animation(&mut self, label: &str) -> AutomationResult<bool> {
        let wait = self.wait_for_skill_animation_finish("Battle", SKILL_WAIT_TIMEOUT)?;
        Ok(wait.finish(|| {
            self.fail_skill_execution(label, "等待攻击按钮超时");
        }))
    }

    fn emit_skill_tap_debug(&self, label: &str, point: Point) {
        self.emit_debug(
            "Battle",
            &format_skill_tap_debug(label, point, self.screen_w, self.screen_h),
        );
    }

    fn wait_for_skill_activation_start(
        &mut self,
        slot: Option<(Point, f64)>,
    ) -> AutomationResult<SkillPostTapOutcome> {
        if !self.config.verify_skill_activation {
            return Ok(SkillPostTapOutcome::ProceedWithoutDialog);
        }
        let dir = tempfile::tempdir()?;
        let frame = dir.path().join("activation.png");
        let mut tracker = SkillActivationProbe::default();
        let start = Instant::now();
        while !self.is_cancelled() {
            let evidence = self.skill_evidence(&mut tracker, &frame, slot)?;
            if let Some(result) = skill_poll_outcome(
                self.is_cancelled(),
                evidence.hidden_twice,
                evidence.menu_visible,
                evidence.cooldown,
                start.elapsed() >= SKILL_ACTIVATION_START_TIMEOUT,
            ) {
                return Ok(result);
            }
            battle_step!(self, "battle.poll_wait", thread::sleep(SKILL_POLL_INTERVAL));
        }
        Ok(SkillPostTapOutcome::Cancelled)
    }

    fn handle_skill_post_tap(
        &mut self,
        action_label: &str,
        expectation: SkillPostTapExpectation,
        slot: Option<(Point, f64)>,
    ) -> AutomationResult<SkillPostTapOutcome> {
        #[cfg(dev)]
        let _span = battle_span!(self, "battle.skill_response_wait").entered();
        let start = Instant::now();
        let mut tick: u32 = 0;
        let mut logged_template_error = false;
        let mut tracker = SkillActivationProbe::default();
        let activation = matches!(expectation, SkillPostTapExpectation::ActivationStart);
        let needs_evidence = activation || slot.is_some();
        let dir = needs_evidence.then(tempfile::tempdir).transpose()?;
        let frame = dir.as_ref().map(|dir| dir.path().join("activation.png"));
        loop {
            if self.is_cancelled() {
                return Ok(SkillPostTapOutcome::Cancelled);
            }

            let probe_started = Instant::now();
            let evidence = match frame.as_deref() {
                Some(path) => self.skill_evidence(&mut tracker, path, slot)?,
                None => SkillEvidence::default(),
            };
            if self.is_cancelled() {
                return Ok(SkillPostTapOutcome::Cancelled);
            }
            if activation && !evidence.lit {
                if start.elapsed() >= SKILL_ACTIVATION_START_TIMEOUT {
                    return Ok(SkillPostTapOutcome::NotObserved);
                }
                battle_step!(self, "battle.poll_wait", thread::sleep(SKILL_POLL_INTERVAL));
                continue;
            }
            let snapshot = frame.as_deref().filter(|_| evidence.lit);
            let probe_result = self.probe_skill_use_dialog(snapshot).recoverable()?;
            let probe_elapsed_ms = probe_started.elapsed().as_millis();
            if self.is_cancelled() {
                return Ok(SkillPostTapOutcome::Cancelled);
            }
            match probe_result {
                Ok((probe, image_path)) => {
                    if let Some(state) = classify_skill_use_dialog_probe(&probe) {
                        self.emit_local_debug(
                            "Battle",
                            &format!(
                                "技能确认 probe: score={:.3}, meanLuma={:.1}, image={}",
                                probe.score,
                                probe.mean_luma,
                                display_skill_use_probe_image_path(image_path.as_ref())
                            ),
                        );
                        match state {
                            SkillUseDialogState::AlreadyUsed => {
                                self.emit(
                                    "Battle",
                                    &format!(
                                        "{action_label}: 技能确认弹窗显示该技能已使用，已跳过"
                                    ),
                                );
                                let _ = self
                                    .tap_skip_animation_button("技能确认弹窗已使用，跳过该技能");
                                battle_step!(self, "battle.poll_wait", thread::sleep(ACTION_DELAY));
                                if self.is_cancelled() {
                                    return Ok(SkillPostTapOutcome::Cancelled);
                                }
                                return Ok(SkillPostTapOutcome::AlreadyUsed);
                            }
                            SkillUseDialogState::Confirm => {
                                self.emit_debug("Battle", "检测到技能确认弹窗，已点击确认");
                                if !self.tap_at("Battle", SKILL_USE_CONFIRM_POINT) {
                                    if self.is_cancelled() {
                                        return Ok(SkillPostTapOutcome::Cancelled);
                                    }
                                    return Err("点击技能确认按钮失败".into());
                                }
                                battle_step!(self, "battle.poll_wait", thread::sleep(ACTION_DELAY));
                                if self.is_cancelled() {
                                    return Ok(SkillPostTapOutcome::Cancelled);
                                }
                                return Ok(SkillPostTapOutcome::Confirmed);
                            }
                        }
                    } else if let Some(err) = probe.error.as_deref() {
                        if !logged_template_error {
                            self.emit_debug(
                                "Battle",
                                &format!("技能确认弹窗模板不可用，回退到原有流程: {err}"),
                            );
                            logged_template_error = true;
                        }
                    }
                }
                Err(err) => {
                    if !logged_template_error {
                        self.emit_debug(
                            "Battle",
                            &format!("技能确认弹窗探测失败，回退到原有流程: {err}"),
                        );
                        logged_template_error = true;
                    }
                }
            }

            let expectation_started = Instant::now();
            let expectation_reached =
                self.skill_post_tap_expectation_reached(expectation, evidence.hidden_twice)?;
            let expectation_elapsed_ms = expectation_started.elapsed().as_millis();
            if let Some(outcome) = skill_poll_outcome(
                self.is_cancelled(),
                expectation_reached,
                evidence.menu_visible,
                evidence.cooldown,
                start.elapsed() >= SKILL_ACTIVATION_START_TIMEOUT,
            ) {
                if outcome == SkillPostTapOutcome::AlreadyUsed {
                    self.emit_debug("Battle", &format!("{action_label} 已进入冷却"));
                } else if outcome == SkillPostTapOutcome::NotObserved {
                    self.emit_local_debug(
                        "Battle",
                        &format!(
                            "技能点击后未观察到状态变化: elapsed={}ms, polls={}, lastProbe={}ms, lastExpectation={}ms",
                            start.elapsed().as_millis(), tick + 1, probe_elapsed_ms, expectation_elapsed_ms
                        ),
                    );
                }
                return Ok(outcome);
            }
            tick += 1;
            if tick % 4 == 1 {
                self.emit_debug("Battle", "等待技能点击后的弹窗或后续状态…");
            }
            battle_step!(self, "battle.poll_wait", thread::sleep(SKILL_POLL_INTERVAL));
        }
    }

    fn probe_skill_use_dialog(
        &mut self,
        snapshot: Option<&Path>,
    ) -> AutomationResult<(SkillUseDialogProbe, Option<PathBuf>)> {
        if self.config.auto_capture_skill_use_probe {
            let image_path = self.capture_skill_use_probe_frame()?;
            let probe = self.sidecar().probe_skill_use_dialog(
                Some(&image_path),
                SKILL_USE_DIALOG_TEMPLATE,
                SKILL_USE_DIALOG_REGION,
                SKILL_USE_DIALOG_THRESHOLD,
                SKILL_USE_CONFIRM_REGION,
            )?;
            Ok((probe, Some(image_path)))
        } else {
            let probe = self.sidecar().probe_skill_use_dialog(
                snapshot,
                SKILL_USE_DIALOG_TEMPLATE,
                SKILL_USE_DIALOG_REGION,
                SKILL_USE_DIALOG_THRESHOLD,
                SKILL_USE_CONFIRM_REGION,
            )?;
            Ok((probe, None))
        }
    }

    fn skill_post_tap_expectation_reached(
        &mut self,
        expectation: SkillPostTapExpectation,
        hidden_twice: bool,
    ) -> AutomationResult<bool> {
        Ok(match expectation {
            SkillPostTapExpectation::ActivationStart => hidden_twice,
            SkillPostTapExpectation::TargetPicker => self
                .sidecar()
                .find_element_by_name(None, BATTLE_SCREEN, SKILL_TARGET_CLOSE_BUTTON_ELEMENT)
                .recoverable()?
                .map(|matched| matched.found)
                .unwrap_or(false),
            SkillPostTapExpectation::OrderChange => self
                .sidecar()
                .find_element_by_name(None, BATTLE_SCREEN, ORDER_CHANGE_CLOSE_BUTTON_ELEMENT)
                .recoverable()?
                .map(|matched| matched.found)
                .unwrap_or(false),
            SkillPostTapExpectation::SelectionDialog(kind) => {
                let region = skill_selection_close_region(kind);
                self.sidecar()
                    .find_element(None, SKILL_SELECTION_CLOSE_BUTTON_TEMPLATE, region, 0.8)
                    .recoverable()?
                    .map(|matched| matched.is_some())
                    .unwrap_or(false)
            }
        })
    }

    pub(crate) fn execute_order_change(
        &mut self,
        change: &crate::OrderChangeSelection,
    ) -> AutomationResult<bool> {
        #[cfg(dev)]
        let _span = battle_span!(self, "battle.order_change").entered();
        if self.is_cancelled() {
            return Ok(false);
        }
        let Some(front_pos) = order_change_slot_position(change.front.as_deref(), 0..3) else {
            self.emit_action(
                "Order Change 前排目标无效，已跳过",
                ActionLogMeta::SkippedAction {
                    servant_id: change.front_servant_id,
                },
            );
            return Ok(true);
        };
        let Some(front_probe_pos) = order_change_selection_position(change.front.as_deref(), 0..3)
        else {
            return Ok(true);
        };
        let Some(back_pos) = order_change_slot_position(change.back.as_deref(), 3..6) else {
            self.emit_action(
                "Order Change 后排目标无效，已跳过",
                ActionLogMeta::SkippedAction {
                    servant_id: change.back_servant_id,
                },
            );
            return Ok(true);
        };
        let Some(back_probe_pos) = order_change_selection_position(change.back.as_deref(), 3..6)
        else {
            return Ok(true);
        };

        self.emit_debug("Battle", "等待换人框出现");
        if self.wait_for_element_visible(
            "Battle",
            ORDER_CHANGE_CLOSE_BUTTON_ELEMENT,
            SKILL_WAIT_TIMEOUT,
            "等待换人框出现…",
            "等待换人框出现超时",
        )? != SkillWait::Ready
        {
            return Ok(false);
        }

        self.emit_action(
            "Order Change",
            ActionLogMeta::OrderChange {
                front_servant_id: change.front_servant_id,
                back_servant_id: change.back_servant_id,
            },
        );
        if !self.select_order_change_slot_until_confirmed("前排", front_pos, front_probe_pos)? {
            return Ok(false);
        }
        if !self.select_order_change_slot_until_confirmed("后排", back_pos, back_probe_pos)? {
            return Ok(false);
        }

        self.emit("Battle", "Order Change 点击进行更替");
        if !self.tap_at("Battle", ORDER_CHANGE_CONFIRM) {
            return Ok(false);
        }
        self.emit_debug("Battle", "等待换人框关闭");
        if self.wait_for_element_hidden(
            "Battle",
            ORDER_CHANGE_CLOSE_BUTTON_ELEMENT,
            SKILL_WAIT_TIMEOUT,
            "等待换人框关闭…",
            "等待换人框关闭超时",
        )? != SkillWait::Ready
        {
            return Ok(false);
        }
        Ok(true)
    }

    /// Click one Order Change slot, then verify its SELECT marker before any
    /// possible retry. Re-clicking a selected slot would toggle it off, so a
    /// successful probe always returns immediately and prevents another tap.
    fn select_order_change_slot_until_confirmed(
        &mut self,
        line: &str,
        tap_pos: Point,
        probe_pos: Point,
    ) -> AutomationResult<bool> {
        let start = Instant::now();
        loop {
            if self.is_cancelled() {
                return Ok(false);
            }
            self.emit_skill_tap_debug("点击换人槽位", tap_pos);
            if !self.tap_at("Battle", tap_pos) {
                return Ok(false);
            }
            battle_step!(
                self,
                "battle.poll_wait",
                thread::sleep(ORDER_CHANGE_SELECTION_CONFIRM_DELAY)
            );
            if self.is_cancelled() {
                return Ok(false);
            }

            let server = self.server;
            match self
                .sidecar()
                .probe_order_change_selection(None, probe_pos.x, probe_pos.y, server)
                .recoverable()?
            {
                Ok(probe) => {
                    self.emit_local_debug(
                        "Battle",
                        &format!(
                            "Order Change {line}选择 probe: selected={}, brightCount={}, sampleLumas={:?}",
                            probe.selected, probe.bright_count, probe.sample_lumas
                        ),
                    );
                    if probe.selected {
                        return Ok(true);
                    }
                }
                Err(err) => {
                    self.emit_local_debug(
                        "Battle",
                        &format!("Order Change {line}选择 probe 失败: {err}"),
                    );
                }
            }

            if start.elapsed() >= ORDER_CHANGE_SELECTION_TIMEOUT {
                self.emit_warn(
                    "Battle",
                    &format!("Order Change {line}选择未确认，已超过确认时间"),
                );
                return Ok(false);
            }
            self.emit_warn(
                "Battle",
                &format!("Order Change {line}选择未确认，重新点击"),
            );
        }
    }

    /// Tap the in-game "skip animation" button so the cut-in / buff
    /// effect plays at full speed. The button is in the top-right corner
    /// and is safe to tap whether or not an animation is currently
    /// playing -- on a normal Battle frame this region is the turn-counter
    /// pill which has no interactive effect.
    pub(crate) fn skip_after_skill(&mut self) -> AutomationResult<()> {
        if self.handle_pending_skill_use_dialog_before_skip()? {
            return Ok(());
        }
        let _ = self.tap_skip_animation_button("普通技能后跳过");
        battle_step!(self, "battle.poll_wait", thread::sleep(ACTION_DELAY));
        Ok(())
    }

    /// Fast animation acceleration used right after `handle_skill_post_tap`
    /// already verified that no skill-confirmation dialog is open. On streamed
    /// touch backends (scrcpy), holds `SKIP_ANIMATION_BUTTON` immediately so
    /// FGO's press-and-hold skill speedup kicks in from the start of the
    /// animation; on command-based ADB fallback, keeps a single tap + short
    /// settle sleep.
    pub(crate) fn skip_after_confirmed_skill(&mut self) -> bool {
        match skill_animation_skip_gesture(self.touch.timing()) {
            SkillSkipGesture::HoldMs(hold_ms) => battle_step!(
                self,
                "battle.skip_animation",
                self.hold_skip_animation_button("技能生效后长按加速", hold_ms)
            ),
            SkillSkipGesture::Tap => {
                let tapped = self.tap_skip_animation_button("技能生效后跳过动画");
                battle_step!(
                    self,
                    "battle.poll_wait",
                    thread::sleep(Duration::from_millis(100))
                );
                tapped
            }
        }
    }

    fn handle_pending_skill_use_dialog_before_skip(&mut self) -> AutomationResult<bool> {
        if self.is_cancelled() {
            return Ok(false);
        }

        Ok(match self.probe_skill_use_dialog(None).recoverable()? {
            Ok((probe, image_path)) => match classify_skill_use_dialog_probe(&probe) {
                Some(SkillUseDialogState::AlreadyUsed) => {
                    self.emit_local_debug(
                        "Battle",
                        &format!(
                            "技能确认 probe: score={:.3}, meanLuma={:.1}, image={}",
                            probe.score,
                            probe.mean_luma,
                            display_skill_use_probe_image_path(image_path.as_ref())
                        ),
                    );
                    self.emit("Battle", "检测到技能确认弹窗已使用状态，先执行战斗跳过");
                    let _ = self.tap_skip_animation_button("技能确认弹窗已使用，执行战斗跳过");
                    battle_step!(self, "battle.poll_wait", thread::sleep(ACTION_DELAY));
                    true
                }
                Some(SkillUseDialogState::Confirm) => {
                    self.emit_local_debug(
                        "Battle",
                        &format!(
                            "技能确认 probe: score={:.3}, meanLuma={:.1}, image={}",
                            probe.score,
                            probe.mean_luma,
                            display_skill_use_probe_image_path(image_path.as_ref())
                        ),
                    );
                    self.emit_debug("Battle", "通用跳过前检测到技能确认弹窗，先点确认");
                    if self.tap_at("Battle", SKILL_USE_CONFIRM_POINT) {
                        battle_step!(self, "battle.poll_wait", thread::sleep(ACTION_DELAY));
                    }
                    false
                }
                None => {
                    if let Some(err) = probe.error.as_deref() {
                        self.emit_debug(
                            "Battle",
                            &format!("通用跳过前技能确认弹窗模板不可用，继续原流程: {err}"),
                        );
                    }
                    false
                }
            },
            Err(err) => {
                self.emit_debug(
                    "Battle",
                    &format!("通用跳过前技能确认弹窗探测失败，继续原流程: {err}"),
                );
                false
            }
        })
    }

    pub(super) fn tap_skip_animation_button(&mut self, reason: &str) -> bool {
        self.emit_local_debug("Battle", &format!("点击战斗跳过区: {reason}"));
        self.tap_at("Battle", SKIP_ANIMATION_BUTTON)
    }

    pub(super) fn hold_skip_animation_button(&mut self, reason: &str, hold_ms: u32) -> bool {
        self.emit_local_debug("Battle", &format!("长按战斗跳过区 ({hold_ms}ms): {reason}"));
        self.press_at("Battle", SKIP_ANIMATION_BUTTON, hold_ms)
    }

    fn capture_skill_use_probe_frame(&mut self) -> AutomationResult<PathBuf> {
        let dir = crate::profile_data_dir(&self.app_handle)
            .join("debug")
            .join("skill-use-probes");
        std::fs::create_dir_all(&dir).context("创建技能确认 probe 截图目录失败")?;
        let timestamp_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .context("获取技能确认 probe 时间戳失败")?
            .as_millis();
        let path = dir.join(format!("skill-use-probe-{timestamp_ms}.jpg"));
        let jpeg = self
            .sidecar()
            .get_frame_jpeg(0.0)
            .context("获取技能确认 probe 视频帧失败")?;
        std::fs::write(&path, jpeg).context("写入技能确认 probe 截图失败")?;
        Ok(path)
    }

    pub(crate) fn select_enemy_target(&mut self, target: Option<&str>) -> AutomationResult<()> {
        let Some(point) = enemy_target_position(target) else {
            return Ok(());
        };
        self.emit(
            "Battle",
            &format!("选择敌方目标: {}", target.unwrap_or("?")),
        );
        if !self.tap_at("Battle", point) {
            return Ok(());
        }
        battle_step!(self, "battle.poll_wait", thread::sleep(ACTION_DELAY));
        self.skip_after_skill()?;
        Ok(())
    }

    fn execute_skill_selection(
        &mut self,
        selection: &crate::SkillSelection,
        action_label: &str,
    ) -> bool {
        let Some(point) = skill_selection_option_position(selection) else {
            if self.config.story_clear {
                return false;
            }
            return self
                .fail_skill_execution(action_label, "技能二次选择配置无效或暂不支持该选项数量");
        };
        self.emit(
            "Battle",
            &format!(
                "选择技能选项: {}",
                selection.label.as_deref().unwrap_or("未命名选项")
            ),
        );
        self.emit_skill_tap_debug("点击技能二次选择", point);
        if !self.tap_at("Battle", point) {
            if self.config.story_clear {
                return false;
            }
            return self.fail_skill_execution(action_label, "点击技能二次选择失败");
        }
        battle_step!(self, "battle.poll_wait", thread::sleep(ACTION_DELAY));
        !self.is_cancelled()
    }

    pub(super) fn recover_story_clear_unavailable_skill(
        &mut self,
        action_label: &str,
        close_equipment_drawer: bool,
    ) -> AutomationResult<()> {
        self.emit_warn(
            "Battle",
            &format!("剧情模式跳过当前不可用技能（可能冷却中/眩晕/封技）: {action_label}"),
        );
        if self.is_cancelled() {
            return Ok(());
        }
        if let Ok(close_btn) = self.sidecar().find_element_by_name(
            None,
            BATTLE_SCREEN,
            SKILL_TARGET_CLOSE_BUTTON_ELEMENT,
        ) {
            if close_btn.found {
                let _ = self.tap_at("Battle", Point::new(close_btn.x, close_btn.y));
                battle_step!(self, "battle.poll_wait", thread::sleep(Duration::from_millis(350)));
            }
        }
        if let Ok(oc_close) = self.sidecar().find_element_by_name(
            None,
            BATTLE_SCREEN,
            ORDER_CHANGE_CLOSE_BUTTON_ELEMENT,
        ) {
            if oc_close.found {
                let _ = self.tap_at("Battle", Point::new(oc_close.x, oc_close.y));
                battle_step!(self, "battle.poll_wait", thread::sleep(Duration::from_millis(350)));
            }
        }
        let attack_visible = self
            .sidecar()
            .find_element_by_name(None, BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)
            .is_ok_and(|m| m.found);
        if close_equipment_drawer && attack_visible {
            let _ = self.tap_at("Battle", EQUIPMENT_BUTTON);
            battle_step!(self, "battle.poll_wait", thread::sleep(Duration::from_millis(350)));
        } else if !attack_visible {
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
                    let _ = self.tap_skip_animation_button("剧情跳过异常技能后等待动画结束");
                    last_skip = Instant::now();
                }
                battle_step!(self, "battle.poll_wait", thread::sleep(Duration::from_millis(250)));
            }
        }
        Ok(())
    }
}

mod helpers;
pub(crate) use helpers::*;

mod execution;
