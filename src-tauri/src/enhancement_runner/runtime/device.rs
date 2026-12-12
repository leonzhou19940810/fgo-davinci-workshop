//! Enhancement observations, device input and bounded waits.

use super::*;

impl EnhancementRunner {
    pub(super) fn sidecar(&mut self) -> &mut SidecarClient {
        self.sidecar.as_mut().expect("enhancement sidecar missing")
    }

    pub(super) fn tap_at(&mut self, screen: &str, point: Point) -> bool {
        let (px, py) = point.to_physical(self.screen_w, self.screen_h);
        match self.touch.tap(px, py) {
            Ok(()) => true,
            Err(err) => {
                self.fail(screen, format!("点击失败: {err}"));
                false
            }
        }
    }

    pub(super) fn swipe_at(
        &mut self,
        screen: &str,
        from: Point,
        to: Point,
        duration_ms: u32,
    ) -> bool {
        let from_px = from.to_physical(self.screen_w, self.screen_h);
        let to_px = to.to_physical(self.screen_w, self.screen_h);
        match self.touch.swipe(from_px, to_px, duration_ms) {
            Ok(()) => true,
            Err(err) => {
                self.fail(screen, format!("滑动失败: {err}"));
                false
            }
        }
    }

    pub(super) fn tap_template_or_point(
        &mut self,
        screen: &str,
        probe: TemplateProbe,
        fallback: Point,
    ) -> AutomationResult<bool> {
        let result = self.probe_template(probe)?;
        if let Some(center) = result.center {
            return Ok(self.tap_at(screen, center));
        }
        self.emit(
            screen,
            &format!(
                "模板 {} 未命中，使用兼容坐标点击。{}",
                probe.key,
                result.summary()
            ),
        );
        Ok(self.tap_at(screen, fallback))
    }

    pub(super) fn ocr_region(&mut self, region: NormRect) -> AutomationResult<OcrRegionResult> {
        Ok(self.sidecar().ocr_region(None, region)?)
    }

    pub(super) fn probe_template(
        &mut self,
        probe: TemplateProbe,
    ) -> AutomationResult<TemplateProbeResult> {
        Ok(
            match self
                .sidecar()
                .find_element_by_name(None, probe.screen, probe.element)
                .recoverable()?
            {
                Ok(result) => TemplateProbeResult::from_match(probe, result),
                Err(err) => TemplateProbeResult {
                    probe,
                    found: false,
                    score: 0.0,
                    center: None,
                    region: None,
                    error: Some(err.to_string()),
                },
            },
        )
    }

    pub(super) fn detect_screen(
        &mut self,
    ) -> AutomationResult<(EnhancementScreen, OcrRegionResult)> {
        let dialog = self.ocr_region(DIALOG_CLASSIFIER_REGION)?;
        let dialog_text = normalize_text(&dialog.full_text);
        if dialog_text.contains("プロフィール") && dialog_text.contains("閉じる") {
            return Ok((EnhancementScreen::ProfileUpdateDialog, dialog));
        }
        if dialog_text.contains("★4以上")
            || (dialog_text.contains("決定")
                && (dialog_text.contains("キャンセル") || dialog_text.contains("取消")))
        {
            return Ok((EnhancementScreen::ConfirmDialog, dialog));
        }

        let template_results = self.collect_template_probe_results()?;
        if let Some(route) = detect_enhancement_screen(&template_results) {
            return Ok(self.route_to_screen(route, &template_results)?);
        }

        let result = self.ocr_region(ASCENSION_RESULT_REGION)?;
        let result_text = normalize_text(&result.full_text);
        if contains_servant_word(&result_text) && result_text.contains("強化へ") {
            return Ok((EnhancementScreen::AscensionResult, result));
        }

        let unknown_summary = self.collect_unknown_region_summaries(&template_results)?;
        Ok((
            EnhancementScreen::Unknown,
            merge_unknown_diagnostics(&template_results, &unknown_summary),
        ))
    }

    pub(super) fn collect_template_probe_results(
        &mut self,
    ) -> AutomationResult<Vec<TemplateProbeResult>> {
        UNKNOWN_DIAGNOSTIC_PROBES
            .into_iter()
            .map(|probe| self.probe_template(probe))
            .collect()
    }

    pub(super) fn collect_unknown_region_summaries(
        &mut self,
        _template_results: &[TemplateProbeResult],
    ) -> AutomationResult<Vec<NamedOcr>> {
        Ok(vec![
            NamedOcr {
                name: "dialog",
                result: self.ocr_region(FILTER_DIALOG_REGION)?,
            },
            NamedOcr {
                name: "servantList",
                result: self.ocr_region(SERVANT_LIST_REGION)?,
            },
            NamedOcr {
                name: "materialList",
                result: self.ocr_region(MATERIAL_LIST_REGION)?,
            },
            NamedOcr {
                name: "level",
                result: self.ocr_region(LEVEL_REGION)?,
            },
        ])
    }

    pub(super) fn tap_fragment_if_present(
        &mut self,
        screen: &str,
        fragments: &[OcrFragment],
        needle: &str,
    ) -> bool {
        if let Some(center) = find_best_fragment_center(fragments, needle) {
            self.tap_at(screen, center)
        } else {
            false
        }
    }

    pub(super) fn ensure_max_density(&mut self) -> AutomationResult<bool> {
        Ok(self.ensure_scale_level_3("MaterialSelect")?)
    }

    pub(super) fn ensure_scale_level_3(&mut self, screen: &str) -> AutomationResult<bool> {
        self.emit(screen, "确认一屏最多显示模式");
        let mut last = self.probe_template(PROBE_BUTTON_SCALE_LEVEL_3)?;
        for attempt in 0..=3 {
            match scale_level_3_decision(attempt, last.found) {
                ScaleLevel3Decision::Done => return Ok(true),
                ScaleLevel3Decision::Fail => {
                    self.fail(
                        screen,
                        format!(
                            "无法切换到一屏最多显示模式，button_scale_level_3 未命中。{}",
                            last.summary()
                        ),
                    );
                    return Ok(false);
                }
                ScaleLevel3Decision::TapAndRetry => {
                    if !self.tap_at(screen, GRID_DENSITY_BUTTON) {
                        return Ok(false);
                    }
                    thread::sleep(Duration::from_millis(500));
                    last = self.probe_template(PROBE_BUTTON_SCALE_LEVEL_3)?;
                }
            }
        }
        Ok(false)
    }

    pub(super) fn read_selected_count(&mut self) -> AutomationResult<u32> {
        let ocr = self.ocr_region(MATERIAL_COUNTER_REGION)?;
        Ok(parse_selected_count(&ocr.full_text).unwrap_or(0))
    }

    pub(super) fn skip_until(
        &mut self,
        label: &str,
        targets: &[EnhancementScreen],
        timeout: Duration,
    ) -> AutomationResult<()> {
        let start = Instant::now();
        let mut last_tap = Instant::now() - Duration::from_secs(3);
        loop {
            if self.is_cancelled() {
                return Ok(());
            }
            let (screen, ocr) = self.detect_screen()?;
            if targets.contains(&screen) {
                return Ok(());
            }
            if screen == EnhancementScreen::ProfileUpdateDialog {
                self.handle_profile_update_dialog(&ocr);
                continue;
            }
            if start.elapsed() >= timeout {
                return Err(format!("{label} 超时").into());
            }
            if last_tap.elapsed() >= Duration::from_millis(1200) {
                self.emit(label, "点击屏幕跳过动画…");
                if !self.tap_at(label, PAGE_CENTER_TAP) {
                    return Err("点击跳过动画失败".into());
                }
                last_tap = Instant::now();
            }
            thread::sleep(Duration::from_millis(400));
        }
    }
}
