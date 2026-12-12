//! Friend-point summon confirmation and results.

use super::*;

impl FriendPointSummonRunner {
    pub(super) fn handle_verify_start(
        &mut self,
        checks: u8,
        stable_matches: u8,
    ) -> AutomationResult<Option<WorkflowState>> {
        let observation = match self.observe_start(true).recoverable()? {
            Ok(observation) => observation,
            Err(error) => {
                self.fail("", format!("友情点页面识别失败: {error}"));
                return Ok(None);
            }
        };
        let next_checks = checks.saturating_add(1);
        let next_stable = if observation == ObservedScreen::Main {
            stable_matches.saturating_add(1)
        } else {
            0
        };

        if next_stable >= REQUIRED_STABLE_MATCHES {
            self.emit(
                "FriendPointSummonMain",
                "已记录本次目标主页，接下来通过确认框验证友情点召唤",
            );
            if !self.tap_at("FriendPointSummonMain", SUMMON_100_BUTTON) {
                return Ok(None);
            }
            self.emit("FriendPointSummonMain", "点击“召唤 × 100”");
            return Ok(Some(WorkflowState::AwaitConfirmation {
                origin: ConfirmationOrigin::Initial,
                checks: 0,
                stable_matches: 0,
                action_taps: 1,
                shell_matches: 0,
                last_tap: Instant::now(),
            }));
        }

        if next_checks >= START_MAX_CHECKS {
            self.fail(
                current_screen_name(observation),
                "启动失败：无法稳定记录目标主页，请停留在国服友情点抽取主页后重试".into(),
            );
            return Ok(None);
        }

        self.emit(
            current_screen_name(observation),
            &format!("正在记录目标主页特征… ({next_checks}/{START_MAX_CHECKS})"),
        );
        Ok(Some(WorkflowState::VerifyStart {
            checks: next_checks,
            stable_matches: next_stable,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_await_confirmation(
        &mut self,
        origin: ConfirmationOrigin,
        checks: u8,
        stable_matches: u8,
        action_taps: u8,
        shell_matches: u8,
        last_tap: Instant,
    ) -> AutomationResult<Option<WorkflowState>> {
        let observed = match origin {
            ConfirmationOrigin::Initial => self.observe_start(false).recoverable()?,
            ConfirmationOrigin::Repeat => self.observe().recoverable()?,
        };
        let observation = match observed {
            Ok(observation) => observation,
            Err(error) => {
                self.fail("", format!("友情点确认框识别失败: {error}"));
                return Ok(None);
            }
        };
        let next_checks = checks.saturating_add(1);
        let next_stable = if observation == ObservedScreen::Confirmation {
            stable_matches.saturating_add(1)
        } else {
            0
        };
        let next_shell_matches = if observation == ObservedScreen::SummonShell {
            shell_matches.saturating_add(1)
        } else {
            0
        };

        if next_stable >= REQUIRED_STABLE_MATCHES {
            self.emit(
                "FriendPointSummonConfirmation",
                "已确认弹窗为友情点100次召唤",
            );
            if !self.tap_at("FriendPointSummonConfirmation", CONFIRM_BUTTON) {
                return Ok(None);
            }
            self.emit("FriendPointSummonConfirmation", "点击“决定”");
            let now = Instant::now();
            return Ok(Some(WorkflowState::AwaitResult {
                started_at: now,
                last_skip_tap: now.checked_sub(SKIP_TAP_INTERVAL).unwrap_or(now),
                last_decision_tap: now,
                decision_taps: 1,
                result_matches: 0,
                shell_matches: 0,
                batch_counted: false,
            }));
        }

        let expected_visible = match origin {
            ConfirmationOrigin::Initial => observation == ObservedScreen::Main,
            ConfirmationOrigin::Repeat => observation == ObservedScreen::ResultContinue100,
        };
        if expected_visible
            && action_taps < MAX_ACTION_TAPS
            && last_tap.elapsed() >= TAP_RETRY_INTERVAL
        {
            let point = match origin {
                ConfirmationOrigin::Initial => SUMMON_100_BUTTON,
                ConfirmationOrigin::Repeat => match self.continue_button_point().recoverable()? {
                    Ok(Some(point)) => point,
                    Ok(None) => {
                        return Ok(Some(WorkflowState::AwaitConfirmation {
                            origin,
                            checks: next_checks,
                            stable_matches: next_stable,
                            action_taps,
                            shell_matches: next_shell_matches,
                            last_tap,
                        }));
                    }
                    Err(error) => {
                        self.fail("", format!("继续召唤按钮识别失败: {error}"));
                        return Ok(None);
                    }
                },
            };
            if !self.tap_at(current_screen_name(observation), point) {
                return Ok(None);
            }
            self.emit(
                current_screen_name(observation),
                &format!(
                    "确认框尚未出现，重试点击 ({}/{MAX_ACTION_TAPS})",
                    action_taps + 1
                ),
            );
            return Ok(Some(WorkflowState::AwaitConfirmation {
                origin,
                checks: next_checks,
                stable_matches: next_stable,
                action_taps: action_taps + 1,
                shell_matches: next_shell_matches,
                last_tap: Instant::now(),
            }));
        }

        if next_checks >= CONFIRMATION_MAX_CHECKS {
            if origin == ConfirmationOrigin::Repeat {
                self.finish("无法再次打开100次友情点召唤确认框，已安全停止");
                return Ok(None);
            }
            self.fail(
                current_screen_name(observation),
                "等待友情点100次召唤确认框超时".into(),
            );
            return Ok(None);
        }

        Ok(Some(WorkflowState::AwaitConfirmation {
            origin,
            checks: next_checks,
            stable_matches: next_stable,
            action_taps,
            shell_matches: next_shell_matches,
            last_tap,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_await_result(
        &mut self,
        started_at: Instant,
        last_skip_tap: Instant,
        last_decision_tap: Instant,
        decision_taps: u8,
        result_matches: u8,
        shell_matches: u8,
        batch_counted: bool,
    ) -> AutomationResult<Option<WorkflowState>> {
        if started_at.elapsed() >= ANIMATION_TIMEOUT {
            self.fail(
                "FriendPointSummonAnimation",
                "等待友情点召唤结果页超时（1000秒）".into(),
            );
            return Ok(None);
        }

        let observation = match self.observe().recoverable()? {
            Ok(observation) => observation,
            Err(error) => {
                self.fail("", format!("召唤结果页识别失败: {error}"));
                return Ok(None);
            }
        };
        let next_result_matches = if observation == ObservedScreen::ResultContinue100 {
            result_matches.saturating_add(1)
        } else {
            0
        };
        let next_shell_matches = if observation == ObservedScreen::SummonShell {
            shell_matches.saturating_add(1)
        } else {
            0
        };

        if observation == ObservedScreen::Confirmation {
            if decision_taps < MAX_ACTION_TAPS && last_decision_tap.elapsed() >= TAP_RETRY_INTERVAL
            {
                if !self.tap_at("FriendPointSummonConfirmation", CONFIRM_BUTTON) {
                    return Ok(None);
                }
                self.emit(
                    "FriendPointSummonConfirmation",
                    &format!(
                        "确认框仍在，重试点击“决定” ({}/{MAX_ACTION_TAPS})",
                        decision_taps + 1
                    ),
                );
                return Ok(Some(WorkflowState::AwaitResult {
                    started_at,
                    last_skip_tap,
                    last_decision_tap: Instant::now(),
                    decision_taps: decision_taps + 1,
                    result_matches: 0,
                    shell_matches: 0,
                    batch_counted,
                }));
            }
            if decision_taps >= MAX_ACTION_TAPS {
                self.fail(
                    "FriendPointSummonConfirmation",
                    "多次点击“决定”后确认框仍未关闭".into(),
                );
                return Ok(None);
            }
        }

        if next_result_matches >= REQUIRED_STABLE_MATCHES {
            let batch_counted = if batch_counted {
                true
            } else {
                self.complete_batch();
                true
            };
            let point = match self.continue_button_point().recoverable()? {
                Ok(Some(point)) => point,
                Ok(None) => {
                    return Ok(Some(WorkflowState::AwaitResult {
                        started_at,
                        last_skip_tap,
                        last_decision_tap,
                        decision_taps,
                        result_matches: next_result_matches,
                        shell_matches: next_shell_matches,
                        batch_counted,
                    }));
                }
                Err(error) => {
                    self.fail("", format!("继续召唤按钮识别失败: {error}"));
                    return Ok(None);
                }
            };
            if !self.tap_at("FriendPointSummonResult", point) {
                return Ok(None);
            }
            self.emit("FriendPointSummonResult", "点击“继续进行100次召唤”");
            return Ok(Some(WorkflowState::AwaitConfirmation {
                origin: ConfirmationOrigin::Repeat,
                checks: 0,
                stable_matches: 0,
                action_taps: 1,
                shell_matches: 0,
                last_tap: Instant::now(),
            }));
        }

        if next_shell_matches >= RESULT_SETTLE_CHECKS {
            if !batch_counted {
                self.complete_batch();
            }
            self.finish("结果页已不再提供“继续进行100次召唤”，抽取完成");
            return Ok(None);
        }

        if observation != ObservedScreen::SummonShell
            && last_skip_tap.elapsed() >= SKIP_TAP_INTERVAL
        {
            if !self.tap_at("FriendPointSummonAnimation", SKIP_ANIMATION_BUTTON) {
                return Ok(None);
            }
            self.emit("FriendPointSummonAnimation", "点击顶部跳过召唤动画…");
            return Ok(Some(WorkflowState::AwaitResult {
                started_at,
                last_skip_tap: Instant::now(),
                last_decision_tap,
                decision_taps,
                result_matches: next_result_matches,
                shell_matches: next_shell_matches,
                batch_counted,
            }));
        }

        Ok(Some(WorkflowState::AwaitResult {
            started_at,
            last_skip_tap,
            last_decision_tap,
            decision_taps,
            result_matches: next_result_matches,
            shell_matches: next_shell_matches,
            batch_counted,
        }))
    }
}
