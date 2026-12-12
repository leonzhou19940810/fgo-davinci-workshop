//! Interlude rewards, stories and return flow.

use super::*;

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
        if !self.collect_interlude_unlock_samples() {
            return Ok(notice && self.tap_interlude_element(path, screen, "unlock_return")?);
        }

        let button = self
            .sidecar()
            .find_element_by_name(Some(path), screen, "unlock_return");
        let button_found = button.as_ref().is_ok_and(|element| element.found);
        if let Some(sample) = UnlockSample::from_matches(notice, button_found) {
            if runtime.unlock_samples.should_save(sample) {
                self.save_interlude_unlock_sample(path, sample);
            }
        }
        if !notice {
            return Ok(false);
        }
        let button = button?;
        Ok(button.found && self.tap_at(screen, Point::new(button.x, button.y)))
    }

    pub(crate) fn try_continue_interlude_settlement(&mut self) -> AutomationResult<bool> {
        let Some(mut runtime) = self.interlude.take() else {
            return Ok(false);
        };
        let result = self.continue_interlude_settlement(&mut runtime);
        self.interlude = Some(runtime);
        result
    }

    pub(super) fn continue_interlude_settlement(
        &mut self,
        runtime: &mut InterludeRuntime,
    ) -> AutomationResult<bool> {
        let Some(attempt) = runtime.attempt else {
            return Ok(false);
        };
        let allow_prompt = attempt.can_continue_unclassified_settlement();
        let probe_completion = attempt.can_probe_localized_completion(self.server);
        if !allow_prompt && !probe_completion {
            return Ok(false);
        }

        let frame = self.capture_interlude_frame()?;
        let path = frame.path().join("interlude.png");
        if self.sidecar().detect(Some(&path))? != Screen::Unknown {
            return Ok(false);
        }
        let screen = "InterludeCompletion";
        if allow_prompt && self.tap_interlude_element(&path, screen, "reward_continue")? {
            self.emit(screen, "按结算继续提示推进");
            return Ok(true);
        }
        if !probe_completion || !self.advance_interlude_unlock(runtime, &path)? {
            return Ok(false);
        }
        if let Some(attempt) = runtime.attempt.as_mut() {
            attempt.quest_cleared = true;
        }
        self.emit(screen, "已处理幕间通关通知");
        Ok(true)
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
        if self
            .sidecar()
            .find_element_by_name(Some(&path), screen, "skip_confirm")?
            .found
        {
            if !runtime.skip_confirm_sent
                && self.tap_interlude_element(&path, screen, "skip_yes")?
            {
                runtime.skip_confirm_sent = true;
                runtime.waited = 0;
                self.emit(screen, "已确认跳过剧情");
                return Ok(());
            }
        } else {
            runtime.skip_confirm_sent = false;
            if self.tap_interlude_element(&path, screen, "skip")? {
                self.emit(screen, "跳过剧情");
            }
        }
        self.wait_for_interlude(runtime, screen, "等待剧情切换");
        Ok(())
    }
}
