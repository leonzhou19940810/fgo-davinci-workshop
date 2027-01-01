//! Device-facing support selection orchestration.
//!
//! Matching, filtering, and region policies remain in the parent module; this
//! module owns Sidecar probes, list navigation, taps, and refresh lifecycle.

use super::*;
use crate::screen::look::{watch, Look, Patience};

impl Runner {
    fn mixed_grand_list(&self) -> bool {
        mixed_grand_support(
            &self.config,
            self.bond_route
                .as_ref()
                .is_some_and(|route| route.is_raid()),
        )
    }

    pub(crate) fn handle_support_select(&mut self) -> AutomationResult<()> {
        if self.support_selected {
            if support_selection_transition_pending(self.support_selected_at, self.clock.now()) {
                self.emit_debug("SupportSelect", "已选择助战，等待进入队伍确认页…");
                return Ok(());
            }
            self.emit_warn("SupportSelect", "点击助战后页面未切换，重新尝试选择");
            self.support_selected = false;
            self.support_selected_at = None;
        }
        if self.try_initial_fixed_support()? {
            return Ok(());
        }
        // Mixed Grand lists need the row badge check even without a CE.
        // The legacy first-row tap cannot distinguish ordinary supports.
        let Some(servant_id) = self.config.support_servant_id else {
            if self.support_ce_filter_enabled() || self.mixed_grand_list() {
                self.handle_support_ce_only_select()?;
            } else {
                self.legacy_pick_first_support()?;
            }
            return Ok(());
        };

        // Lazy-load (name, np_names, class_name) once per run. The shared
        // static cache in `lib.rs` makes this cheap, but caching on the
        // runner avoids even hashing it at every poll.
        if self.support_meta.is_none() {
            match load_servant_metadata_for_variant(
                self.app(),
                servant_id,
                self.server,
                self.config.support_servant_variant_key.as_deref(),
            ) {
                Ok(meta) => self.support_meta = Some(meta),
                Err(e) => {
                    self.fail_action(
                        "SupportSelect",
                        "加载助战元数据",
                        format!("servant {servant_id}: {e}"),
                    );
                    return Ok(());
                }
            }
        }
        let meta = self.support_meta.clone().unwrap();

        // Apply the current search stage before OCR. Both mode scans the
        // corresponding class first, then the leftmost ALL slot before refresh.
        if self.apply_support_class_filter(&meta.class_name, self.config.support_class_filter_mode)?
        {
            return Ok(());
        }

        // OCR the current (class-filtered) screen and look for a row
        // whose name + NP both fuzzy-match the pinned servant.
        let include_support_details =
            support_level_filtering_enabled(self.server) && self.has_support_level_requirements();
        let support_full_list_ocr_fallback = self.config.support_full_list_ocr_fallback;
        let response = support_phase!(
            "support.find_supports",
            self.sidecar().find_supports(
                None,
                &meta.name,
                &meta.names,
                &meta.excluded_names,
                &meta.np_names,
                meta.require_np_match,
                include_support_details,
                support_full_list_ocr_fallback,
                false,
            )
        );
        let result = match self.recoverable_probe(response)? {
            Ok(r) => r,
            Err(e) => {
                self.release_support_ocr()?;
                self.fail_action("SupportSelect", "OCR 助战识别", e.to_string());
                return Ok(());
            }
        };

        // `supports` is already sorted top-down by the sidecar. Default
        // pick = first match, but optional CE / level filters can reject
        // rows before we tap.
        let grand_page = SupportGrandPageProbe::from_diagnostics(&result.diagnostics)
            .with_mixed_sort(self.mixed_grand_list());
        let ce_filter_enabled = self.support_ce_filter_enabled();
        let mut waiting_for_skill_panel = false;
        let mut ce_filter_reasons: Vec<String> = Vec::new();
        let mut ce_filter_debug_summaries: Vec<String> = Vec::new();
        // Distinct mismatch reasons across the visible candidates, in
        // first-seen order. Same servant from multiple friends often
        // means the same gap (e.g. "持有技能 2 ≥ 10（实际 8）"); dedup
        // keeps the log readable.
        let mut level_filter_reasons: Vec<String> = Vec::new();
        let mut skill_wait_diagnostic: Option<String> = None;
        let mut chosen_index: Option<usize> = None;
        let mut had_eligible_candidate = false;
        for (index, row) in result.supports.iter().enumerate() {
            if !grand_page.allows_candidate(self.config.support_grand_mode, row) {
                continue;
            }
            had_eligible_candidate = true;
            if let Some(mismatch) = self.support_row_ce_mismatch(row)? {
                if !ce_filter_reasons.contains(&mismatch.reason) {
                    ce_filter_reasons.push(mismatch.reason);
                }
                if let Some(summary) = mismatch.debug_summary {
                    if !ce_filter_debug_summaries.contains(&summary) {
                        ce_filter_debug_summaries.push(summary);
                    }
                }
                continue;
            }
            let previous_candidate_key = self.support_level_progress.candidate_key.clone();
            let current_candidate_key = support_level_candidate_key(row);
            match support_row_matches_level_requirements_with_progress(
                self.server,
                &self.config,
                row,
                &mut self.support_level_progress,
            ) {
                SupportLevelFilter::Pass => {
                    chosen_index = Some(index);
                    break;
                }
                SupportLevelFilter::WaitingForPanel => {
                    let diagnostic = support_level_wait_diagnostic(
                        row,
                        previous_candidate_key.as_deref(),
                        &current_candidate_key,
                    );
                    if self.support_level_progress.panel_toggle_taps
                        < SUPPORT_SKILL_PANEL_MAX_TOGGLE_TAPS
                    {
                        waiting_for_skill_panel = true;
                        skill_wait_diagnostic = Some(diagnostic);
                        break;
                    }
                    self.emit(
                        "SupportSelect",
                        &format!(
                            "切换面板已达上限，跳过当前助战，继续检查同屏候选…；识别 {diagnostic}"
                        ),
                    );
                    self.support_level_progress = SupportLevelPanelProgress::default();
                }
                SupportLevelFilter::Fail(reason) => {
                    if !level_filter_reasons.contains(&reason) {
                        level_filter_reasons.push(reason);
                    }
                }
            }
        }
        let chosen = chosen_index.and_then(|index| result.supports.get(index));

        if let Some(row) = chosen {
            if !self.should_defer_support_ocr_release() {
                self.release_support_ocr()?;
            }
            self.emit("SupportSelect", &support_found_summary(&meta.name, row));
            self.emit_debug(
                "SupportSelect",
                &support_found_debug_detail(&meta.name, row),
            );
            if !support_phase!(
                "support.select",
                self.tap_at("SupportSelect", support_row_tap_point(row))
            ) {
                return Ok(());
            }
            self.support_selected = true;
            self.support_selected_at = Some(self.clock.now());
            self.clock.sleep(ACTION_DELAY);
            return Ok(());
        }

        // OCR found rows but the pinned CE didn't match any of them —
        // emit a distinct message before falling through to the
        // scroll/refresh branch so the user knows it's a CE filter miss
        // (vs a name miss).
        if ce_filter_enabled && had_eligible_candidate {
            let reason = if ce_filter_reasons.is_empty() {
                "礼装不匹配".to_string()
            } else {
                ce_filter_reasons.join("；")
            };
            self.emit("SupportSelect", &format!("找到从者但{reason}，继续查找…"));
            for summary in ce_filter_debug_summaries {
                self.emit_debug("SupportSelect", &summary);
            }
        }
        if waiting_for_skill_panel {
            // The candidate's name + NP match but we still need the
            // *other* skill panel to confirm its level requirements.
            // We can't rely on the game auto-flipping panels (the user
            // may have the toggle locked on 固定持有 or 固定追加), so
            // actively tap "技能显示切换" until both panels have been
            // observed. The per-row cap is enforced inside the scan loop
            // so an exhausted top candidate can fall through to another
            // visible candidate before we scroll/refresh.
            self.support_level_progress.panel_toggle_taps += 1;
            self.emit(
                "SupportSelect",
                &format!(
                    "找到从者，主动点击技能显示切换 ({}/{}){}",
                    self.support_level_progress.panel_toggle_taps,
                    SUPPORT_SKILL_PANEL_MAX_TOGGLE_TAPS,
                    skill_wait_diagnostic
                        .as_deref()
                        .map(|diag| format!("；识别 {diag}"))
                        .unwrap_or_default(),
                ),
            );
            if !self.tap_at("SupportSelect", SUPPORT_SKILL_PANEL_TOGGLE_BUTTON) {
                return Ok(());
            }
            support_phase!(
                "support.skill_panel_wait",
                self.clock.sleep(SUPPORT_SKILL_PANEL_TOGGLE_SETTLE)
            );
            return Ok(());
        }
        if !level_filter_reasons.is_empty() {
            self.emit(
                "SupportSelect",
                &format!(
                    "找到从者但等级不匹配（{}），继续查找…",
                    level_filter_reasons.join("；"),
                ),
            );
        }

        // Evaluate all eligible candidates before testing the list boundary.
        if self.try_interlude_fixed_support(Some((
            &meta.class_name,
            self.config.support_class_filter_mode,
        )))? {
            return Ok(());
        }
        let grand_section_exhausted =
            self.config.support_grand_mode && self.support_grand_page_exhausted(&grand_page);
        // Grand exhaustion must not skip the scrollbar diagnostic probe.
        Ok(
            if !support_list_exhausted(grand_section_exhausted, || {
                self.support_scroll_bar_at_end()
            })? {
                self.emit(
                    "SupportSelect",
                    &support_not_found_scroll_message(
                        &meta.name,
                        self.config.support_grand_mode,
                        self.support_scroll_count + 1,
                    ),
                );
                if !self.scroll_support_list(&result.diagnostics.confirm_button_anchors) {
                    return Ok(());
                }
                self.support_scroll_count += 1;
                self.support_level_progress = SupportLevelPanelProgress::default();
                support_phase!(
                    "support.scroll_redraw_wait",
                    self.clock.sleep(support_scroll_redraw_wait(self.touch.timing()))
                );
            } else if self.advance_exhausted_support_search(
                Some(self.config.support_class_filter_mode),
                result.supports.is_empty(),
            )? {
                self.emit(
                    "SupportSelect",
                    "对应职阶未找到匹配助战，切换全职阶继续查找…",
                );
            } else if self.support_refresh_count < SUPPORT_MAX_REFRESHES {
                #[cfg(dev)]
                let _span =
                    tracing::info_span!(target: "mash::support", "support.refresh").entered();
                let reason = if grand_section_exhausted {
                    "当前页已出现普通助战，冠位区域已扫完"
                } else {
                    "已到底部"
                };
                self.emit(
                    "SupportSelect",
                    &format!(
                        "{reason}，刷新助战列表 ({}/{})",
                        self.support_refresh_count + 1,
                        SUPPORT_MAX_REFRESHES,
                    ),
                );
                if !self.wait_for_support_refresh_available()? {
                    if (self.config.story_clear || self.interlude.is_some()) && !self.is_cancelled()
                    {
                        self.handle_story_support_refresh_timeout()?;
                    }
                    return Ok(());
                }
                if !self.tap_at("SupportSelect", SUPPORT_REFRESH_BUTTON) {
                    return Ok(());
                }
                self.support_scroll_count = 0;
                self.support_refresh_count += 1;
                self.support_scroll_end_progress = SupportScrollEndProgress::default();
                self.support_level_progress = SupportLevelPanelProgress::default();
                // Refresh occasionally snaps the class filter back to "all";
                // re-tap the class tab on the next poll to be safe.
                self.support_class_search = SupportClassSearchProgress::default();
                if !self.confirm_support_refresh_dialog_if_needed()? {
                    return Ok(());
                }
            } else {
                self.release_support_ocr()?;
                self.fail_action(
                    "SupportSelect",
                    "查找助战",
                    format!("刷新 {} 次仍未找到 {}", SUPPORT_MAX_REFRESHES, meta.name),
                );
            },
        )
    }

    fn tap_support_class_tab(&mut self, tab: Point) -> AutomationResult<()> {
        if !self.tap_at("SupportSelect", tab) {
            return Ok(());
        }
        self.support_class_search.wanted_tab = Some(tab);
        if tab == SUPPORT_TAB_ALL && self.cn_fixed_support_enabled() {
            self.begin_all_tab_wait(AllTabPurpose::MatchPin)?;
        } else {
            self.support_class_search.all_tab = AllTabState::Inactive;
        }
        self.support_class_search.tab_done = true;
        support_phase!(
            "support.class_filter_wait",
            self.clock.sleep(SUPPORT_CLASS_TAB_SETTLE)
        );
        Ok(())
    }

    /// The same tab again, and not what the search would choose by now: ALL is tapped for
    /// one pass only.
    fn retap_lost_support_tab(&mut self) -> AutomationResult<bool> {
        match self.lost_support_tab()? {
            Some(tab) => self.tap_support_class_tab(tab).map(|()| true),
            None => Ok(false),
        }
    }

    /// The tab to tap again, if the page stands on another class than the one tapped.
    /// Asked before every look at the list, because searching the wrong class finds
    /// nobody, however long. A page that cannot be read does not count.
    fn lost_support_tab(&mut self) -> AutomationResult<Option<Point>> {
        let Some(tab) = self.support_class_search.wanted_tab else {
            return Ok(None);
        };
        let Some(wanted) = support_tab_name(tab) else {
            return Ok(None);
        };
        // Tapping the same tab again does no harm, so a picture that stands still may
        // cost a tap, never a wrong choice.
        const SHOWN: Patience = Patience {
            time: Duration::from_millis(700),
            looks: 3,
            pause: SUPPORT_CLASS_TAB_SETTLE,
        };
        let clock = self.clock.clone();
        let mut lost = None;
        let seen = watch(clock.as_ref(), SHOWN, |_| {
            Ok(match self.sidecar().read_support_class_tab().recoverable() {
                Ok(Ok(Some(tab))) if tab != wanted => Look::NotYet(tab),
                Ok(_) => Look::Seen(()),
                Err(error) => {
                    lost = Some(error);
                    Look::Seen(())
                }
            })
        });
        if let Some(error) = lost {
            return Err(error);
        }
        let Err(shown) = seen else {
            self.support_class_search.lost_taps = 0;
            return Ok(None);
        };
        self.support_class_search.lost_taps += 1;
        let tries = self.support_class_search.lost_taps;
        let (wanted, shown) = (support_class_tab_label(wanted), support_class_tab_label(&shown));
        if tries > SUPPORT_TAB_RETRIES {
            self.support_class_search.wanted_tab = None;
            self.emit_warn(
                "SupportSelect",
                &format!("点了多次「{wanted}」，游戏仍停在「{shown}」，先在当前列表里找；请核对助战页"),
            );
            return Ok(None);
        }
        self.support_scroll_count = 0;
        self.support_scroll_end_progress = SupportScrollEndProgress::default();
        self.support_level_progress = SupportLevelPanelProgress::default();
        self.emit_warn(
            "SupportSelect",
            &format!("游戏停在「{shown}」，重新点「{wanted}」（第 {tries} 次）"),
        );
        Ok(Some(tab))
    }

    pub(super) fn apply_support_class_filter(
        &mut self,
        class_name: &str,
        mode: crate::SupportClassFilterMode,
    ) -> AutomationResult<bool> {
        if self.support_class_search.tab_done {
            return self.retap_lost_support_tab();
        }
        match self.support_class_search.filter_action(
            self.server,
            Some(class_name),
            mode,
            self.config.enable_extra_class_filter,
            self.support_extra_class_filter_configured,
        ) {
            Some(SupportClassFilterAction::Tap(tab)) => {
                #[cfg(dev)]
                let _span =
                    tracing::info_span!(target: "mash::support", "support.class_filter").entered();
                self.emit(
                    "SupportSelect",
                    &format!(
                        "切换职阶筛选 -> {}",
                        if tab.x == SUPPORT_TAB_ALL.x {
                            "全职阶"
                        } else {
                            support_class_tab_label(class_name)
                        },
                    ),
                );
                let wait_all = tab == SUPPORT_TAB_ALL && self.cn_fixed_support_enabled();
                if wait_all
                    && matches!(self.support_class_search.all_tab, AllTabState::Ready { .. })
                {
                    self.support_class_search.tab_done = true;
                    return Ok(false);
                }
                self.tap_support_class_tab(tab)?;
                Ok(true)
            }
            Some(SupportClassFilterAction::CnExtra(extra)) => {
                #[cfg(dev)]
                let _span =
                    tracing::info_span!(target: "mash::support", "support.class_filter_extra")
                        .entered();
                self.emit(
                    "SupportSelect",
                    &format!("设置 EXTRA 具体职阶筛选 -> {}", extra.label),
                );
                if !self.configure_cn_extra_class_filter(extra)? {
                    return Ok(true);
                }
                self.support_extra_class_filter_configured = true;
                self.support_class_search.wanted_tab = Some(SUPPORT_TAB_EXTRA);
                self.support_class_search.all_tab = AllTabState::Inactive;
                self.support_class_search.tab_done = true;
                support_phase!(
                    "support.class_filter_wait",
                    self.clock.sleep(SUPPORT_EXTRA_FILTER_RESULT_SETTLE)
                );
                Ok(true)
            }
            None => {
                // Unknown class → mark done so we don't loop, and let
                // the OCR pass run against whatever tab is active.
                eprintln!(
                    "[runner] no class-tab mapping for className='{class_name}', skipping filter",
                );
                self.support_class_search.tab_done = true;
                Ok(false)
            }
        }
    }

    /// Select a support by its equipped Craft Essence when no servant is
    /// pinned. The sidecar returns the visible row anchors without applying
    /// name matching, then the ordinary/grand CE verifier chooses a row.
    pub(crate) fn handle_support_ce_only_select(&mut self) -> AutomationResult<()> {
        let missing_template = if self.config.support_grand_mode {
            let expected = (0..3).find(|&index| {
                !grand_support_ce_ids(&self.config, index).is_empty()
                    && self.resolve_support_grand_ce_templates()[index].is_empty()
            });
            expected.map(|index| format!("冠位礼装 {} 模板不可用", index + 1))
        } else if !ordinary_support_ce_ids(&self.config).is_empty()
            && self.resolve_support_ce_templates().is_empty()
        {
            Some("已配置礼装的识别模板不可用".to_string())
        } else {
            None
        };
        if let Some(reason) = missing_template {
            if self.try_interlude_fixed_support(None)? {
                return Ok(());
            }
            self.fail_action("SupportSelect", "按礼装查找助战", reason);
            return Ok(());
        }

        let class_filter = unrestricted_support_class_filter(&self.config);
        if let Some((ref class_name, filter_mode)) = class_filter {
            if self.apply_support_class_filter(class_name, filter_mode)? {
                return Ok(());
            }
        } else if self.retap_lost_support_tab()? {
            // Without a class of its own this search still taps ALL for its last pass.
            return Ok(());
        } else if self.cn_fixed_support_enabled() {
            self.support_class_search.tab_done = true;
        }

        let support_full_list_ocr_fallback = self.config.support_full_list_ocr_fallback;
        let response = support_phase!(
            "support.find_supports",
            self.sidecar().find_supports(
                None,
                "",
                &[],
                &[],
                &[],
                false,
                false,
                support_full_list_ocr_fallback,
                true,
            )
        );
        let result = match self.recoverable_probe(response)? {
            Ok(result) => result,
            Err(error) => {
                self.release_support_ocr()?;
                self.fail_action("SupportSelect", "OCR 助战识别", error.to_string());
                return Ok(());
            }
        };

        let grand_page = SupportGrandPageProbe::from_diagnostics(&result.diagnostics)
            .with_mixed_sort(self.mixed_grand_list());
        let mut mismatch_reasons = Vec::new();
        let mut mismatch_debug_summaries = Vec::new();
        for (index, row) in result.supports.iter().enumerate() {
            if !grand_page.allows_candidate(self.config.support_grand_mode, row) {
                continue;
            }
            if let Some(mismatch) = self.support_row_ce_mismatch(row)? {
                if !mismatch_reasons.contains(&mismatch.reason) {
                    mismatch_reasons.push(mismatch.reason);
                }
                if let Some(summary) = mismatch.debug_summary {
                    if !mismatch_debug_summaries.contains(&summary) {
                        mismatch_debug_summaries.push(summary);
                    }
                }
                continue;
            }

            if !self.should_defer_support_ocr_release() {
                self.release_support_ocr()?;
            }
            let label = if row.name_text.is_empty() {
                format!("第 {} 行", index + 1)
            } else {
                row.name_text.clone()
            };
            let mlb_required = if self.config.support_grand_mode {
                (0..3).any(|slot| {
                    !grand_support_ce_ids(&self.config, slot).is_empty()
                        && grand_ce_mlb_required(
                            self.config.support_grand_craft_essence_mlb_required,
                            slot,
                        )
                })
            } else {
                self.config.support_craft_essence_mlb_required
            };
            let mlb_summary = if mlb_required {
                "满破检查通过"
            } else {
                "未启用满破要求"
            };
            self.emit(
                "SupportSelect",
                &format!("找到符合礼装条件的助战: {label}（{mlb_summary}）"),
            );
            self.emit_debug("SupportSelect", &format!("礼装匹配助战 {label}"));
            if !support_phase!(
                "support.select",
                self.tap_at("SupportSelect", support_row_tap_point(row))
            ) {
                return Ok(());
            }
            self.support_selected = true;
            self.support_selected_at = Some(self.clock.now());
            self.clock.sleep(ACTION_DELAY);
            return Ok(());
        }

        if !mismatch_reasons.is_empty() {
            self.emit(
                "SupportSelect",
                &format!(
                    "当前助战礼装不满足要求（{}），继续查找…",
                    mismatch_reasons.join("；")
                ),
            );
            for summary in mismatch_debug_summaries {
                self.emit_debug("SupportSelect", &summary);
            }
        }

        if self.try_interlude_fixed_support(
            class_filter
                .as_ref()
                .map(|(name, mode)| (name.as_str(), *mode)),
        )? {
            return Ok(());
        }
        let grand_section_exhausted =
            self.config.support_grand_mode && self.support_grand_page_exhausted(&grand_page);
        // Grand exhaustion must not skip the scrollbar diagnostic probe.
        Ok(
            if !support_list_exhausted(grand_section_exhausted, || {
                self.support_scroll_bar_at_end()
            })? {
                self.emit(
                    "SupportSelect",
                    &format!(
                        "当前{}助战没有匹配礼装，继续滚动… ({})",
                        if self.config.support_grand_mode {
                            "冠位"
                        } else {
                            "普通"
                        },
                        self.support_scroll_count + 1
                    ),
                );
                if !self.scroll_support_list(&result.diagnostics.confirm_button_anchors) {
                    return Ok(());
                }
                self.support_scroll_count += 1;
                support_phase!(
                    "support.scroll_redraw_wait",
                    self.clock.sleep(support_scroll_redraw_wait(self.touch.timing()))
                );
            } else if self.advance_exhausted_support_search(
                class_filter.as_ref().map(|(_, mode)| *mode),
                result.supports.is_empty(),
            )? {
                self.emit(
                    "SupportSelect",
                    "对应职阶未找到匹配礼装，切换全职阶继续查找…",
                );
            } else if self.support_refresh_count < SUPPORT_MAX_REFRESHES {
                #[cfg(dev)]
                let _span =
                    tracing::info_span!(target: "mash::support", "support.refresh").entered();
                let reason = if grand_section_exhausted {
                    "当前页已出现普通助战，冠位区域已扫完"
                } else {
                    "已到底部"
                };
                self.emit(
                    "SupportSelect",
                    &format!(
                        "{reason}，刷新助战列表 ({}/{})",
                        self.support_refresh_count + 1,
                        SUPPORT_MAX_REFRESHES
                    ),
                );
                if !self.wait_for_support_refresh_available()? {
                    if (self.config.story_clear || self.interlude.is_some()) && !self.is_cancelled()
                    {
                        self.handle_story_support_refresh_timeout()?;
                    }
                    return Ok(());
                }
                if !self.tap_at("SupportSelect", SUPPORT_REFRESH_BUTTON) {
                    return Ok(());
                }
                self.support_scroll_count = 0;
                self.support_refresh_count += 1;
                self.support_scroll_end_progress = SupportScrollEndProgress::default();
                self.support_class_search = SupportClassSearchProgress::default();
                if !self.confirm_support_refresh_dialog_if_needed()? {
                    return Ok(());
                }
            } else {
                self.release_support_ocr()?;
                self.fail_action(
                    "SupportSelect",
                    "查找助战",
                    format!("刷新 {} 次仍未找到匹配礼装的助战", SUPPORT_MAX_REFRESHES),
                );
            },
        )
    }

    pub(crate) fn release_support_ocr(&mut self) -> AutomationResult<()> {
        // Navigation, support and the next entry share one live stream. Let the
        // worker's own idle and memory limits reap it between short transitions.
        if self.sidecar().stream_size().is_some() {
            return Ok(());
        }
        let release = self.sidecar().release_ocr();
        if let Err(error) = self.recoverable_probe(release)? {
            eprintln!("[mash-cv] release support-search OCR worker failed: {error}");
        }
        Ok(())
    }

    pub(crate) fn has_support_level_requirements(&self) -> bool {
        self.config.support_servant_level_min.is_some()
            || self.config.support_noble_phantasm_level_min.is_some()
            || self.config.support_star_map_score_min.is_some()
            || (self.config.support_grand_mode
                && self.config.support_grand_star_map_score_min.is_some())
            || self
                .config
                .support_skill_level_mins
                .iter()
                .any(Option::is_some)
            || self
                .config
                .support_append_skill_level_mins
                .iter()
                .any(Option::is_some)
    }
}

#[cfg(test)]
mod fixed_support_runtime_tests {
    use super::*;
    use crate::SupportClassFilterMode::CorrespondingClass;
    use serde_json::{json, Value};

    #[derive(Default, Clone)]
    struct TabTaps(Arc<Mutex<Vec<(u32, u32)>>>, Arc<Mutex<usize>>);

    impl TouchBackend for TabTaps {
        fn name(&self) -> &'static str {
            "tab-recorder"
        }
        fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
            self.0.lock().unwrap().push((x, y));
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
            *self.1.lock().unwrap() += 1;
            Ok(())
        }
    }

    fn search(story: bool, interlude: bool, grand: bool) -> (Runner, TabTaps) {
        let project =
            crate::commands::projects::new_project("test".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.story_clear = story;
        config.story_universal_auto = story;
        config.interlude = interlude.then_some(InterludeWorkflowConfig::All);
        config.support_grand_mode = grand;
        config.support_class_filter_mode = CorrespondingClass;
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let mut runner = Runner::cancel_on_detection(config, &run);
        let taps = TabTaps::default();
        runner.touch = click_firewall::ClickFirewall::new(
            Box::new(taps.clone()),
            (1920, 1080),
            Server::Cn,
            &runner.config,
        );
        runner.touch.observe(Screen::SupportSelect);
        (runner, taps)
    }

    fn filtered_search(ce_only: bool) -> (Runner, TabTaps) {
        let (mut r, taps) = search(!ce_only, ce_only, false);
        if ce_only {
            r.config.support_class_filter = Some("berserker".into());
            r.config.support_craft_essence_id = Some(CHALDEA_TEATIME_CE_ID);
            r.support_ce_templates = Some(vec!["ce.png".into()]);
        } else {
            r.config.support_servant_id = Some(386);
            r.support_meta = Some(ServantMetadata {
                id: 386,
                name: "阿尔托莉雅".into(),
                names: vec![],
                excluded_names: vec![],
                np_names: vec![],
                require_np_match: false,
                class_name: "berserker".into(),
            });
        }
        (r, taps)
    }

    fn support_list(npc: bool) -> Value {
        let rect = json!({"x":0.05,"y":0.22,"w":0.90,"h":0.22});
        let mut rows = vec![];
        if npc {
            rows.push(json!({
                "rowRegion":rect,"tap":{"x":0.45,"y":0.33},
                "nameText":"玛修","nameScore":0.98,"nameRegion":rect,
                "npText":"","npScore":0.0,"npRegion":rect,"npMatchedName":"",
                "scoreAnchor":{"x":0.80,"y":0.26,"w":0.10,"h":0.08}
            }));
        }
        json!({"supports":rows,"diagnostics":{
            "listRegion":rect,"nameCandidates":[],"npCandidates":[],"fragmentCount":0
        }})
    }

    fn support_response(req: &Value) -> Value {
        match req["cmd"].as_str().unwrap() {
            "freeze_stream_frame" => {
                json!({"ok":true,"streamAlive":true,"width":1920,"height":1080,"frameId":req["afterFrameId"].as_u64().unwrap_or(0)+1})
            }
            "clear_frozen_frame" | "release_ocr" | "stop_stream" => json!({"ok":true}),
            "detect" => json!({"screen":"SupportSelect","score":1.0}),
            "find_element_by_name" => json!({"found":false}),
            "ocr_region" => json!({"fragments":[]}),
            "find_supports" => support_list(false),
            "read_support_class_tab" => json!({"tab": null}),
            _ => panic!("unexpected request {req}"),
        }
    }

    #[test]
    fn empty_class_then_all_checks_pin_before_selecting_fixed_npc_for_servant_and_ce() {
        for ce_only in [false, true] {
            let (mut r, taps) = filtered_search(ce_only);
            let observed = taps.clone();
            let mut matched_on_all = false;
            let cv = SidecarClient::scripted_stream(move |req| {
                let all = observed.0.lock().unwrap().len() == 2;
                Ok(match req["cmd"].as_str().unwrap() {
                    "freeze_stream_frame" if all => {
                        // The post-tap head is 2. Both the pin stage and the
                        // subsequent guest check can use static frame 3.
                        let id = if req["waitSeconds"] == 0.0 {
                            assert_eq!(req["requireNewer"], false);
                            2
                        } else {
                            assert_eq!(req["afterFrameId"], 2);
                            assert_eq!(req["requireNewer"], true);
                            3
                        };
                        json!({"ok":true,"streamAlive":true,"width":1920,"height":1080,"frameId":id})
                    }
                    "find_supports" if all => {
                        if !ce_only && req["matchAnyServant"] == false {
                            assert_eq!(req["expectedName"], "阿尔托莉雅");
                            matched_on_all = true;
                        }
                        support_list(req["matchAnyServant"] == true)
                    }
                    "verify_support_ce" if all && ce_only => {
                        matched_on_all = true;
                        json!({"score":0.05,"passed":false})
                    }
                    "ocr_region" if all && req["region"]["x"] == 0.06 => {
                        assert!(
                            matched_on_all,
                            "fixed NPC must not preempt pinned support search"
                        );
                        json!({"fragments":[{"text":"NPC","ocrConfidence":0.99,
                            "region":{"x":0.2,"y":0.28,"w":0.1,"h":0.04}}]})
                    }
                    _ => support_response(req),
                })
            });
            r.io = io::RunnerIo::Scripted(Box::new(cv));
            // The public handler also routes the unpinned case to CE-only search.
            r.handle_support_select().unwrap();
            r.handle_support_select().unwrap();
            assert_eq!(r.support_scroll_count, 1);
            r.handle_support_select().unwrap();
            assert_eq!(r.support_scroll_count, 0);
            r.handle_support_select().unwrap();
            assert!(r.support_selected);
            assert!(!r.config.story_support_only);
            assert_eq!(r.config.story_universal_auto, !ce_only);
            assert_eq!(r.support_refresh_count, 0);
            assert_eq!(*taps.1.lock().unwrap(), 1);
            let taps = taps.0.lock().unwrap();
            let expected = [
                SUPPORT_TAB_BERSERKER,
                SUPPORT_TAB_ALL,
                Point::new(0.77, 0.30),
            ];
            assert_eq!(taps.len(), expected.len());
            for (&(a, b), point) in taps.iter().zip(expected) {
                let (x, y) = point.to_physical(1920, 1080);
                assert!(a.abs_diff(x) <= 12 && b.abs_diff(y) <= 12);
            }
        }
    }

    #[test]
    fn cn_story_guest_replay_rechecks_all_after_refresh_even_with_saved_grand_filters() {
        for (refreshes, grand, mixed) in [
            (0, false, false),
            (1, true, false),
            (99, true, false),
            (1, false, true),
        ] {
            let (mut r, taps) = filtered_search(false);
            r.config.support_grand_mode = grand;
            r.support_refresh_count = refreshes;
            r.support_meta.as_mut().unwrap().class_name = "caster".into();
            let observed = taps.clone();
            let cv = SidecarClient::scripted_stream(move |req| {
                Ok(match req["cmd"].as_str().unwrap() {
                    "ocr_region" if req["region"]["x"] == 0.06 => {
                        let mut rows: Vec<Value> = serde_json::from_str(include_str!(
                            "../../../tests/fixtures/cn_guest_support.json"
                        ))
                        .unwrap();
                        assert_eq!(req["minScore"], 0.0);
                        if mixed && !observed.0.lock().unwrap().is_empty() {
                            for word in ["最后", "登录"] {
                                rows.push(json!({"text":word,"ocrConfidence":0.40,
                                    "region":{"x":0.70,"y":0.58,"w":0.08,"h":0.04}}));
                            }
                        }
                        json!({"fragments": rows})
                    }
                    "find_supports" => {
                        assert_eq!(req["matchAnyServant"], true);
                        support_list(false)
                    }
                    _ => support_response(req),
                })
            });
            r.io = io::RunnerIo::Scripted(Box::new(cv));
            r.handle_support_select().unwrap();
            assert_eq!(r.support_refresh_count, refreshes);
            assert_eq!(r.config.support_grand_mode, grand);
            assert_eq!(r.support_selected, !mixed);
            assert!(!r.config.story_support_only);
            let calls = taps.0.lock().unwrap();
            assert_eq!(calls.len(), 2);
            let second = if mixed {
                SUPPORT_TAB_CASTER
            } else {
                Point::new(0.45, 0.3703)
            };
            for (&(a, b), point) in calls.iter().zip([SUPPORT_TAB_ALL, second]) {
                let (x, y) = point.to_physical(1920, 1080);
                assert!(a.abs_diff(x) <= 12 && b.abs_diff(y) <= 12);
            }
        }
    }

    #[test]
    fn long_guest_list_reaches_the_last_frame_before_selecting_and_vetoes_hidden_players() {
        for mixed in [false, true] {
            let (mut r, taps) = filtered_search(false);
            let observed = taps.clone();
            let cv = SidecarClient::scripted_stream(move |req| {
                let swipes = *observed.1.lock().unwrap();
                let cmd = req["cmd"].as_str().unwrap();
                Ok(match cmd {
                    "ocr_region" if req["region"]["x"] == 0.06 => {
                        let mut rows: Vec<Value> = serde_json::from_str(include_str!(
                            "../../../tests/fixtures/cn_guest_support.json"
                        ))
                        .unwrap();
                        if swipes != 0 {
                            rows[2]["text"] = json!("Passionlip");
                            rows[8]["text"] = json!("第三位客将");
                            for row in &mut rows {
                                row["region"]["y"] =
                                    json!(row["region"]["y"].as_f64().unwrap() + 0.13);
                            }
                            if mixed {
                                rows.push(json!({"text":"非好友","ocrConfidence":0.92,
                                    "region":{"x":0.7,"y":0.6,"w":0.09,"h":0.02}}));
                            }
                        }
                        json!({"fragments":rows})
                    }
                    "find_element_by_name" => {
                        let (found, y) = match req["element"].as_str().unwrap() {
                            SUPPORT_SCROLL_THUMB_START_ELEMENT => {
                                (true, if swipes == 0 { 0.23 } else { 0.38 })
                            }
                            SUPPORT_SCROLL_THUMB_END_ELEMENT => {
                                (true, if swipes == 0 { 0.79 } else { 0.95 })
                            }
                            "support_scroll_start" => (swipes == 0, 0.23),
                            SUPPORT_SCROLL_END_ELEMENT => (swipes > 0, 0.95),
                            _ => (false, 0.0),
                        };
                        json!({"found":found,"x":0.96,"y":y})
                    }
                    _ => support_response(req),
                })
            });
            r.io = io::RunnerIo::Scripted(Box::new(cv));
            assert_eq!(r.try_initial_fixed_support().unwrap(), !mixed);
            assert_eq!(r.support_selected, !mixed);
            assert_eq!(*taps.1.lock().unwrap(), 1);
            assert_eq!(taps.0.lock().unwrap().len(), if mixed { 1 } else { 2 });
        }
    }

    #[test]
    fn all_requires_a_new_frame_even_when_the_decoder_reports_stale_success() {
        for stale_success in [false, true] {
            let (mut r, taps) = filtered_search(false);
            let observed = taps.clone();
            let mut initial = true;
            let cv = SidecarClient::scripted_stream(move |req| {
                let after_tap = !observed.0.lock().unwrap().is_empty();
                Ok(match req["cmd"].as_str().unwrap() {
                    "freeze_stream_frame" if after_tap && req["waitSeconds"] == 0.0 => {
                        assert_eq!(req["requireNewer"], false);
                        json!({"ok":true,"streamAlive":true,"width":1920,"height":1080,"frameId":42})
                    }
                    "freeze_stream_frame" if after_tap => {
                        assert_eq!(req["afterFrameId"], 42);
                        assert_eq!(req["requireNewer"], true);
                        if stale_success {
                            json!({"ok":true,"streamAlive":true,"width":1920,"height":1080,"frameId":42})
                        } else {
                            json!({"ok":false,"streamAlive":true,"error":"no newer frame available yet"})
                        }
                    }
                    "freeze_stream_frame" => {
                        assert!(initial);
                        initial = false;
                        json!({"ok":true,"streamAlive":true,"width":1920,"height":1080,"frameId":41})
                    }
                    "ocr_region" if req["region"]["x"] == 0.06 => {
                        assert!(!after_tap, "stale frame must never reach the selector");
                        assert_eq!(req["minScore"], 0.0);
                        let rows: Value = serde_json::from_str(include_str!(
                            "../../../tests/fixtures/cn_guest_support.json"
                        ))
                        .unwrap();
                        json!({"fragments":rows})
                    }
                    _ => support_response(req),
                })
            });
            r.io = io::RunnerIo::Scripted(Box::new(cv));
            r.handle_support_select().unwrap();
            assert!(!r.support_selected);
            assert_eq!(taps.0.lock().unwrap().len(), 1);
        }
    }

    #[test]
    fn new_all_frame_with_faint_player_evidence_cannot_use_the_old_guest_badge() {
        for words in [vec!["最后登录"], vec!["好", "友"], vec!["助战编队", "确认"]] {
            let (mut r, taps) = filtered_search(false);
            let mut id = 0;
            let cv = SidecarClient::scripted_stream(move |req| {
                Ok(match req["cmd"].as_str().unwrap() {
                    "freeze_stream_frame" => {
                        if id == 13 {
                            assert_eq!(req["waitSeconds"], 0.0);
                            assert_eq!(req["requireNewer"], false);
                        } else if id == 26 {
                            assert_eq!(req["afterFrameId"], 26);
                            assert_eq!(req["requireNewer"], true);
                        }
                        id += 13;
                        json!({"ok":true,"streamAlive":true,"width":1920,"height":1080,"frameId":id})
                    }
                    "ocr_region" if req["region"]["x"] == 0.06 => {
                        assert_eq!(req["minScore"], 0.0);
                        let mut rows: Vec<Value> = serde_json::from_str(include_str!(
                            "../../../tests/fixtures/cn_guest_support.json"
                        ))
                        .unwrap();
                        if id == 39 {
                            rows.extend(words.iter().map(|word| {
                                json!({"text":word,"ocrConfidence":0.40,
                                "region":{"x":0.70,"y":0.58,"w":0.08,"h":0.04}})
                            }));
                        }
                        json!({"fragments":rows})
                    }
                    _ => support_response(req),
                })
            });
            r.io = io::RunnerIo::Scripted(Box::new(cv));
            assert!(!r.try_initial_fixed_support().unwrap());
            assert!(!r.support_selected);
            assert_eq!(r.sidecar().stream_frame_id(), Some(39));
            assert_eq!(taps.0.lock().unwrap().len(), 1);
        }
    }

    #[test]
    fn all_wait_survives_polls_when_decoder_advances_during_ocr() {
        for outcome in ["mixed", "pure", "stalled", "sample-retry"] {
            let (mut r, taps) = filtered_search(false);
            let observed = taps.clone();
            let mut head = 1;
            let mut failed_sample = false;
            let mut waits = 0;
            let cv = SidecarClient::scripted_stream(move |req| {
                Ok(match req["cmd"].as_str().unwrap() {
                    "freeze_stream_frame" => {
                        let clicked = !observed.0.lock().unwrap().is_empty();
                        let saved = |id: u64| {
                            json!({"ok":true,"streamAlive":true,
                            "width":1920,"height":1080,"frameId":id})
                        };
                        if !clicked {
                            assert_eq!(head, 1);
                            saved(head)
                        } else if req["waitSeconds"] == 0.0 {
                            assert_eq!(head, 2);
                            assert_eq!(waits, 0, "do not rebase while polling");
                            assert_eq!(req["requireNewer"], false);
                            if outcome == "sample-retry" && !failed_sample {
                                failed_sample = true;
                                json!({"ok":false,"streamAlive":true,"error":"no newer frame available yet"})
                            } else {
                                saved(head)
                            }
                        } else {
                            assert_eq!(req["afterFrameId"], 2);
                            assert_eq!(req["requireNewer"], true);
                            waits += 1;
                            if waits + usize::from(failed_sample) <= 2 || outcome == "stalled" {
                                json!({"ok":false,"streamAlive":true,"error":"no newer frame available yet"})
                            } else {
                                head = 3;
                                saved(head)
                            }
                        }
                    }
                    "ocr_region" if req["region"]["x"] == 0.06 => {
                        let mut rows: Vec<Value> = serde_json::from_str(include_str!(
                            "../../../tests/fixtures/cn_guest_support.json"
                        ))
                        .unwrap();
                        if head == 1 {
                            // The decoder already has another filtered frame before the ALL tap.
                            head = 2;
                        } else {
                            assert_eq!(head, 3, "never inspect the pre-tap frame");
                            if matches!(outcome, "mixed" | "sample-retry") {
                                rows.push(json!({"text":"好友","ocrConfidence":0.40,
                                    "region":{"x":0.70,"y":0.58,"w":0.08,"h":0.04}}));
                            }
                        }
                        json!({"fragments":rows})
                    }
                    _ => support_response(req),
                })
            });
            r.io = io::RunnerIo::Scripted(Box::new(cv));
            for _ in 0..2 {
                r.handle_support_select().unwrap();
                assert_eq!(taps.0.lock().unwrap().len(), 1);
                assert!(!r.support_selected);
                r.clock.sleep(Duration::from_millis(100));
            }
            if outcome == "stalled" {
                r.clock.sleep(SUPPORT_SELECT_TRANSITION_TIMEOUT);
            }
            r.handle_support_select().unwrap();
            assert_eq!(r.support_selected, outcome == "pure");
            assert_eq!(
                matches!(*r.state.lock().unwrap(), RunnerState::Error { .. }),
                outcome == "stalled"
            );
            let taps = taps.0.lock().unwrap();
            let near = |&(x, y): &(u32, u32), point: Point| {
                let (a, b) = point.to_physical(1920, 1080);
                a.abs_diff(x) <= 12 && b.abs_diff(y) <= 12
            };
            assert!(near(&taps[0], SUPPORT_TAB_ALL));
            assert_eq!(taps.iter().filter(|t| near(t, SUPPORT_TAB_ALL)).count(), 1);
            match outcome {
                "stalled" => assert_eq!(taps.len(), 1),
                "mixed" | "sample-retry" => {
                    assert_eq!(taps.len(), 2);
                    assert!(near(&taps[1], SUPPORT_TAB_BERSERKER));
                }
                _ => assert_eq!(taps.len(), 2),
            }
        }
    }

    #[test]
    fn unhealthy_fixed_or_scrollbar_probe_stops_before_switching_or_swiping() {
        use crate::{automation_error::AutomationError, screen::CvError};
        #[derive(Clone, Copy)]
        enum Fault {
            Template,
            Release,
            Disconnect,
        }
        for scrollbar in [false, true] {
            for fault in [Fault::Template, Fault::Release, Fault::Disconnect] {
                let (mut r, taps) = filtered_search(false);
                r.support_class_search.tab_done = scrollbar;
                let cv = SidecarClient::scripted(move |req| {
                    let probe = if scrollbar {
                        "find_element_by_name"
                    } else {
                        "detect"
                    };
                    Ok(match req["cmd"].as_str().unwrap() {
                        "clear_frozen_frame" => json!({"ok": matches!(fault, Fault::Disconnect)}),
                        cmd if matches!(fault, Fault::Disconnect) && cmd == probe => {
                            return Err("broken pipe".into())
                        }
                        cmd if matches!(fault, Fault::Template) && cmd == probe => json!({
                            "errorCode":"template_load_failed","error":"broken template",
                            "templateKey":"support","templatePath":"support.png"
                        }),
                        _ => support_response(req),
                    })
                });
                r.io = io::RunnerIo::Scripted(Box::new(cv));
                let error = r.handle_support_select().unwrap_err();
                match fault {
                    Fault::Template => assert!(matches!(
                        error,
                        AutomationError::Cv(CvError::TemplateLoad { .. })
                    )),
                    Fault::Release => assert!(error.to_string().contains("释放助战快照失败")),
                    Fault::Disconnect => assert!(error.to_string().contains("broken pipe")),
                }
                assert!(!r.sidecar().is_healthy());
                assert!(taps.0.lock().unwrap().is_empty());
                assert_eq!(*taps.1.lock().unwrap(), 0);
                assert_eq!(r.support_scroll_count, 0);
                assert_eq!(r.support_refresh_count, 0);
            }
        }
    }

    #[test]
    fn cn_empty_berserker_or_ce_tab_taps_all_once_before_refresh() {
        for (story, interlude) in [(true, false), (false, true)] {
            for mode in [Some(CorrespondingClass), None] {
                let (mut r, taps) = search(story, interlude, false);
                r.io = io::RunnerIo::Scripted(Box::new(SidecarClient::scripted_stream(|req| {
                    Ok(support_response(req))
                })));
                for cycle in 0..2 {
                    r.support_refresh_count = cycle;
                    r.support_class_search = SupportClassSearchProgress::default();
                    r.support_class_search.tab_done = true;
                    r.support_scroll_count = 1;
                    assert!(r.advance_exhausted_support_search(mode, true).unwrap());
                    assert_eq!(r.support_scroll_count, 0);
                    assert_eq!(r.support_refresh_count, cycle);
                    assert!(!r.try_initial_fixed_support().unwrap());
                    assert!(!r
                        .apply_support_class_filter("berserker", CorrespondingClass)
                        .unwrap());
                    assert!(!r.advance_exhausted_support_search(mode, true).unwrap());
                    assert!(!r.config.story_support_only);
                    assert_eq!(r.config.story_universal_auto, story);
                }
                let taps = taps.0.lock().unwrap();
                let (x, y) = SUPPORT_TAB_ALL.to_physical(1920, 1080);
                assert_eq!(taps.len(), 2);
                assert!(taps
                    .iter()
                    .all(|&(a, b)| a.abs_diff(x) <= 12 && b.abs_diff(y) <= 12));
            }
        }
    }

    /// Report of 2027-01-01, v0.43.3: 杀阶 was tapped while the page loaded, the game went
    /// to 骑阶 by itself, and the search never left it.
    #[test]
    fn a_class_tab_that_did_not_take_is_tapped_until_the_page_shows_it() {
        for (taken_after, story) in [(1, false), (3, false), (3, true)] {
            let (mut r, taps) = filtered_search(false);
            r.config.story_clear = story;
            let observed = taps.clone();
            let searched = Arc::new(Mutex::new(Vec::new()));
            let lists = searched.clone();
            r.io = io::RunnerIo::Scripted(Box::new(SidecarClient::scripted_stream(move |req| {
                let sent = observed.0.lock().unwrap().len();
                let shown = if sent >= taken_after { "berserker" } else { "rider" };
                if req["cmd"] == "find_supports" {
                    lists.lock().unwrap().push(shown);
                }
                Ok(match req["cmd"].as_str().unwrap() {
                    "read_support_class_tab" => json!({"tab": shown}),
                    _ => support_response(req),
                })
            })));
            while r.support_scroll_count == 0 {
                r.handle_support_select().unwrap();
            }
            assert_eq!(taps.0.lock().unwrap().len(), taken_after);
            // The guest check may look at the list before any tab is chosen.
            let searched = searched.lock().unwrap();
            assert_eq!(searched.last(), Some(&"berserker"));
            assert!(story || searched.iter().all(|shown| *shown == "berserker"), "{searched:?}");
        }
    }

    /// An essence search that starts on whatever tab is open still taps ALL at the end,
    /// and that tap can be lost like any other.
    #[test]
    fn the_last_pass_without_a_class_of_its_own_checks_all_too() {
        let (mut r, taps) = search(false, true, false);
        r.config.support_class_filter = Some("keep".into());
        r.config.support_craft_essence_id = Some(CHALDEA_TEATIME_CE_ID);
        r.support_ce_templates = Some(vec!["ce.png".into()]);
        let observed = taps.clone();
        let searched = Arc::new(Mutex::new(Vec::new()));
        let lists = searched.clone();
        r.io = io::RunnerIo::Scripted(Box::new(SidecarClient::scripted_stream(move |req| {
            // The first tap on ALL is lost.
            let shown = if observed.0.lock().unwrap().len() >= 2 { "all" } else { "rider" };
            if req["cmd"] == "find_supports" {
                lists.lock().unwrap().push(shown);
            }
            Ok(match req["cmd"].as_str().unwrap() {
                "read_support_class_tab" => json!({"tab": shown}),
                _ => support_response(req),
            })
        })));
        for _ in 0..12 {
            r.handle_support_select().unwrap();
            if searched.lock().unwrap().contains(&"all") {
                break;
            }
        }
        let taps = taps.0.lock().unwrap().clone();
        let (x, y) = SUPPORT_TAB_ALL.to_physical(1920, 1080);
        assert_eq!(taps.len(), 2, "{taps:?}");
        assert!(taps.iter().all(|&(a, b)| a.abs_diff(x) <= 12 && b.abs_diff(y) <= 12));
        assert_eq!(searched.lock().unwrap().last(), Some(&"all"));
    }

    #[test]
    fn a_tab_that_never_takes_or_cannot_be_read_does_not_hold_up_the_search() {
        for (tab, taps_sent) in [(json!("rider"), 1 + SUPPORT_TAB_RETRIES as usize), (json!(null), 1)] {
            let (mut r, taps) = filtered_search(false);
            r.config.story_clear = false;
            r.io = io::RunnerIo::Scripted(Box::new(SidecarClient::scripted_stream(move |req| {
                Ok(match req["cmd"].as_str().unwrap() {
                    "read_support_class_tab" => json!({"tab": tab}),
                    _ => support_response(req),
                })
            })));
            for _ in 0..40 {
                if r.support_scroll_count > 0 {
                    break;
                }
                r.handle_support_select().unwrap();
            }
            assert_eq!(r.support_scroll_count, 1);
            assert_eq!(taps.0.lock().unwrap().len(), taps_sent);
            assert_eq!(*r.state.lock().unwrap(), RunnerState::Running);
        }
    }

    #[test]
    fn farming_and_non_cn_skip_discovery_and_extra_tab() {
        for (server, story, grand) in [
            (Server::Cn, false, false),
            (Server::Cn, false, true),
            (Server::Jp, true, false),
            (Server::Tw, true, false),
        ] {
            // No sidecar in this runner: any unexpected list OCR would panic.
            let (mut r, taps) = search(story, false, grand);
            r.server = server;
            assert!(!r.try_initial_fixed_support().unwrap());
            assert!(!r
                .try_interlude_fixed_support(Some(("berserker", CorrespondingClass)))
                .unwrap());
            assert!(!r
                .advance_exhausted_support_search(Some(CorrespondingClass), true)
                .unwrap());
            assert!(!r.advance_exhausted_support_search(None, true).unwrap());
            assert!(taps.0.lock().unwrap().is_empty());
        }
    }
}
