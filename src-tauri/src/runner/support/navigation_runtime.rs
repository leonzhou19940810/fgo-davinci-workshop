//! Support-list scrolling, exhaustion probes, refresh flow, and legacy selection.

use super::*;

impl Runner {
    /// Scroll the support list by an adaptive distance so the last
    /// visible confirm-button anchor lands near the first-row confirm
    /// position. See `scroll_support_list_delta` for the math; the short
    /// version is `delta = last_button.y - SUPPORT_SCROLL_TARGET_TOP_ANCHOR_Y`.
    /// This avoids guessing about clipped rows below the viewport.
    ///
    /// When no anchors are visible (rare — usually means the template
    /// detector glitched on this frame) we fall back to a single fixed
    /// delta so the runner still makes progress.
    ///
    /// Emits a local-only debug log with the detected anchor positions
    /// and the chosen delta for development triage.
    #[cfg_attr(
        dev,
        tracing::instrument(target = "mash::support", name = "support.scroll", skip_all)
    )]
    pub(crate) fn scroll_support_list(&mut self, confirm_button_anchors: &[NormRect]) -> bool {
        let delta = scroll_support_list_delta(confirm_button_anchors);
        let from_y = SUPPORT_SCROLL_FROM_Y;
        let to_y = (from_y - delta).max(0.05);
        let swipe_ms = scroll_support_list_duration_ms(delta);
        let scroll_msg = format_scroll_debug(
            confirm_button_anchors,
            delta,
            from_y,
            to_y,
            swipe_ms,
            SUPPORT_SCROLL_SETTLE_MS,
        );
        // Tag the debug line with the active touch backend's name so
        // an operator can tell at a glance which backend produced the
        // gesture they're triaging — useful when we add more
        // backends behind the `TouchBackend` trait again.
        self.emit_local_debug(
            "SupportSelect",
            &format!("{scroll_msg} [{}]", self.touch.name()),
        );
        self.swipe_with_settle_at(
            "SupportSelect",
            Point::new(0.50, from_y),
            Point::new(0.50, to_y),
            swipe_ms,
            SUPPORT_SCROLL_SETTLE_MS,
        )
    }

    /// Probe both thumb tips across the complete track on one frozen frame.
    /// The list may already be between its endpoints when automation starts.
    #[cfg_attr(
        dev,
        tracing::instrument(target = "mash::support", name = "support.scrollbar_probe", skip_all)
    )]
    pub(crate) fn support_scroll_bar_at_end(&mut self) -> AutomationResult<bool> {
        let snapshot = tempfile::tempdir().context("创建助战滚动条截图目录失败")?;
        let image_path = snapshot.path().join("support-scrollbar.png");
        let png = match self.sidecar().get_frame_png(0.0).recoverable()? {
            Ok(png) => png,
            Err(error) => {
                self.support_scroll_end_progress = SupportScrollEndProgress::default();
                self.emit_debug(
                    "SupportSelect",
                    &format!("滚动条截图失败，继续查找: {error}"),
                );
                return Ok(false);
            }
        };
        std::fs::write(&image_path, png).context("写入助战滚动条截图失败")?;
        let mut matches = Vec::new();
        for element in [
            SUPPORT_SCROLL_THUMB_START_ELEMENT,
            SUPPORT_SCROLL_THUMB_END_ELEMENT,
            SUPPORT_SCROLL_END_ELEMENT,
        ] {
            match self
                .sidecar()
                .find_element_by_name(Some(&image_path), SUPPORT_SELECT_SCREEN, element)
                .recoverable()?
            {
                Ok(result) => matches.push(result),
                Err(error) => {
                    self.support_scroll_end_progress = SupportScrollEndProgress::default();
                    self.emit_debug(
                        "SupportSelect",
                        &format!("滚动条识别失败，继续查找: {error}"),
                    );
                    return Ok(false);
                }
            }
        }
        let decision = self.support_scroll_end_progress.observe(
            &matches[0],
            &matches[1],
            matches[2].found,
            self.support_scroll_count,
        );
        self.emit_debug(
            "SupportSelect",
            &format!(
                "滚动条: 上端={:.3} 下端={:.3} 底部={:.3} 判定={decision:?}",
                matches[0].score, matches[1].score, matches[2].score,
            ),
        );
        Ok(matches!(
            decision,
            SupportScrollEndDecision::AtEnd | SupportScrollEndDecision::NoScrollbar
        ))
    }

    pub(crate) fn handle_story_support_refresh_timeout(
        &mut self,
        supports: &[SupportRowMatch],
    ) -> AutomationResult<()> {
        let has_npc_evidence = if self.config.story_support_only {
            true
        } else if self.server == Server::Cn {
            self.sidecar()
                .ocr_region(
                    None,
                    crate::screen::NormRect {
                        x: 0.08,
                        y: 0.16,
                        w: 0.84,
                        h: 0.56,
                    },
                )
                .map(|r| has_cn_story_npc_support_evidence(&r.fragments))
                .unwrap_or(false)
        } else {
            false
        };
        if !self.should_defer_support_ocr_release() {
            self.release_support_ocr()?;
        }
        match decide_story_support_refresh_timeout(
            self.config.story_clear,
            self.config.story_support_only,
            has_npc_evidence,
            supports,
        ) {
            StorySupportRefreshTimeoutAction::SelectFirst(tap) => {
                self.emit(
                    "SupportSelect",
                    "剧情关卡助战列表不可刷新（已核实固定 NPC 剧情助战），选择已识别的首位助战",
                );
                if !support_phase!("support.select", self.tap_at("SupportSelect", tap)) {
                    return Ok(());
                }
                self.support_selected = true;
                self.support_selected_at = Some(self.clock.now());
                self.clock.sleep(ACTION_DELAY);
                Ok(())
            }
            StorySupportRefreshTimeoutAction::Pause(reason) => {
                self.fail_action("SupportSelect", "等待助战刷新", reason.into());
                Ok(())
            }
        }
    }

    #[cfg_attr(
        dev,
        tracing::instrument(
            target = "mash::support",
            name = "support.refresh_available",
            skip_all
        )
    )]
    pub(crate) fn wait_for_support_refresh_available(&mut self) -> AutomationResult<bool> {
        let deadline = self.clock.now() + SUPPORT_REFRESH_AVAILABLE_TIMEOUT;
        let mut emitted_wait = false;
        loop {
            if self.is_cancelled() {
                return Ok(false);
            }
            match self
                .sidecar()
                .find_element_by_name(
                    None,
                    SUPPORT_SELECT_SCREEN,
                    SUPPORT_REFRESH_AVAILABLE_ELEMENT,
                )
                .recoverable()?
            {
                Ok(m) if m.found => {
                    eprintln!("[runner] support-refresh score={:.3} -> available", m.score);
                    return Ok(true);
                }
                Ok(m) => {
                    eprintln!("[runner] support-refresh score={:.3} -> cooldown", m.score);
                    if !emitted_wait {
                        self.emit("SupportSelect", "等待助战刷新按钮可用");
                        emitted_wait = true;
                    }
                }
                Err(e)
                    if is_unknown_element_error(
                        &e.to_string(),
                        SUPPORT_SELECT_SCREEN,
                        SUPPORT_REFRESH_AVAILABLE_ELEMENT,
                    ) =>
                {
                    eprintln!(
                        "[runner] support-refresh availability probe not configured; tapping directly"
                    );
                    return Ok(true);
                }
                Err(e) => {
                    eprintln!("[runner] support-refresh availability probe failed: {e}");
                    if !emitted_wait {
                        self.emit("SupportSelect", "等待助战刷新按钮可用");
                        emitted_wait = true;
                    }
                }
            }
            if self.clock.now() >= deadline {
                if self.config.story_clear {
                    return Ok(false);
                }
                self.fail_action("SupportSelect", "等待助战刷新", "刷新按钮仍不可用".into());
                return Ok(false);
            }
            support_phase!(
                "support.refresh_wait",
                self.clock.sleep(SUPPORT_REFRESH_AVAILABLE_POLL)
            );
        }
    }

    /// Call after this page's eligible Grand candidates have been checked.
    pub(crate) fn support_grand_page_exhausted(&self, probe: &SupportGrandPageProbe) -> bool {
        self.emit_debug("SupportSelect", &support_grand_section_probe_message(probe));
        probe.exhausted()
    }

    /// After tapping the support-list refresh button, confirm the modal when
    /// the server's cv.json defines one. Servers without a modal template
    /// fall back to the legacy fixed settle delay.
    #[cfg_attr(
        dev,
        tracing::instrument(target = "mash::support", name = "support.refresh_confirm", skip_all)
    )]
    pub(crate) fn confirm_support_refresh_dialog_if_needed(&mut self) -> AutomationResult<bool> {
        let appear_deadline = self.clock.now() + SUPPORT_REFRESH_DIALOG_APPEAR_TIMEOUT;
        loop {
            if self.is_cancelled() {
                return Ok(false);
            }
            match self
                .sidecar()
                .find_element_by_name(None, SUPPORT_SELECT_SCREEN, SUPPORT_REFRESH_DIALOG_ELEMENT)
                .recoverable()?
            {
                Ok(m) if m.found => break,
                Ok(_) => {}
                Err(e)
                    if is_unknown_element_error(
                        &e.to_string(),
                        SUPPORT_SELECT_SCREEN,
                        SUPPORT_REFRESH_DIALOG_ELEMENT,
                    ) =>
                {
                    support_phase!(
                        "support.refresh_wait",
                        self.clock.sleep(SUPPORT_REFRESH_SETTLE)
                    );
                    return Ok(true);
                }
                Err(e) => {
                    eprintln!("[runner] refresh dialog probe failed (treating as absent): {e}");
                    break;
                }
            }
            if self.clock.now() >= appear_deadline {
                support_phase!(
                    "support.refresh_wait",
                    self.clock.sleep(SUPPORT_REFRESH_SETTLE)
                );
                return Ok(true);
            }
            support_phase!(
                "support.refresh_wait",
                self.clock.sleep(SUPPORT_REFRESH_DIALOG_POLL)
            );
        }

        support_phase!(
            "support.refresh_wait",
            self.clock.sleep(SUPPORT_REFRESH_DIALOG_CONFIRM_SETTLE)
        );
        if self.is_cancelled() {
            return Ok(false);
        }

        self.emit("SupportSelect", "助战刷新需要确认，点击确定");
        if !self.tap_at("SupportSelect", SUPPORT_REFRESH_CONFIRM_BUTTON) {
            return Ok(false);
        }

        let dismiss_deadline = self.clock.now() + SUPPORT_REFRESH_DIALOG_DISMISS_TIMEOUT;
        loop {
            if self.is_cancelled() {
                return Ok(false);
            }
            match self
                .sidecar()
                .find_element_by_name(None, SUPPORT_SELECT_SCREEN, SUPPORT_REFRESH_DIALOG_ELEMENT)
                .recoverable()?
            {
                Ok(m) if !m.found => {
                    support_phase!(
                        "support.refresh_wait",
                        self.clock.sleep(SUPPORT_REFRESH_DIALOG_POLL)
                    );
                    return Ok(true);
                }
                Ok(_) => {}
                Err(e)
                    if is_unknown_element_error(
                        &e.to_string(),
                        SUPPORT_SELECT_SCREEN,
                        SUPPORT_REFRESH_DIALOG_ELEMENT,
                    ) =>
                {
                    support_phase!(
                        "support.refresh_wait",
                        self.clock.sleep(SUPPORT_REFRESH_SETTLE)
                    );
                    return Ok(true);
                }
                Err(e) => {
                    eprintln!("[runner] refresh dialog disappearance probe failed: {e}");
                    support_phase!(
                        "support.refresh_wait",
                        self.clock.sleep(SUPPORT_REFRESH_SETTLE)
                    );
                    return Ok(true);
                }
            }
            if self.clock.now() >= dismiss_deadline {
                self.emit("SupportSelect", "等待助战刷新确认关闭超时");
                return Ok(false);
            }
            support_phase!(
                "support.refresh_wait",
                self.clock.sleep(SUPPORT_REFRESH_DIALOG_POLL)
            );
        }
    }

    /// Legacy "tap the top of the list" path used when the project hasn't
    /// pinned a support servant. Mirrors the pre-OCR behaviour so existing
    /// projects don't regress; new setups should pin a servant via the
    /// team-builder support slot to engage the OCR-based flow above.
    #[cfg_attr(
        dev,
        tracing::instrument(target = "mash::support", name = "support.legacy_select", skip_all)
    )]
    pub(crate) fn legacy_pick_first_support(&mut self) -> AutomationResult<()> {
        if let Some((class_name, filter_mode)) = unrestricted_support_class_filter(&self.config) {
            if self.apply_support_class_filter(&class_name, filter_mode)? {
                return Ok(());
            }
        }
        if let Some(name) = self.config.support_servant_name.clone() {
            let region = NormRect {
                x: 0.0,
                y: 0.15,
                w: 1.0,
                h: 0.75,
            };
            if let Ok(Some(pos)) = self
                .sidecar()
                .find_element(None, &name, region, 0.8)
                .recoverable()?
            {
                self.emit("SupportSelect", &format!("找到助战从者: {name}"));
                if !support_phase!("support.select", self.tap_at("SupportSelect", pos)) {
                    return Ok(());
                }
                self.support_selected = true;
                self.support_selected_at = Some(self.clock.now());
                support_phase!("support.legacy_wait", self.clock.sleep(ACTION_DELAY));
                return Ok(());
            }
            // Template miss → fall through to scroll/refresh below.
            if self.support_scroll_count < self.config.max_support_scrolls {
                if !support_phase!(
                    "support.scroll",
                    self.swipe_at(
                        "SupportSelect",
                        Point::new(0.50, 0.70),
                        Point::new(0.50, 0.30),
                        300
                    )
                ) {
                    return Ok(());
                }
                self.support_scroll_count += 1;
                support_phase!("support.scroll_redraw_wait", self.clock.sleep(ACTION_DELAY));
            } else {
                #[cfg(dev)]
                let _span =
                    tracing::info_span!(target: "mash::support", "support.refresh").entered();
                if !self.tap_at("SupportSelect", Point::new(0.92, 0.08)) {
                    return Ok(());
                }
                self.support_scroll_count = 0;
                support_phase!(
                    "support.refresh_wait",
                    self.clock.sleep(Duration::from_secs(2))
                );
            }
            return Ok(());
        }

        self.emit("SupportSelect", "选择第一个助战从者");
        if !support_phase!(
            "support.select",
            self.tap_at("SupportSelect", Point::new(0.50, 0.35))
        ) {
            return Ok(());
        }
        self.support_selected = true;
        self.support_selected_at = Some(self.clock.now());
        support_phase!("support.legacy_wait", self.clock.sleep(ACTION_DELAY));
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum StorySupportRefreshTimeoutAction {
    SelectFirst(Point),
    Pause(&'static str),
}

/// Positive on-screen evidence that the CN SupportSelect list is locked to
/// story-only fixed NPC supports (not an ordinary friend-support list whose
/// refresh button transiently timed out).
pub(crate) fn has_cn_story_npc_support_evidence(
    fragments: &[crate::screen::OcrFragment],
) -> bool {
    fragments.iter().any(|f| {
        if f.ocr_confidence < 0.88 {
            return false;
        }
        let compact = f.text.replace(' ', "");
        let upper = compact.to_uppercase();
        upper == "NPC"
            || compact.contains("剧情助战")
            || compact.contains("限定助战")
            || compact.contains("固定助战")
    })
}

pub(crate) fn decide_story_support_refresh_timeout(
    story_clear: bool,
    story_support_only: bool,
    has_npc_evidence: bool,
    supports: &[SupportRowMatch],
) -> StorySupportRefreshTimeoutAction {
    if !story_clear || (!story_support_only && !has_npc_evidence) {
        return StorySupportRefreshTimeoutAction::Pause(
            "刷新按钮仍不可用且未检测到固定 NPC 剧情助战，已安全暂停",
        );
    }
    match supports.first() {
        Some(first) => StorySupportRefreshTimeoutAction::SelectFirst(support_row_tap_point(first)),
        None => StorySupportRefreshTimeoutAction::Pause(
            "助战列表不可刷新且未识别到可选助战行，已安全暂停",
        ),
    }
}

#[cfg(test)]
mod story_support_timeout_tests {
    use super::*;
    use crate::screen::{NormRect, OcrFragment};

    fn sample_support() -> SupportRowMatch {
        SupportRowMatch {
            row_region: NormRect {
                x: 0.05,
                y: 0.22,
                w: 0.90,
                h: 0.22,
            },
            tap: Point::new(0.45, 0.33),
            name_text: "玛修".into(),
            name_score: 0.95,
            name_matched_name: None,
            name_region: NormRect {
                x: 0.20,
                y: 0.24,
                w: 0.20,
                h: 0.05,
            },
            np_text: "".into(),
            np_score: 0.0,
            np_region: NormRect {
                x: 0.20,
                y: 0.30,
                w: 0.20,
                h: 0.05,
            },
            score_anchor: None,
            score_region: None,
            star_map_score: None,
            grand_star_map_score: None,
            score_text: None,
            score_confidence: None,
            np_matched_name: String::new(),
            np_level: None,
            servant_level: None,
            servant_level_header_hint: None,
            skill_panel: None,
            skill_levels: vec![None, None, None],
            append_skill_levels: Vec::new(),
            skill_level_diagnostics: Vec::new(),
        }
    }

    fn frag(text: &str, conf: f64) -> OcrFragment {
        OcrFragment {
            text: text.into(),
            ocr_confidence: conf,
            region: NormRect {
                x: 0.2,
                y: 0.3,
                w: 0.1,
                h: 0.05,
            },
        }
    }

    #[test]
    fn normal_story_refresh_timeout_without_npc_evidence_pauses_with_zero_taps() {
        let supports = vec![sample_support()];
        assert!(!has_cn_story_npc_support_evidence(&[
            frag("好友", 0.98),
            frag("Lv.90", 0.99),
            frag("助战编队确认", 0.97),
        ]));
        assert!(matches!(
            decide_story_support_refresh_timeout(true, false, false, &supports),
            StorySupportRefreshTimeoutAction::Pause(_)
        ));
        assert!(matches!(
            decide_story_support_refresh_timeout(false, false, true, &supports),
            StorySupportRefreshTimeoutAction::Pause(_)
        ));
    }

    #[test]
    fn fixed_npc_story_support_with_positive_evidence_selects_first_identified_row() {
        let supports = vec![sample_support()];
        assert!(has_cn_story_npc_support_evidence(&[frag("NPC", 0.95)]));
        assert!(has_cn_story_npc_support_evidence(&[frag("剧情助战", 0.96)]));
        assert!(matches!(
            decide_story_support_refresh_timeout(true, false, true, &supports),
            StorySupportRefreshTimeoutAction::SelectFirst(_)
        ));
        assert!(matches!(
            decide_story_support_refresh_timeout(true, true, false, &supports),
            StorySupportRefreshTimeoutAction::SelectFirst(_)
        ));
        // Empty support list MUST still pause with zero taps even when NPC evidence exists.
        assert!(matches!(
            decide_story_support_refresh_timeout(true, true, true, &[]),
            StorySupportRefreshTimeoutAction::Pause(_)
        ));
    }
}
