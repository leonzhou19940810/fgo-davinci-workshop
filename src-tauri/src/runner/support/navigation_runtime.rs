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
        let matches = self.sidecar().read_live_snapshot(|cv| {
            [
                SUPPORT_SCROLL_THUMB_START_ELEMENT,
                SUPPORT_SCROLL_THUMB_END_ELEMENT,
                SUPPORT_SCROLL_END_ELEMENT,
            ]
            .into_iter()
            .map(|element| cv.find_element_by_name(None, SUPPORT_SELECT_SCREEN, element))
            .collect::<Result<Vec<_>, _>>()
        });
        let matches = match matches.recoverable()? {
            Ok(matches) => matches,
            Err(error) => {
                self.support_scroll_end_progress = SupportScrollEndProgress::default();
                self.emit_debug(
                    "SupportSelect",
                    &format!("滚动条识别失败，继续查找: {error}"),
                );
                return Ok(false);
            }
        };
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

    /// Run only after the configured support / CE search missed. Never
    /// combine labels from a moving list with anchors from a previous frame.
    pub(super) fn try_interlude_fixed_support(&mut self) -> AutomationResult<bool> {
        if self.interlude.is_none() || self.is_cancelled() {
            return Ok(false);
        }
        let full_list = self.config.support_full_list_ocr_fallback;
        let probe = self.sidecar().read_live_snapshot(|cv| {
            if cv.detect(None)? != Screen::SupportSelect {
                return Ok(None);
            }
            let labels = cv
                .ocr_region(
                    None,
                    NormRect {
                        x: 0.06,
                        y: 0.15,
                        w: 0.90,
                        h: 0.80,
                    },
                )?
                .fragments;
            if !labels.iter().any(is_cn_npc_support_marker) {
                return Ok(None);
            }
            let rows = cv
                .find_supports(None, "", &[], &[], &[], false, false, full_list, true)?
                .supports;
            Ok(interlude_fixed_row(&rows, &labels))
        });
        let Ok(Some(point)) = probe.recoverable()? else {
            return Ok(false);
        };
        if self.is_cancelled() {
            return Ok(true);
        }
        self.emit("SupportSelect", "幕间物语已核实固定剧情助战，选择该行 NPC");
        if support_phase!("support.select", self.tap_at("SupportSelect", point)) {
            self.support_selected = true;
            self.support_selected_at = Some(self.clock.now());
            self.clock.sleep(ACTION_DELAY);
        }
        Ok(true)
    }

    pub(crate) fn handle_story_support_refresh_timeout(
        &mut self,
        supports: &[SupportRowMatch],
    ) -> AutomationResult<()> {
        if self.interlude.is_some() {
            if !self.try_interlude_fixed_support()? && !self.is_cancelled() {
                self.fail_action(
                    "SupportSelect",
                    "等待助战刷新",
                    "幕间助战无法刷新，未能核实可选的固定助战，请手动选择后继续".into(),
                );
            }
            return Ok(());
        }
        let ocr_fragments: Vec<crate::screen::OcrFragment> =
            if !self.config.story_support_only && self.server == Server::Cn {
                self.sidecar()
                    .ocr_region(
                        None,
                        crate::screen::NormRect {
                            x: 0.08,
                            y: 0.16,
                            w: 0.84,
                            h: 0.78,
                        },
                    )
                    .map(|r| r.fragments)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
        let has_npc_evidence = if self.config.story_support_only {
            true
        } else if self.server == Server::Cn {
            has_cn_story_npc_support_evidence(&ocr_fragments)
        } else {
            false
        };
        let fallback_rows: Vec<SupportRowMatch> =
            if self.config.story_clear && has_npc_evidence && supports.is_empty() {
                let full_list_fallback = self.config.support_full_list_ocr_fallback;
                self.sidecar()
                    .find_supports(
                        None,
                        "",
                        &[],
                        &[],
                        &[],
                        false,
                        false,
                        full_list_fallback,
                        true,
                    )
                    .recoverable()?
                    .map(|r| r.supports)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
        let effective_supports = if supports.is_empty() {
            fallback_rows.as_slice()
        } else {
            supports
        };
        if !self.should_defer_support_ocr_release() {
            self.release_support_ocr()?;
        }
        match decide_story_support_refresh_timeout(
            self.config.story_clear,
            self.config.story_support_only,
            has_npc_evidence,
            effective_supports,
            &ocr_fragments,
        ) {
            StorySupportRefreshTimeoutAction::SelectFirst(tap) => {
                self.emit(
                    "SupportSelect",
                    "剧情关卡助战列表不可刷新（已按行核实固定 NPC 剧情助战），选择已确认的 NPC 助战",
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
                if self.config.story_clear || self.interlude.is_some() {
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
            if self.try_interlude_fixed_support()? {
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

fn is_cn_player_support_marker(f: &crate::screen::OcrFragment) -> bool {
    if f.ocr_confidence < 0.75 {
        return false;
    }
    let compact = f.text.replace(' ', "");
    if compact.contains("最后登录")
        || compact.contains("好友")
        || compact.contains("关注")
        || compact.contains("跟随")
        || compact.contains("フレンド")
        || compact.contains("フォロー")
        || compact.contains("最終ログイン")
    {
        return true;
    }
    f.region.x >= 0.68
        && (compact.contains("分钟前")
            || compact.contains("小时前")
            || compact.contains("天前")
            || compact.contains("日前")
            || compact.contains("秒前")
            || compact.contains("个月前")
            || compact.contains("年前"))
}

fn is_cn_npc_support_marker(f: &crate::screen::OcrFragment) -> bool {
    if f.ocr_confidence < 0.88 {
        return false;
    }
    let compact = f.text.replace(' ', "");
    let upper = compact.to_uppercase().replace("ＮＰＣ", "NPC");
    upper == "NPC"
        || compact.contains("剧情助战")
        || compact.contains("限定助战")
        || compact.contains("固定助战")
        || compact.contains("固定サポート")
        || compact.contains("ストーリーサポート")
}

fn row_card_y_bounds(row: &SupportRowMatch) -> (f64, f64) {
    let extra_top = (0.24 - row.row_region.h).clamp(0.02, 0.155);
    let default_top = (row.row_region.y - extra_top).max(0.0);
    let top = row
        .score_anchor
        .map(|anchor| (anchor.y - 0.03).max(0.0).min(row.row_region.y - 0.02))
        .unwrap_or(default_top)
        .max(0.0);
    let bottom = (row.row_region.y + row.row_region.h + 0.025).min(1.0);
    (top, bottom)
}

fn row_has_verified_npc_identity(
    row: &SupportRowMatch,
    fragments: &[crate::screen::OcrFragment],
) -> bool {
    let (top, bottom) = row_card_y_bounds(row);
    let in_row = |f: &crate::screen::OcrFragment| {
        let cy = f.region.y + f.region.h / 2.0;
        cy >= top && cy <= bottom
    };
    if fragments.iter().any(|f| in_row(f) && is_cn_player_support_marker(f)) {
        return false;
    }
    fragments
        .iter()
        .any(|f| in_row(f) && is_cn_npc_support_marker(f))
}

fn interlude_fixed_row(
    rows: &[SupportRowMatch],
    labels: &[crate::screen::OcrFragment],
) -> Option<Point> {
    // On mixed lists an explicit story/fixed label is needed. A plain NPC
    // badge alone is sufficient only in the absence of player evidence.
    let mixed = labels.iter().any(is_cn_player_support_marker);
    rows.iter()
        .find(|row| {
            if !row_has_verified_npc_identity(row, labels) {
                return false;
            }
            let (top, bottom) = row_card_y_bounds(row);
            labels.iter().any(|label| {
                let y = label.region.y + label.region.h / 2.0;
                (top..=bottom).contains(&y)
                    && is_cn_npc_support_marker(label)
                    && (!mixed || label.text.contains("助战") || label.text.contains("サポート"))
                    && rows
                        .iter()
                        .filter(|other| {
                            let (t, b) = row_card_y_bounds(other);
                            (t..=b).contains(&y)
                        })
                        .count()
                        == 1
            })
        })
        .map(support_row_tap_point)
}

/// Positive on-screen evidence that the CN SupportSelect list is locked to
/// story-only fixed NPC supports (not an ordinary friend-support list whose
/// refresh button transiently timed out, nor a mixed NPC+player list).
pub(crate) fn has_cn_story_npc_support_evidence(
    fragments: &[crate::screen::OcrFragment],
) -> bool {
    if fragments.iter().any(is_cn_player_support_marker) {
        return false;
    }
    fragments.iter().any(is_cn_npc_support_marker)
}

pub(crate) fn decide_story_support_refresh_timeout(
    story_clear: bool,
    story_support_only: bool,
    has_npc_evidence: bool,
    supports: &[SupportRowMatch],
    ocr_fragments: &[crate::screen::OcrFragment],
) -> StorySupportRefreshTimeoutAction {
    if !story_clear || (!story_support_only && !has_npc_evidence) {
        return StorySupportRefreshTimeoutAction::Pause(
            "刷新按钮仍不可用且未检测到固定 NPC 剧情助战，已安全暂停",
        );
    }
    if story_support_only {
        return match supports.first() {
            Some(first) => {
                StorySupportRefreshTimeoutAction::SelectFirst(support_row_tap_point(first))
            }
            None => StorySupportRefreshTimeoutAction::Pause(
                "助战列表不可刷新且未识别到可选助战行，已安全暂停",
            ),
        };
    }
    if !has_cn_story_npc_support_evidence(ocr_fragments) {
        return StorySupportRefreshTimeoutAction::Pause(
            "刷新按钮仍不可用且助战列表存在玩家标识或缺少纯 NPC 证据，已安全暂停",
        );
    }
    match supports
        .iter()
        .find(|row| row_has_verified_npc_identity(row, ocr_fragments))
    {
        Some(npc_row) => {
            StorySupportRefreshTimeoutAction::SelectFirst(support_row_tap_point(npc_row))
        }
        None => StorySupportRefreshTimeoutAction::Pause(
            "助战列表不可刷新且未能按行确认固定 NPC 助战，已安全暂停",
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
        frag_at(text, conf, 0.2, 0.3)
    }

    fn frag_at(text: &str, conf: f64, x: f64, y: f64) -> OcrFragment {
        OcrFragment {
            text: text.into(),
            ocr_confidence: conf,
            region: NormRect {
                x,
                y,
                w: 0.1,
                h: 0.05,
            },
        }
    }

    fn support_row_at(y: f64, h: f64) -> SupportRowMatch {
        let mut row = sample_support();
        row.row_region = NormRect { x: 0.05, y, w: 0.90, h };
        row.tap = Point::new(0.45, y + h / 2.0);
        row
    }

    #[test]
    fn interlude_selects_only_confirmed_cn_or_jp_npc_rows() {
        let rows = [support_row_at(0.38, 0.10), support_row_at(0.68, 0.10)];
        for label in [
            "NPC",
            "ＮＰＣ",
            "剧情助战",
            "固定助战",
            "固定サポート",
            "ストーリーサポート",
        ] {
            assert_eq!(
                interlude_fixed_row(&rows, &[frag_at(label, 0.96, 0.2, 0.57)]),
                Some(support_row_tap_point(&rows[1]))
            );
        }
        let friend = frag_at("フレンド", 0.98, 0.7, 0.28);
        assert!(
            interlude_fixed_row(&rows, &[friend.clone(), frag_at("NPC", 0.96, 0.2, 0.57)])
                .is_none()
        );
        assert_eq!(
            interlude_fixed_row(
                &rows,
                &[friend.clone(), frag_at("固定助战", 0.96, 0.2, 0.57)]
            ),
            Some(support_row_tap_point(&rows[1]))
        );
        assert!(interlude_fixed_row(&rows, &[friend, frag("剧情助战", 0.96)]).is_none());
        assert!(interlude_fixed_row(&rows, &[frag("NPC", 0.7)]).is_none());
        assert!(interlude_fixed_row(&[], &[frag("NPC", 0.98)]).is_none());
    }

    #[test]
    fn normal_story_refresh_timeout_without_npc_evidence_pauses_with_zero_taps() {
        let supports = vec![sample_support()];
        assert!(!has_cn_story_npc_support_evidence(&[
            frag("好友", 0.98),
            frag("Lv.90", 0.99),
            frag("助战编队确认", 0.97),
        ]));
        // Real CN friend rows show 「最后登录」 + relative time (e.g. 「1小时前」) without 「好友」 text.
        assert!(!has_cn_story_npc_support_evidence(&[
            frag_at("NPC", 0.96, 0.22, 0.28),
            frag_at("最后登录", 0.97, 0.65, 0.56),
            frag_at("伊吹童子", 0.98, 0.28, 0.65),
        ]));
        assert!(!has_cn_story_npc_support_evidence(&[
            frag_at("NPC", 0.96, 0.22, 0.28),
            frag_at("1小时前", 0.95, 0.77, 0.56),
        ]));
        // Mixed NPC + Friend list must NOT be treated as an NPC-only locked list.
        assert!(!has_cn_story_npc_support_evidence(&[
            frag("NPC", 0.96),
            frag("好友", 0.97),
            frag("伊吹童子", 0.98),
        ]));
        assert!(matches!(
            decide_story_support_refresh_timeout(true, false, false, &supports, &[]),
            StorySupportRefreshTimeoutAction::Pause(_)
        ));
        assert!(matches!(
            decide_story_support_refresh_timeout(false, false, true, &supports, &[frag("NPC", 0.95)]),
            StorySupportRefreshTimeoutAction::Pause(_)
        ));
        // Even if has_npc_evidence were true, mixed 「NPC + 最后登录」 in OCR fragments forces Pause.
        assert!(matches!(
            decide_story_support_refresh_timeout(
                true,
                false,
                true,
                &supports,
                &[
                    frag_at("NPC", 0.96, 0.22, 0.28),
                    frag_at("最后登录", 0.95, 0.65, 0.56),
                ]
            ),
            StorySupportRefreshTimeoutAction::Pause(_)
        ));
        // Per-row identity verification: NPC badge on row 1 (y=0.28) must NOT authorize tapping
        // an unrelated row 2 (y=0.64..0.74) that has no NPC marker in its own band.
        let row2_only = vec![support_row_at(0.64, 0.10)];
        assert!(matches!(
            decide_story_support_refresh_timeout(
                true,
                false,
                true,
                &row2_only,
                &[frag_at("NPC", 0.96, 0.22, 0.26)]
            ),
            StorySupportRefreshTimeoutAction::Pause(_)
        ));
    }

    #[test]
    fn fixed_npc_story_support_with_positive_evidence_selects_first_identified_row() {
        let supports = vec![support_row_at(0.38, 0.10)];
        let npc_frags = vec![frag_at("NPC", 0.95, 0.22, 0.27)];
        assert!(has_cn_story_npc_support_evidence(&npc_frags));
        assert!(has_cn_story_npc_support_evidence(&[frag("剧情助战", 0.96)]));
        assert!(matches!(
            decide_story_support_refresh_timeout(true, false, true, &supports, &npc_frags),
            StorySupportRefreshTimeoutAction::SelectFirst(_)
        ));
        assert!(matches!(
            decide_story_support_refresh_timeout(true, true, false, &supports, &[]),
            StorySupportRefreshTimeoutAction::SelectFirst(_)
        ));
        // Empty support list MUST still pause with zero taps even when NPC evidence exists.
        assert!(matches!(
            decide_story_support_refresh_timeout(true, true, true, &[], &npc_frags),
            StorySupportRefreshTimeoutAction::Pause(_)
        ));
    }
}
