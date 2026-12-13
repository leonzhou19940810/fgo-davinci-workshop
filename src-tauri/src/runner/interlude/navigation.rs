//! Interlude list and map navigation.

use super::*;

impl Runner {
    pub(super) fn handle_interlude_page(
        &mut self,
        runtime: &mut InterludeRuntime,
        screen: Screen,
    ) -> AutomationResult<()> {
        let label = screen.to_string();
        let frame = self.capture_interlude_frame()?;
        let path = frame.path().join("interlude.png");
        if self.sidecar().detect(Some(&path))? != screen {
            return Ok(());
        }

        let starting = matches!(runtime.phase, InterludePhase::Starting);
        if starting && !runtime.start_at(screen) {
            self.fail_action(&label, "启动幕间物语", runtime.start_guidance().into());
            return Ok(());
        }

        if runtime.attempt.is_some_and(|attempt| attempt.quest_cleared) {
            return self.return_after_interlude_completion(runtime, screen, &path);
        }

        if matches!(runtime.phase, InterludePhase::Quest) {
            let Some(attempt) = runtime.attempt else {
                return Ok(());
            };
            let ap_recovered = runtime
                .ap_recovery_before
                .take()
                .is_some_and(|before| before != self.ap_recovery_usage);
            if !attempt.can_verify_progress() && !ap_recovered {
                return self.wait_for_interlude_quest(runtime, screen, &path);
            }
            if ap_recovered {
                runtime.attempt = None;
            }
            // The arrival frame can still be the original list during the entry
            // animation. Require a changed quest row before opening the next phase.
            runtime.transition(if screen == Screen::InterludeMap {
                InterludePhase::Map
            } else {
                InterludePhase::List
            });
            runtime.seek_top = false;
            runtime.scanned_from_top = false;
        }

        if self
            .sidecar()
            .find_element_by_name(Some(&path), &label, "start_confirm")?
            .found
        {
            if starting {
                self.fail_action(
                    &label,
                    "启动幕间物语",
                    format!("请先在游戏内关闭任务确认框。{}", runtime.start_guidance()),
                );
            } else {
                self.wait_for_interlude(runtime, &label, "等待关闭幕间任务确认框");
            }
            return Ok(());
        }
        let view = self.sidecar().find_interlude_rows(Some(&path), screen)?;
        match (runtime.phase, screen) {
            (InterludePhase::List | InterludePhase::ReturningToList, Screen::InterludeList) => {
                if matches!(runtime.phase, InterludePhase::ReturningToList) {
                    runtime.transition(InterludePhase::List);
                }
                self.scan_interlude_list(runtime, &view)
            }
            (
                InterludePhase::OpeningMap | InterludePhase::LoadingMapRows | InterludePhase::Map,
                Screen::InterludeMap,
            ) => {
                if matches!(runtime.phase, InterludePhase::OpeningMap) {
                    runtime.transition(InterludePhase::LoadingMapRows);
                }
                if runtime.wait_for_map_rows(&view) {
                    self.wait_for_interlude(runtime, &label, "等待幕间地图关卡加载");
                    return Ok(());
                }
                if matches!(runtime.phase, InterludePhase::LoadingMapRows) {
                    runtime.transition(InterludePhase::Map);
                }
                self.scan_interlude_map(runtime, &view, &path)
            }
            (
                InterludePhase::OpeningMap | InterludePhase::LoadingMapRows,
                Screen::InterludeList,
            ) => {
                self.wait_for_interlude(runtime, &label, "等待地图跳转");
                Ok(())
            }
            (InterludePhase::ReturningToList, Screen::InterludeMap) => {
                match runtime.check_map_return(&view) {
                    MapReturnAction::ContinueQuest => {
                        self.emit(&label, "已重新找到地图上的幕间关卡，继续处理");
                        self.scan_interlude_map(runtime, &view, &path)
                    }
                    MapReturnAction::RetryReturn => self.wait_for_list_return(runtime, &path, true),
                    MapReturnAction::Wait => self.wait_for_list_return(runtime, &path, false),
                }
            }
            _ => {
                self.fail_action(&label, "识别幕间物语", "幕间任务页面切换异常".into());
                Ok(())
            }
        }
    }

    pub(super) fn wait_for_interlude_quest(
        &mut self,
        runtime: &mut InterludeRuntime,
        screen: Screen,
        frame: &Path,
    ) -> AutomationResult<()> {
        let label = screen.to_string();
        let attempt = runtime.attempt.as_mut().unwrap();
        if !attempt.start_confirmed
            && self
                .sidecar()
                .find_element_by_name(Some(frame), &label, "start_confirm")?
                .found
        {
            attempt.entry_retry = None;
            if self.tap_interlude_element(frame, &label, "start_button")? {
                attempt.start_confirmed = true;
                runtime.waited = 0;
                return Ok(());
            }
        }

        let message = if attempt.entry_retry.is_some() {
            "等待幕间关卡打开"
        } else {
            "等待幕间关卡打开或结算"
        };
        if self.wait_for_interlude(runtime, &label, message) {
            self.retry_interlude_quest_entry(runtime, screen, frame)?;
        }
        Ok(())
    }

    pub(super) fn retry_interlude_quest_entry(
        &mut self,
        runtime: &mut InterludeRuntime,
        screen: Screen,
        frame: &Path,
    ) -> AutomationResult<()> {
        let (Some(attempt), Some(identity)) = (runtime.attempt.as_mut(), runtime.active) else {
            return Ok(());
        };
        if !attempt.entry_retry_due(screen, self.clock.now()) {
            return Ok(());
        }
        let label = screen.to_string();
        match self
            .sidecar()
            .find_interlude_rows(Some(frame), screen)
            .recoverable()?
        {
            Ok(view) => {
                if let Some(row) = attempt.entry_retry_row(&view.rows, identity) {
                    self.tap_interlude_row(&label, row);
                }
            }
            Err(error) => self.emit_debug(&label, &format!("暂时无法确认幕间关卡位置: {error}")),
        }
        attempt.schedule_entry_retry(screen, self.clock.now());
        Ok(())
    }

    pub(super) fn scan_interlude_list(
        &mut self,
        runtime: &mut InterludeRuntime,
        view: &InterludeRows,
    ) -> AutomationResult<()> {
        let screen = "InterludeList";
        runtime.scanned_from_top |= view.at_top;
        if runtime.seek_top {
            if !view.at_top {
                self.scroll_interlude(runtime, screen, view, true);
                return Ok(());
            }
            runtime.seek_top = false;
            runtime.scroll_page.clear();
            runtime.unchanged_swipes = 0;
        }
        let selected = runtime.selected_target();
        if let Some(row) = runtime.list_candidate(&view.rows) {
            if !runtime.stable(row) {
                return Ok(());
            }
            if row.restricted || !row.actionable {
                if runtime.attempt.is_some_and(|attempt| {
                    attempt.progressed(row.progress)
                        || (!row.restricted && attempt.can_verify_progress())
                }) {
                    self.record_interlude_progress(runtime);
                }
                self.finish_interlude_target(runtime, row.restricted, Some(row.identity));
            } else if row.kind == InterludeRowKind::QuickLink {
                if runtime.empty_map_checked {
                    match runtime.config {
                        InterludeWorkflowConfig::Single(_) => {
                            self.fail_action(
                                screen,
                                "确认幕间进度",
                                "地图关卡未找到，但快捷入口仍在".into(),
                            );
                        }
                        InterludeWorkflowConfig::All => {
                            self.emit_warn(screen, "地图关卡未找到，已暂时跳过该任务");
                            self.finish_interlude_target(runtime, false, Some(row.identity));
                        }
                    }
                } else if self.tap_interlude_row(screen, row) {
                    runtime.active = Some(row.identity);
                    runtime.transition(InterludePhase::OpeningMap);
                }
            } else {
                self.open_interlude_quest(runtime, Screen::InterludeList, row);
            }
            return Ok(());
        }

        runtime.last_row = None;
        if selected.is_some() && !runtime.scanned_from_top {
            runtime.seek_top = true;
            self.scroll_interlude(runtime, screen, view, true);
        } else if view.at_bottom || (view.at_top && view.rows.is_empty()) {
            if let Some(identity) = selected {
                if runtime.attempt.is_some_and(Attempt::can_verify_progress) {
                    self.record_interlude_progress(runtime);
                    self.finish_interlude_target(runtime, false, Some(identity));
                } else {
                    self.fail_action(screen, "定位幕间物语", "列表中未找到所选任务".into());
                }
            } else {
                self.emit(screen, "可执行的幕间物语已处理");
                self.transition_lifecycle(RunnerLifecycleEvent::Finished);
            }
        } else {
            self.scroll_interlude(runtime, screen, view, false);
        }
        Ok(())
    }

    pub(super) fn scan_interlude_map(
        &mut self,
        runtime: &mut InterludeRuntime,
        view: &InterludeRows,
        frame: &Path,
    ) -> AutomationResult<()> {
        let screen = "InterludeMap";
        let Some(identity) = runtime.active else {
            if self.tap_interlude_element(frame, screen, "return_to_list")? {
                runtime.transition(InterludePhase::ReturningToList);
            } else {
                self.wait_for_interlude(runtime, screen, "等待返回幕间物语总列表");
            }
            return Ok(());
        };
        if let Some(row) = unique_target(&view.rows, identity) {
            if !runtime.stable(row) {
                return Ok(());
            }
            if row.restricted || !row.actionable {
                let restricted = row.restricted;
                // A disabled row can be the completed quest shown after its last phase.
                if runtime.attempt.is_some_and(|attempt| {
                    attempt.progressed(row.progress)
                        || (!restricted && attempt.can_verify_progress())
                }) {
                    self.record_interlude_progress(runtime);
                }
                if self.tap_interlude_element(frame, screen, "return_to_list")? {
                    self.finish_interlude_target(runtime, restricted, Some(identity));
                    runtime.transition(InterludePhase::ReturningToList);
                }
            } else {
                self.open_interlude_quest(runtime, Screen::InterludeMap, row);
            }
        } else if view.at_bottom || runtime.unchanged_swipes >= 2 {
            if self.tap_interlude_element(frame, screen, "return_to_list")? {
                self.emit(screen, "当前地图未找到目标幕间关卡，尝试返回总列表");
                runtime.empty_map_checked = true;
                runtime.seek_top = true;
                runtime.transition(InterludePhase::ReturningToList);
            } else {
                self.wait_for_interlude(runtime, screen, "等待地图的返回幕间物语按钮");
            }
        } else {
            self.scroll_interlude(runtime, screen, view, false);
        }
        Ok(())
    }

    pub(super) fn open_interlude_quest(
        &mut self,
        runtime: &mut InterludeRuntime,
        screen: Screen,
        row: &InterludeRow,
    ) {
        let Some(progress) = row.progress else {
            return;
        };
        let label = screen.to_string();
        if let Some(attempt) = runtime.attempt {
            if !attempt.progressed(Some(progress)) {
                self.wait_for_interlude(runtime, &label, "等待确认幕间关卡进度变化");
                return;
            }
            self.record_interlude_progress(runtime);
            if self.should_stop_after_current() {
                self.transition_lifecycle(RunnerLifecycleEvent::Finished);
                return;
            }
        }
        if self.tap_interlude_row(&label, row) {
            let mut attempt = Attempt::new(progress);
            attempt.schedule_entry_retry(screen, self.clock.now());
            runtime.active = Some(row.identity);
            runtime.attempt = Some(attempt);
            runtime.unlock_samples = UnlockSamples::default();
            runtime.empty_map_checked = false;
            runtime.transition(InterludePhase::Quest);
        }
    }
}
