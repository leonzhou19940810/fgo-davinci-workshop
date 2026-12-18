//! Interlude rewards, stories and return flow.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InterludeSettlementStep {
    NotHandled,
    PromptTapped,
    DialogueAdvanced,
}

impl Runner {
    pub(super) fn finish_current_interlude_battle(&mut self, screen: Screen) {
        self.record_quest_battle_completion();
        self.emit(
            &screen.to_string(),
            &format!("当前战斗已结束，自动化已停止。{BATCH_START_GUIDANCE}"),
        );
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
    }

    pub(super) fn finish_interlude_target(
        &mut self,
        runtime: &mut InterludeRuntime,
        restricted: bool,
        identity: Option<InterludeIdentity>,
    ) {
        if restricted {
            self.emit("InterludeList", "已跳过有编成条件的幕间关卡");
        }
        runtime.start_list_scan(identity);
        if !matches!(runtime.config, InterludeWorkflowConfig::All)
            || self.should_stop_after_current()
        {
            self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        }
    }

    pub(super) fn record_interlude_progress(&mut self, runtime: &mut InterludeRuntime) {
        if runtime
            .attempt
            .take()
            .is_some_and(Attempt::completed_battle)
        {
            self.record_quest_battle_completion();
        }
    }

    pub(super) fn handle_interlude_completion(
        &mut self,
        runtime: &mut InterludeRuntime,
    ) -> AutomationResult<()> {
        let screen = "InterludeCompletion";
        let frame = self.capture_interlude_frame()?;
        let path = frame.path().join("interlude.png");
        if self.sidecar().detect(Some(&path))? != Screen::InterludeCompletion {
            return Ok(());
        }

        if self.advance_interlude_completion(runtime, &path)? {
            if let Some(attempt) = runtime.attempt.as_mut() {
                attempt.quest_cleared = true;
            }
        }
        self.wait_for_interlude(runtime, screen, "处理幕间通关奖励与通知");
        Ok(())
    }

    pub(super) fn advance_interlude_completion(
        &mut self,
        runtime: &mut InterludeRuntime,
        path: &Path,
    ) -> AutomationResult<bool> {
        let screen = "InterludeCompletion";
        if self.server == Server::Cn
            && self
                .sidecar()
                .find_element_by_name(Some(path), screen, "rank_up_unlock_title")?
                .found
        {
            let closed = self
                .sidecar()
                .find_element_by_name(Some(path), screen, "rank_up_unlock_open")?
                .found
                && self.tap_interlude_element(path, screen, "rank_up_unlock_close")?;
            if closed {
                self.emit(screen, "已关闭强化关卡开放通知");
            }
            return Ok(closed);
        }
        for (title, button, message) in [
            ("profile_update", "profile_close", "已关闭从者资料更新通知"),
            ("reward_title", "reward_continue", "已继续幕间通关奖励"),
            ("power_up_title", "reward_continue", "已关闭宝具强化展示"),
        ] {
            if self
                .sidecar()
                .find_element_by_name(Some(path), screen, title)?
                .found
            {
                let advanced = self.tap_interlude_element(path, screen, button)?;
                if advanced {
                    self.emit(screen, message);
                }
                return Ok(advanced);
            }
        }
        self.advance_interlude_unlock(runtime, path)
    }

    pub(super) fn advance_interlude_unlock(
        &mut self,
        runtime: &mut InterludeRuntime,
        path: &Path,
    ) -> AutomationResult<bool> {
        let screen = "InterludeCompletion";
        let notice = self
            .sidecar()
            .find_element_by_name(Some(path), screen, "unlock_notice")?
            .found;
        // A negative notice must not launch a second textPattern OCR.
        // Keep transport errors distinct from a clean miss on both probes.
        let collect = self.collect_interlude_unlock_samples();
        if !notice && !collect {
            return Ok(false);
        }

        let button = self
            .sidecar()
            .find_element_by_name(Some(path), screen, "unlock_return");
        let button_found = button.as_ref().is_ok_and(|element| element.found);
        if collect {
            if let Some(sample) = UnlockSample::from_matches(notice, button_found) {
                if runtime.unlock_samples.should_save(sample) {
                    self.save_interlude_unlock_sample(path, sample);
                }
            }
        }
        let button = button?;
        Ok(notice && button.found && self.tap_at(screen, Point::new(button.x, button.y)))
    }

    pub(crate) fn try_continue_interlude_settlement(
        &mut self,
    ) -> AutomationResult<InterludeSettlementStep> {
        let Some(mut runtime) = self.interlude.take() else {
            return Ok(InterludeSettlementStep::NotHandled);
        };
        let result = self.continue_interlude_settlement(&mut runtime);
        self.interlude = Some(runtime);
        result
    }

    pub(super) fn continue_interlude_settlement(
        &mut self,
        runtime: &mut InterludeRuntime,
    ) -> AutomationResult<InterludeSettlementStep> {
        let Some(attempt) = runtime.attempt else {
            return Ok(InterludeSettlementStep::NotHandled);
        };
        let allow_prompt = attempt.can_continue_unclassified_settlement();
        let probe_completion = attempt.can_probe_localized_completion(self.server);
        if !allow_prompt && !probe_completion {
            return Ok(InterludeSettlementStep::NotHandled);
        }

        let frame = self.capture_interlude_frame()?;
        let path = frame.path().join("interlude.png");
        if self.sidecar().detect(Some(&path))? != Screen::Unknown {
            return Ok(InterludeSettlementStep::NotHandled);
        }
        let screen = "InterludeCompletion";
        if allow_prompt && self.tap_interlude_element(&path, screen, "reward_continue")? {
            self.emit(screen, "按结算继续提示推进");
            return Ok(InterludeSettlementStep::PromptTapped);
        }
        if !probe_completion || !self.advance_interlude_unlock(runtime, &path)? {
            if allow_prompt
                && self.server == Server::Cn
                && self.advance_story_clear_dialogue_with_ocr_fallback(true)?
            {
                return Ok(InterludeSettlementStep::DialogueAdvanced);
            }
            return Ok(InterludeSettlementStep::NotHandled);
        }
        if let Some(attempt) = runtime.attempt.as_mut() {
            attempt.quest_cleared = true;
        }
        self.emit(screen, "已处理幕间通关通知");
        Ok(InterludeSettlementStep::PromptTapped)
    }

    pub(super) fn return_after_interlude_completion(
        &mut self,
        runtime: &mut InterludeRuntime,
        screen: Screen,
        frame: &Path,
    ) -> AutomationResult<()> {
        if screen == Screen::InterludeList {
            self.record_interlude_progress(runtime);
            self.emit("InterludeList", "已确认幕间任务通关并返回总列表");
            let finished = runtime.active;
            self.finish_interlude_target(runtime, false, finished);
        } else if !matches!(runtime.phase, InterludePhase::ReturningToList)
            && self.tap_interlude_element(frame, "InterludeMap", "return_to_list")?
        {
            runtime.transition(InterludePhase::ReturningToList);
        } else {
            let retry = matches!(runtime.phase, InterludePhase::ReturningToList)
                && runtime.retry_list_return_due();
            return self.wait_for_list_return(runtime, frame, retry);
        }
        Ok(())
    }

    pub(super) fn wait_for_list_return(
        &mut self,
        runtime: &mut InterludeRuntime,
        frame: &Path,
        retry: bool,
    ) -> AutomationResult<()> {
        let screen = "InterludeMap";
        if retry && self.tap_interlude_element(frame, screen, "return_to_list")? {
            self.emit(screen, "地图仍在显示，重试返回幕间物语总列表");
        }
        self.wait_for_interlude(runtime, screen, "等待返回幕间物语总列表");
        Ok(())
    }

    pub(super) fn handle_interlude_story(
        &mut self,
        runtime: &mut InterludeRuntime,
    ) -> AutomationResult<()> {
        let screen = "InterludeStory";
        let frame = self.capture_interlude_frame()?;
        let path = frame.path().join("interlude.png");
        if self.sidecar().detect(Some(&path))? != Screen::InterludeStory {
            return Ok(());
        }
        runtime.attempt.as_mut().unwrap().story_seen = true;
        let skip_confirm = self
            .sidecar()
            .find_element_by_name(Some(&path), screen, "skip_confirm")?
            .found;
        let probed_skip_yes = if should_probe_interlude_skip_yes(runtime, skip_confirm) {
            let m = self
                .sidecar()
                .find_element_by_name(Some(&path), screen, "skip_yes")?;
            Some(m.found.then_some(Point::new(m.x, m.y)))
        } else {
            None
        };
        let skip_yes_found = matches!(probed_skip_yes, Some(Some(_)));
        let skip_yes_prompt = if !skip_confirm && skip_yes_found {
            let ocr_frags = self
                .sidecar()
                .ocr_region_with_min_score(
                    Some(&path),
                    STORY_SKIP_CONFIRM_BODY_AREA,
                    SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE,
                )
                .recoverable()?
                .map(|r| r.fragments)
                .unwrap_or_default();
            Some(classify_in_run_story_skip_yes_prompt(&ocr_frags, false))
        } else {
            None
        };
        let skip_button = if !skip_confirm && !skip_yes_found {
            let m = self
                .sidecar()
                .find_element_by_name(Some(&path), screen, "skip")?;
            m.found.then_some(Point::new(m.x, m.y))
        } else {
            None
        };

        match decide_interlude_story_step(
            runtime,
            skip_confirm,
            probed_skip_yes,
            skip_yes_prompt,
            skip_button,
        ) {
            InterludeStoryAction::TapConfirmYes { point, message } => {
                if self.tap_at(screen, point) {
                    let first_tap = runtime.skip_confirm_attempts == 0;
                    runtime.skip_confirm_sent = true;
                    runtime.skip_confirm_waits = 0;
                    runtime.skip_confirm_attempts = runtime.skip_confirm_attempts.saturating_add(1);
                    runtime.story_skip_stalls = 0;
                    runtime.story_choice_taps = 0;
                    if first_tap {
                        runtime.waited = 0;
                        self.emit(screen, message);
                        return Ok(());
                    }
                    self.emit(screen, message);
                }
            }
            InterludeStoryAction::TapChoice(point) => {
                if self.tap_at(screen, point) {
                    runtime.story_choice_taps = runtime.story_choice_taps.saturating_add(1);
                    runtime.story_skip_stalls = 0;
                    self.emit(screen, "检测到幕间剧情分支选项，自动选择后继续跳过");
                }
            }
            InterludeStoryAction::TapSkip(point) => {
                if self.tap_at(screen, point) {
                    runtime.story_skip_stalls = runtime.story_skip_stalls.saturating_add(1);
                    self.emit(screen, "跳过剧情");
                }
            }
            InterludeStoryAction::Wait => {}
        }
        self.wait_for_interlude(runtime, screen, "等待剧情切换");
        Ok(())
    }
}

pub(super) const INTERLUDE_SKIP_CONFIRM_RETRY_WAITS: u32 = 3;
pub(super) const MAX_INTERLUDE_SKIP_CONFIRM_TAPS: u32 = 3;
pub(super) const INTERLUDE_SKIPS_BEFORE_FALLBACK: u32 = 3;
pub(super) const MAX_INTERLUDE_CHOICE_TAPS: u32 = 6;

pub(super) fn should_probe_interlude_skip_yes(
    runtime: &InterludeRuntime,
    skip_confirm: bool,
) -> bool {
    skip_confirm
        || runtime.skip_confirm_attempts > 0
        || runtime.story_skip_stalls >= INTERLUDE_SKIPS_BEFORE_FALLBACK
}

#[derive(Debug, PartialEq)]
pub(super) enum InterludeStoryAction {
    TapConfirmYes { point: Point, message: &'static str },
    TapChoice(Point),
    TapSkip(Point),
    Wait,
}

pub(super) fn decide_interlude_story_step(
    runtime: &mut InterludeRuntime,
    skip_confirm: bool,
    probed_skip_yes: Option<Option<Point>>,
    skip_yes_prompt: Option<InRunStoryYesPrompt>,
    skip_button: Option<Point>,
) -> InterludeStoryAction {
    if skip_confirm {
        runtime.story_skip_stalls = 0;
        runtime.story_choice_taps = 0;
        if runtime.skip_confirm_attempts >= MAX_INTERLUDE_SKIP_CONFIRM_TAPS {
            return InterludeStoryAction::Wait;
        }
        if !runtime.skip_confirm_sent
            || runtime.skip_confirm_waits >= INTERLUDE_SKIP_CONFIRM_RETRY_WAITS
        {
            if let Some(Some(point)) = probed_skip_yes {
                return InterludeStoryAction::TapConfirmYes {
                    point,
                    message: "已确认跳过剧情",
                };
            }
        } else {
            runtime.skip_confirm_waits = runtime.skip_confirm_waits.saturating_add(1);
        }
        return InterludeStoryAction::Wait;
    }

    if let Some(Some(point)) = probed_skip_yes {
        if skip_yes_prompt != Some(InRunStoryYesPrompt::SkipCutscene) {
            return InterludeStoryAction::Wait;
        }
        if runtime.skip_confirm_attempts >= MAX_INTERLUDE_SKIP_CONFIRM_TAPS {
            return InterludeStoryAction::Wait;
        }
        if !runtime.skip_confirm_sent
            || runtime.skip_confirm_waits >= INTERLUDE_SKIP_CONFIRM_RETRY_WAITS
        {
            return InterludeStoryAction::TapConfirmYes {
                point,
                message: "已通过文字核对确认跳过剧情",
            };
        }
        runtime.skip_confirm_waits = runtime.skip_confirm_waits.saturating_add(1);
        return InterludeStoryAction::Wait;
    }

    // Only reset confirm-dialog tracking once probing actually confirms skip_yes is gone.
    if matches!(probed_skip_yes, Some(None)) {
        runtime.skip_confirm_sent = false;
        runtime.skip_confirm_waits = 0;
        runtime.skip_confirm_attempts = 0;
    }

    if runtime.story_skip_stalls >= INTERLUDE_SKIPS_BEFORE_FALLBACK
        && runtime.story_choice_taps < MAX_INTERLUDE_CHOICE_TAPS
    {
        let option =
            STORY_CHOICE_POINTS[runtime.story_choice_taps as usize % STORY_CHOICE_POINTS.len()];
        return InterludeStoryAction::TapChoice(option);
    }

    if let Some(point) = skip_button {
        return InterludeStoryAction::TapSkip(point);
    }
    InterludeStoryAction::Wait
}
