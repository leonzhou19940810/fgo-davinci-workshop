//! Device-facing craft-essence template resolution and row verification.

use super::*;
use crate::commands::catalog::ce_card_path;
use crate::screen::CvError;

impl Runner {
    /// Resolve all ordinary-support CE templates. The ordered multi-select
    /// list takes precedence; a legacy single id is used as fallback.
    /// Cached on first call so repeated polls don't restat the filesystem.
    pub(crate) fn resolve_support_ce_templates(&mut self) -> Vec<PathBuf> {
        if let Some(cached) = &self.support_ce_templates {
            return cached.clone();
        }
        let resolved = if self.config.support_grand_mode {
            Vec::new()
        } else {
            ordinary_support_ce_ids(&self.config)
                .into_iter()
                .filter_map(|ce_id| self.resolve_ce_template_path(ce_id))
                .collect()
        };
        self.support_ce_templates = Some(resolved.clone());
        resolved
    }

    pub(crate) fn resolve_support_grand_ce_templates(&mut self) -> [Vec<PathBuf>; 3] {
        if let Some(cached) = &self.support_grand_ce_templates {
            return cached.clone();
        }
        let resolved = std::array::from_fn(|index| {
            grand_support_ce_ids(&self.config, index)
                .into_iter()
                .filter_map(|ce_id| self.resolve_ce_template_path(ce_id))
                .collect()
        });
        self.support_grand_ce_templates = Some(resolved.clone());
        resolved
    }

    pub(crate) fn resolve_ce_template_path(&self, ce_id: u32) -> Option<PathBuf> {
        let dir = self.ce_assets_dir.as_ref()?;
        let path = ce_card_path(dir, ce_id);
        if path.is_file() {
            Some(path)
        } else {
            eprintln!(
                "[runner] support CE template missing: {} (skipping candidate)",
                path.display()
            );
            None
        }
    }

    pub(crate) fn support_ce_filter_enabled(&self) -> bool {
        if self.config.support_grand_mode {
            (0..3).any(|index| !grand_support_ce_ids(&self.config, index).is_empty())
        } else {
            !ordinary_support_ce_ids(&self.config).is_empty()
        }
    }

    /// Compute the narrow CE search window from the row's right-side
    /// confirm-button anchor. Rows without a detected anchor cannot be
    /// safely checked and return `None`.
    pub(crate) fn support_ce_search_region(row: &SupportRowMatch) -> Option<NormRect> {
        row.score_anchor.map(ce_search_region)
    }

    pub(crate) fn support_grand_ce_search_region(
        row: &SupportRowMatch,
        slot: usize,
    ) -> Option<NormRect> {
        grand_ce_search_region(row, slot)
    }

    #[cfg_attr(
        dev,
        tracing::instrument(target = "mash::support", name = "support.verify_ce", skip_all)
    )]
    pub(crate) fn support_row_region_ce_mismatch(
        &mut self,
        region: NormRect,
        template_path: &Path,
        label: &str,
        mut options: SupportCeVerificationOptions,
    ) -> AutomationResult<Option<SupportCeMismatch>> {
        let support_ce_threshold = self.config.support_ce_threshold;
        options.full_gate_threshold = self.config.support_ce_full_gate_threshold;
        options.mlb_icon_threshold = self.config.support_mlb_icon_threshold;
        options.bond_icon_threshold = self.config.support_bond_icon_threshold;
        let sidecar = self.sidecar();
        let response =
            sidecar.verify_support_ce(None, region, template_path, support_ce_threshold, options);
        Self::support_ce_probe_mismatch(response, sidecar.is_healthy(), label, support_ce_threshold)
    }

    fn support_ce_probe_mismatch(
        response: Result<SupportCeVerificationResult, CvError>,
        sidecar_healthy: bool,
        label: &str,
        support_ce_threshold: f64,
    ) -> AutomationResult<Option<SupportCeMismatch>> {
        Ok(match response.recoverable()? {
            Ok(result) => {
                let effective_threshold = if result.threshold > 0.0 {
                    result.threshold
                } else {
                    support_ce_threshold
                };
                eprintln!(
                    "[runner] {label} verify: score={:.3} threshold={:.2} -> {}",
                    result.score,
                    effective_threshold,
                    if result.passed { "PASS" } else { "skip" },
                );
                if !result.artwork_checks.is_empty() {
                    eprintln!(
                        "[runner] {label} variants: {}",
                        format_ce_artwork_checks(&result.artwork_checks),
                    );
                }
                for check in &result.icon_checks {
                    eprintln!(
                        "[runner] {label} {} icon: score={:.3} threshold={:.2} -> {}",
                        check.kind,
                        check.score,
                        check.threshold,
                        if check.passed { "PASS" } else { "skip" },
                    );
                }
                mismatch_from_ce_result(label, &result, effective_threshold)
            }
            Err(e) if !sidecar_healthy => return Err(e),
            Err(e) => {
                eprintln!("[runner] support CE verify failed (treating as skip): {e}");
                Some(SupportCeMismatch::reason_only(format!("{label} 校验失败")))
            }
        })
    }

    fn grand_row_ce_mismatch(
        row: &SupportRowMatch,
        templates: &[Vec<PathBuf>; 3],
        flags: [bool; 3],
        bond_mode: SupportGrandBondCeMode,
        mut verify: impl FnMut(
            NormRect,
            &Path,
            &str,
            SupportCeVerificationOptions,
        ) -> AutomationResult<Option<SupportCeMismatch>>,
    ) -> AutomationResult<Option<SupportCeMismatch>> {
        if templates.iter().all(Vec::is_empty) {
            return Ok(None);
        }
        if row.score_anchor.is_none() {
            return Ok(Some(SupportCeMismatch::reason_only("确认按钮未完整显示")));
        }
        let regions = [0, 1, 2].map(|index| Self::support_grand_ce_search_region(row, index));
        let mut cache: HashMap<(usize, PathBuf, bool), Option<SupportCeMismatch>> = HashMap::new();
        let mut check_slot_in_region =
            |config_slot: usize, region_index: usize| -> AutomationResult<_> {
                let candidates = &templates[config_slot];
                if candidates.is_empty() {
                    return Ok(None);
                }
                let Some(region) = regions[region_index] else {
                    return Ok(Some(SupportCeMismatch::reason_only(format!(
                        "冠位礼装 {} 区域无效",
                        region_index + 1
                    ))));
                };
                let mlb_required = grand_ce_mlb_required(flags, config_slot);
                let mut last_mismatch = None;
                for (index, path) in candidates.iter().enumerate() {
                    let key = (region_index, path.clone(), mlb_required);
                    if let Some(cached) = cache.get(&key) {
                        last_mismatch = cached.clone();
                    } else {
                        let label = if candidates.len() == 1 {
                            format!("冠位礼装 {}", config_slot + 1)
                        } else {
                            format!("冠位礼装 {} 候选 {}", config_slot + 1, index + 1)
                        };
                        last_mismatch = verify(
                            region,
                            path,
                            &label,
                            SupportCeVerificationOptions {
                                mlb_required,
                                grand_bond_ce_mode: grand_bond_ce_mode_wire(config_slot, bond_mode),
                                ..Default::default()
                            },
                        )?;
                        cache.insert(key, last_mismatch.clone());
                    }
                    if last_mismatch.is_none() {
                        break;
                    }
                }
                Ok(last_mismatch)
            };

        if let Some(mismatch) = check_slot_in_region(1, 1)? {
            return Ok(Some(mismatch));
        }
        // An empty slot imposes no constraint. Each pairing uses distinct regions.
        let mut check_pair = |first, third| {
            if let Some(mismatch) = check_slot_in_region(0, first)? {
                return Ok(Some(mismatch));
            }
            check_slot_in_region(2, third)
        };
        let direct = check_pair(0, 2)?;
        if direct.is_none() || check_pair(2, 0)?.is_none() {
            return Ok(None);
        }
        Ok(direct)
    }

    pub(crate) fn support_row_ce_mismatch(
        &mut self,
        row: &SupportRowMatch,
    ) -> AutomationResult<Option<SupportCeMismatch>> {
        Ok(if self.config.support_grand_mode {
            let templates = self.resolve_support_grand_ce_templates();
            for (index, candidates) in templates.iter().enumerate() {
                if candidates.is_empty() && !grand_support_ce_ids(&self.config, index).is_empty() {
                    return Ok(Some(SupportCeMismatch::reason_only(format!(
                        "冠位礼装 {} 模板不可用",
                        index + 1
                    ))));
                }
            }
            Self::grand_row_ce_mismatch(
                row,
                &templates,
                self.config.support_grand_craft_essence_mlb_required,
                self.config.support_grand_bond_ce_mode,
                |region, path, label, options| {
                    self.support_row_region_ce_mismatch(region, path, label, options)
                },
            )?
        } else {
            let templates = self.resolve_support_ce_templates();
            if templates.is_empty() {
                if !ordinary_support_ce_ids(&self.config).is_empty() {
                    return Ok(Some(SupportCeMismatch::reason_only(
                        "已配置礼装的识别模板不可用",
                    )));
                }
                return Ok(None);
            }
            let Some(region) = Self::support_ce_search_region(row) else {
                return Ok(Some(SupportCeMismatch::reason_only(
                    "助战编队确认锚点未识别，无法定位礼装",
                )));
            };
            let mut final_mismatch = None;
            for (index, template) in templates.iter().enumerate() {
                let label = if templates.len() == 1 {
                    "礼装".to_string()
                } else {
                    format!("候选礼装 {}", index + 1)
                };
                match self.support_row_region_ce_mismatch(
                    region,
                    template,
                    &label,
                    SupportCeVerificationOptions {
                        mlb_required: self.config.support_craft_essence_mlb_required,
                        grand_bond_ce_mode: None,
                        ..Default::default()
                    },
                )? {
                    None => return Ok(None),
                    Some(mismatch) => final_mismatch = Some(mismatch),
                }
            }
            final_mismatch.map(|mismatch| SupportCeMismatch {
                reason: if mismatch.reason.contains("完整匹配不足") {
                    let suffix = mismatch
                        .reason
                        .split_once("完整匹配不足")
                        .map(|(_, suffix)| suffix)
                        .unwrap_or_default();
                    format!("礼装完整匹配不足{suffix}")
                } else {
                    "礼装不匹配".to_string()
                },
                debug_summary: mismatch.debug_summary,
            })
        })
    }
}

#[cfg(test)]
mod grand_ce_tests {
    use super::*;

    fn row() -> SupportRowMatch {
        let rect = serde_json::json!({"x": 0.84, "y": 0.3, "w": 0.07, "h": 0.06});
        serde_json::from_value(serde_json::json!({
            "rowRegion": rect, "tap": {"x": 0.5, "y": 0.4}, "scoreAnchor": rect,
            "nameText": "", "nameScore": 0.0, "nameRegion": rect,
            "npText": "", "npScore": 0.0, "npRegion": rect, "npMatchedName": ""
        }))
        .unwrap()
    }

    // Simulate only the CV verdict. Record every request at the verification boundary.
    fn check(
        slots: [&[&str]; 3],
        flags: [bool; 3],
        frame: [(&str, bool); 3],
    ) -> (Option<SupportCeMismatch>, Vec<String>) {
        let row = row();
        let templates = slots.map(|items| items.iter().map(PathBuf::from).collect());
        let regions = [0, 1, 2].map(|i| grand_ce_search_region(&row, i).unwrap());
        let mut calls = Vec::new();
        let mismatch = Runner::grand_row_ce_mismatch(
            &row,
            &templates,
            flags,
            SupportGrandBondCeMode::BondNp,
            |region, path, label, options| {
                let i = regions.iter().position(|r| r.y == region.y).unwrap();
                assert_eq!(
                    options.grand_bond_ce_mode.as_deref(),
                    (i == 1).then_some("bondNp")
                );
                if i == 1 {
                    assert!(!options.mlb_required);
                }
                calls.push(format!("{}@{i}", path.display()));
                let (actual, mlb) = frame[i];
                let matched = path == Path::new(actual) && (!options.mlb_required || mlb);
                Ok((!matched).then(|| SupportCeMismatch::reason_only(format!("{label}@{i}"))))
            },
        )
        .unwrap();
        (mismatch, calls)
    }

    const OUTER: [&[&str]; 3] = [&["A"], &[], &["B"]];
    const EMPTY: (&str, bool) = ("", false);

    fn pinned_runner(assets: &Path, grand: bool) -> Runner {
        let config = serde_json::from_value(serde_json::json!({
            "projectId": "test", "servantSelections": [], "maxSupportScrolls": 3,
            "supportServantId": 1, "supportGrandMode": grand
        }))
        .unwrap();
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let mut runner = Runner::cancel_on_detection(config, &run);
        runner.ce_assets_dir = Some(assets.to_owned());
        runner
    }

    #[test]
    fn missing_third_template_cannot_turn_a_pair_into_a_single_swapped_match() {
        let dir = tempfile::tempdir().unwrap();
        let a = ce_card_path(dir.path(), 101);
        std::fs::create_dir_all(a.parent().unwrap()).unwrap();
        std::fs::write(&a, b"A").unwrap();
        let mut runner = pinned_runner(dir.path(), true);
        runner.config.support_grand_craft_essence_id_lists = [vec![101], vec![], vec![102]];
        assert_eq!(
            runner.resolve_support_grand_ce_templates(),
            [vec![a], vec![], vec![]]
        );

        // Only an unconfigured third slot may accept C / empty / A.
        let frame = [("C", true), EMPTY, ("A", true)];
        assert_eq!(check([&["A"], &[], &[]], [true; 3], frame).0, None);
        // The offline runner has no sidecar: a probe here would panic.
        let mismatch = runner.support_row_ce_mismatch(&row()).unwrap().unwrap();
        assert_eq!(mismatch.reason(), "冠位礼装 3 模板不可用");
    }

    #[test]
    fn missing_bond_template_rejects_the_row_before_matching() {
        let dir = tempfile::tempdir().unwrap();
        let mut runner = pinned_runner(dir.path(), true);
        runner.config.support_grand_craft_essence_ids[1] = Some(102);
        let mismatch = runner.support_row_ce_mismatch(&row()).unwrap().unwrap();
        assert_eq!(mismatch.reason(), "冠位礼装 2 模板不可用");
    }

    #[test]
    fn missing_ordinary_template_rejects_only_configured_filters() {
        let dir = tempfile::tempdir().unwrap();
        let mut runner = pinned_runner(dir.path(), false);
        runner.config.support_craft_essence_id = Some(101);
        let mismatch = runner.support_row_ce_mismatch(&row()).unwrap().unwrap();
        assert_eq!(mismatch.reason(), "已配置礼装的识别模板不可用");
        let mut unconfigured = pinned_runner(dir.path(), false);
        assert_eq!(unconfigured.support_row_ce_mismatch(&row()).unwrap(), None);
    }

    fn direct_probe_error(
        error: CvError,
        healthy: bool,
    ) -> (AutomationResult<Option<SupportCeMismatch>>, Vec<String>) {
        let row = row();
        let mut calls = Vec::new();
        let result = Runner::grand_row_ce_mismatch(
            &row,
            &[vec!["A".into()], vec![], vec!["B".into()]],
            [true; 3],
            SupportGrandBondCeMode::Any,
            |region, path, label, _| {
                let i = (0..3)
                    .find(|&i| grand_ce_search_region(&row, i).unwrap().y == region.y)
                    .unwrap();
                calls.push(format!("{}@{i}", path.display()));
                if calls.len() == 1 {
                    Runner::support_ce_probe_mismatch(Err(error.clone()), healthy, label, 0.7)
                } else {
                    Ok(None)
                }
            },
        );
        (result, calls)
    }

    #[test]
    fn unhealthy_sidecar_aborts_before_swapped_probes() {
        let error = CvError::Other("failed to write to sidecar: Broken pipe".into());
        let (result, calls) = direct_probe_error(error.clone(), false);
        assert_eq!(calls, ["A@0"]);
        assert!(
            matches!(result, Err(crate::automation_error::AutomationError::Cv(e)) if e == error)
        );
    }

    #[test]
    fn template_load_error_aborts_before_swapped_probes_even_with_healthy_status() {
        let error = CvError::TemplateLoad {
            message: "unreadable template".into(),
            key: Some("A".into()),
            path: Some("A/card_ce.png".into()),
        };
        let (result, calls) = direct_probe_error(error.clone(), true);
        assert_eq!(calls, ["A@0"]);
        assert!(
            matches!(result, Err(crate::automation_error::AutomationError::Cv(e)) if e == error)
        );
    }

    #[test]
    fn healthy_recognition_error_still_allows_a_swapped_match() {
        let (result, calls) = direct_probe_error(CvError::Other("frame unavailable".into()), true);
        assert_eq!(result.unwrap(), None);
        assert_eq!(calls, ["A@0", "A@2", "B@0"]);
    }

    #[test]
    fn direct_match_stops_without_swapped_probes() {
        let (mismatch, calls) = check(OUTER, [true; 3], [("A", true), EMPTY, ("B", true)]);
        assert_eq!(mismatch, None);
        assert_eq!(calls, ["A@0", "B@2"]);
    }

    #[test]
    fn swapped_match_skips_the_rest_of_a_failed_pair() {
        let (mismatch, calls) = check(OUTER, [true; 3], [("B", true), EMPTY, ("A", true)]);
        assert_eq!(mismatch, None);
        assert_eq!(calls, ["A@0", "A@2", "B@0"]);
    }

    #[test]
    fn either_single_outer_slot_can_match_in_the_other_region() {
        for (slots, frame, expected) in [
            (
                [OUTER[0], &[][..], &[][..]],
                [EMPTY, EMPTY, ("A", true)],
                ["A@0", "A@2"],
            ),
            (
                [&[][..], &[][..], OUTER[2]],
                [("B", true), EMPTY, EMPTY],
                ["B@2", "B@0"],
            ),
        ] {
            let (mismatch, calls) = check(slots, [true; 3], frame);
            assert_eq!(mismatch, None);
            assert_eq!(calls, expected);
        }
    }

    #[test]
    fn outer_slots_must_match_distinct_regions_and_keep_the_direct_failure() {
        let frame = [("A", true), EMPTY, ("C", true)];
        for slots in [OUTER, [OUTER[0], &[], OUTER[0]]] {
            let (mismatch, _) = check(slots, [true; 3], frame);
            assert_eq!(mismatch.unwrap().reason(), "冠位礼装 3@2");
        }
        let (mismatch, calls) = check(OUTER, [true; 3], [EMPTY, ("A", true), EMPTY]);
        assert_eq!(mismatch.unwrap().reason(), "冠位礼装 1@0");
        assert_eq!(calls, ["A@0", "A@2"]);
    }

    #[test]
    fn swapped_mlb_requirement_follows_the_configured_slot() {
        let flags = [true, true, false];
        assert!(check(OUTER, flags, [("B", false), EMPTY, ("A", true)])
            .0
            .is_none());
        assert!(check(OUTER, flags, [("B", true), EMPTY, ("A", false)])
            .0
            .is_some());

        // Same path and region, different MLB rules: the second A@0 must be rechecked.
        let (mismatch, calls) = check(
            [&["A"], &[], &["A"]],
            flags,
            [("A", false), EMPTY, ("A", true)],
        );
        assert_eq!(mismatch, None);
        assert_eq!(calls, ["A@0", "A@2", "A@0"]);
    }

    #[test]
    fn bond_is_checked_first_and_only_in_the_middle() {
        let slots: [&[&str]; 3] = [&["A"], &["Bond"], &["B"]];
        let bond = ("Bond", false);
        for frame in [
            [bond, ("A", true), ("B", true)],
            [("A", true), ("B", true), bond],
        ] {
            let (mismatch, calls) = check(slots, [true; 3], frame);
            assert_eq!(mismatch.unwrap().reason(), "冠位礼装 2@1");
            assert_eq!(calls, ["Bond@1"]);
        }
        let (mismatch, calls) = check(slots, [true; 3], [("B", true), bond, ("A", true)]);
        assert_eq!(mismatch, None);
        assert_eq!(calls, ["Bond@1", "A@0", "A@2", "B@0"]);
    }

    #[test]
    fn swapped_multi_select_stops_at_each_first_match() {
        let (mismatch, calls) = check(
            [&["A1", "A2"], &[], &["B1", "B2"]],
            [true; 3],
            [("B2", true), EMPTY, ("A1", true)],
        );
        assert_eq!(mismatch, None);
        assert_eq!(calls, ["A1@0", "A2@0", "A1@2", "B1@0", "B2@0"]);
    }

    #[test]
    fn overlapping_candidates_reuse_hits_and_misses_when_retrying() {
        let (mismatch, calls) = check(
            [&["A", "B"], &[], &["A", "C"]],
            [true; 3],
            [("A", true), EMPTY, ("B", true)],
        );
        assert_eq!(mismatch, None);
        assert_eq!(calls, ["A@0", "A@2", "C@2", "B@2"]);

        let (mismatch, calls) = check(
            [&["A", "B"], &[], &["A", "B"]],
            [true; 3],
            [("A", true), EMPTY, EMPTY],
        );
        assert_eq!(mismatch.unwrap().reason(), "冠位礼装 3 候选 2@2");
        assert_eq!(calls, ["A@0", "A@2", "B@2"]);
    }

    #[test]
    fn missing_anchor_only_blocks_configured_templates_before_any_cv_call() {
        let mut row = row();
        row.score_anchor = None;
        let verify = |templates| {
            Runner::grand_row_ce_mismatch(
                &row,
                &templates,
                [true; 3],
                SupportGrandBondCeMode::Any,
                |_, _, _, _| panic!("missing anchor must not trigger CV"),
            )
            .unwrap()
        };
        assert_eq!(verify(Default::default()), None);
        assert_eq!(
            verify([vec![], vec![], vec!["B".into()]]).unwrap().reason(),
            "确认按钮未完整显示"
        );
    }
}
