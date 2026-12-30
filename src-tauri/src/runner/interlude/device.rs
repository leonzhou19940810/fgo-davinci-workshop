//! Interlude capture, diagnostics and device input.

use super::*;

/// The dialog asked before an interlude starts. A CN quest without a battle has
/// its own wording and a `任务开始` button, so the template of the usual text
/// never matches it. Its sentence is read only when the button is there.
pub(crate) fn interlude_start_dialog_open(
    cv: &mut SidecarClient,
    server: Server,
    frame: &Path,
    screen: &str,
) -> Result<bool, crate::screen::CvError> {
    let mut found = |name: &str| {
        cv.find_element_by_name(Some(frame), screen, name)
            .map(|element| element.found)
    };
    Ok(found("start_confirm")?
        || (server == Server::Cn && found("start_button")? && found("start_confirm_no_battle")?))
}

impl Runner {
    pub(super) fn interlude_start_dialog(
        &mut self,
        frame: &Path,
        screen: &str,
    ) -> AutomationResult<bool> {
        let server = self.server;
        Ok(interlude_start_dialog_open(self.sidecar(), server, frame, screen)?)
    }

    // Temporary dev-only captures for diagnosing CN unlock recognition.
    // Remove the sample collection once recognition is verified.
    pub(super) fn collect_interlude_unlock_samples(&self) -> bool {
        cfg!(debug_assertions) && tauri::is_dev() && self.server == Server::Cn
    }

    pub(super) fn save_interlude_unlock_sample(&self, path: &Path, sample: UnlockSample) {
        let saved = sample.save(&crate::paths::profile_data_dir(self.app()), path);
        match saved {
            Ok(path) => self.emit(
                "InterludeCompletion",
                &format!("已留存幕间解锁截图：{}", path.display()),
            ),
            Err(error) => self.emit_warn(
                "InterludeCompletion",
                &format!("幕间解锁截图保存失败：{error}"),
            ),
        }
    }

    pub(in crate::runner) fn save_interlude_settlement_timeout_sample(&mut self) {
        if !self.collect_interlude_unlock_samples()
            || !self
                .interlude
                .as_ref()
                .and_then(|runtime| runtime.attempt)
                .is_some_and(|attempt| attempt.can_probe_localized_completion(self.server))
        {
            return;
        }
        match self.capture_interlude_frame() {
            Ok(frame) => self.save_interlude_unlock_sample(
                &frame.path().join("interlude.png"),
                UnlockSample::Unrecognized,
            ),
            Err(error) => self.emit_warn(
                "InterludeCompletion",
                &format!("幕间结算超时截图保存失败：{error:#}"),
            ),
        }
    }

    pub(super) fn capture_interlude_frame(&mut self) -> AutomationResult<tempfile::TempDir> {
        let frame = tempfile::tempdir().context("创建幕间识别截图目录")?;
        std::fs::write(
            frame.path().join("interlude.png"),
            self.sidecar().get_frame_png(0.0)?,
        )
        .context("写入幕间识别截图")?;
        Ok(frame)
    }

    pub(super) fn tap_interlude_element(
        &mut self,
        frame: &Path,
        screen: &str,
        name: &str,
    ) -> AutomationResult<bool> {
        let element = self
            .sidecar()
            .find_element_by_name(Some(frame), screen, name)?;
        Ok(element.found && self.tap_at(screen, Point::new(element.x, element.y)))
    }

    pub(super) fn tap_interlude_row(&mut self, screen: &str, row: &InterludeRow) -> bool {
        self.emit(
            screen,
            if row.kind == InterludeRowKind::QuickLink {
                "前往幕间关卡所在地图"
            } else {
                "进入幕间关卡"
            },
        );
        self.tap_at(
            screen,
            Point::new(
                row.region.x + row.region.w * 0.54,
                row.region.y + row.region.h * 0.42,
            ),
        )
    }

    pub(super) fn wait_for_interlude(
        &self,
        runtime: &mut InterludeRuntime,
        screen: &str,
        message: &str,
    ) -> bool {
        if runtime.waited == 0 {
            runtime.waiting_since = Some(self.clock.now());
        }
        runtime.waited = runtime.waited.saturating_add(1);
        let timeout = POLL_INTERVAL.saturating_mul(self.config.unknown_screen_timeout_count);
        if self.clock.elapsed(runtime.waiting_since.expect("interlude wait started")) >= timeout {
            self.fail_action(screen, message, "等待画面切换超时".into());
            false
        } else {
            self.emit(screen, message);
            true
        }
    }

    pub(super) fn scroll_interlude(
        &mut self,
        runtime: &mut InterludeRuntime,
        screen: &str,
        view: &InterludeRows,
        to_top: bool,
    ) {
        let page: Vec<_> = view
            .rows
            .iter()
            .map(|row| (row.identity, (row.region.y * 1000.0).round() as i32))
            .collect();
        if page.len() == runtime.scroll_page.len()
            && page
                .iter()
                .zip(&runtime.scroll_page)
                .all(|((id, y), (prev, prev_y))| {
                    (y - prev_y).abs() < 4 && same_interlude(*id, *prev)
                })
        {
            runtime.unchanged_swipes += 1;
        } else {
            runtime.unchanged_swipes = 0;
        }
        runtime.scroll_page = page;
        if runtime.unchanged_swipes >= 3 {
            self.fail_action(screen, "扫描幕间列表", "未能确认滚动到列表边缘".into());
            return;
        }
        let (from, to) = if to_top {
            (SCROLL_UPPER, SCROLL_LOWER)
        } else {
            (SCROLL_LOWER, SCROLL_UPPER)
        };
        let _ = self.swipe_with_settle_at(screen, from, to, 500, 250);
    }
}
