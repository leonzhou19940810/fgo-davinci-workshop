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
/// Scheduled runs and first clears prohibit spending Command Spells.
pub(crate) fn command_spell_allowed(config: &RunConfig) -> bool {
    !config.scheduler_zero_spend && !config.story_clear && !config.chapter_clear
}

/// Strip `Action::CommandSpell` entries from saved normal-team battle scenes
/// when the run config forbids Command Spells.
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

#[derive(Debug, PartialEq, Eq)]
enum SlotPoll {
    Wait,
    Retry,
    Confirmed,
    TimedOut,
}

#[derive(Clone, Copy, Debug)]
struct OrderChangeFrame {
    id: u64,
    // A missing dialog is not an unselected slot.
    selected: Option<bool>,
}

fn order_change_frame(
    cv: &mut SidecarClient,
    probe: Point,
    server: Server,
) -> io::Reading<OrderChangeFrame> {
    cv.read_live_snapshot(|cv| {
        let id = cv.stream_frame_id().ok_or("换人画面缺少帧号")?;
        let open = cv
            .find_element_by_name(None, BATTLE_SCREEN, ORDER_CHANGE_CLOSE_BUTTON_ELEMENT)?
            .found;
        let selected = if open {
            Some(
                cv.probe_order_change_selection(None, probe.x, probe.y, server)?
                    .selected,
            )
        } else {
            None
        };
        Ok(OrderChangeFrame { id, selected })
    })
}

#[derive(Default)]
struct OrderChangePoll {
    last_frame: Option<u64>,
    missed: bool,
    retried: bool,
}

impl OrderChangePoll {
    fn observe(&mut self, elapsed: Duration, frame: Option<OrderChangeFrame>) -> SlotPoll {
        let fresh = frame.filter(|f| self.last_frame.is_none_or(|prev| f.id > prev));
        if let Some(f) = fresh {
            self.last_frame = Some(f.id);
        }
        let selected = fresh.and_then(|f| f.selected);
        if selected == Some(true) {
            return SlotPoll::Confirmed;
        }
        if elapsed >= SKILL_WAIT_TIMEOUT {
            return SlotPoll::TimedOut;
        }
        let consecutive = self.missed && selected == Some(false);
        self.missed = selected == Some(false);
        if !self.retried && consecutive && elapsed >= ORDER_CHANGE_SELECTION_TIMEOUT {
            SlotPoll::Retry
        } else {
            SlotPoll::Wait
        }
    }

    fn retry<P: io::ObservationPort>(
        &mut self,
        touch: &mut click_firewall::ClickFirewall,
        port: &mut P,
        cancel: &AtomicBool,
        point: Point,
        recheck: impl FnOnce(&mut P) -> AutomationResult<(Duration, Option<OrderChangeFrame>)>,
    ) -> AutomationResult<SlotPoll> {
        let mut outcome = SlotPoll::Wait;
        let sent = touch.retry_tap_if(port, cancel, point, |port| {
            // The firewall's OCR may outlast SELECT's entrance animation.
            // Require another strictly newer, still-open, unselected frame.
            let (elapsed, frame) = recheck(port)?;
            outcome = self.observe(elapsed, frame);
            Ok(outcome == SlotPoll::Retry)
        });
        if cancel.load(Ordering::Acquire) {
            return Ok(SlotPoll::Wait);
        }
        if sent? {
            self.retried = true;
        }
        Ok(outcome)
    }
}

#[derive(Default)]
pub(crate) struct SkillActivationProbe {
    previous_frame_id: Option<u64>,
    previous_hidden: bool,
    previous_cooldown: bool,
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
    /// A skill that is not unlocked has no icon. A tap there opens the servant's
    /// details instead. Every servant has the first skill, so its icon must be
    /// readable in the same frame. Otherwise nothing is known and the slot counts
    /// as present.
    pub(super) fn servant_skill_locked(&mut self, pos: Point) -> AutomationResult<bool> {
        let Some(row) = SERVANT_SKILLS.iter().find(|row| row[1..].contains(&pos)) else {
            return Ok(false);
        };
        let reading = self.observations().skill_icon_edges(&[row[0], pos]);
        let edges = self.recoverable_probe(reading)?;
        Ok(matches!(edges.as_deref(), Ok([first, slot]) if *first >= 0.9 && *slot < 0.6))
    }

    fn skill_slot_luma(&mut self, pos: Point) -> Option<f64> {
        self.observations().slot_luma(pos).ok()
    }

    fn skill_evidence(
        &mut self,
        tracker: &mut SkillActivationProbe,
        scratch: &mut Option<tempfile::TempDir>,
        slot: Option<(Point, f64)>,
    ) -> AutomationResult<(SkillEvidence, Option<PathBuf>)> {
        let sample = self
            .observations()
            .skill_sample(slot.map(|(point, _)| point), scratch)?;
        Ok((
            tracker.stable_reading(&sample, slot.map(|(_, pre)| pre)).0,
            sample.image,
        ))
    }

    fn fail_skill_execution(&self, action_label: &str, reason: &str) -> bool {
        if self.input_interrupted() {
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
        let start = self.clock.now();
        let mut poll = OrderChangePoll::default();
        let server = self.server;
        if self.is_cancelled() {
            return Ok(false);
        }
        self.emit_skill_tap_debug("点击换人槽位", tap_pos);
        if !self.tap_at("Battle", tap_pos) {
            return Ok(false);
        }
        while !self.is_cancelled() {
            battle_step!(
                self,
                "battle.poll_wait",
                self.clock.sleep(ORDER_CHANGE_SELECTION_CONFIRM_DELAY)
            );
            if self.is_cancelled() {
                return Ok(false);
            }
            let frame = match order_change_frame(self.sidecar(), probe_pos, server).recoverable()? {
                Ok(frame) => {
                    self.emit_debug(
                        "Battle",
                        &format!("Order Change {line}选择 probe: {frame:?}"),
                    );
                    Some(frame)
                }
                Err(err) => {
                    self.emit_debug(
                        "Battle",
                        &format!("Order Change {line}选择 probe 失败: {err}"),
                    );
                    None
                }
            };
            if self.is_cancelled() {
                return Ok(false);
            }
            let mut outcome = poll.observe(self.clock.elapsed(start), frame);
            if outcome == SlotPoll::Retry {
                if self.resume_pending() {
                    return Err(checkpoint::UNPROVEN.into());
                }
                let clock = &self.clock;
                let cv = self
                    .io
                    .desktop()
                    .and_then(|host| host.cv.as_mut())
                    .ok_or("图像识别尚未就绪")?;
                outcome = poll.retry(&mut self.touch, cv, &self.cancel, tap_pos, |cv| {
                    let frame = order_change_frame(cv, probe_pos, server)
                        .recoverable()?
                        .ok();
                    Ok((clock.elapsed(start), frame))
                })?;
                if self.is_cancelled() {
                    return Ok(false);
                }
            }
            match outcome {
                SlotPoll::Confirmed => return Ok(true),
                SlotPoll::TimedOut => {
                    self.emit_warn(
                        "Battle",
                        &format!("Order Change {line}选择未确认，已超过确认时间"),
                    );
                    return Ok(false);
                }
                SlotPoll::Retry => self.emit_warn(
                    "Battle",
                    &format!("Order Change {line}选择未确认，已补点一次"),
                ),
                SlotPoll::Wait => {}
            }
        }
        Ok(false)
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
        battle_step!(self, "battle.poll_wait", self.clock.sleep(ACTION_DELAY));
        Ok(())
    }

    /// Fast animation acceleration used right after `handle_skill_post_tap`
    /// already verified that no skill-confirmation dialog is open. On streamed
    /// touch backends (scrcpy), holds `SKIP_ANIMATION_BUTTON` immediately so
    /// FGO's press-and-hold skill speedup kicks in from the start of the
    /// animation; on command-based ADB fallback, keeps a single tap + short
    /// settle sleep.
    pub(crate) fn skip_after_confirmed_skill(&mut self) -> bool {
        if self.touch.supports_continuous_hold() {
            return self.start_skip_animation_hold(
                "技能生效后持续长按加速",
                SKILL_CONTINUOUS_HOLD_WATCHDOG_MS,
            );
        }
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
                    self.clock.sleep(Duration::from_millis(100))
                );
                tapped
            }
        }
    }

    fn handle_pending_skill_use_dialog_before_skip(&mut self) -> AutomationResult<bool> {
        if self.is_cancelled() {
            return Ok(false);
        }

        // A dead stream is fatal even when the dialog itself is optional.
        let mut scratch = self.skill_capture_dir()?;
        let snapshot = if scratch.is_some() {
            self.observations().skill_sample(None, &mut scratch)?.image
        } else {
            None
        };
        Ok(
            match self
                .probe_skill_use_dialog(snapshot.as_deref())
                .recoverable()?
            {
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
                        battle_step!(self, "battle.poll_wait", self.clock.sleep(ACTION_DELAY));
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
                            battle_step!(self, "battle.poll_wait", self.clock.sleep(ACTION_DELAY));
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
            },
        )
    }

    pub(super) fn tap_skip_animation_button(&mut self, reason: &str) -> bool {
        self.emit_local_debug("Battle", &format!("点击战斗跳过区: {reason}"));
        self.tap_at("Battle", SKIP_ANIMATION_BUTTON)
    }

    pub(super) fn hold_skip_animation_button(&mut self, reason: &str, hold_ms: u32) -> bool {
        self.emit_local_debug("Battle", &format!("长按战斗跳过区 ({hold_ms}ms): {reason}"));
        self.press_at("Battle", SKIP_ANIMATION_BUTTON, hold_ms)
    }

    pub(super) fn start_skip_animation_hold(&mut self, reason: &str, max_ms: u32) -> bool {
        use super::click_firewall::{Gesture, Intent};
        self.emit_local_debug("Battle", reason);
        battle_step!(
            self,
            "battle.skip_animation",
            self.send_gesture(
                "Battle",
                "按压",
                Gesture::HoldStart(SKIP_ANIMATION_BUTTON, max_ms),
                Intent::Ordinary
            )
        )
    }

    fn capture_skill_use_probe_frame(&self, snapshot: &Path) -> AutomationResult<PathBuf> {
        let dir = crate::profile_data_dir(self.app())
            .join("debug")
            .join("skill-use-probes");
        std::fs::create_dir_all(&dir).context("创建技能确认 probe 截图目录失败")?;
        let timestamp_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .context("获取技能确认 probe 时间戳失败")?
            .as_millis();
        let path = dir.join(format!("skill-use-probe-{timestamp_ms}.png"));
        std::fs::copy(snapshot, &path).context("写入技能确认 probe 截图失败")?;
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
        battle_step!(self, "battle.poll_wait", self.clock.sleep(ACTION_DELAY));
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
        battle_step!(self, "battle.poll_wait", self.clock.sleep(ACTION_DELAY));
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
                battle_step!(
                    self,
                    "battle.poll_wait",
                    self.clock.sleep(Duration::from_millis(350))
                );
            }
        }
        if let Ok(oc_close) = self.sidecar().find_element_by_name(
            None,
            BATTLE_SCREEN,
            ORDER_CHANGE_CLOSE_BUTTON_ELEMENT,
        ) {
            if oc_close.found {
                let _ = self.tap_at("Battle", Point::new(oc_close.x, oc_close.y));
                battle_step!(
                    self,
                    "battle.poll_wait",
                    self.clock.sleep(Duration::from_millis(350))
                );
            }
        }
        let attack_visible = self
            .observations()
            .element(BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)
            .is_ok_and(|m| m.found);
        if close_equipment_drawer && attack_visible {
            let _ = self.tap_at("Battle", EQUIPMENT_BUTTON);
            battle_step!(
                self,
                "battle.poll_wait",
                self.clock.sleep(Duration::from_millis(350))
            );
        } else if !attack_visible {
            let wait_start = self.clock.now();
            let mut last_skip = self.clock.now();
            while self.clock.elapsed(wait_start) < Duration::from_secs(6) {
                if self.is_cancelled() {
                    return Ok(());
                }
                if self
                    .observations()
                    .element(BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)
                    .is_ok_and(|m| m.found)
                {
                    break;
                }
                if self.clock.elapsed(last_skip) >= Duration::from_millis(900) {
                    let _ = self.tap_skip_animation_button("剧情跳过异常技能后等待动画结束");
                    last_skip = self.clock.now();
                }
                battle_step!(
                    self,
                    "battle.poll_wait",
                    self.clock.sleep(Duration::from_millis(250))
                );
            }
        }
        Ok(())
    }
}

mod helpers;
pub(crate) use helpers::*;

mod execution;
mod receipt;
mod spell;

#[cfg(test)]
mod order_change_tests {
    use super::*;
    use crate::runner::io::{ObservationPort, Reading, SkillSample};
    use crate::screen::{ElementMatch, OcrRegionResult};
    use std::sync::atomic::AtomicUsize;
    use SlotPoll::*;

    fn frame(id: u64, selected: Option<bool>) -> Option<OrderChangeFrame> {
        Some(OrderChangeFrame { id, selected })
    }

    #[test]
    fn order_change_polls_through_late_front_and_slow_first_back_probe_without_toggling() {
        for times in [
            &[550, 1116, 1681][..],
            &[560, 1113, 1666, 2232],
            &[3886, 4440],
            &[3681, 4235],
        ] {
            let mut poll = OrderChangePoll::default();
            for &ms in &times[..times.len() - 1] {
                assert_eq!(
                    poll.observe(Duration::from_millis(ms), frame(ms, Some(false))),
                    Wait
                );
            }
            let ms = *times.last().unwrap();
            assert_eq!(
                poll.observe(Duration::from_millis(ms), frame(ms, Some(true))),
                Confirmed
            );
        }
    }

    #[test]
    fn order_change_retry_requires_open_dialog_and_two_fresh_misses() {
        let mut poll = OrderChangePoll::default();
        for (sec, sample, expected) in [
            (1, frame(1, Some(false)), Wait),
            (2, frame(2, Some(false)), Wait),
            (3, None, Wait),
            (4, frame(4, Some(false)), Wait),
            (5, frame(5, None), Wait),
            (6, frame(6, Some(false)), Wait),
            (7, frame(6, Some(false)), Wait),
            (8, frame(5, Some(false)), Wait),
            (9, frame(7, Some(false)), Wait),
            (10, frame(8, Some(false)), Retry),
            (15, frame(9, Some(false)), TimedOut),
        ] {
            assert_eq!(poll.observe(Duration::from_secs(sec), sample), expected);
        }
    }

    #[derive(Clone, Copy)]
    enum DuringOcr {
        LateSelect,
        SameFrame,
        Closed,
        Unknown,
        Timeout,
        Cancel,
        CancelAfterProbe,
        StillMissed,
    }

    struct Camera {
        during: DuringOcr,
        checked: bool,
        cancel: Arc<AtomicBool>,
    }

    impl ObservationPort for Camera {
        fn ocr(&mut self, _: NormRect) -> Reading<OcrRegionResult> {
            self.checked = true;
            if matches!(self.during, DuringOcr::Cancel) {
                self.cancel.store(true, Ordering::Release);
            }
            Ok(OcrRegionResult {
                fragments: vec![],
                full_text: String::new(),
            })
        }
        fn screen(&mut self) -> Reading<Screen> {
            unreachable!()
        }
        fn battle_frame(&mut self, _: &[Point]) -> Reading<checkpoint::BattleFrame> {
            unreachable!()
        }
        fn label(&mut self) -> Reading<(String, f64)> {
            unreachable!()
        }
        fn element(&mut self, _: &str, _: &str) -> Reading<ElementMatch> {
            unreachable!()
        }
        fn scene(&mut self) -> Reading<Option<(u32, u32)>> {
            unreachable!()
        }
        fn slot_luma(&mut self, _: Point) -> Reading<f64> {
            unreachable!()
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

    struct Taps(Arc<AtomicUsize>);
    impl TouchBackend for Taps {
        fn name(&self) -> &'static str {
            "record-only"
        }
        fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
            assert_eq!((x, y), ORDER_CHANGE_SLOTS[1].to_physical(1920, 1080));
            self.0.fetch_add(1, Ordering::Relaxed);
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

    #[test]
    fn order_change_rechecks_after_firewall_ocr_and_never_taps_after_cancel() {
        use DuringOcr::*;
        let project =
            crate::commands::projects::new_project("换人".into(), false, Default::default());
        for (during, expected, count) in [
            (LateSelect, Confirmed, 0),
            (SameFrame, Wait, 0),
            (Closed, Wait, 0),
            (Unknown, Wait, 0),
            (Timeout, TimedOut, 0),
            (Cancel, Wait, 0),
            (CancelAfterProbe, Wait, 0),
            (StillMissed, Retry, 1),
        ] {
            let mut poll = OrderChangePoll::default();
            let elapsed = Duration::from_secs(4);
            assert_eq!(poll.observe(elapsed, frame(41, Some(false))), Wait);
            assert_eq!(poll.observe(elapsed, frame(42, Some(false))), Retry);
            let cancel = Arc::new(AtomicBool::new(false));
            let mut camera = Camera {
                during,
                checked: false,
                cancel: cancel.clone(),
            };
            let taps = Arc::new(AtomicUsize::new(0));
            let mut firewall = click_firewall::ClickFirewall::new(
                Box::new(Taps(taps.clone())),
                (1920, 1080),
                Server::Cn,
                &RunConfig::from_project(&project),
            );
            let outcome = poll
                .retry(
                    &mut firewall,
                    &mut camera,
                    &cancel,
                    ORDER_CHANGE_SLOTS[1],
                    |cam| {
                        assert!(cam.checked, "SELECT must be checked after the resource OCR");
                        let sample = match cam.during {
                            LateSelect => frame(43, Some(true)),
                            SameFrame => frame(42, Some(false)),
                            Closed => frame(43, None),
                            Unknown => None,
                            Timeout => return Ok((SKILL_WAIT_TIMEOUT, frame(43, Some(false)))),
                            Cancel => panic!("cancelled during OCR"),
                            CancelAfterProbe => {
                                cam.cancel.store(true, Ordering::Release);
                                frame(43, Some(false))
                            }
                            StillMissed => frame(43, Some(false)),
                        };
                        Ok((elapsed, sample))
                    },
                )
                .unwrap();
            assert!(camera.checked);
            assert_eq!(outcome, expected);
            assert_eq!(taps.load(Ordering::Relaxed), count);
            if count == 1 {
                for id in 44..=47 {
                    assert_eq!(poll.observe(elapsed, frame(id, Some(false))), Wait);
                }
            }
        }
    }
}
