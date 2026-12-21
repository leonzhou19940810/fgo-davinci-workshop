//! Support-list OCR and craft-essence verification debug command.

use super::*;
use crate::commands::catalog::ce_card_path;
use crate::sync_util::MutexExt;
use std::path::Path;

/// Per-row CE verification info computed by `debug_find_supports` when a
/// `craft_essence_id` is supplied. Surfaces both the search region (so
/// the overlay can draw a second box per row to confirm the offset) and
/// the raw `TM_CCOEFF_NORMED` score (so the user can tune
/// `SUPPORT_CE_THRESHOLD` against real numbers).
#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DebugSupportCeInfo {
    pub region: NormRect,
    pub score: f64,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artwork_checks: Vec<SupportCeArtworkCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub icon_checks: Vec<SupportCeIconCheck>,
    /// Threshold the runner would have applied. Returned alongside the
    /// score so the debug UI doesn't have to mirror the constant.
    pub threshold: f64,
    /// Resolved template path, useful for "we couldn't find the file"
    /// diagnostics. `None` when the template isn't on disk.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_path: Option<String>,
    /// Sidecar error message when verification failed before scoring.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn format_ce_artwork_checks(checks: &[SupportCeArtworkCheck]) -> String {
    checks
        .iter()
        .map(|check| {
            let marker = if check.selected {
                "*"
            } else if check.passed {
                "✓"
            } else {
                "✗"
            };
            format!(
                "{}:{} {:.3}/{:.2}{}",
                check.region_kind, check.variant, check.score, check.threshold, marker
            )
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DebugSupportRow {
    #[serde(flatten)]
    pub row: SupportRowMatch,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score_filter_passed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score_filter_reason: Option<String>,
    /// Present only when the caller passed a `craft_essence_id` *and*
    /// the template was resolvable. Absent rows render exactly like the
    /// pre-CE behaviour so the overlay stays backwards-compatible.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ce: Option<DebugSupportCeInfo>,
    #[serde(rename = "grandCes", skip_serializing_if = "Vec::is_empty")]
    pub grand_ces: Vec<DebugSupportCeInfo>,
}

#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DebugSupportScoreFilter {
    pub grand_mode: bool,
    pub star_map_score_min: Option<u32>,
    pub grand_star_map_score_min: Option<u32>,
}

#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DebugFindSupportsResult {
    pub supports: Vec<DebugSupportRow>,
    pub diagnostics: SupportDiagnostics,
    pub score_filter: DebugSupportScoreFilter,
}

/// Use the same confirm-button-anchored CE strip as the runner.
fn ce_search_region(row: &SupportRowMatch) -> Option<NormRect> {
    row.score_anchor.map(runner::ce_search_region)
}

fn inspect_grand_ces(
    templates: &[Option<PathBuf>; 3],
    regions: [Option<NormRect>; 3],
    grand_craft_essence_mlb_required: Option<[bool; 3]>,
    mut verify: impl FnMut(usize, NormRect, &Path, bool) -> DebugSupportCeInfo,
) -> Vec<DebugSupportCeInfo> {
    let flags = grand_craft_essence_mlb_required.unwrap_or([true; 3]);
    let mut check = |index: usize, region_index: usize| {
        let path = templates[index].as_deref()?;
        let region = regions[region_index]?;
        let mlb_required = runner::grand_ce_mlb_required(flags, index);
        Some(verify(index, region, path, mlb_required))
    };
    let failed = |info: &Option<DebugSupportCeInfo>| info.as_ref().is_some_and(|ce| !ce.passed);

    // Keep all configured diagnostics in slot order, even on a failed row.
    let bond = check(1, 1);
    let mut first = check(0, 0);
    let mut third = check(2, 2);
    let identical = templates[0] == templates[2] && flags[0] == flags[2];
    if !failed(&bond) && !identical && (failed(&first) || failed(&third)) {
        let swapped_first = check(0, 2);
        if !failed(&swapped_first) {
            let swapped_third = check(2, 0);
            if !failed(&swapped_third) {
                first = swapped_first;
                third = swapped_third;
            }
        }
    }
    [first, bond, third].into_iter().flatten().collect()
}

/// Run the OCR-based support-row detector against the most recent debug
/// screenshot. Loads the servant's metadata (name + every Noble Phantasm
/// name) from ``assets/servants/{servant_id}/servant.json`` and returns
/// every row whose OCR'd name fragment + NP fragment fuzzy-match within
/// the proximity tolerance, plus diagnostics for missed candidates so the
/// debug overlay can render misses too.
///
/// When `craft_essence_id` is supplied, also runs the runner's CE
/// verification per row and returns the anchored search region + score
/// so the user can inspect the detected CE strip without restarting a
/// real run.
#[tauri::command]
pub fn debug_find_supports(
    app: crate::ProfileApp,
    server_state: crate::ProfileState<Mutex<Server>>,
    debug_state: crate::ProfileState<DebugSidecar>,
    recognition_settings_state: crate::ProfileState<Mutex<RecognitionSettings>>,
    handle_state: crate::ProfileState<Mutex<RunnerHandle>>,
    enhancement_handle_state: crate::ProfileState<Mutex<EnhancementRunnerHandle>>,
    ce_enhancement_handle_state: crate::ProfileState<Mutex<CraftEssenceEnhancementRunnerHandle>>,
    friend_point_summon_handle_state: crate::ProfileState<Mutex<FriendPointSummonRunnerHandle>>,
    servant_id: u32,
    servant_variant_key: Option<String>,
    craft_essence_id: Option<u32>,
    grand_craft_essence_ids: Option<[Option<u32>; 3]>,
    craft_essence_mlb_required: Option<bool>,
    grand_craft_essence_mlb_required: Option<[bool; 3]>,
    grand_bond_ce_mode: Option<String>,
    support_grand_mode: Option<bool>,
    support_star_map_score_min: Option<u32>,
    support_grand_star_map_score_min: Option<u32>,
) -> Result<DebugFindSupportsResult, String> {
    require_automation_idle(
        &handle_state,
        &enhancement_handle_state,
        &ce_enhancement_handle_state,
        &friend_point_summon_handle_state,
    )?;
    let recognition_settings = *recognition_settings_state.lock_or_recover();
    let support_ce_threshold = recognition_settings.support_ce_threshold;
    let support_ce_full_gate_threshold = recognition_settings.support_ce_full_gate_threshold;
    let support_mlb_icon_threshold = recognition_settings.support_mlb_icon_threshold;
    let support_bond_icon_threshold = recognition_settings.support_bond_icon_threshold;
    let support_full_list_ocr_fallback = recognition_settings.support_full_list_ocr_fallback;
    let support_grand_mode = support_grand_mode.unwrap_or(false);
    let support_star_map_score_min = support_star_map_score_min.map(|score| score.min(62));
    let support_grand_star_map_score_min =
        support_grand_star_map_score_min.map(|score| score.min(16));
    let score_filter_configured = support_star_map_score_min.is_some()
        || (support_grand_mode && support_grand_star_map_score_min.is_some());

    let image_path = debug_image_path(&app);
    if !image_path.exists() {
        return Err("尚未截取画面，请先点击 截取画面".into());
    }

    let server = current_server(&server_state);
    let meta = load_servant_metadata_for_variant(
        &app,
        servant_id,
        server,
        servant_variant_key.as_deref(),
    )?;
    eprintln!(
        "[debug_find_supports] servant_id={servant_id} variant={:?} server={server} name={:?} np_names={:?} ce={:?} grand={:?}",
        servant_variant_key, meta.name, meta.np_names, craft_essence_id, grand_craft_essence_ids
    );

    ensure_debug_sidecar(&app, &debug_state, server)?;

    // Resolve the CE template up-front (outside the sidecar lock). A
    // missing or unconfigured CE just leaves `ce_template = None` so the
    // OCR pass still runs and the response carries no per-row CE info.
    let ce_template: Option<PathBuf> = craft_essence_id.and_then(|id| {
        let dir = resolve_ce_assets_dir(&app)?;
        let path = ce_card_path(&dir, id);
        if path.is_file() {
            Some(path)
        } else {
            eprintln!(
                "[debug_find_supports] CE template missing: {} (skipping CE verify)",
                path.display()
            );
            None
        }
    });
    let grand_ce_template_paths: [Option<PathBuf>; 3] = std::array::from_fn(|index| {
        grand_craft_essence_ids
            .and_then(|ids| ids[index])
            .and_then(|id| resolve_ce_assets_dir(&app).map(|dir| ce_card_path(&dir, id)))
    });

    let mut guard = debug_state.0.lock_or_recover();
    let client = guard
        .as_mut()
        .ok_or_else(|| "debug sidecar not initialized".to_string())?;
    let find_result: Result<FindSupportsResult, crate::screen::CvError> = client.find_supports(
        Some(&image_path),
        &meta.name,
        &meta.names,
        &meta.excluded_names,
        &meta.np_names,
        meta.require_np_match,
        true,
        support_full_list_ocr_fallback,
        false,
    );
    let release_result = client.release_ocr();
    let result = find_result?;
    release_result?;
    eprintln!(
        "[debug_find_supports] {} match(es), {} name cand(s), {} np cand(s), {} fragment(s)",
        result.supports.len(),
        result.diagnostics.name_candidates.len(),
        result.diagnostics.np_candidates.len(),
        result.diagnostics.fragment_count,
    );

    let template_path_str = ce_template
        .as_ref()
        .map(|p| p.to_string_lossy().to_string());

    let mut supports: Vec<DebugSupportRow> = Vec::with_capacity(result.supports.len());
    for (row_index, row) in result.supports.into_iter().enumerate() {
        if row.score_anchor.is_none() {
            eprintln!(
                "[debug_find_supports] row {} y={:.3} support row anchor missing",
                row_index + 1,
                row.row_region.y
            );
        }
        let ce = match (ce_template.as_deref(), ce_search_region(&row)) {
            (Some(template), Some(region)) => {
                let info = match client.verify_support_ce(
                    Some(&image_path),
                    region,
                    template,
                    support_ce_threshold,
                    SupportCeVerificationOptions {
                        mlb_required: craft_essence_mlb_required.unwrap_or(true),
                        grand_bond_ce_mode: None,
                        full_gate_threshold: support_ce_full_gate_threshold,
                        mlb_icon_threshold: support_mlb_icon_threshold,
                        bond_icon_threshold: support_bond_icon_threshold,
                    },
                ) {
                    Ok(result) => {
                        let effective_threshold = if result.threshold > 0.0 {
                            result.threshold
                        } else {
                            support_ce_threshold
                        };
                        eprintln!(
                            "[debug_find_supports] row y={:.3} CE score={:.3} threshold={:.2} -> {}",
                            row.row_region.y,
                            result.score,
                            effective_threshold,
                            if result.passed { "PASS" } else { "skip" },
                        );
                        if !result.artwork_checks.is_empty() {
                            eprintln!(
                                "[debug_find_supports] row y={:.3} CE variants: {} | {}",
                                row.row_region.y,
                                format_ce_artwork_checks(&result.artwork_checks),
                                runner::format_ce_verification_summary(
                                    &result.artwork_checks,
                                    &result.icon_checks
                                ),
                            );
                        }
                        DebugSupportCeInfo {
                            region,
                            score: result.score,
                            passed: result.passed,
                            artwork_checks: result.artwork_checks,
                            icon_checks: result.icon_checks,
                            threshold: effective_threshold,
                            template_path: template_path_str.clone(),
                            error: None,
                        }
                    }
                    Err(e) => {
                        eprintln!(
                            "[debug_find_supports] row y={:.3} CE verify failed: {e}",
                            row.row_region.y,
                        );
                        DebugSupportCeInfo {
                            region,
                            score: 0.0,
                            passed: false,
                            artwork_checks: Vec::new(),
                            icon_checks: Vec::new(),
                            threshold: support_ce_threshold,
                            template_path: template_path_str.clone(),
                            error: Some(e.to_string()),
                        }
                    }
                };
                Some(info)
            }
            _ => None,
        };
        let verify_grand_ce = |index: usize, region, template_path: &Path, mlb_required| {
            let template_path_str = Some(template_path.to_string_lossy().to_string());
            if template_path.is_file() {
                match client.verify_support_ce(
                    Some(&image_path),
                    region,
                    template_path,
                    support_ce_threshold,
                    SupportCeVerificationOptions {
                        mlb_required,
                        grand_bond_ce_mode: if index == 1 {
                            Some(
                                grand_bond_ce_mode
                                    .clone()
                                    .filter(|mode| !mode.trim().is_empty())
                                    .unwrap_or_else(|| "any".to_string()),
                            )
                        } else {
                            None
                        },
                        full_gate_threshold: support_ce_full_gate_threshold,
                        mlb_icon_threshold: support_mlb_icon_threshold,
                        bond_icon_threshold: support_bond_icon_threshold,
                    },
                ) {
                    Ok(result) => {
                        let effective_threshold = if result.threshold > 0.0 {
                            result.threshold
                        } else {
                            support_ce_threshold
                        };
                        if !result.artwork_checks.is_empty() {
                            eprintln!(
                                "[debug_find_supports] row y={:.3} Grand CE {} variants: {} | {}",
                                row.row_region.y,
                                index + 1,
                                format_ce_artwork_checks(&result.artwork_checks),
                                runner::format_ce_verification_summary(
                                    &result.artwork_checks,
                                    &result.icon_checks
                                ),
                            );
                        }
                        DebugSupportCeInfo {
                            region,
                            score: result.score,
                            passed: result.passed,
                            artwork_checks: result.artwork_checks,
                            icon_checks: result.icon_checks,
                            threshold: effective_threshold,
                            template_path: template_path_str,
                            error: result.error,
                        }
                    }
                    Err(e) => DebugSupportCeInfo {
                        region,
                        score: 0.0,
                        passed: false,
                        artwork_checks: Vec::new(),
                        icon_checks: Vec::new(),
                        threshold: support_ce_threshold,
                        template_path: template_path_str,
                        error: Some(e.to_string()),
                    },
                }
            } else {
                eprintln!(
                    "[debug_find_supports] grand CE template missing: {}",
                    template_path.display()
                );
                DebugSupportCeInfo {
                    region,
                    score: 0.0,
                    passed: false,
                    artwork_checks: Vec::new(),
                    icon_checks: Vec::new(),
                    threshold: support_ce_threshold,
                    template_path: template_path_str,
                    error: Some("礼装模板不存在".into()),
                }
            }
        };
        let grand_ces = inspect_grand_ces(
            &grand_ce_template_paths,
            [0, 1, 2].map(|index| runner::grand_ce_search_region(&row, index)),
            grand_craft_essence_mlb_required,
            verify_grand_ce,
        );
        let score_filter_reason = score_filter_configured
            .then(|| {
                runner::support_score_filter_mismatch(
                    &row,
                    support_grand_mode,
                    support_star_map_score_min,
                    support_grand_star_map_score_min,
                )
            })
            .flatten();
        let score_filter_passed = score_filter_configured.then_some(score_filter_reason.is_none());
        supports.push(DebugSupportRow {
            row,
            score_filter_passed,
            score_filter_reason,
            ce,
            grand_ces,
        });
    }

    Ok(DebugFindSupportsResult {
        supports,
        diagnostics: result.diagnostics,
        score_filter: DebugSupportScoreFilter {
            grand_mode: support_grand_mode,
            star_map_score_min: support_star_map_score_min,
            grand_star_map_score_min: support_grand_star_map_score_min,
        },
    })
}

#[cfg(test)]
mod grand_ce_tests {
    use super::*;

    fn inspect(
        slots: [Option<&str>; 3],
        flags: Option<[bool; 3]>,
        frame: [&str; 3],
        calls: &mut Vec<(usize, usize, bool)>,
    ) -> Vec<DebugSupportCeInfo> {
        let regions = [0, 1, 2].map(|i| runner::grand_ce_search_region_from_third_center(0.6, i));
        inspect_grand_ces(
            &slots.map(|slot| slot.map(PathBuf::from)),
            regions,
            flags,
            |slot, region, path, mlb_required| {
                let index = regions
                    .iter()
                    .position(|r| r.unwrap().y == region.y)
                    .unwrap();
                calls.push((slot, index, mlb_required));
                let passed = path == Path::new(frame[index]);
                DebugSupportCeInfo {
                    region,
                    score: if passed { 1.0 } else { 0.0 },
                    passed,
                    artwork_checks: vec![],
                    icon_checks: vec![],
                    threshold: 0.7,
                    template_path: Some(path.display().to_string()),
                    error: None,
                }
            },
        )
    }

    #[test]
    fn direct_hit_skips_swap_and_legacy_flags_never_require_bond_mlb() {
        let mut calls = vec![];
        let infos = inspect(
            [Some("A"), Some("Bond"), Some("B")],
            None,
            ["A", "Bond", "B"],
            &mut calls,
        );
        assert!(infos.iter().all(|info| info.passed));
        assert_eq!(calls, [(1, 1, false), (0, 0, true), (2, 2, true)]);
    }

    #[test]
    fn swapped_results_keep_slot_order_and_report_the_matching_regions() {
        let mut calls = vec![];
        let slots = [Some("A"), Some("Bond"), Some("B")];
        let infos = inspect(
            slots,
            Some([true, true, false]),
            ["B", "Bond", "A"],
            &mut calls,
        );
        assert_eq!(infos.len(), 3);
        for (slot, info) in infos.iter().enumerate() {
            assert_eq!(info.template_path.as_deref(), slots[slot]);
            assert!(info.passed);
            let region = runner::grand_ce_search_region_from_third_center(0.6, 2 - slot).unwrap();
            assert_eq!(info.region.y, region.y);
        }
        assert!(calls.ends_with(&[(0, 2, true), (2, 0, false)]));
    }

    #[test]
    fn single_outer_slot_reports_only_the_actual_match() {
        for slot in [0, 2] {
            let mut slots = [None; 3];
            slots[slot] = Some("A");
            let mut frame = [""; 3];
            frame[2 - slot] = "A";
            let infos = inspect(slots, None, frame, &mut vec![]);
            assert_eq!(infos.len(), 1);
            assert!(infos[0].passed);
            let region = runner::grand_ce_search_region_from_third_center(0.6, 2 - slot).unwrap();
            assert_eq!(infos[0].region.y, region.y);
        }
    }

    #[test]
    fn failed_pair_retains_direct_diagnostics_and_bond_failure_skips_swaps() {
        let mut calls = vec![];
        let infos = inspect(
            [Some("A"), None, Some("B")],
            None,
            ["C", "", "A"],
            &mut calls,
        );
        assert_eq!(infos.len(), 2);
        assert!(infos.iter().all(|info| !info.passed));
        assert!(infos[0].region.y < infos[1].region.y);

        calls.clear();
        let infos = inspect(
            [Some("A"), Some("Bond"), Some("B")],
            None,
            ["B", "C", "A"],
            &mut calls,
        );
        assert_eq!(infos.len(), 3);
        assert!(!infos[1].passed);
        assert_eq!(calls, [(1, 1, false), (0, 0, true), (2, 2, true)]);
    }
}
