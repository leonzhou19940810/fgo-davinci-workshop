//! Shared runner runtime helpers.
//!
//! These methods provide sidecar access, status emission, cancellation checks,
//! and touch/wait primitives used by the domain modules. Keeping them together
//! makes the domain modules depend on one small runtime surface instead of each
//! owning its own ADB or sidecar plumbing.

use super::click_firewall::{Gesture, Intent};
use super::*;
use crate::sync_util::MutexExt;

const ATTACK_RETRY_EXPIRED: &str = "反复点击攻击仍未进入指令卡画面，已保留现场";

pub(super) fn input_if_active<T>(cancel: &AtomicBool, touch: impl FnOnce() -> T) -> Option<T> {
    (!cancel.load(Ordering::Acquire)).then(touch)
}

impl Runner {
    // Conditional taps (speed, skill retries, raid and result checks) return
    // errors through `?` instead of send_gesture's boolean. Unwind the whole
    // action first so a veto cannot look like an already satisfied retry.
    pub(super) fn input_step<T>(
        &mut self,
        step: impl FnOnce(&mut Self) -> AutomationResult<T>,
        on_veto: impl FnOnce(GuardedPoll) -> T,
    ) -> AutomationResult<T> {
        match step(self) {
            Err(crate::automation_error::AutomationError::Message(message))
                if message == click_firewall::AP_VETO =>
            {
                Ok(on_veto(self.guard_ap_prompt()))
            }
            other => other,
        }
    }

    // -- helpers -------------------------------------------------------------

    pub(crate) fn transition_lifecycle(
        &self,
        event: RunnerLifecycleEvent,
    ) -> RunnerLifecycleTransition {
        let mut state = self.state.lock_or_recover();
        let transition = runner_lifecycle_transition(state.clone(), event);
        if transition.accepted {
            *state = transition.next.clone();
        }
        transition
    }

    pub(crate) fn emit(&self, screen: &str, message: &str) {
        self.emit_with_level(screen, message, LogLevel::Info);
    }

    pub(crate) fn emit_warn(&self, screen: &str, message: &str) {
        self.emit_with_level(screen, message, LogLevel::Warn);
    }

    /// Like [`emit`] but at `LogLevel::Debug`. Use for technical
    /// diagnostics that the user doesn't normally want to see — they
    /// stay hidden behind the operation-log "显示调试" toggle in the
    /// status bar. Keep these messages compact (a single line) since
    /// the panel doesn't wrap long entries gracefully.
    pub(crate) fn emit_debug(&self, screen: &str, message: &str) {
        self.emit_with_level(screen, message, LogLevel::Debug);
    }

    /// Local-only diagnostics for details that are useful during
    /// development but too noisy for packaged builds.
    pub(crate) fn emit_local_debug(&self, screen: &str, message: &str) {
        #[cfg(debug_assertions)]
        self.emit_with_level(screen, message, LogLevel::LocalDebug);

        #[cfg(not(debug_assertions))]
        let _ = (screen, message);
    }

    pub(crate) fn emit_with_level(&self, screen: &str, message: &str, level: LogLevel) {
        self.emit_with_level_and_meta(screen, message, level, None, None);
    }

    pub(crate) fn emit_attack(&self, message: &str, attack: AttackLogMeta) {
        self.emit_with_level_and_meta("Attack", message, LogLevel::Info, Some(attack), None);
    }

    pub(crate) fn emit_action(&self, message: &str, action: ActionLogMeta) {
        self.emit_with_level_and_meta("Battle", message, LogLevel::Info, None, Some(action));
    }

    pub(crate) fn emit_with_level_and_meta(
        &self,
        screen: &str,
        message: &str,
        level: LogLevel,
        attack: Option<AttackLogMeta>,
        action: Option<ActionLogMeta>,
    ) {
        let Some(app) = self.io.app() else {
            return;
        };
        let (state_str, status) = {
            let s = self.state.lock_or_recover();
            (format!("{:?}", *s), s.status())
        };
        crate::recognition_diagnostics::logs::record(app, screen, message);
        let _ = app.emit(
            "automation-status",
            AutomationEvent {
                state: state_str,
                status,
                current_screen: screen.into(),
                message: message.into(),
                level,
                attack,
                action,
            },
        );
    }

    /// Record the first result before handling a timeout, cancellation or tap error.
    pub(crate) fn detect_run_screen(&mut self) -> Result<Screen, crate::screen::CvError> {
        let screen = match self.observations().screen() {
            Ok(screen) => screen,
            Err(err) => {
                // Retry loops may keep the previous screen for navigation only.
                self.touch.clear_observation();
                return Err(err);
            }
        };
        self.touch.observe(screen);
        if self.resume_pending() && screen != Screen::Battle {
            return Err(crate::screen::CvError::Other(checkpoint::UNPROVEN.into()));
        }
        self.progress
            .lock_or_recover()
            .observe_battle_screen(screen);
        Ok(screen)
    }

    pub(crate) fn emit_run_progress(&self) {
        if let Some(recorder) = &self.run_recorder {
            recorder.checkpoint(self.completed_mission_runs, &self.ap_recovery_usage);
        }
        let progress = {
            let mut progress = self.progress.lock_or_recover();
            progress.completed_runs = self.completed_mission_runs;
            progress.reached_settlement |= self.completed_mission_runs > 0;
            progress.max_runs = self.config.max_mission_runs;
            progress.ap_recovery_usage = self.ap_recovery_usage.clone();
            progress.clone()
        };
        if let Some(app) = self.io.app() {
            let _ = app.emit("battle-run-progress", progress);
        }
    }

    pub(crate) fn record_ap_recovery_usage(&mut self, spend: RecoverySpend) {
        spend.record(&mut self.ap_recovery_usage);
        self.emit_run_progress();
    }

    pub(crate) fn checkpoint_run_statistics_if_due(&mut self) {
        if self.clock.elapsed(self.last_run_statistics_checkpoint) < Duration::from_secs(30) {
            return;
        }
        if let Some(recorder) = &self.run_recorder {
            recorder.checkpoint(self.completed_mission_runs, &self.ap_recovery_usage);
        }
        self.last_run_statistics_checkpoint = self.clock.now();
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// A rejected gesture must not be followed by a fallback tap or a
    /// secondary failure that overwrites the original stop reason.
    pub(super) fn input_interrupted(&self) -> bool {
        self.is_cancelled()
            || self.touch.ap_rechecks != 0
            || matches!(
                *self.state.lock_or_recover(),
                RunnerState::Finished | RunnerState::Error { .. }
            )
    }

    pub(crate) fn should_stop_after_current(&self) -> bool {
        self.stop_after_current.load(Ordering::Relaxed)
    }

    pub(crate) fn fail_action(&self, screen: &str, action: &str, err: String) {
        if self.is_cancelled() {
            return;
        }
        let message = format!("{action}失败: {err}");
        self.transition_lifecycle(RunnerLifecycleEvent::Failed {
            message: message.clone(),
        });
        self.emit(screen, &message);
    }

    pub(crate) fn tap_at(&mut self, screen: &str, point: Point) -> bool {
        self.send_gesture(screen, "点击", Gesture::Tap(point), Intent::Ordinary)
    }

    pub(super) fn try_tap_at(&mut self, point: Point) -> Result<(), String> {
        self.try_gesture(Gesture::Tap(point), Intent::Ordinary)
            .map(|_| ())
    }

    pub(super) fn try_gesture(
        &mut self,
        gesture: Gesture,
        intent: Intent,
    ) -> Result<Option<RecoverySpend>, String> {
        if self.resume_pending() {
            return Err(checkpoint::UNPROVEN.into());
        }
        self.touch
            .dispatch(self.io.port(), &self.cancel, gesture, intent)
    }

    pub(super) fn send_gesture(
        &mut self,
        screen: &str,
        action: &str,
        gesture: Gesture,
        intent: Intent,
    ) -> bool {
        if self.input_interrupted() {
            return false;
        }
        match self.try_gesture(gesture, intent) {
            Ok(_) => true,
            Err(err) if intent == Intent::Ordinary && err == click_firewall::AP_VETO => {
                self.guard_ap_prompt();
                false
            }
            Err(err) => {
                self.fail_action(screen, action, err);
                false
            }
        }
    }

    /// Hold a stationary touch at `point` for a controlled duration. The
    /// settle-style backend emits a real DOWN/MOVE/UP stream, which supports
    /// both long presses and short human-like presses that must not use
    /// Android's instantaneous `input tap`.
    pub(crate) fn press_at(&mut self, screen: &str, point: Point, duration_ms: u32) -> bool {
        self.send_gesture(
            screen,
            "按压",
            Gesture::Swipe(point, point, 0, Some(duration_ms)),
            Intent::Ordinary,
        )
    }

    pub(super) fn battle_input_budget(&self) -> Duration {
        engine::unknown_screen_budget(
            self.config.unknown_screen_timeout_count,
            false,
            self.config.chapter_clear,
        )
        .max(SKILL_WAIT_TIMEOUT)
    }

    pub(super) fn battle_input_expired(&self, start: Instant) -> bool {
        self.clock.elapsed(start) >= self.battle_input_budget()
    }

    pub(super) fn check_attack_retry_time(&self) -> AutomationResult<()> {
        if self
            .battle
            .first_attack_tap
            .is_some_and(|at| self.battle_input_expired(at))
        {
            return Err(ATTACK_RETRY_EXPIRED.into());
        }
        Ok(())
    }

    /// The firewall and the live target check can each block on OCR. Neither
    /// can authorize a tap once the original Attack wait has expired.
    pub(super) fn tap_with_attack_deadline(
        &mut self,
        point: Point,
        verify: impl FnOnce(&mut dyn io::ObservationPort) -> AutomationResult<bool>,
    ) -> AutomationResult<bool> {
        if self.resume_pending() {
            return Err(checkpoint::UNPROVEN.into());
        }
        let deadline = self
            .battle
            .first_attack_tap
            .map(|at| at + self.battle_input_budget());
        let clock = &self.clock;
        let check = || -> AutomationResult<()> {
            if deadline.is_some_and(|end| clock.now() >= end) {
                return Err(ATTACK_RETRY_EXPIRED.into());
            }
            Ok(())
        };
        check()?;
        self.touch
            .retry_tap_if(self.io.port(), &self.cancel, point, |port| {
                check()?;
                let verified = verify(port)?;
                check()?;
                Ok(verified)
            })
    }

    pub(crate) fn tap_attack_button(&mut self) -> AutomationResult<bool> {
        self.check_attack_retry_time()?;
        if !self.prepare_noble_phantasm_gauge_before_attack()? {
            return Ok(false);
        }
        self.capture_before_attack_if_enabled()?;
        if !battle_step!(
            self,
            "battle.tap_attack",
            if self.battle.first_attack_tap.is_some() {
                self.tap_with_attack_deadline(ATTACK_BUTTON, |_| Ok(true))?
            } else {
                self.tap_at("Battle", ATTACK_BUTTON)
            }
        ) {
            return Ok(false);
        }
        self.transition_battle_flow(BattleFlowEvent::AttackButtonTapped {
            at: self.clock.now(),
        });
        Ok(true)
    }

    pub(crate) fn swipe_at(
        &mut self,
        screen: &str,
        from: Point,
        to: Point,
        duration_ms: u32,
    ) -> bool {
        self.send_gesture(
            screen,
            "滑动",
            Gesture::Swipe(from, to, duration_ms, None),
            Intent::Ordinary,
        )
    }

    /// "Press, drag, hold, release" swipe via the active `TouchBackend`.
    /// Use this for any swipe whose precise stopping position matters
    /// — the settle window prevents Android's fling momentum from
    /// continuing the scroll past the lift-off coordinate.
    pub(crate) fn swipe_with_settle_at(
        &mut self,
        screen: &str,
        from: Point,
        to: Point,
        swipe_ms: u32,
        settle_ms: u32,
    ) -> bool {
        self.send_gesture(
            screen,
            "滑动",
            Gesture::Swipe(from, to, swipe_ms, Some(settle_ms)),
            Intent::Ordinary,
        )
    }

    /// Tap `point` repeatedly, every `interval`, until either
    /// `sidecar.detect()` returns a screen different from `from_screen`,
    /// `timeout` elapses, or the user cancels the run.
    ///
    /// The bond and EXP result pages in particular have a ~3–5 s
    /// per-servant level-up / bond animation that absorbs the very first
    /// tap silently — the page stays mounted until the animation
    /// completes, so the legacy "one tap per main-loop poll" cadence
    /// (~one tap every 800 ms) wastes most of those taps and leaves the
    /// runner sitting on the result page much longer than necessary.
    /// Tapping inside the handler at a tighter cadence and bailing the
    /// instant the screen actually changes drops the average bond-screen
    /// dwell from ~6 s to under 2 s on common quests.
    ///
    /// Returns ``true`` when the screen changed away from `from_screen`,
    /// ``false`` on timeout, cancellation, or ADB tap failure (which is
    /// already reported via `fail_action` from `tap_at`).
    pub(crate) fn tap_until_screen_changes(
        &mut self,
        screen_label: &str,
        from_screen: Screen,
        point: Point,
        interval: Duration,
        timeout: Duration,
    ) -> AutomationResult<bool> {
        #[cfg(dev)]
        let _span = battle_span!(self, "battle.element_wait").entered();
        let start = self.clock.now();
        let mut taps: u32 = 0;
        loop {
            if self.is_cancelled() {
                return Ok(false);
            }
            if self.bound_cn_raid() && from_screen == Screen::BattleResultExp {
                if self.resume_pending() {
                    return Err(checkpoint::UNPROVEN.into());
                }
                if !self
                    .touch
                    .retry_tap_if(self.io.port(), &self.cancel, point, |port| {
                        Ok(port.screen().recoverable()?.ok() == Some(from_screen))
                    })?
                {
                    return Ok(true);
                }
            } else if !self.tap_at(screen_label, point) {
                return Ok(false);
            }
            taps += 1;
            self.clock.sleep(interval);
            // detect() failures are best-effort here — treat them as
            // "screen unchanged" so we keep tapping rather than bailing.
            // A persistent CV error will surface on the main loop's
            // next iteration via the same call path.
            let detected = self
                .detect_run_screen()
                .recoverable()?
                .unwrap_or(from_screen);
            if detected != from_screen {
                return Ok(true);
            }
            if self.clock.elapsed(start) >= timeout {
                self.emit(
                    screen_label,
                    &format!("等待画面切换超时 (已点击 {taps} 次)"),
                );
                return Ok(false);
            }
        }
    }

    /// Like [`Self::tap_until_screen_changes`], but preserves the sidecar's
    /// raw screen label. Result overlays such as `BattleResultBondLevelUp`
    /// intentionally map to the same public `Screen` variant as their base
    /// result page, so comparing only `Screen` would tap straight through the
    /// overlay and make the next main-loop pass handle it as the base page.
    pub(crate) fn tap_until_screen_label_changes(
        &mut self,
        screen_label: &str,
        from_label: &str,
        point: Point,
        interval: Duration,
        timeout: Duration,
    ) -> AutomationResult<bool> {
        let start = self.clock.now();
        let mut taps: u32 = 0;
        loop {
            if self.is_cancelled() {
                return Ok(false);
            }
            if self.bound_cn_raid() {
                if self.resume_pending() {
                    return Err(checkpoint::UNPROVEN.into());
                }
                if !self
                    .touch
                    .retry_tap_if(self.io.port(), &self.cancel, point, |port| {
                        Ok(port
                            .label()
                            .recoverable()?
                            .is_ok_and(|(label, _)| label == from_label))
                    })?
                {
                    return Ok(true);
                }
            } else if !self.tap_at(screen_label, point) {
                return Ok(false);
            }
            taps += 1;
            self.clock.sleep(interval);
            let Ok((detected, _)) = self.observations().label().recoverable()? else {
                return Ok(false);
            };
            if detected != from_label {
                return Ok(true);
            }
            if self.clock.elapsed(start) >= timeout {
                self.emit(
                    screen_label,
                    &format!("等待画面切换超时 (已点击 {taps} 次)"),
                );
                return Ok(false);
            }
        }
    }

    pub(crate) fn wait_for_element_visible(
        &mut self,
        screen: &str,
        element: &str,
        timeout: Duration,
        status_text: &str,
        timeout_text: &str,
    ) -> AutomationResult<SkillWait> {
        let ready =
            self.wait_for_element_state(screen, element, true, timeout, status_text, timeout_text)?;
        Ok(SkillWait::after_poll(ready, self.is_cancelled()))
    }

    pub(crate) fn wait_for_element_hidden(
        &mut self,
        screen: &str,
        element: &str,
        timeout: Duration,
        status_text: &str,
        timeout_text: &str,
    ) -> AutomationResult<SkillWait> {
        let ready = self.wait_for_element_state(
            screen,
            element,
            false,
            timeout,
            status_text,
            timeout_text,
        )?;
        Ok(SkillWait::after_poll(ready, self.is_cancelled()))
    }

    pub(crate) fn wait_for_element_state(
        &mut self,
        screen: &str,
        element: &str,
        expected_found: bool,
        timeout: Duration,
        status_text: &str,
        timeout_text: &str,
    ) -> AutomationResult<bool> {
        let start = self.clock.now();
        let mut tick: u32 = 0;
        loop {
            if self.is_cancelled() {
                return Ok(false);
            }
            let found = match self
                .observations()
                .element(BATTLE_SCREEN, element)
                .recoverable()?
            {
                Ok(matched) => Some(matched.found),
                Err(err) => {
                    eprintln!(
                        "[runner] find_element_by_name({BATTLE_SCREEN}.{element}) failed: {err}"
                    );
                    None
                }
            };
            if self.is_cancelled() {
                return Ok(false);
            }
            if found == Some(expected_found) {
                return Ok(true);
            }
            if self.clock.elapsed(start) >= timeout {
                self.emit_warn(screen, timeout_text);
                return Ok(false);
            }
            tick += 1;
            if tick % 4 == 1 {
                self.emit_debug(screen, status_text);
            }
            battle_step!(
                self,
                "battle.poll_wait",
                self.clock.sleep(SKILL_POLL_INTERVAL)
            );
        }
    }

    /// Block until the Battle HUD is reliably interactive again after
    /// returning from an overlay or card selection.
    pub(crate) fn wait_for_attack_button(
        &mut self,
        screen: &str,
        timeout: Duration,
    ) -> AutomationResult<bool> {
        self.wait_for_attack_button_inner(screen, timeout, false)
    }

    /// Block until the Battle HUD is reliably interactive again after a
    /// skill, Order Change, or Command Spell animation. While the HUD is
    /// completely hidden, holds the safe top-right skip zone on streamed touch
    /// backends (scrcpy) to keep FGO's press-and-hold skill acceleration
    /// engaged.
    pub(crate) fn wait_for_skill_animation_finish(
        &mut self,
        screen: &str,
        timeout: Duration,
    ) -> AutomationResult<SkillWait> {
        let ready = self.wait_for_attack_button_inner(screen, timeout, true)?;
        Ok(SkillWait::after_poll(ready, self.is_cancelled()))
    }

    fn wait_for_attack_button_inner(
        &mut self,
        screen: &str,
        timeout: Duration,
        accelerate_skill: bool,
    ) -> AutomationResult<bool> {
        let result = self.wait_for_attack_button_loop(screen, timeout, accelerate_skill);
        let release = self.touch.release_hold();
        let ready = result?;
        release?;
        Ok(ready)
    }

    /// One successful observation per tick. Keep a contact through partial
    /// HUD recovery, but only begin a new segment with both controls hidden.
    pub(super) fn poll_skill_animation_hold(
        &mut self,
        started_at: &mut Option<Instant>,
        hidden: bool,
    ) -> AutomationResult<bool> {
        if started_at.is_none() && hidden {
            if !self.start_skip_animation_hold(
                "技能动画持续长按加速",
                SKILL_CONTINUOUS_HOLD_WATCHDOG_MS,
            ) {
                return Ok(false);
            }
            *started_at = Some(self.clock.now());
        }
        let mut delay = SKILL_HOLD_POLL_INTERVAL;
        if let Some(at) = *started_at {
            let remaining = Duration::from_millis(SKILL_CONTINUOUS_HOLD_SEGMENT_MS)
                .saturating_sub(self.clock.elapsed(at));
            if remaining.is_zero() {
                self.touch.release_hold()?;
                *started_at = None;
                // Re-read the HUD before requesting another firewall check.
                return Ok(true);
            }
            delay = delay.min(remaining);
        }
        battle_step!(self, "battle.poll_wait", self.clock.sleep(delay));
        Ok(true)
    }

    fn wait_for_attack_button_loop(
        &mut self,
        screen: &str,
        timeout: Duration,
        accelerate_skill: bool,
    ) -> AutomationResult<bool> {
        #[cfg(dev)]
        let _span = battle_span!(self, "battle.actionable_wait").entered();
        let start = self.clock.now();
        let continuous = accelerate_skill && self.touch.supports_continuous_hold();
        let mut hold_started_at = self.touch.is_holding().then_some(start);
        let mut last_skip_tap = start;
        let mut tick: u32 = 0;
        let mut last_visibility: Option<(bool, bool)> = None;
        loop {
            if self.is_cancelled() {
                return Ok(false);
            }
            let ready = self.observations().battle_ready().recoverable()?;
            let observed = ready.is_ok();
            let (attack_visible, menu_visible) = ready.unwrap_or((false, false));
            if self.is_cancelled() {
                return Ok(false);
            }
            if !observed && hold_started_at.is_some() {
                self.touch.release_hold()?;
                hold_started_at = None;
            }
            let visibility = (attack_visible, menu_visible);
            if last_visibility != Some(visibility) {
                self.emit_local_debug(
                    screen,
                    &format!(
                        "battle_ready_probe attack_visible={attack_visible} menu_visible={menu_visible}"
                    ),
                );
                last_visibility = Some(visibility);
            }
            if attack_visible && menu_visible {
                return Ok(true);
            }
            if self.clock.elapsed(start) >= timeout {
                self.emit_local_debug(
                    screen,
                    &format!(
                        "battle_ready_probe timeout attack_visible={attack_visible} menu_visible={menu_visible}"
                    ),
                );
                self.emit_warn(screen, "等待攻击按钮超时");
                return Ok(false);
            }
            if continuous && observed {
                if !self.poll_skill_animation_hold(
                    &mut hold_started_at,
                    !attack_visible && !menu_visible,
                )? {
                    return Ok(false);
                }
                continue;
            }
            let mut held_to_accelerate = false;
            if observed && !attack_visible && !menu_visible {
                if accelerate_skill {
                    match skill_animation_skip_gesture(self.touch.timing()) {
                        SkillSkipGesture::HoldMs(hold_ms) => {
                            if !battle_step!(
                                self,
                                "battle.skip_animation",
                                self.hold_skip_animation_button(
                                    "等待技能动画结束时长按加速",
                                    hold_ms,
                                )
                            ) {
                                return Ok(false);
                            }
                            last_skip_tap = self.clock.now();
                            held_to_accelerate = true;
                        }
                        SkillSkipGesture::Tap => {
                            if self.clock.elapsed(last_skip_tap) >= Duration::from_millis(450) {
                                let _ = self.tap_skip_animation_button("等待技能动画结束时快进");
                                last_skip_tap = self.clock.now();
                            }
                        }
                    }
                } else if self.clock.elapsed(last_skip_tap) >= Duration::from_millis(450) {
                    let _ = self.tap_skip_animation_button("等待技能动画结束时快进");
                    last_skip_tap = self.clock.now();
                }
            }
            tick += 1;
            if tick % 4 == 1 {
                self.emit_debug(screen, "等待技能动画结束…");
            }
            if !held_to_accelerate {
                battle_step!(
                    self,
                    "battle.poll_wait",
                    self.clock.sleep(SKILL_POLL_INTERVAL)
                );
            }
        }
    }
}
