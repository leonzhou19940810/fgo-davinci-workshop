//! An inconclusive frame is not evidence of a missed tap. Before retrying,
//! sample the original slot again without sending any input.
use super::*;

impl Runner {
    pub(super) fn retry_servant_skill(
        &mut self,
        slot: Option<(Point, f64)>,
    ) -> AutomationResult<bool> {
        let Some((point, pre)) = slot.filter(|(_, v)| (35.0..=255.0).contains(v)) else {
            return Err("技能槽基准不明，已保留现场，未重复点击".into());
        };
        if self.resume_pending() {
            return Err(checkpoint::UNPROVEN.into());
        }
        let cancel = &self.cancel;
        let clock = &self.clock;
        self.touch
            .retry_tap_if(self.io.port(), cancel, point, |port| {
                let mut scratch = None;
                let mut tracker = SkillActivationProbe::default();
                for pass in 0..2 {
                    if pass == 1 {
                        clock.sleep(SKILL_POLL_INTERVAL);
                    }
                    if cancel.load(Ordering::Acquire) {
                        return Err("操作已取消".into());
                    }
                    let sample = port.skill_sample(Some(point), &mut scratch)?;
                    let evidence = tracker.stable_reading(
                        sample.core,
                        sample.menu,
                        sample.slot.map(|now| (pre, now)),
                    );
                    if evidence.cooldown {
                        return Ok(false);
                    }
                    if pass == 0
                        && evidence.menu_visible == Some(true)
                        && sample.slot.is_some_and(|v| (v - pre).abs() <= pre * 0.10)
                    {
                        return Ok(true);
                    }
                }
                Err("补点前技能槽状态发生变化，已保留现场".into())
            })
    }

    pub(super) fn settle_skill_receipt(
        &mut self,
        slot: Option<(Point, f64)>,
    ) -> AutomationResult<SkillPostTapOutcome> {
        let Some((point, pre)) = slot.filter(|(_, v)| v.is_finite() && *v >= 35.0) else {
            return Err("技能槽基准不明，已保留现场，未重复点击".into());
        };
        let mut scratch = None;
        let mut tracker = SkillActivationProbe::default();
        let mut ready = 0;
        // Keep the existing activation timeout. This separate check closes
        // the race between that deadline and the second, irreversible tap.
        for _ in 0..4 {
            self.clock.sleep(SKILL_POLL_INTERVAL);
            if self.is_cancelled() {
                return Ok(SkillPostTapOutcome::Cancelled);
            }
            let sample = self
                .observations()
                .skill_sample(Some(point), &mut scratch)?;
            let e = tracker.stable_reading(sample.core, sample.menu, sample.slot.map(|v| (pre, v)));
            if e.cooldown {
                return Ok(SkillPostTapOutcome::AlreadyUsed);
            }
            if e.hidden_twice {
                return Ok(SkillPostTapOutcome::ProceedWithoutDialog);
            }
            if e.menu_visible == Some(true)
                && sample.slot.is_some_and(|v| (pre - v).abs() <= pre * 0.10)
            {
                ready += 1;
            } else {
                ready = 0;
            }
        }
        if self.is_cancelled() {
            return Ok(SkillPostTapOutcome::Cancelled);
        }
        if ready >= 2
            && self.detect_run_screen()? == Screen::Battle
            && self
                .observations()
                .element(BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)?
                .found
        {
            return Ok(SkillPostTapOutcome::NotObserved);
        }
        Err("技能回执不明确，已暂停，未重复点击".into())
    }
}

impl SkillActivationProbe {
    // A single dark flash over a ready slot can look exactly like cooldown.
    // Keep the raw per-frame classifier and all its thresholds unchanged.
    pub(super) fn stable_reading(
        &mut self,
        luma: Option<f64>,
        menu: Option<bool>,
        slot: Option<(f64, f64)>,
    ) -> SkillEvidence {
        let mut evidence = self.observe(luma, menu, slot);
        let was_cooldown = std::mem::replace(&mut self.previous_cooldown, evidence.cooldown);
        evidence.cooldown &= was_cooldown;
        evidence
    }
}

impl Runner {
    pub(super) fn wait_for_skill_activation_start(
        &mut self,
        slot: Option<(Point, f64)>,
    ) -> AutomationResult<SkillPostTapOutcome> {
        if !self.config.verify_skill_activation {
            return Ok(SkillPostTapOutcome::ProceedWithoutDialog);
        }
        let mut scratch = None;
        let mut tracker = SkillActivationProbe::default();
        let start = self.clock.now();
        while !self.is_cancelled() {
            let (evidence, _) = self.skill_evidence(&mut tracker, &mut scratch, slot)?;
            if let Some(result) = skill_poll_outcome(
                self.is_cancelled(),
                evidence.hidden_twice,
                evidence.menu_visible,
                evidence.cooldown,
                self.clock.elapsed(start) >= SKILL_ACTIVATION_START_TIMEOUT,
            ) {
                return Ok(result);
            }
            battle_step!(
                self,
                "battle.poll_wait",
                self.clock.sleep(SKILL_POLL_INTERVAL)
            );
        }
        Ok(SkillPostTapOutcome::Cancelled)
    }

    pub(super) fn handle_skill_post_tap(
        &mut self,
        action_label: &str,
        expectation: SkillPostTapExpectation,
        slot: Option<(Point, f64)>,
    ) -> AutomationResult<SkillPostTapOutcome> {
        #[cfg(dev)]
        let _span = battle_span!(self, "battle.skill_response_wait").entered();
        let start = self.clock.now();
        let mut tick: u32 = 0;
        let mut logged_template_error = false;
        let mut used_hint = false;
        let mut tracker = SkillActivationProbe::default();
        let activation = matches!(expectation, SkillPostTapExpectation::ActivationStart);
        let needs_evidence = activation || slot.is_some();
        let mut scratch = None;
        loop {
            if self.is_cancelled() {
                return Ok(SkillPostTapOutcome::Cancelled);
            }

            let confirmed_used = std::mem::take(&mut used_hint);
            let probe_started = self.clock.now();
            let (evidence, frame) = if needs_evidence {
                self.skill_evidence(&mut tracker, &mut scratch, slot)?
            } else {
                (SkillEvidence::default(), None)
            };
            if self.is_cancelled() {
                return Ok(SkillPostTapOutcome::Cancelled);
            }
            if activation && !evidence.lit {
                if self.clock.elapsed(start) >= SKILL_ACTIVATION_START_TIMEOUT {
                    return Ok(SkillPostTapOutcome::NotObserved);
                }
                battle_step!(
                    self,
                    "battle.poll_wait",
                    self.clock.sleep(SKILL_POLL_INTERVAL)
                );
                continue;
            }
            let snapshot = frame.as_deref().filter(|_| evidence.lit);
            let probe_result = self.probe_skill_use_dialog(snapshot).recoverable()?;
            let probe_elapsed_ms = self.clock.elapsed(probe_started).as_millis();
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
                                // A single dimmed popup during a fade must not
                                // cause the runner to skip a still-ready skill.
                                if !confirmed_used {
                                    if self.clock.elapsed(start) >= SKILL_ACTIVATION_START_TIMEOUT {
                                        return Err("无法复核技能已使用提示，已保留现场".into());
                                    }
                                    used_hint = true;
                                    self.clock.sleep(SKILL_POLL_INTERVAL);
                                    continue;
                                }
                                self.emit(
                                    "Battle",
                                    &format!(
                                        "{action_label}: 技能确认弹窗显示该技能已使用，已跳过"
                                    ),
                                );
                                let _ = self
                                    .tap_skip_animation_button("技能确认弹窗已使用，跳过该技能");
                                battle_step!(
                                    self,
                                    "battle.poll_wait",
                                    self.clock.sleep(ACTION_DELAY)
                                );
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
                                battle_step!(
                                    self,
                                    "battle.poll_wait",
                                    self.clock.sleep(ACTION_DELAY)
                                );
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

            let expectation_started = self.clock.now();
            let expectation_reached =
                self.skill_post_tap_expectation_reached(expectation, evidence.hidden_twice)?;
            let expectation_elapsed_ms = self.clock.elapsed(expectation_started).as_millis();
            if let Some(outcome) = skill_poll_outcome(
                self.is_cancelled(),
                expectation_reached,
                evidence.menu_visible,
                evidence.cooldown,
                self.clock.elapsed(start) >= SKILL_ACTIVATION_START_TIMEOUT,
            ) {
                if outcome == SkillPostTapOutcome::AlreadyUsed {
                    self.emit_debug("Battle", &format!("{action_label} 已进入冷却"));
                } else if outcome == SkillPostTapOutcome::NotObserved {
                    self.emit_local_debug(
                        "Battle",
                        &format!(
                            "技能点击后未观察到状态变化: elapsed={}ms, polls={}, lastProbe={}ms, lastExpectation={}ms",
                            self.clock.elapsed(start).as_millis(), tick + 1, probe_elapsed_ms, expectation_elapsed_ms
                        ),
                    );
                }
                return Ok(outcome);
            }
            tick += 1;
            if tick % 4 == 1 {
                self.emit_debug("Battle", "等待技能点击后的弹窗或后续状态…");
            }
            battle_step!(
                self,
                "battle.poll_wait",
                self.clock.sleep(SKILL_POLL_INTERVAL)
            );
        }
    }

    pub(super) fn probe_skill_use_dialog(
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
            let probe = self.observations().skill_dialog(snapshot)?;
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
                .observations()
                .element(BATTLE_SCREEN, SKILL_TARGET_CLOSE_BUTTON_ELEMENT)
                .recoverable()?
                .map(|matched| matched.found)
                .unwrap_or(false),
            SkillPostTapExpectation::OrderChange => self
                .observations()
                .element(BATTLE_SCREEN, ORDER_CHANGE_CLOSE_BUTTON_ELEMENT)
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
}
