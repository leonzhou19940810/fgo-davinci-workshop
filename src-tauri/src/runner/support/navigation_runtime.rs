//! Support-list scrolling, exhaustion probes, refresh flow, and legacy selection.

use super::*;
use crate::SupportClassFilterMode;

fn cn_fixed_support_search(server: Server, story: bool, interlude: bool, grand: bool) -> bool {
    // A saved Grand filter still governs every player row. A story may
    // instead force guest cards, independently of that saved preference.
    server == Server::Cn && (story || (interlude && !grand))
}

/// Only an exhausted, empty corresponding-class search can widen a user's
/// single-tab setting. Reuse the existing one-way Both stage until refresh.
fn advance_after_support_miss(
    progress: &mut SupportClassSearchProgress,
    mode: Option<SupportClassFilterMode>,
    cn_fixed: bool,
    empty: bool,
) -> bool {
    use SupportClassFilterMode::*;
    let scan_all = mode == Some(Both)
        || (cn_fixed && empty && matches!(mode, Some(CorrespondingClass) | None));
    scan_all && progress.advance_to_all_classes(Both)
}

fn probe_on_arrival(enabled: bool, tab_done: bool, scrolls: u32) -> bool {
    enabled && !tab_done && scrolls == 0
}

fn probe_after_miss(
    mut stage: SupportClassSearchProgress,
    filter: Option<(&str, SupportClassFilterMode)>,
    scrolls: u32,
) -> bool {
    // A later page may hide player rows already seen on the first page.
    if scrolls != 0 {
        return false;
    }
    let Some((class, mode)) = filter else {
        return true;
    };
    // Resolve the active tab from a copy without re-arming the live tap.
    stage.tab_done = false;
    matches!(
        stage.filter_action(Server::Cn, Some(class), mode, false, false),
        Some(SupportClassFilterAction::Tap(tab)) if tab == SUPPORT_TAB_ALL
    )
}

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
        let matches = match self.recoverable_probe(matches)? {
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

    pub(super) fn cn_fixed_support_enabled(&self) -> bool {
        cn_fixed_support_search(
            self.server,
            self.config.story_clear,
            self.interlude.is_some(),
            self.config.support_grand_mode,
        )
    }

    pub(super) fn advance_exhausted_support_search(
        &mut self,
        mode: Option<SupportClassFilterMode>,
        empty: bool,
    ) -> AutomationResult<bool> {
        let cn_fixed = self.cn_fixed_support_enabled();
        if !advance_after_support_miss(&mut self.support_class_search, mode, cn_fixed, empty) {
            return Ok(false);
        }
        self.support_scroll_count = 0;
        self.support_level_progress = SupportLevelPanelProgress::default();
        if cn_fixed {
            self.support_scroll_end_progress = SupportScrollEndProgress::default();
            // Finish the switch here, including CE-only searches without a
            // class filter. The next poll must match the user's pin first.
            self.apply_support_class_filter("all", SupportClassFilterMode::AllClasses)?;
        }
        Ok(true)
    }

    pub(super) fn try_initial_fixed_support(&mut self) -> AutomationResult<bool> {
        if matches!(
            self.support_class_search.all_tab,
            AllTabState::Waiting { .. }
        ) {
            return self.resume_all_tab();
        }
        if !probe_on_arrival(
            self.cn_fixed_support_enabled(),
            self.support_class_search.tab_done,
            self.support_scroll_count,
        ) {
            return Ok(false);
        }
        self.try_fixed_support(AllTabPurpose::VerifyGuests)
    }

    /// A filtered miss is not evidence that the other classes have no
    /// friends. Check the unfiltered page only after normal matching.
    pub(super) fn try_interlude_fixed_support(
        &mut self,
        filter: Option<(&str, SupportClassFilterMode)>,
    ) -> AutomationResult<bool> {
        if self.server == Server::Cn {
            if !self.cn_fixed_support_enabled()
                || !probe_after_miss(self.support_class_search, filter, self.support_scroll_count)
            {
                return Ok(false);
            }
        } else if self.interlude.is_none() {
            return Ok(false);
        }
        // A long-list probe may have uncovered player rows. Match the
        // current page on the next poll rather than scrolling with old anchors.
        let before = self.support_scroll_count;
        let handled = self.try_fixed_support(AllTabPurpose::VerifyGuests)?;
        Ok(handled || self.support_scroll_count != before)
    }

    /// Never combine labels from a moving list with filtered or stale rows.
    fn fixed_page(&mut self, after: Option<u64>) -> AutomationResult<Option<FixedPage>> {
        let cn = self.server == Server::Cn;
        let full_list = self.config.support_full_list_ocr_fallback;
        let probe = self.sidecar().read_live_snapshot_after(after, |cv| {
            if cv.detect(None)? != Screen::SupportSelect {
                return Ok(after.map(|_| FixedPage::Pending));
            }
            let region = NormRect {
                x: 0.06,
                y: 0.15,
                w: 0.90,
                h: 0.80,
            };
            let labels = if cn {
                // Weak player text vetoes a selection. Only positive NPC
                // evidence is confidence-gated below.
                cv.ocr_region_with_min_score(None, region, 0.)?
            } else {
                cv.ocr_region(None, region)?
            }
            .fragments;
            if !labels.iter().any(is_cn_npc_support_marker)
                || (cn && !has_cn_story_npc_support_evidence(&labels))
            {
                return Ok(None);
            }
            let found = cv.find_supports(None, "", &[], &[], &[], false, false, full_list, true)?;
            if !cn {
                return Ok(interlude_fixed_row(&found.supports, &labels).map(FixedPage::Short));
            }
            let start = cv.find_element_by_name(
                None,
                SUPPORT_SELECT_SCREEN,
                SUPPORT_SCROLL_THUMB_START_ELEMENT,
            )?;
            let end = cv.find_element_by_name(
                None,
                SUPPORT_SELECT_SCREEN,
                SUPPORT_SCROLL_THUMB_END_ELEMENT,
            )?;
            let anchors = &found.diagnostics.confirm_button_anchors;
            if anchors.len() > found.supports.len() {
                return Ok(None);
            }
            if !start.found && !end.found {
                return Ok(
                    cn_fixed_row(false, !anchors.is_empty(), &found.supports, &labels)
                        .map(FixedPage::Short),
                );
            }
            // A single thumb tip or a player anchor cannot prove continuity.
            if !start.found
                || !end.found
                || start.y >= end.y
                || (start.x - end.x).abs() > 0.015
                || !anchors.is_empty()
                || !found.supports.is_empty()
            {
                return Ok(None);
            }
            let at_top = cv
                .find_element_by_name(None, SUPPORT_SELECT_SCREEN, "support_scroll_start")?
                .found;
            let at_end = end.y >= 0.90
                && cv
                    .find_element_by_name(None, SUPPORT_SELECT_SCREEN, SUPPORT_SCROLL_END_ELEMENT)?
                    .found;
            Ok(guest_page(&labels, start.y, at_top, at_end).map(FixedPage::Long))
        });
        match self.recoverable_probe(probe)? {
            Ok(page) => Ok(page),
            // Do not fall through to another selector on a stale pre-input frame.
            Err(_) if after.is_some() => Ok(Some(FixedPage::Pending)),
            Err(_) => Ok(None),
        }
    }

    // OCR can lag several frames behind the decoder. Install the wait
    // immediately after the tap, even when the head cannot yet be sampled.
    pub(super) fn begin_all_tab_wait(&mut self, purpose: AllTabPurpose) -> AutomationResult<()> {
        let since = self.clock.now();
        let sample = self.sidecar().sample_live_frame_id();
        let after = self.recoverable_probe(sample)?.ok();
        self.support_class_search.all_tab = AllTabState::Waiting {
            after,
            since,
            purpose,
        };
        Ok(())
    }

    fn resume_all_tab(&mut self) -> AutomationResult<bool> {
        let AllTabState::Waiting {
            after,
            since,
            purpose,
        } = self.support_class_search.all_tab
        else {
            return Ok(false);
        };
        if self.is_cancelled() {
            return Ok(true);
        }
        if self.clock.elapsed(since) >= SUPPORT_SELECT_TRANSITION_TIMEOUT {
            self.fail_action(
                "SupportSelect",
                "等待全职阶列表更新",
                "未能核实切换后的新画面，请检查助战列表后重试".into(),
            );
            return Ok(true);
        }
        let Some(after) = after else {
            let sample = self.sidecar().sample_live_frame_id();
            self.support_class_search.all_tab = AllTabState::Waiting {
                after: self.recoverable_probe(sample)?.ok(),
                since,
                purpose,
            };
            return Ok(true);
        };
        if matches!(purpose, AllTabPurpose::MatchPin) {
            // Normal class-filter searches must give the pin first choice.
            let fresh = self
                .sidecar()
                .read_live_snapshot_after(Some(after), |cv| cv.detect(None));
            if !matches!(self.recoverable_probe(fresh)?, Ok(Screen::SupportSelect)) {
                return Ok(true);
            }
            self.support_class_search.all_tab = AllTabState::Ready { after };
            return Ok(false);
        }
        let page = self.fixed_page(Some(after))?;
        if matches!(page, Some(FixedPage::Pending)) {
            return Ok(true);
        }
        self.support_class_search.all_tab = AllTabState::Ready { after };
        if let Some(page) = page {
            if self.select_fixed_page(page)? {
                return Ok(true);
            }
        }
        if matches!(purpose, AllTabPurpose::RefreshTimeout) {
            self.fail_fixed_support_timeout();
            return Ok(true);
        }
        Ok(false)
    }

    fn try_fixed_support(&mut self, purpose: AllTabPurpose) -> AutomationResult<bool> {
        if self.is_cancelled() {
            return Ok(false);
        }
        let after = match self.support_class_search.all_tab {
            AllTabState::Waiting { .. } => return self.resume_all_tab(),
            AllTabState::Ready { after } => Some(after),
            AllTabState::Inactive => None,
        };
        let Some(page) = self.fixed_page(after)? else {
            return Ok(false);
        };
        if matches!(page, FixedPage::Pending) {
            self.support_class_search.all_tab = AllTabState::Waiting {
                after,
                since: self.clock.now(),
                purpose,
            };
            return Ok(true);
        }
        if self.server == Server::Cn && after.is_none() {
            if self.is_cancelled() || !self.tap_at("SupportSelect", SUPPORT_TAB_ALL) {
                return Ok(true);
            }
            self.begin_all_tab_wait(purpose)?;
            self.clock.sleep(SUPPORT_CLASS_TAB_SETTLE);
            return self.resume_all_tab();
        }
        self.select_fixed_page(page)
    }

    fn select_fixed_page(&mut self, page: FixedPage) -> AutomationResult<bool> {
        let point = match page {
            FixedPage::Pending => return Ok(true),
            FixedPage::Short(p) => p,
            FixedPage::Long(mut current) => {
                // A remembered ALL tab can reopen partway down the list.
                // Rewind only across verified overlapping guests, then audit
                // from the top. A stationary thumb ends the probe immediately.
                let mut rewind = !current.at_top;
                while rewind || !current.at_end {
                    let high = Point::new(0.50, 0.49);
                    let low = Point::new(0.50, 0.75);
                    let (from, to) = if rewind { (high, low) } else { (low, high) };
                    let Some(before) = self.sidecar().stream_frame_id() else {
                        return Ok(true);
                    };
                    if self.is_cancelled()
                        || !self.swipe_with_settle_at(
                            "SupportSelect",
                            from,
                            to,
                            scroll_support_list_duration_ms(0.26),
                            SUPPORT_SCROLL_SETTLE_MS,
                        )
                    {
                        return Ok(true);
                    }
                    self.support_scroll_count += 1;
                    self.clock
                        .sleep(support_scroll_redraw_wait(self.touch.timing()));
                    if self.is_cancelled() {
                        return Ok(true);
                    }
                    let Some(FixedPage::Long(next)) = self.fixed_page(Some(before))? else {
                        return Ok(false);
                    };
                    let continuous = if rewind {
                        next.overlaps(&current)
                    } else {
                        current.overlaps(&next)
                    };
                    if !continuous {
                        return Ok(false);
                    }
                    rewind &= !next.at_top;
                    current = next;
                }
                current.tap
            }
        };
        if !self.should_defer_support_ocr_release() {
            self.release_support_ocr()?;
        }
        if self.is_cancelled() {
            return Ok(true);
        }
        self.emit("SupportSelect", "已逐行核实固定剧情助战，选择 NPC");
        if support_phase!("support.select", self.tap_at("SupportSelect", point)) {
            self.support_selected = true;
            self.support_selected_at = Some(self.clock.now());
            self.clock.sleep(ACTION_DELAY);
        }
        Ok(true)
    }

    pub(crate) fn handle_story_support_refresh_timeout(&mut self) -> AutomationResult<()> {
        if (self.cn_fixed_support_enabled()
            || (self.server != Server::Cn && self.interlude.is_some()))
            && self.try_fixed_support(AllTabPurpose::RefreshTimeout)?
        {
            return Ok(());
        }
        self.fail_fixed_support_timeout();
        Ok(())
    }

    fn fail_fixed_support_timeout(&self) {
        if !self.is_cancelled() {
            self.fail_action(
                "SupportSelect",
                "等待助战刷新",
                "助战无法刷新，未能逐行核实纯固定 NPC 助战，请手动选择后继续".into(),
            );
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
            if self.try_interlude_fixed_support(None)? {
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

fn is_cn_player_support_marker(f: &crate::screen::OcrFragment) -> bool {
    if f.ocr_confidence < 0.75 {
        return false;
    }
    let compact = f.text.replace(' ', "");
    if compact.contains("最后登录")
        || compact.contains("好友")
        || compact.contains("助战编队确认")
        || compact.contains("关注")
        || compact.contains("跟随")
        || compact.contains("フレンド")
        || compact.contains("フォロー")
        || compact.contains("最終ログイン")
    {
        return true;
    }
    f.region.x >= 0.68 && relative_login_time(&compact)
}

fn relative_login_time(compact: &str) -> bool {
    compact.contains("分钟前")
        || compact.contains("小时前")
        || compact.contains("天前")
        || compact.contains("日前")
        || compact.contains("秒前")
        || compact.contains("个月前")
        || compact.contains("年前")
}

fn is_cn_npc_support_marker(f: &crate::screen::OcrFragment) -> bool {
    if !(0.88..=1.).contains(&f.ocr_confidence) {
        return false;
    }
    let compact = crate::commands::automation::cn_nav::canonical_alnum(&f.text);
    let upper = compact.to_ascii_uppercase();
    upper == "NPC"
        || compact.contains("剧情助战")
        || compact.contains("故事助战")
        || compact.contains("限定助战")
        || compact.contains("固定助战")
        || compact.contains("客将从者")
        || compact.contains("ゲストサーヴァント")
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
    if fragments
        .iter()
        .any(|f| in_row(f) && is_cn_player_support_marker(f))
    {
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
    // Legacy non-CN interludes: a mixed list needs an explicit label. A plain NPC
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
                    && (!mixed
                        || label.text.contains("助战")
                        || label.text.contains("サポート")
                        || label.text.contains("客将从者")
                        || label.text.contains("ゲスト"))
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
pub(crate) fn has_cn_story_npc_support_evidence(fragments: &[crate::screen::OcrFragment]) -> bool {
    if !fragments.iter().any(is_cn_npc_support_marker) {
        return false;
    }
    // Veto split or faint player labels too. Only positive badges need
    // high confidence. Relative login times still require the right column.
    let text = fragments
        .iter()
        .map(|f| crate::commands::automation::cn_nav::canonical_alnum(&f.text))
        .collect::<String>();
    let right = fragments
        .iter()
        .filter(|f| f.region.x >= 0.68 && f.ocr_confidence >= 0.75)
        .map(|f| crate::commands::automation::cn_nav::canonical_alnum(&f.text))
        .collect::<String>();
    !["最后登录", "好友", "关注", "跟随", "助战编队确认"]
        .iter()
        .any(|word| text.contains(word))
        && !relative_login_time(&right)
        && !fragments.iter().any(is_cn_player_support_marker)
}

enum FixedPage {
    Pending,
    Short(Point),
    Long(GuestPage),
}

struct GuestPage {
    thumb: f64,
    at_top: bool,
    at_end: bool,
    names: Vec<(String, f64)>,
    tap: Point,
}

impl GuestPage {
    fn overlaps(&self, next: &Self) -> bool {
        next.thumb > self.thumb
            && self.names.iter().any(|(name, y)| {
                next.names
                    .iter()
                    .any(|(other, next_y)| name == other && (0.0..=0.30).contains(&(y - next_y)))
            })
    }
}

fn panel_cue(f: &crate::screen::OcrFragment) -> Option<f64> {
    let cx = f.region.x + f.region.w / 2.;
    let cy = f.region.y + f.region.h / 2.;
    if !(0.85..=1.).contains(&f.ocr_confidence)
        || is_cn_npc_support_marker(f)
        || !(0.17..=0.62).contains(&cx)
        || !(0.18..=0.94).contains(&cy)
    {
        return None;
    }
    let text = crate::commands::automation::cn_nav::canonical_alnum(&f.text);
    (text.contains("从者") || text.contains("宝具")).then_some(cy)
}

// More than one viewport requires stronger evidence than the short-list
// fallback: explicit guest titles at card pitch and named, overlapping rows.
fn guest_page(
    labels: &[crate::screen::OcrFragment],
    thumb: f64,
    at_top: bool,
    at_end: bool,
) -> Option<GuestPage> {
    use crate::commands::automation::cn_nav::canonical_alnum;
    if !has_cn_story_npc_support_evidence(labels) || (at_top && at_end) {
        return None;
    }
    let mut badges: Vec<_> = labels
        .iter()
        .filter(|f| is_cn_npc_support_marker(f) && canonical_alnum(&f.text) == "客将从者")
        .map(|f| f.region.y + f.region.h / 2.)
        .filter(|y| (0.235..=0.94).contains(y))
        .collect();
    badges.sort_by(f64::total_cmp);
    let first = *badges.first()?;
    let last = *badges.last()?;
    if first > (if at_top { 0.37 } else { 0.53 })
        || (at_end && last < 0.69)
        || badges
            .windows(2)
            .any(|w| !(0.245..=0.31).contains(&(w[1] - w[0])))
    {
        return None;
    }
    let cues: Vec<_> = labels.iter().filter_map(panel_cue).collect();
    for cy in &cues {
        // The preceding row may lose its header above the clip on later pages.
        if !at_top && *cy < first - 0.09 && *cy < 0.40 {
            continue;
        }
        if !badges.iter().any(|y| (0.015..=0.17).contains(&(cy - y))) {
            return None;
        }
    }
    let mut names = Vec::new();
    for y in badges {
        if !at_end && y > 0.80 {
            continue;
        }
        if !cues.iter().any(|cy| (0.015..=0.17).contains(&(cy - y))) {
            return None;
        }
        let name = labels.iter().find_map(|f| {
            let text = canonical_alnum(&f.text);
            let name = text.trim_start_matches("从者");
            ((0.90..=1.).contains(&f.ocr_confidence)
                && (0.27..0.55).contains(&f.region.x)
                && (0.055..=0.118).contains(&(f.region.y + f.region.h / 2. - y))
                && !name.is_empty()
                && name != "宝具")
                .then(|| name.to_owned())
        })?;
        names.push((name, y));
    }
    let y = names.first()?.1;
    Some(GuestPage {
        thumb,
        at_top,
        at_end,
        names,
        tap: Point::new(0.45, y + 0.05),
    })
}

/// Every visible row needs its own unambiguous badge. A shared badge in
/// overlapping card bands cannot authorize either row.
fn cn_fixed_row(
    scrollbar: bool,
    has_confirm_anchors: bool,
    rows: &[SupportRowMatch],
    labels: &[crate::screen::OcrFragment],
) -> Option<Point> {
    if scrollbar || !has_cn_story_npc_support_evidence(labels) {
        return None;
    }
    if rows.is_empty() {
        // A detected confirmation button with no readable row is inconclusive.
        if has_confirm_anchors {
            return None;
        }
        // Pure story cards can show friend points but lack the confirmation
        // buttons used as row anchors. Check each visible name/NP panel instead.
        let cues: Vec<_> = labels.iter().filter_map(panel_cue).collect();
        if cues.is_empty() {
            return None;
        }
        let badges: Vec<_> = labels
            .iter()
            .filter(|f| is_cn_npc_support_marker(f))
            .map(|f| f.region.y + f.region.h / 2.0)
            .filter(|y| (0.16..=0.90).contains(y))
            .collect();
        let mut top = f64::INFINITY;
        for cy in cues {
            // Measured guest title -> NP = 0.1425/0.1419, with ~0.279
            // between cards. The band remains narrower than the pitch.
            let mut matches = badges
                .iter()
                .copied()
                .filter(|y| (cy - 0.17..=cy + 0.08).contains(y));
            let matched = matches.next()?;
            if matches.next().is_some() {
                return None;
            }
            top = top.min(matched);
        }
        return Some(Point::new(0.45, (top + 0.05).clamp(0.24, 0.84)));
    }
    let mut verified = vec![false; rows.len()];
    for label in labels.iter().filter(|f| is_cn_npc_support_marker(f)) {
        let y = label.region.y + label.region.h / 2.;
        let mut hits = rows.iter().enumerate().filter(|(_, row)| {
            let (top, bottom) = row_card_y_bounds(row);
            (top..=bottom).contains(&y)
        });
        if let Some((index, _)) = hits.next() {
            if hits.next().is_none() {
                verified[index] = true;
            }
        }
    }
    if verified.iter().all(|&ok| ok) {
        rows.first().map(support_row_tap_point)
    } else {
        None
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
        row.row_region = NormRect {
            x: 0.05,
            y,
            w: 0.90,
            h,
        };
        row.tap = Point::new(0.45, y + h / 2.0);
        row
    }

    #[test]
    fn non_cn_interlude_keeps_legacy_explicit_fixed_row_policy() {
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
        for title in ["固定助战", "客将从者", "ゲストサーヴァント"] {
            assert_eq!(
                interlude_fixed_row(&rows, &[friend.clone(), frag_at(title, 0.96, 0.2, 0.57)]),
                Some(support_row_tap_point(&rows[1])),
                "{title}"
            );
        }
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
        assert_eq!(cn_fixed_row(false, true, &supports, &[]), None);
        assert_eq!(
            cn_fixed_row(
                false,
                true,
                &supports,
                &[frag("NPC", 0.96), frag_at("最后登录", 0.97, 0.65, 0.56)]
            ),
            None
        );
        assert_eq!(
            cn_fixed_row(
                false,
                true,
                &[support_row_at(0.64, 0.10)],
                &[frag_at("NPC", 0.96, 0.22, 0.26)]
            ),
            None
        );
    }

    #[test]
    fn relative_login_time_needs_the_right_column_and_sufficient_confidence() {
        for (x, confidence, veto) in [(0.68, 0.75, true), (0.67, 0.98, false), (0.72, 0.74, false)]
        {
            let labels = [frag("NPC", 0.96), frag_at("3 分钟前", confidence, x, 0.35)];
            assert_eq!(has_cn_story_npc_support_evidence(&labels), !veto);
        }
    }

    #[test]
    fn fixed_npc_needs_one_independent_badge_for_every_visible_row() {
        let rows = [support_row_at(0.38, 0.10), support_row_at(0.68, 0.10)];
        let labels = [frag("剧情助战", 0.96), frag_at("ＮＰＣ", 0.96, 0.22, 0.56)];
        assert_eq!(
            cn_fixed_row(false, true, &rows, &labels),
            Some(support_row_tap_point(&rows[0]))
        );
        assert_eq!(cn_fixed_row(true, true, &rows, &labels), None);
        assert_eq!(cn_fixed_row(false, true, &rows, &labels[..1]), None);
        assert_eq!(cn_fixed_row(false, true, &rows, &labels[1..]), None);
        assert_eq!(cn_fixed_row(true, false, &[], &labels), None);
        assert_eq!(
            cn_fixed_row(false, true, &rows[..1], &[frag("NPC", 0.75)]),
            None
        );
        let overlapping = [support_row_at(0.38, 0.10), support_row_at(0.46, 0.10)];
        assert_eq!(
            cn_fixed_row(
                false,
                true,
                &overlapping,
                &[frag_at("NPC", 0.98, 0.2, 0.38)]
            ),
            None
        );
        for marker in [
            "最后登录",
            "好友",
            "关注",
            "非好友",
            "助战编队确认",
            "跟随",
            "1小时前",
        ] {
            let mut mixed = labels.to_vec();
            mixed.push(frag_at("从者", 0.98, 0.30, 0.35));
            mixed.push(frag_at("从者", 0.98, 0.30, 0.62));
            mixed.push(frag_at(marker, 0.98, 0.75, 0.83));
            assert_eq!(cn_fixed_row(false, true, &rows, &mixed), None, "{marker}");
            assert_eq!(cn_fixed_row(false, false, &[], &mixed), None, "{marker}");
        }
    }

    #[test]
    fn pure_cn_npc_with_friend_points_works_with_or_without_confirm_anchors() {
        let rows = [sample_support()];
        let labels = [
            frag("NPC", 0.96),
            frag_at("友情点+200", 0.99, 0.75, 0.31),
            frag_at("从者", 0.99, 0.30, 0.35),
            frag_at("宝具", 0.95, 0.30, 0.41),
        ];
        assert_eq!(
            cn_fixed_row(false, true, &rows, &labels),
            Some(support_row_tap_point(&rows[0]))
        );
        assert_eq!(
            cn_fixed_row(false, false, &[], &labels),
            Some(Point::new(0.45, 0.375))
        );
        assert_eq!(cn_fixed_row(true, false, &[], &labels), None);
        assert_eq!(cn_fixed_row(false, true, &[], &labels), None);
        assert_eq!(cn_fixed_row(false, false, &[], &labels[1..]), None);
    }

    fn guest_labels() -> Vec<OcrFragment> {
        // PP-OCRv6 over kejiang_game_16x9, full-frame normalized boxes.
        serde_json::from_str(include_str!(
            "../../../tests/fixtures/cn_guest_support.json"
        ))
        .unwrap()
    }

    #[test]
    fn guest_np_distance_real_capture_aspect_drift_and_mixed_vetoes() {
        let mut labels = guest_labels();
        let center = |i: usize| labels[i].region.y + labels[i].region.h / 2.;
        assert!((center(4) - center(1) - 0.1425).abs() < 0.0001);
        assert!((center(10) - center(7) - 0.1419).abs() < 0.0001);
        let point = cn_fixed_row(false, false, &[], &labels).unwrap();
        assert!((point.y - 0.3703).abs() < 0.0001);
        for label in &mut labels {
            if label.text == "宝具" {
                label.region.y += 0.017;
                label.region.x -= 0.039;
            }
        }
        assert_eq!(cn_fixed_row(false, false, &[], &labels), Some(point));
        for extra in [
            frag_at("好友", 0.54, 0.8, 0.7),
            frag_at("1小时前", 0.94, 0.71, 0.57),
            frag_at("从者", 0.96, 0.54, 0.82),
            frag_at("宝具", 0.96, 0.15, 0.48),
            frag_at("客将从者", 0.96, 0.28, 0.36),
        ] {
            labels.push(extra);
            assert!(cn_fixed_row(false, false, &[], &labels).is_none());
            labels.pop();
        }
        labels.remove(7);
        assert!(cn_fixed_row(false, false, &[], &labels).is_none());
    }

    #[test]
    fn scrollable_guests_need_unbroken_named_overlap_and_both_edges() {
        let labels = guest_labels();
        assert!(cn_fixed_row(true, false, &[], &labels).is_none());
        let top = guest_page(&labels, 0.23, true, false).unwrap();
        let mut next = labels.clone();
        for f in &mut next {
            f.region.y += 0.13;
        }
        next[2].text = "Passionlip".into();
        next[8].text = "第三位客将".into();
        let bottom = guest_page(&next, 0.38, false, true).unwrap();
        assert!(top.overlaps(&bottom));
        assert!(!top.overlaps(&top));
        next[2].text = "另一名从者".into();
        assert!(!top.overlaps(&guest_page(&next, 0.38, false, true).unwrap()));
        next.push(frag_at("最后登录", 0.4, 0.71, 0.58));
        assert!(guest_page(&next, 0.38, false, true).is_none());
        next.pop();
        next.remove(7);
        assert!(guest_page(&next, 0.38, false, true).is_none());
    }

    #[test]
    fn cn_guest_servants_without_confirm_buttons_require_both_guest_titles() {
        // With no CE strip, even a separately recognized 从者 cue can sit at x=0.21.
        let mut labels = vec![
            frag_at("客将从者", 0.99, 0.21, 0.30),
            frag_at("从者 岸波白野", 0.99, 0.21, 0.35),
            frag_at("宝具 观测吧，没有主人的月之馆 等级3", 0.98, 0.21, 0.41),
            frag_at("客将从者", 0.99, 0.21, 0.57),
            frag_at("从者 Passionlip", 0.97, 0.21, 0.62),
            frag_at("宝具 直至死亡拆散两人 等级3", 0.98, 0.21, 0.68),
        ];
        let top = Some(Point::new(0.45, 0.375));
        assert_eq!(cn_fixed_row(false, false, &[], &labels), top);
        labels.push(frag_at("友情点+200", 0.99, 0.75, 0.33));
        assert_eq!(cn_fixed_row(false, false, &[], &labels), top);
        for marker in ["助战编队确认", "最后登录"] {
            labels.push(frag_at(marker, 0.98, 0.75, 0.58));
            assert_eq!(cn_fixed_row(false, false, &[], &labels), None, "{marker}");
            labels.pop();
        }
        labels.remove(3);
        assert_eq!(cn_fixed_row(false, false, &[], &labels), None);
        let mut cue = frag_at("从者", 0.96, 0.19, 0.62);
        cue.region.w = 0.04;
        labels.truncate(3);
        labels.push(cue);
        assert_eq!(cn_fixed_row(false, false, &[], &labels), None);
    }

    #[test]
    fn anchorless_cn_list_needs_a_badge_in_each_visible_card_band() {
        for cue in ["从者", "宝具"] {
            let mut labels = vec![
                frag("NPC", 0.98),
                frag_at("从者", 0.94, 0.32, 0.36),
                frag_at(cue, 0.85, 0.32, 0.64),
            ];
            assert_eq!(cn_fixed_row(false, false, &[], &labels), None, "{cue}");
            labels.insert(0, frag_at("故事助战", 0.95, 0.2, 0.55));
            assert_eq!(
                cn_fixed_row(false, false, &[], &labels),
                Some(Point::new(0.45, 0.375))
            );
        }
    }

    #[test]
    fn anchorless_cn_list_never_taps_an_isolated_or_misaligned_badge() {
        for badge in ["NPC", "客将从者"] {
            let mut labels = vec![frag(badge, 0.98)];
            assert_eq!(cn_fixed_row(false, false, &[], &labels), None, "{badge}");
            labels.push(frag_at("从者", 0.84, 0.30, 0.35));
            assert_eq!(cn_fixed_row(false, false, &[], &labels), None);
            labels.push(frag_at("宝具", 0.98, 0.30, 0.65));
            assert_eq!(cn_fixed_row(false, false, &[], &labels), None);
            // Only the lower badge now has a matching card panel.
            labels.push(frag_at(badge, 0.98, 0.20, 0.55));
            assert_eq!(
                cn_fixed_row(false, false, &[], &labels),
                Some(Point::new(0.45, 0.55 + 0.025 + 0.05))
            );
        }
    }

    #[test]
    fn anchorless_cn_badges_must_be_in_the_list_and_taps_stay_inside_cards() {
        for (y, confidence) in [(0.12, 0.99), (0.89, 0.99), (0.3, 0.87)] {
            let labels = [
                frag_at("NPC", confidence, 0.2, y),
                frag_at("从者", 0.98, 0.3, y.clamp(0.18, 0.85)),
            ];
            assert_eq!(cn_fixed_row(false, false, &[], &labels), None);
        }
        for (y, tap_y) in [(0.15, 0.24), (0.85, 0.84)] {
            let labels = [
                frag_at("NPC", 0.88, 0.2, y),
                frag_at("从者", 0.98, 0.3, y + 0.03),
            ];
            assert_eq!(
                cn_fixed_row(false, false, &[], &labels),
                Some(Point::new(0.45, tap_y))
            );
        }
    }

    #[test]
    fn initial_pure_list_precedes_class_filter_but_mixed_rows_leave_the_pin_in_control() {
        let rows = [sample_support()];
        let npc = frag("固定助战", 0.98);
        let enabled = cn_fixed_support_search(Server::Cn, true, false, false);
        let mut stage = SupportClassSearchProgress::default();
        assert!(probe_on_arrival(enabled, stage.tab_done, 0));
        assert_eq!(
            cn_fixed_row(false, true, &rows, &[npc.clone()]),
            Some(support_row_tap_point(&rows[0]))
        );
        for mut labels in [
            vec![npc.clone(), frag("好友", 0.98)],
            vec![npc.clone(), frag("非 好　友", 0.50)],
            vec![npc.clone(), frag("最后", 0.96), frag("登录", 0.96)],
            vec![
                npc.clone(),
                frag_at("3小时", 0.96, 0.72, 0.50),
                frag_at("前", 0.95, 0.8, 0.50),
            ],
            vec![npc.clone(), frag("助战编队确认", 0.62)],
            vec![npc.clone(), frag("助战编队", 0.92), frag("确认", 0.96)],
        ] {
            labels.push(frag_at("从者", 0.98, 0.30, 0.35));
            assert_eq!(cn_fixed_row(false, true, &rows, &labels), None);
            assert_eq!(cn_fixed_row(false, false, &[], &labels), None);
        }
        let mode = SupportClassFilterMode::CorrespondingClass;
        assert!(matches!(
            stage.filter_action(Server::Cn, Some("berserker"), mode, false, false),
            Some(SupportClassFilterAction::Tap(tab)) if tab == SUPPORT_TAB_BERSERKER
        ));
        stage.tab_done = true;
        assert!(!probe_on_arrival(enabled, stage.tab_done, 0));
        assert!(!probe_after_miss(stage, Some(("berserker", mode)), 0));
        assert!(!probe_on_arrival(enabled, false, 1));
    }

    #[test]
    fn all_stage_checks_fixed_rows_after_pin_miss_then_refreshes_on_player_evidence() {
        use SupportClassFilterMode::*;
        for (story, interlude) in [(true, false), (false, true)] {
            let enabled = cn_fixed_support_search(Server::Cn, story, interlude, false);
            for mode in [Some(CorrespondingClass), Some(Both), None] {
                let mut stage = SupportClassSearchProgress::default();
                stage.tab_done = true;
                assert!(advance_after_support_miss(&mut stage, mode, enabled, true));
                stage.tab_done = true;
                let filter = mode.map(|m| ("berserker", m));
                assert!(!probe_on_arrival(enabled, stage.tab_done, 0));
                assert!(probe_after_miss(stage, filter, 0));
                let rows = [sample_support()];
                assert_eq!(
                    cn_fixed_row(false, true, &rows, &[frag("NPC", 0.98)]),
                    Some(rows[0].tap)
                );
                assert_eq!(
                    cn_fixed_row(false, true, &rows, &[frag("非好友", 0.98)]),
                    None
                );
                assert!(!probe_after_miss(stage, filter, 1));
                assert!(!advance_after_support_miss(&mut stage, mode, enabled, true));
            }
        }
        let mut stage = SupportClassSearchProgress::default();
        assert!(!advance_after_support_miss(
            &mut stage,
            Some(AllClasses),
            true,
            true
        ));
        assert!(!advance_after_support_miss(
            &mut stage,
            Some(CorrespondingClass),
            true,
            false
        ));
        assert!(advance_after_support_miss(
            &mut stage,
            Some(Both),
            false,
            false
        ));
    }
}
