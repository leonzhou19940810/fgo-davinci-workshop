//! Support craft-essence configuration, search geometry, and verification diagnostics.

use super::*;

pub(crate) fn ordinary_support_ce_ids(config: &RunConfig) -> Vec<u32> {
    let mut ids = Vec::new();
    for id in config
        .support_craft_essence_ids
        .iter()
        .copied()
        .chain(config.support_craft_essence_id)
    {
        if !ids.contains(&id) {
            ids.push(id);
        }
        if ids.len() == 10 {
            break;
        }
    }
    ids
}

pub(crate) fn grand_ce_mlb_required(flags: [bool; 3], slot: usize) -> bool {
    // Bond CEs only exist at max limit break, including legacy all-true profiles.
    slot != 1 && flags[slot]
}

pub(crate) fn grand_support_ce_ids(config: &RunConfig, index: usize) -> Vec<u32> {
    let limit = if index == 1 { 1 } else { 10 };
    let mut ids = Vec::new();
    for id in config.support_grand_craft_essence_id_lists[index]
        .iter()
        .copied()
        .chain(config.support_grand_craft_essence_ids[index])
    {
        if !ids.contains(&id) {
            ids.push(id);
        }
        if ids.len() == limit {
            break;
        }
    }
    ids
}

/// Ordinary support CE thumbnails occupy a narrow strip at the lower-left
/// of the row. The confirm button anchor gives a stable vertical reference
/// even when OCR row bounds vary; x is fixed because CE thumbnails stay in
/// the left column. The window includes a small margin around the rendered
/// CE image while excluding the servant portrait.
pub(crate) const SUPPORT_CE_X: f64 = 0.030;
pub(crate) const SUPPORT_CE_W: f64 = 0.145;
pub(crate) const SUPPORT_CE_H: f64 = 0.080;
pub(crate) const SUPPORT_CE_CENTER_FROM_BUTTON_TOP_Y: f64 = 0.188;
/// Grand support rows show three CE strips in a fixed left-side column.
/// Their vertical position tracks the right-side "助战编队确认" panel in
/// Grand support rows. The panel's top edge is cleaner than the score
/// badge because it has no overflowing numeric text.
pub(crate) const SUPPORT_GRAND_CE_X: f64 = 0.172;
pub(crate) const SUPPORT_GRAND_CE_W: f64 = 0.124;
pub(crate) const SUPPORT_GRAND_CE_H: f64 = 0.064;
pub(crate) const SUPPORT_GRAND_CE_GAP: f64 = 0.000;
pub(crate) const SUPPORT_GRAND_CE_THIRD_CENTER_FROM_BUTTON_TOP_Y: f64 = 0.180;
pub(crate) const SUPPORT_GRAND_CE_THIRD_CENTER_FROM_PANEL_TOP_Y: f64 = 0.220;

pub(crate) fn format_ce_artwork_checks(checks: &[SupportCeArtworkCheck]) -> String {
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

fn ce_artwork_variant_label(variant: &str) -> &str {
    match variant {
        "full" => "完整匹配",
        "center" => "中间匹配",
        "top_right" => "右上匹配",
        other => other,
    }
}

fn ce_icon_check_label(kind: &str) -> &str {
    match kind {
        "mlb" => "满破图标",
        "grandBond" | "grandBondNp" => "牵绊图标",
        other => other,
    }
}

pub(crate) fn format_ce_verification_summary(
    artwork_checks: &[SupportCeArtworkCheck],
    icon_checks: &[SupportCeIconCheck],
) -> String {
    let selected_region_kind = artwork_checks
        .iter()
        .find(|check| check.selected)
        .map(|check| check.region_kind.as_str());
    let artwork_parts = artwork_checks
        .iter()
        .filter(|check| {
            selected_region_kind
                .map(|region_kind| check.region_kind == region_kind)
                .unwrap_or(true)
        })
        .map(|check| {
            format!(
                "{}（{:.2}/{:.2}）",
                ce_artwork_variant_label(&check.variant),
                check.score,
                check.threshold
            )
        });
    let icon_parts = icon_checks.iter().map(|check| {
        format!(
            "{}（{:.2}/{:.2}）",
            ce_icon_check_label(&check.kind),
            check.score,
            check.threshold
        )
    });
    artwork_parts
        .chain(icon_parts)
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SupportCeMismatch {
    pub(super) reason: String,
    pub(super) debug_summary: Option<String>,
}

impl SupportCeMismatch {
    fn new(reason: String, debug_summary: Option<String>) -> Self {
        Self {
            reason,
            debug_summary,
        }
    }

    pub(super) fn reason_only(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            debug_summary: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn reason(&self) -> &str {
        &self.reason
    }

    #[cfg(test)]
    pub(crate) fn debug_summary(&self) -> Option<&str> {
        self.debug_summary.as_deref()
    }
}

pub(crate) fn mismatch_from_ce_result(
    label: &str,
    result: &SupportCeVerificationResult,
    effective_threshold: f64,
) -> Option<SupportCeMismatch> {
    if result.passed {
        return None;
    }
    let summary = format_ce_verification_summary(&result.artwork_checks, &result.icon_checks);
    let debug_summary = (!summary.is_empty()).then(|| format!("{label}：{summary}"));
    let reason = if result.score < effective_threshold {
        format!("{label} 不匹配")
    } else if !result.full_gate_passed {
        let hint = format!(
            "当完整匹配不满足且中间匹配或右上匹配满足时，要求完整匹配至少为 {:.2}，可在设置调整",
            result.full_gate_threshold
        );
        format!(
            "{label} 完整匹配不足（{:.2}/{:.2}）：{hint}",
            result.full_gate_score, result.full_gate_threshold
        )
    } else if let Some(check) = result.icon_checks.iter().find(|check| !check.passed) {
        let kind = match check.kind.as_str() {
            "mlb" => "满破图标",
            "grandBond" => "通常效果（原始牵绊）图标",
            "grandBondNp" => "自充 50%（冠位连接）图标",
            other => other,
        };
        format!("{label} {kind}不匹配")
    } else {
        format!("{label} 不匹配")
    };
    Some(SupportCeMismatch::new(reason, debug_summary))
}

/// Project the ordinary CE strip from the row's right-side confirm-button
/// anchor. Extracted as a pure helper so its normalized geometry can be
/// tested independently from OCR and device state.
pub(crate) fn ce_search_region(confirm_button: NormRect) -> NormRect {
    NormRect {
        x: SUPPORT_CE_X,
        y: confirm_button.y + SUPPORT_CE_CENTER_FROM_BUTTON_TOP_Y - SUPPORT_CE_H / 2.0,
        w: SUPPORT_CE_W,
        h: SUPPORT_CE_H,
    }
}

pub(crate) fn grand_ce_search_region_from_third_center(
    third_center_y: f64,
    slot: usize,
) -> Option<NormRect> {
    if slot >= 3 {
        return None;
    }
    let pitch = SUPPORT_GRAND_CE_H + SUPPORT_GRAND_CE_GAP;
    let center_y = third_center_y - (2 - slot) as f64 * pitch;
    Some(NormRect {
        x: SUPPORT_GRAND_CE_X,
        y: center_y - SUPPORT_GRAND_CE_H / 2.0,
        w: SUPPORT_GRAND_CE_W,
        h: SUPPORT_GRAND_CE_H,
    })
}

pub(crate) fn grand_bond_ce_mode_wire(
    slot_index: usize,
    mode: SupportGrandBondCeMode,
) -> Option<String> {
    if slot_index != 1 {
        return None;
    }
    Some(match mode {
        SupportGrandBondCeMode::Any => "any".to_string(),
        SupportGrandBondCeMode::Bond => "bond".to_string(),
        SupportGrandBondCeMode::BondNp => "bondNp".to_string(),
    })
}

pub(crate) fn grand_ce_search_region(row: &SupportRowMatch, slot: usize) -> Option<NormRect> {
    let third_center_y = row
        .score_anchor
        .as_ref()
        .map(|anchor| {
            let offset = if anchor.h <= 0.075 {
                SUPPORT_GRAND_CE_THIRD_CENTER_FROM_BUTTON_TOP_Y
            } else {
                SUPPORT_GRAND_CE_THIRD_CENTER_FROM_PANEL_TOP_Y
            };
            anchor.y + offset
        })
        .unwrap_or_else(|| {
            let r = row.row_region;
            r.y + r.h + 0.13
        });
    grand_ce_search_region_from_third_center(third_center_y, slot)
}

#[cfg(test)]
mod grand_bond_wire_tests {
    use super::*;

    #[test]
    fn grand_bond_icon_failures_name_the_selected_effect() {
        for (kind, effect) in [
            ("grandBond", "通常效果（原始牵绊）"),
            ("grandBondNp", "自充 50%（冠位连接）"),
        ] {
            let result = serde_json::from_value(serde_json::json!({
                "score": 0.9, "passed": false,
                "iconChecks": [{
                    "kind": kind, "templateKey": kind,
                    "region": {"x": 0.1, "y": 0.2, "w": 0.1, "h": 0.1},
                    "score": 0.4, "threshold": 0.7, "passed": false
                }]
            }))
            .unwrap();
            let mismatch = mismatch_from_ce_result("冠位礼装 2", &result, 0.65).unwrap();
            assert_eq!(mismatch.reason(), format!("冠位礼装 2 {effect}图标不匹配"));
        }
    }

    #[test]
    fn legacy_all_true_mlb_flags_only_apply_to_non_bond_slots() {
        assert_eq!(
            [0, 1, 2].map(|i| grand_ce_mlb_required([true; 3], i)),
            [true, false, true]
        );
        assert!(!grand_ce_mlb_required([false; 3], 0));
    }

    #[test]
    fn grand_bond_slot_always_sends_bond_mode_including_any() {
        assert_eq!(
            grand_bond_ce_mode_wire(1, SupportGrandBondCeMode::Any).as_deref(),
            Some("any")
        );
        assert_eq!(
            grand_bond_ce_mode_wire(1, SupportGrandBondCeMode::Bond).as_deref(),
            Some("bond")
        );
        assert_eq!(
            grand_bond_ce_mode_wire(1, SupportGrandBondCeMode::BondNp).as_deref(),
            Some("bondNp")
        );
        for slot in [0, 2] {
            for mode in [
                SupportGrandBondCeMode::Any,
                SupportGrandBondCeMode::Bond,
                SupportGrandBondCeMode::BondNp,
            ] {
                assert_eq!(grand_bond_ce_mode_wire(slot, mode), None);
            }
        }
    }
}
