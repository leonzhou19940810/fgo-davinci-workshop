//! An inconclusive frame is not evidence of a missed tap. Before retrying,
//! sample the original slot again without sending any input.
use super::*;

impl Runner {
    pub(super) fn skill_capture_dir(&self) -> AutomationResult<Option<tempfile::TempDir>> {
        Ok(self
            .config
            .auto_capture_skill_use_probe
            .then(tempfile::tempdir)
            .transpose()?)
    }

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
        let mut scratch = self.skill_capture_dir()?;
        let cancel = &self.cancel;
        let clock = &self.clock;
        self.touch
            .retry_tap_if(self.io.port(), cancel, point, |port| {
                let mut tracker = SkillActivationProbe::default();
                for pass in 0..2 {
                    if pass == 1 {
                        clock.sleep(SKILL_POLL_INTERVAL);
                    }
                    if cancel.load(Ordering::Acquire) {
                        return Err("操作已取消".into());
                    }
                    let sample = port.skill_sample(Some(point), &mut scratch)?;
                    let (evidence, _) = tracker.stable_reading(&sample, Some(pre));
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
        let mut scratch = self.skill_capture_dir()?;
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
            let (e, fresh) = tracker.stable_reading(&sample, Some(pre));
            if !fresh {
                continue;
            }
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
        sample: &crate::runner::io::SkillSample,
        pre: Option<f64>,
    ) -> (SkillEvidence, bool) {
        let fresh = !sample.static_frame
            && sample
                .frame_id
                .is_some_and(|id| self.previous_frame_id.is_none_or(|previous| id > previous));
        self.previous_frame_id = self.previous_frame_id.max(sample.frame_id);
        if !fresh {
            // A repeated HUD is still readable. It cannot advance either streak.
            let lit = sample.core.is_some_and(|v| v >= 12.0);
            return (
                SkillEvidence {
                    lit,
                    menu_visible: sample.menu.filter(|_| lit),
                    ..Default::default()
                },
                false,
            );
        }
        let mut evidence = self.observe(sample.core, sample.menu, pre.zip(sample.slot));
        let was_cooldown = std::mem::replace(&mut self.previous_cooldown, evidence.cooldown);
        evidence.cooldown &= was_cooldown;
        (evidence, true)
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
        let mut scratch = self.skill_capture_dir()?;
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

    /// Looking longer sends no input. Only a miss that is tapped again, or skipped
    /// by the story runner, has to be recognised quickly.
    fn skill_reaction_time(&self, expectation: SkillPostTapExpectation) -> Duration {
        let tapped_again = self.config.verify_skill_activation
            && !matches!(expectation, SkillPostTapExpectation::OrderChange);
        if tapped_again || self.config.story_clear {
            SKILL_ACTIVATION_START_TIMEOUT
        } else {
            SKILL_LATE_REACTION_TIMEOUT
        }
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
        let patience = self.skill_reaction_time(expectation);
        let mut tick: u32 = 0;
        let mut logged_template_error = false;
        let mut used_hint = false;
        let mut tracker = SkillActivationProbe::default();
        let activation = matches!(expectation, SkillPostTapExpectation::ActivationStart);
        let mut scratch = self.skill_capture_dir()?;
        loop {
            if self.is_cancelled() {
                return Ok(SkillPostTapOutcome::Cancelled);
            }

            let probe_started = self.clock.now();
            let frame = self
                .observations()
                .skill_frame(slot.map(|(point, _)| point), &mut scratch)?;
            let (evidence, fresh) = tracker.stable_reading(&frame.sample, slot.map(|(_, pre)| pre));
            let confirmed_used = fresh && std::mem::take(&mut used_hint);
            if self.is_cancelled() {
                return Ok(SkillPostTapOutcome::Cancelled);
            }
            if activation && !evidence.lit {
                if self.clock.elapsed(start) >= patience {
                    return Ok(SkillPostTapOutcome::NotObserved);
                }
                battle_step!(
                    self,
                    "battle.poll_wait",
                    self.clock.sleep(SKILL_POLL_INTERVAL)
                );
                continue;
            }
            let probe_result = match frame.dialog_probe {
                Some(probe) => Ok((probe, None)),
                None => {
                    let snapshot = frame.sample.image.as_deref();
                    self.probe_skill_use_dialog(snapshot).recoverable()?
                }
            };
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
                                    if self.clock.elapsed(start) >= patience {
                                        return Err("无法复核技能已使用提示，已保留现场".into());
                                    }
                                    used_hint |= fresh;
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
                self.clock.elapsed(start) >= patience,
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
            let image_path =
                self.capture_skill_use_probe_frame(snapshot.ok_or("缺少技能回执截图")?)?;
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
                self.observations()
                    .template_found(SKILL_SELECTION_CLOSE_BUTTON_TEMPLATE, region, 0.8)
                    .recoverable()?
                    .unwrap_or(false)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::io::{ObservationPort, Reading, SkillFrame, SkillSample};
    use crate::screen::{ElementMatch, OcrRegionResult};
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn repeated_or_static_hud_cannot_confirm_cooldown_or_menu_loss() {
        for menu in [false, true] {
            let mut tracker = SkillActivationProbe::default();
            let mut sample = SkillSample {
                core: Some(100.0),
                menu: Some(menu),
                slot: Some(38.0),
                frame_id: Some(41),
                ..Default::default()
            };
            for (id, static_frame) in [
                (41, false),
                (41, false),
                (41, true),
                (42, true),
                (42, false),
            ] {
                sample.frame_id = Some(id);
                sample.static_frame = static_frame;
                let (e, _) = tracker.stable_reading(&sample, Some(120.0));
                assert_eq!(e.menu_visible, Some(menu));
                assert!(!e.cooldown && !e.hidden_twice);
            }
            sample.frame_id = Some(43);
            sample.static_frame = false;
            let (confirmed, _) = tracker.stable_reading(&sample, Some(120.0));
            assert_eq!((confirmed.cooldown, confirmed.hidden_twice), (menu, !menu));
        }
    }

    struct Camera {
        luma: f64,
        polls: Arc<AtomicUsize>,
        freeze: bool,
        /// Without a dialog, the look from which the slot shows its cooldown.
        dark_from: Option<u64>,
    }

    impl ObservationPort for Camera {
        fn skill_frame(
            &mut self,
            slot: Option<Point>,
            scratch: &mut Option<tempfile::TempDir>,
        ) -> AutomationResult<SkillFrame> {
            assert!(scratch.is_none());
            assert_eq!(slot, Some(SERVANT_SKILLS[0][0]));
            let id = self.polls.fetch_add(1, Ordering::Relaxed) as u64;
            Ok(SkillFrame {
                sample: SkillSample {
                    // The CN screenshots still show the action menu behind the dialog.
                    frame_id: Some(if self.freeze { 0 } else { id }),
                    static_frame: self.freeze,
                    core: Some(74.0),
                    menu: Some(true),
                    slot: Some(if self.dark_from.is_some_and(|from| id >= from) { 40.0 } else { 112.0 }),
                    image: None,
                },
                dialog_probe: Some(SkillUseDialogProbe {
                    found: self.dark_from.is_none(),
                    score: if self.dark_from.is_none() { 0.92 } else { 0.1 },
                    mean_luma: self.luma,
                    region: None,
                    error: None,
                }),
            })
        }
        fn battle_ready(&mut self) -> Reading<(bool, bool)> {
            Ok((true, true))
        }
        fn skill_dialog(&mut self, _: Option<&Path>) -> Reading<SkillUseDialogProbe> {
            panic!("must use the dialog reading from the sampled frame")
        }
        fn element(&mut self, _: &str, _: &str) -> Reading<ElementMatch> {
            panic!("battle readiness must use a single observation")
        }
        fn ocr(&mut self, _: NormRect) -> Reading<OcrRegionResult> {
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
        fn scene(&mut self) -> Reading<Option<(u32, u32)>> {
            unreachable!()
        }
        fn slot_luma(&mut self, _: Point) -> Reading<f64> {
            unreachable!()
        }
        fn skill_sample(
            &mut self,
            _: Option<Point>,
            scratch: &mut Option<tempfile::TempDir>,
        ) -> AutomationResult<SkillSample> {
            assert!(scratch.is_some());
            Err("stream is dead".into())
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

    struct ExpectedTap(Point);
    impl TouchBackend for ExpectedTap {
        fn name(&self) -> &'static str {
            "record"
        }
        fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
            assert_eq!((x, y), self.0.to_physical(1920, 1080));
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
    fn debug_stream_loss_before_animation_skip_propagates_without_a_tap() {
        let project =
            crate::commands::projects::new_project("测试队".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.auto_capture_skill_use_probe = true;
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(Camera {
                dark_from: None,
                luma: 109.,
                freeze: false,
                polls: Arc::default(),
            }),
            Box::new(ExpectedTap(Point::new(0.0, 0.0))),
        );
        assert!(runner
            .skip_after_skill()
            .unwrap_err()
            .to_string()
            .contains("stream is dead"));
    }

    #[test]
    fn static_dim_popup_times_out_without_skipping_or_tapping() {
        let project =
            crate::commands::projects::new_project("测试队".into(), false, Default::default());
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let polls = Arc::new(AtomicUsize::new(0));
        let mut runner = Runner::offline(
            RunConfig::from_project(&project),
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(Camera {
                dark_from: None,
                luma: 109.,
                freeze: true,
                polls: polls.clone(),
            }),
            Box::new(ExpectedTap(Point::new(0.0, 0.0))),
        );
        let error = runner
            .handle_skill_post_tap(
                "技能",
                SkillPostTapExpectation::ActivationStart,
                Some((SERVANT_SKILLS[0][0], 100.)),
            )
            .unwrap_err();
        assert!(error.to_string().contains("无法复核"));
        assert!(polls.load(Ordering::Relaxed) > 2);
    }

    #[test]
    fn same_frame_dialog_confirms_immediately_and_rechecks_used_once() {
        for (luma, expected, tap, count) in [
            (
                217.,
                SkillPostTapOutcome::Confirmed,
                SKILL_USE_CONFIRM_POINT,
                1,
            ),
            (
                109.,
                SkillPostTapOutcome::AlreadyUsed,
                SKIP_ANIMATION_BUTTON,
                2,
            ),
        ] {
            let polls = Arc::new(AtomicUsize::new(0));
            let project =
                crate::commands::projects::new_project("测试队".into(), false, Default::default());
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
            let mut runner = Runner::offline(
                RunConfig::from_project(&project),
                vec![],
                &run,
                Arc::new(clock::VirtualClock::default()),
                Box::new(Camera {
                    dark_from: None,
                    luma,
                    freeze: luma > 200.,
                    polls: polls.clone(),
                }),
                Box::new(ExpectedTap(tap)),
            );
            let outcome = runner
                .handle_skill_post_tap(
                    "技能",
                    SkillPostTapExpectation::ActivationStart,
                    Some((SERVANT_SKILLS[0][0], 100.)),
                )
                .unwrap();
            assert_eq!(outcome, expected);
            assert_eq!(polls.load(Ordering::Relaxed), count);
            assert!(runner
                .wait_for_attack_button("Battle", Duration::ZERO)
                .unwrap());
        }
    }

    #[test]
    fn a_skill_that_goes_off_late_is_seen_without_another_tap() {
        let look = |verify, dark_from| {
            let project =
                crate::commands::projects::new_project("测试队".into(), false, Default::default());
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
            let mut config = RunConfig::from_project(&project);
            config.verify_skill_activation = verify;
            let mut runner = Runner::offline(
                config,
                vec![],
                &run,
                Arc::new(clock::VirtualClock::default()),
                Box::new(Camera {
                    dark_from: Some(dark_from),
                    luma: 0.,
                    freeze: false,
                    polls: Arc::default(),
                }),
                Box::new(ExpectedTap(Point::new(0.0, 0.0))),
            );
            runner
                .handle_skill_post_tap(
                    "技能",
                    SkillPostTapExpectation::ActivationStart,
                    Some((SERVANT_SKILLS[0][0], 112.)),
                )
                .unwrap()
        };
        // About five seconds of looks. The old two-second window ended the battle.
        assert_eq!(look(false, 40), SkillPostTapOutcome::AlreadyUsed);
        assert_eq!(look(false, 10_000), SkillPostTapOutcome::NotObserved);
        // Where a second tap follows, a miss is still reported promptly.
        assert_eq!(look(true, 40), SkillPostTapOutcome::NotObserved);
    }
}
