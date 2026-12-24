//! Activity-page OCR, identity and cost readings.

use super::*;
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn area(x: f64, y: f64, w: f64, h: f64) -> NormRect {
    NormRect { x, y, w, h }
}
pub(super) fn canonical(text: &str) -> String {
    let normalized = text
        .replace('Ⅰ', "I")
        .replace('Ⅱ', "II")
        .replace('Ⅲ', "III")
        .replace('Ⅳ', "IV")
        .replace('Ⅴ', "V")
        .replace('Ⅵ', "VI")
        .replace('Ⅶ', "VII")
        .replace('Ⅷ', "VIII");
    crate::commands::automation::cn_nav::canonical_alnum(&normalized)
}
pub(super) fn unique(rows: &[OcrFragment], text: &str, bounds: NormRect) -> Option<Point> {
    let expected = canonical(text);
    let mut hits = rows.iter().filter(|r| {
        r.ocr_confidence >= 0.85
            && canonical(&r.text) == expected
            && r.region.x >= bounds.x
            && r.region.y >= bounds.y
            && r.region.x < bounds.x + bounds.w
            && r.region.y < bounds.y + bounds.h
    });
    let r = hits.next()?;
    hits.next().is_none().then_some(Point::new(
        r.region.x + r.region.w / 2.,
        r.region.y + r.region.h / 2.,
    ))
}
/// Match the genuine red `冠位戴冠战` entry banner on the CN Terminal list.
///
/// The CN Terminal can also display `"冠位戴冠战"` in two non-entry places:
/// 1. The top rotating news carousel (`x ≈ 0.535, w ≈ 0.176, h ≈ 0.098`).
/// 2. A promotional badge stamped on the right half of the `迦勒底之门` banner
///    (`x ≈ 0.806, w ≈ 0.123, h ≈ 0.072`).
///
/// Genuine red entry banners across 720p/1080p/1440p consistently have
/// `x ∈ [0.57, 0.72]`, `w >= 0.19`, `h >= 0.105` and never share a horizontal
/// banner band with `迦勒底之门`.
pub(super) fn terminal_grand_entry(rows: &[OcrFragment]) -> Option<Point> {
    let expected = canonical("冠位戴冠战");
    let chaldea_gate_ys: Vec<f64> = rows
        .iter()
        .filter(|r| {
            r.ocr_confidence >= 0.85
                && canonical(&r.text) == "迦勒底之门"
                && r.region.x >= 0.48
                && r.region.x < 0.85
                && r.region.y >= 0.12
                && r.region.y < 0.85
        })
        .map(|r| r.region.y + r.region.h / 2.)
        .collect();
    let mut hits = rows.iter().filter(|r| {
        if r.ocr_confidence < 0.85 || canonical(&r.text) != expected {
            return false;
        }
        let b = r.region;
        if !(b.x >= 0.57 && b.x <= 0.72 && b.y >= 0.12 && b.y < 0.85) {
            return false;
        }
        if b.w < 0.19 || b.h < 0.105 {
            return false;
        }
        let cy = b.y + b.h / 2.;
        !chaldea_gate_ys
            .iter()
            .any(|gate_y| (cy - gate_y).abs() <= 0.10)
    });
    let r = hits.next()?;
    hits.next().is_none().then_some(Point::new(
        r.region.x + r.region.w / 2.,
        r.region.y + r.region.h / 2.,
    ))
}
const GRAND_CLASS_CENTER: NormRect = NormRect {
    x: 0.03,
    y: 0.40,
    w: 0.30,
    h: 0.20,
};

fn canonical_grand_class(text: &str) -> String {
    canonical(text)
        .replace("魔木师", "魔术师")
        .replace("暗医者", "暗匿者")
}

pub(super) fn selected_grand_class(rows: &[OcrFragment], class: &str) -> bool {
    let expected = canonical_grand_class(class);
    let center = GRAND_CLASS_CENTER;
    !expected.is_empty()
        && rows
            .iter()
            .filter(|r| {
                r.ocr_confidence >= 0.85
                    && (center.x..center.x + center.w).contains(&r.region.x)
                    && (center.y..center.y + center.h).contains(&r.region.y)
                    && canonical_grand_class(&r.text) == expected
            })
            .count()
            == 1
}
pub(super) fn matches_grand_class_text(text: &str, class: &str) -> bool {
    // Compare the bracketed class only: 额外职阶I is a prefix of 额外职阶II.
    let label = text
        .split_once(['〔', '[', '【'])
        .and_then(|(_, rest)| rest.split_once(['〕', ']', '】']))
        .map_or(text, |(label, _)| label);
    let expected = canonical_grand_class(class);
    !expected.is_empty() && canonical_grand_class(label) == expected
}

pub(super) fn supplement_grand_class(
    rows: &mut Vec<OcrFragment>,
    grand: bool,
    target_class: Option<&str>,
    scan: impl FnOnce(NormRect) -> Result<Vec<OcrFragment>, String>,
) -> Result<(), String> {
    if grand
        && unique(rows, "挑战", area(0.65, 0.7, 0.3, 0.18)).is_some()
        && target_class.is_some_and(|class| !selected_grand_class(rows, class))
    {
        rows.extend(scan(GRAND_CLASS_CENTER)?);
    }
    Ok(())
}
pub(super) fn is_grand_list_row_text(text: &str) -> bool {
    let normalized = crate::commands::automation::cn_nav::normalize_cjk_ocr_variants(text);
    ["冠位钻研战", "冠位认定战", "冠位解放战"]
        .iter()
        .any(|prefix| {
            normalized.strip_prefix(prefix).is_some_and(|tail| {
                let tail = tail.trim();
                (tail.starts_with('〔') || tail.starts_with('[') || tail.starts_with('【'))
                    && (tail.contains('〕') || tail.contains(']') || tail.contains('】'))
            })
        })
}
pub(super) fn grand_difficulty_list(rows: &[OcrFragment]) -> bool {
    // The class carousel heading disappears after entering the difficulty list.
    // Identify that page by its own quest labels in the list, not the old header.
    rows.iter().any(|r| {
        r.ocr_confidence >= 0.85
            && r.region.x >= 0.47
            && r.region.x < 0.94
            && r.region.y >= 0.12
            && r.region.y < 0.89
            && is_grand_list_row_text(&r.text)
    })
}

pub(in crate::commands::automation) fn quantity(rows: &[OcrFragment], label: &str) -> Option<u32> {
    let label = canonical(label);
    let mut labels = rows
        .iter()
        .filter(|r| r.ocr_confidence >= 0.88 && canonical(&r.text) == label);
    let row = labels.next()?;
    if labels.next().is_some() || row.region.h <= 0. {
        return None;
    }
    let mut numbers = rows
        .iter()
        .filter(|r| {
            r.ocr_confidence >= 0.88
                && r.region.x > row.region.x + row.region.w
                // Broad OCR can merge vertically adjacent cost 0 and owned 9
                // into a confident "09". A quantity must fit one label line;
                // top-edge proximity alone would incorrectly accept it as 9.
                && r.region.h > 0.
                && r.region.h <= row.region.h * 1.6
                && (r.region.y + r.region.h / 2. - row.region.y - row.region.h / 2.)
                    .abs()
                    <= row.region.h * 0.4
        })
        .filter_map(|r| r.text.trim().parse::<u32>().ok());
    let number = numbers.next()?;
    numbers.next().is_none().then_some(number)
}
#[derive(Debug, PartialEq, Eq)]
pub(super) enum CostReadError {
    /// Dialog is present ("任务开始" visible), but title or numeric cost rows
    /// could not be read on this frame (e.g. mid-fade-in animation with
    /// background quest-list bleed). Safe to wait for a strictly newer frame.
    Unreadable(String),
    /// Dialog title, AP/storm-pod cost, or held stock was positively read and
    /// contradicts the selected quest or entering requirements. Fail immediately.
    ConfirmedMismatch(String),
}

#[derive(Debug, PartialEq, Eq)]
struct GrandQuestTitle {
    kind: &'static str,
    class_label: String,
    suffix: Option<String>,
}

fn is_valid_grand_class(s: &str) -> bool {
    matches!(
        s,
        "剑士"
            | "弓兵"
            | "枪兵"
            | "骑兵"
            | "魔术师"
            | "暗匿者"
            | "狂战士"
            | "额外职阶"
            | "额外职阶I"
            | "额外职阶II"
    )
}

fn is_valid_roman_tier(s: &str) -> bool {
    matches!(s, "I" | "II" | "III" | "IV" | "V" | "VI" | "VII" | "VIII")
}

/// Parse a complete, valid CN Grand quest title into `(kind, class, suffix)`.
///
/// Any corrupted Roman suffix (e.g. `V1`, `Vl`, `VI|`), missing difficulty tier
/// on `冠位钻研战`, garbled class name (e.g. `魔木师`), missing Extra element
/// (`地`/`火`/`水`/`风`), or trailing bleed text returns `None` so fade-in OCR
/// glitches wait as `Unreadable` rather than raising a false mismatch.
fn parse_grand_quest_title(text: &str) -> Option<GrandQuestTitle> {
    let normalized = crate::commands::automation::cn_nav::normalize_cjk_ocr_variants(text);
    let trimmed = normalized.trim();
    let (kind, rest) = ["冠位钻研战", "冠位认定战", "冠位解放战"]
        .into_iter()
        .find_map(|prefix| trimmed.strip_prefix(prefix).map(|r| (prefix, r)))?;
    let rest = rest.trim_start();
    let open = rest.chars().next()?;
    if !matches!(open, '〔' | '[' | '【') {
        return None;
    }
    let after_open = &rest[open.len_utf8()..];
    let close_idx = after_open.find(['〕', ']', '】'])?;
    let inner = &after_open[..close_idx];
    if inner.contains(['〔', '[', '【'])
        || inner
            .chars()
            .any(|c| !c.is_alphanumeric() && !c.is_whitespace())
    {
        return None;
    }
    let class_label = canonical(inner);
    if !is_valid_grand_class(&class_label) {
        return None;
    }
    let close_char = after_open[close_idx..].chars().next()?;
    let tail_raw = after_open[close_idx + close_char.len_utf8()..].trim();
    if kind != "冠位钻研战" {
        return tail_raw.is_empty().then_some(GrandQuestTitle {
            kind,
            class_label,
            suffix: None,
        });
    }
    if tail_raw.is_empty() {
        return None;
    }
    let (elem_prefix, roman_raw) = if class_label.starts_with("额外职阶") {
        let first = tail_raw.chars().next()?;
        if !matches!(first, '地' | '火' | '水' | '风') {
            return None;
        }
        (Some(first), tail_raw[first.len_utf8()..].trim_start())
    } else {
        (None, tail_raw)
    };
    if roman_raw.is_empty()
        || !roman_raw
            .chars()
            .all(|c| matches!(c, 'Ⅰ' | 'Ⅱ' | 'Ⅲ' | 'Ⅳ' | 'Ⅴ' | 'Ⅵ' | 'Ⅶ' | 'Ⅷ' | 'I' | 'V'))
    {
        return None;
    }
    let roman = canonical(roman_raw);
    if !is_valid_roman_tier(&roman) {
        return None;
    }
    let suffix = match elem_prefix {
        Some(elem) => format!("{elem}{roman}"),
        None => roman,
    };
    Some(GrandQuestTitle {
        kind,
        class_label,
        suffix: Some(suffix),
    })
}

/// Parse the Grand quest confirmation-dialog title from ALL high-confidence
/// header fragments inside `title_bounds`.
///
/// - A single box must parse cleanly as a complete `GrandQuestTitle`.
/// - Multiple boxes are accepted ONLY when they form one vertically aligned,
///   horizontally adjacent split title (e.g. `冠位钻研战〔弓兵〕` + `Ⅵ`) with
///   no contradictory trailing or competing tokens. If a complete title box
///   coexists with another token in `title_bounds` (e.g. `冠位钻研战〔术阶〕VI`
///   plus detached `VII`), this returns `None` (`Unreadable`) rather than
///   blindly accepting the single box.
fn parse_grand_dialog_header(candidates: &[&OcrFragment]) -> Option<GrandQuestTitle> {
    match candidates {
        [] => None,
        [only] => parse_grand_quest_title(&only.text),
        many => {
            let mut sorted = many.to_vec();
            sorted.sort_by(|a, b| {
                a.region
                    .x
                    .partial_cmp(&b.region.x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let min_cy = sorted
                .iter()
                .map(|r| r.region.y + r.region.h / 2.0)
                .fold(f64::INFINITY, f64::min);
            let max_cy = sorted
                .iter()
                .map(|r| r.region.y + r.region.h / 2.0)
                .fold(f64::NEG_INFINITY, f64::max);
            if max_cy - min_cy > 0.035 {
                return None;
            }
            for pair in sorted.windows(2) {
                let prev_right = pair[0].region.x + pair[0].region.w;
                let gap = pair[1].region.x - prev_right;
                if !(-0.02..=0.14).contains(&gap) {
                    return None;
                }
            }
            // Reject if any individual fragment already contains a complete Grand title
            // alongside extra header fragments (prevents contradictory `[VI, VII]` bypasses).
            if sorted
                .iter()
                .any(|r| parse_grand_quest_title(&r.text).is_some())
            {
                return None;
            }
            let joined = sorted
                .iter()
                .map(|r| r.text.trim())
                .collect::<Vec<_>>()
                .join(" ");
            parse_grand_quest_title(&joined)
        }
    }
}

pub(super) fn cost_checked(
    rows: &[OcrFragment],
    quest: &ActivityQuest,
    entering: bool,
) -> Result<Option<ActivityPreview>, CostReadError> {
    let confirm = unique(rows, "任务开始", area(0.5, 0.65, 0.3, 0.2));
    if confirm.is_none() {
        return Ok(None);
    }
    let title_bounds = area(0.2, 0.10, 0.6, 0.13);
    let expected_grand = (quest.kind == "grand")
        .then(|| parse_grand_quest_title(&quest.title))
        .flatten();
    let title_candidates: Vec<&OcrFragment> = rows
        .iter()
        .filter(|r| {
            let non_empty = if expected_grand.is_some() {
                // Keep punctuation/pipe noise like `|` or `!` for Grand quests so a
                // detached broken stroke cannot be stripped into a false clean match.
                !r.text.trim().is_empty()
            } else {
                !canonical(&r.text).is_empty()
            };
            r.ocr_confidence >= 0.85
                && non_empty
                && r.region.x >= title_bounds.x
                && r.region.y >= title_bounds.y
                && r.region.x < title_bounds.x + title_bounds.w
                && r.region.y < title_bounds.y + title_bounds.h
        })
        .collect();
    if let Some(ref expected) = expected_grand {
        // For Grand quests, inspect ALL fragments inside `title_bounds` together
        // so contradictory siblings (e.g. `[VI, VII]`) or corrupted tiers (`V1`)
        // fail closed as Unreadable while distinct valid tiers (`VI` vs `VII`)
        // fail immediately on frame 1 as ConfirmedMismatch.
        match parse_grand_dialog_header(&title_candidates) {
            Some(actual) if &actual == expected => {}
            Some(_) => {
                return Err(CostReadError::ConfirmedMismatch(
                    "任务开始弹窗的关卡与所选活动不一致".to_string(),
                ));
            }
            None => {
                return Err(CostReadError::Unreadable(
                    "任务开始弹窗的关卡与所选活动不一致".to_string(),
                ));
            }
        }
    } else if unique(rows, &quest.title, title_bounds).is_none() {
        let expected_title = canonical(&quest.title);
        let confirmed_different_quest = match title_candidates.as_slice() {
            [only] => {
                let cand = canonical(&only.text);
                only.region.x >= 0.25 && only.region.w >= 0.12 && !expected_title.contains(&cand)
            }
            _ => false,
        };
        let msg = "任务开始弹窗的关卡与所选活动不一致".to_string();
        return Err(if confirmed_different_quest {
            CostReadError::ConfirmedMismatch(msg)
        } else {
            CostReadError::Unreadable(msg)
        });
    }
    let ap_opt = quantity(rows, "AP消耗");
    let has_pod_label = rows.iter().any(|r| canonical(&r.text) == "风暴罐消耗");
    let pods_opt = if has_pod_label {
        quantity(rows, "风暴罐消耗")
    } else if quest.kind == "grand" || quest.storm_pods > 0 {
        None
    } else {
        Some(0)
    };
    let held_storm_pods = quantity(rows, "风暴罐持有");

    // Check every positively-read cost/stock field BEFORE treating a missing
    // sibling row as transiently unreadable, so a confirmed AP mismatch,
    // storm-pod cost mismatch, or insufficient held stock against the confirmed
    // entry quote always fails on frame 1 even if another row is still fading in.
    if entering {
        if let Some(ap) = ap_opt {
            if ap != quest.ap {
                return Err(CostReadError::ConfirmedMismatch(
                    "活动入场费用与原关记录不一致，请重新定位预览".into(),
                ));
            }
        }
        if let Some(storm_pods) = pods_opt {
            if storm_pods > quest.storm_pods {
                return Err(CostReadError::ConfirmedMismatch(
                    "活动入场费用与原关记录不一致，请重新定位预览".into(),
                ));
            }
        }
        if held_storm_pods.is_some_and(|n| n < pods_opt.unwrap_or(quest.storm_pods)) {
            return Err(CostReadError::ConfirmedMismatch(
                "风暴罐数量不足或未能读取，已保留费用预览".into(),
            ));
        }
    }

    let ap = ap_opt.ok_or_else(|| CostReadError::Unreadable("未能核对活动入场 AP".into()))?;
    let storm_pods = match pods_opt {
        Some(n) => n,
        None if has_pod_label => {
            return Err(CostReadError::Unreadable("未能核对风暴罐费用".into()));
        }
        None => {
            return Err(CostReadError::Unreadable(
                "未能核对风暴罐费用，已保留入场预览".into(),
            ));
        }
    };
    if entering && storm_pods > 0 && held_storm_pods.is_none() {
        return Err(CostReadError::Unreadable(
            "风暴罐数量不足或未能读取，已保留费用预览".into(),
        ));
    }
    Ok(Some(ActivityPreview {
        ap,
        storm_pods,
        held_storm_pods,
        confirm_point: confirm,
        ..preview(quest, true)
    }))
}

#[cfg(test)]
pub(super) fn cost(
    rows: &[OcrFragment],
    quest: &ActivityQuest,
    entering: bool,
) -> Result<Option<ActivityPreview>, String> {
    cost_checked(rows, quest, entering).map_err(|e| match e {
        CostReadError::Unreadable(msg) | CostReadError::ConfirmedMismatch(msg) => msg,
    })
}
/// A raid observation is local to one frame. Never infer a missing tier or
/// pick a "nearest" title. A readable sibling only permits a list scroll.
#[derive(Debug, PartialEq)]
pub(crate) enum RaidList {
    Target(Point),
    Siblings(String),
    Defeated,
    WrongAp,
    /// Title and AP are readable, but the pair does not yet authorize input.
    NeedsTierEvidence,
    Unreadable,
    Outside,
}

// Keep punctuation: slashes distinguish counters from levels, and both
// kinds of star are meaningful in the CN difficulty column.
fn raid_compact_text(text: &str) -> String {
    crate::commands::automation::cn_nav::normalize_cjk_ocr_variants(text)
        .chars()
        .map(crate::commands::automation::cn_nav::fold_full_width)
        .filter(|c| !c.is_whitespace())
        .collect()
}

fn raid_ap_prompt(rows: &[OcrFragment]) -> bool {
    static MASTER_AP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:行动力[0-9]+(?:/[0-9]+)*|",
            r"(?:完全回复剩余|距离下一次回复剩余)(?:[0-9]+:?[0-9]{2}(?::?[0-9]{2})?)?)$"
        ))
        .unwrap()
    });
    // Only the full-screen AP check joins these two unrelated HUD lines.
    // Modal arbitration, revive checks and button vetoes see the original frame.
    let candidates: Vec<_> = rows
        .iter()
        .filter(|r| {
            !(r.region.x < 0.36
                && r.region.y >= 0.88
                && MASTER_AP.is_match(&raid_compact_text(&r.text)))
        })
        .cloned()
        .collect();
    crate::runner::contains_ap_recovery_prompt(&candidates)
}

/// The weekly mission badge has a fixed place on the terminal HUD and says
/// nothing about the quest. Its stacked lines are misread in a new way on almost
/// every frame, so the raid pages never look at text lying entirely inside it. A
/// dialog is still caught by its title, body and other buttons.
fn in_weekly_badge(b: NormRect) -> bool {
    b.x >= 0.368 && b.x + b.w <= 0.472 && b.y >= 0.752 && b.y + b.h <= 0.865
}

fn raid_unknown_button(row: &OcrFragment) -> bool {
    static WEEKLY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            // PP-OCRv6 can merge the two stacked lines of the blue 周常任务 HUD
            // pill (e.g. 完常任务7I7, 完常任77, 完常任7IT7, 完里常任务77) and
            // read the thin yellow slash in 2/7 as 1, I, l, T or |.
            r"^(?:(?:周|完里?|同)?(?:常任务?|任务)(?:完成)?[0-9/lIT|]*|",
            r"完成[0-9/lIT|]{1,6}|已?全部完成|",
            r"剩余[0-9]+(?:日|天|小时|时|分))$"
        ))
        .unwrap()
    });
    static PLAQUE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?i)Lostbelt-?(?:No\.?[1-7]|NO_?No\.?)$").unwrap());
    let b = row.region;
    let center = b.x + b.w / 2.;
    let button = (0.32..0.58).contains(&center) && (0.65..0.84).contains(&b.y) && b.x < 0.47;
    // A panned plaque can overlap the badge. Neither exception authorizes a tap.
    let badge = (0.36..0.47).contains(&b.x) && (0.72..=0.86).contains(&b.y);
    if !button && !badge {
        return false;
    }
    let text = raid_compact_text(&row.text);
    !(PLAQUE.is_match(&text) || badge && WEEKLY.is_match(&text))
}

pub(crate) fn raid_obscured(rows: &[OcrFragment]) -> bool {
    raid_obscured_reason(rows).is_some()
}

pub(super) fn raid_obscured_reason(rows: &[OcrFragment]) -> Option<String> {
    use crate::commands::automation::cn_nav::{arbitrate_cn_modal_from_unified, CnModalDecision};
    let rows: &[OcrFragment] = &rows
        .iter()
        .filter(|r| !in_weekly_badge(r.region))
        .cloned()
        .collect::<Vec<_>>();
    match arbitrate_cn_modal_from_unified(None, rows) {
        CnModalDecision::None => {}
        CnModalDecision::PauseDanger { kind, .. } => return Some(format!("modal({kind:?})")),
        _ => return Some("modal".into()),
    }
    if raid_ap_prompt(rows) {
        return Some("ap_recovery".into());
    }
    if crate::runner::contains_defeat_revive_prompt(rows) {
        return Some("defeat_revive".into());
    }
    rows.iter().find_map(|r| {
        raid_row_veto(r).map(|reason| {
            format!(
                "{reason}({:.16}@{:.3},{:.3})",
                canonical(&r.text),
                r.region.x,
                r.region.y
            )
        })
    })
}

fn raid_row_veto(r: &OcrFragment) -> Option<&'static str> {
    let text = canonical(&r.text);
    if text.is_empty() || (text == "关闭" && r.region.x < 0.16 && r.region.y < 0.12) {
        return None;
    }
    let reason = if [
        "确认",
        "确定",
        "取消",
        "关闭",
        "重试",
        "决定",
        "任务开始",
        "是",
        "否",
        "返回标题",
        "OK",
        "提示",
        "注意",
        "公告",
        "未知弹窗",
    ]
    .contains(&text.as_str())
    {
        "button"
    } else if [
        "果实",
        "圣晶石",
        "令咒",
        "复活",
        "续关",
        "撤退",
        "是否",
        "回复AP",
        "AP回复",
        "通信错误",
    ]
    .iter()
    .any(|s| text.contains(s))
    {
        "warning"
    } else if raid_unknown_button(r) {
        "unknown_button"
    } else {
        return None;
    };
    Some(reason)
}

pub(crate) fn raid_map_chrome(rows: &[OcrFragment]) -> (bool, bool) {
    let close = unique(rows, "关闭", area(0., 0., 0.16, 0.12)).is_some();
    let menu = rows.iter().any(|r| {
        r.ocr_confidence >= 0.85
            && r.region.x >= 0.80
            && r.region.y >= 0.83
            && matches!(canonical(&r.text).as_str(), "菜单" | "MENU" | "菜单MENU")
    });
    (close, menu)
}

fn raid_ap(rows: &[OcrFragment], y: f64, next: f64) -> Option<u32> {
    let mut costs = rows.iter().filter_map(|r| {
        if !(0.47..0.94).contains(&r.region.x)
            || r.region.y <= y
            || r.region.y >= next.min(y + 0.18)
        {
            return None;
        }
        let text = raid_compact_text(&r.text);
        let amount = text.strip_prefix("AP")?;
        Some(
            (r.ocr_confidence >= 0.88 && amount.bytes().all(|c| c.is_ascii_digit()))
                .then(|| amount.parse().ok())
                .flatten(),
        )
    });
    let amount = costs.next()??;
    costs.next().is_none().then_some(amount)
}

enum PairEvidence {
    Verified,
    Missing,
    Conflict,
}

/// A pair can appear in either direction. Only trust the titles if all
/// observations fit their order and at least one rules out the reverse.
fn raid_pair_evidence(
    rows: &[OcrFragment],
    siblings: &[(f64, usize)],
    boundaries: &[f64],
) -> PairEvidence {
    // PP-OCRv6 may split off 推荐 and join the neighboring column label.
    static LEVEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:推荐)?(?:等级|(?i:lv)\.?)([0-9]+)([★*]*)(?:倾向|倾问|职阶)?$").unwrap()
    });
    let levels = [(100, 0), (100, 1), (100, 2), (100, 3), (110, 3), (120, 3)];
    let mut claimed_fits = true;
    let mut swapped_fits = true;
    for (&(top, rank), &(_, swapped_rank)) in siblings.iter().zip(siblings.iter().rev()) {
        let bottom = boundaries
            .iter()
            .copied()
            .filter(|y| *y > top)
            .fold(top + 0.18, f64::min);
        for row in rows.iter().filter(|r| {
            (0.47..0.96).contains(&r.region.x)
                && (top..bottom).contains(&r.region.y)
                && r.ocr_confidence >= 0.85
        }) {
            let text = raid_compact_text(&row.text);
            let Some(parts) = LEVEL.captures(&text) else {
                continue;
            };
            let Ok(read_lv) = parts[1].parse::<u32>() else {
                continue;
            };
            let star_count = parts[2].chars().count();
            let solid_stars = parts[2].matches('★').count();
            let has_ascii_star = parts[2].contains('*');
            // A count containing '*' is a lower bound since OCR can drop stars.
            let fits = |(lv, stars): (u32, usize)| {
                read_lv == lv
                    && star_count <= stars
                    && (has_ascii_star || solid_stars == 0 || solid_stars == stars)
            };
            claimed_fits &= fits(levels[rank]);
            swapped_fits &= fits(levels[swapped_rank]);
        }
    }
    match (claimed_fits, swapped_fits) {
        (false, _) => PairEvidence::Conflict,
        (true, false) => PairEvidence::Verified,
        (true, true) => PairEvidence::Missing,
    }
}

pub(crate) fn raid_list(rows: &[OcrFragment], title: &str, expected_ap: u32) -> RaidList {
    if raid_obscured(rows) {
        return RaidList::Unreadable;
    }
    let expected = canonical(title);
    let tiers = "ζεδγβα";
    let prefix = expected.strip_suffix(|c: char| tiers.contains(c));
    let tree = prefix
        .and_then(|p| p.strip_suffix("追忆战"))
        .filter(|s| !s.is_empty());
    let mut siblings = Vec::new();
    let mut target = None;
    let mut defeated = false;
    let mut target_identity = false;
    let mut other_tree = false;
    let mut boundary = Vec::new();
    for row in rows {
        let b = row.region;
        if !(0.47..0.96).contains(&b.x) || !(0.10..0.93).contains(&b.y) {
            continue;
        }
        let name = canonical(&row.text);
        if name.contains("追忆战") || name.contains("决断战") {
            boundary.push(b.y);
        }
        let mut marker = false;
        if let Some(tree) = tree {
            if name == tree && row.ocr_confidence >= 0.85 {
                target_identity = true;
            }
            for label in ["追忆战", "决断战", "已击退", "讨伐完成", "剩余0"] {
                let Some((owner, rest)) = name.split_once(label) else {
                    continue;
                };
                if label == "剩余0" && !matches!(rest, "" | "体" | "次") {
                    continue;
                }
                if row.ocr_confidence < 0.85 {
                    return RaidList::Unreadable;
                }
                if !owner.is_empty() {
                    if owner == tree {
                        target_identity = true;
                    } else {
                        other_tree = true;
                    }
                }
                marker = label != "追忆战";
                break;
            }
        }
        defeated |= marker;
        if let Some(suffix) = prefix.and_then(|p| name.strip_prefix(p)) {
            let Some(rank) = tiers.chars().position(|c| suffix == c.to_string()) else {
                return RaidList::Unreadable;
            };
            if row.ocr_confidence < 0.85 {
                return RaidList::Unreadable;
            }
            siblings.push((b.y, rank));
        }
        if name == expected {
            if target.is_some() || row.ocr_confidence < 0.85 || !(0.12..0.89).contains(&b.y) {
                return RaidList::Unreadable;
            }
            target = Some(b);
        }
    }
    if other_tree && (defeated || target.is_none()) {
        return if target_identity {
            RaidList::Unreadable
        } else {
            RaidList::Outside
        };
    }
    siblings.sort_by(|a, b| a.0.total_cmp(&b.0));
    if !siblings
        .windows(2)
        .all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1)
        && !siblings
            .windows(2)
            .all(|w| w[0].0 < w[1].0 && w[0].1 > w[1].1)
    {
        return RaidList::Unreadable;
    }
    let cost = |y| {
        raid_ap(
            rows,
            y,
            boundary
                .iter()
                .copied()
                .filter(|b| *b > y)
                .fold(1., f64::min),
        )
    };
    let target_ap = target.and_then(|b| cost(b.y));
    // While the original row is visible but ambiguous, even a simultaneous
    // defeat label must wait for a fresh list before disabling the schedule.
    if target_ap == Some(expected_ap) && siblings.len() == 2 {
        match raid_pair_evidence(rows, &siblings, &boundary) {
            PairEvidence::Verified => {}
            PairEvidence::Missing => return RaidList::NeedsTierEvidence,
            PairEvidence::Conflict => return RaidList::Unreadable,
        }
    }
    if defeated {
        return if target_identity {
            RaidList::Defeated
        } else {
            RaidList::Unreadable
        };
    }
    if let Some(b) = target {
        return match target_ap {
            Some(ap) if ap == expected_ap => {
                RaidList::Target(Point::new(b.x + b.w / 2., b.y + b.h / 2.))
            }
            Some(_) => RaidList::WrongAp,
            None => RaidList::Unreadable,
        };
    }
    if siblings.is_empty() {
        return RaidList::Outside;
    }
    if !siblings.iter().any(|(y, _)| cost(*y) == Some(expected_ap)) {
        return RaidList::Unreadable;
    }
    RaidList::Siblings(
        siblings
            .iter()
            .map(|(y, rank)| format!("{rank}@{:.0}", y * 40.))
            .collect::<Vec<_>>()
            .join("|"),
    )
}

pub(super) fn preview(q: &ActivityQuest, dialog: bool) -> ActivityPreview {
    ActivityPreview {
        quest_id: q.quest_id,
        title: q.title.clone(),
        war: q.war.clone(),
        ap: q.ap,
        storm_pods: q.storm_pods,
        confirmation_required: dialog,
        message: if dialog {
            "已核对活动入场费用，尚未确认".into()
        } else {
            "已定位活动关卡，尚未进入".into()
        },
        servant_box_full: false,
        held_storm_pods: None,
        confirm_point: None,
    }
}
/// During limited events an "活动报酬 Reward" button replaces the top-right
/// "终端" title text, so also accept bottom-right "菜单" + top-left "通知".
pub(super) fn is_cn_terminal(
    terminal_title: bool,
    terminal_menu: bool,
    top: &[OcrFragment],
) -> bool {
    terminal_title || (terminal_menu && unique(top, "通知", area(0., 0., 0.14, 0.12)).is_some())
}

/// Safely exit an accidental non-target pre-battle `队伍确认` screen or its
/// centered `编制限制` notice modal (e.g. if the screen was left on a 5 AP
/// certification quest) without ever pressing start or touching AP/SQ dialogs.
pub(super) fn prebattle_leave_point(
    rows: &[OcrFragment],
    top: &[OcrFragment],
    team_confirm_screen: bool,
) -> Option<Point> {
    let has_formation_restriction = unique(rows, "编制限制", area(0.32, 0.08, 0.36, 0.14))
        .is_some()
        || unique(rows, "编成限制", area(0.32, 0.08, 0.36, 0.14)).is_some();
    if has_formation_restriction {
        if let Some(close) = unique(rows, "关闭", area(0.35, 0.72, 0.30, 0.16)) {
            return Some(close);
        }
    }
    let on_team_confirm =
        team_confirm_screen || unique(rows, "队伍确认", area(0.70, 0., 0.30, 0.12)).is_some();
    if on_team_confirm {
        return unique(top, "返回", area(0., 0., 0.14, 0.12));
    }
    None
}

/// A battle keeps these labels in its top right corner, also during animations.
pub(super) fn in_battle(rows: &[OcrFragment]) -> bool {
    let corner = area(0.5, 0., 0.5, 0.2);
    ["战斗场次", "敌方单位", "回合数"]
        .iter()
        .filter(|label| unique(rows, label, corner).is_some())
        .count()
        >= 2
}

/// Before entry, a bound raid can start from its own support or team page. Both
/// return to the quest list for free. A dialog over either page blocks this.
pub(super) fn raid_prebattle_leave(view: &View) -> Option<Point> {
    // Ordinary labels here look like unknown buttons to the map, and the bottom
    // toolbar has its own 确认 (特效详情). No dialog reaches down to the toolbar.
    let rows: Vec<_> = view
        .rows
        .iter()
        .filter(|r| r.region.y < 0.89 && raid_row_veto(r) != Some("unknown_button"))
        .cloned()
        .collect();
    if raid_obscured(&rows) {
        return None;
    }
    if view.support {
        return view.leave;
    }
    unique(&view.rows, "队伍确认", area(0.70, 0., 0.30, 0.12))?;
    view.leave
}

/// Safely exit a benign non-target Terminal subpage (`迦勒底之门` with top-left
/// `关闭`) back to Terminal without touching any quest or modal.
pub(super) fn chaldea_gate_leave_point(rows: &[OcrFragment], top: &[OcrFragment]) -> Option<Point> {
    unique(rows, "迦勒底之门", area(0.70, 0., 0.30, 0.12))?;
    unique(top, "关闭", area(0., 0., 0.14, 0.12))
}

/// Top-left OCR is only needed to confirm event-active Terminal ("通知"),
/// leave enhancement/pre-battle/Chaldea-Gate menus, or back out of an unrelated Grand difficulty list.
pub(super) fn needs_top_ocr(
    terminal_title: bool,
    terminal_menu: bool,
    bond: bool,
    enhancement: bool,
    rows: &[OcrFragment],
    target_title: Option<&str>,
) -> bool {
    if (!terminal_title && terminal_menu) || bond || enhancement {
        return true;
    }
    if unique(rows, "队伍确认", area(0.70, 0., 0.30, 0.12)).is_some()
        || unique(rows, "迦勒底之门", area(0.70, 0., 0.30, 0.12)).is_some()
    {
        return true;
    }
    let grand = unique(rows, "冠位戴冠战", area(0.72, 0., 0.28, 0.12)).is_some();
    let grand_list = grand_difficulty_list(rows);
    if !(grand || grand_list) {
        return false;
    }
    let has_cost = unique(rows, "任务开始", area(0.5, 0.65, 0.3, 0.2)).is_some();
    let has_challenge = unique(rows, "挑战", area(0.65, 0.7, 0.3, 0.18)).is_some();
    let has_target = target_title
        .is_some_and(|title| unique(rows, title, area(0.47, 0.12, 0.47, 0.77)).is_some());
    !has_cost && !has_challenge && !has_target
}

fn ap_recovery_close_area() -> NormRect {
    area(0.35, 0.78, 0.30, 0.16)
}

pub(super) fn ap_recovery_close_point(rows: &[OcrFragment]) -> Option<Point> {
    let bounds = ap_recovery_close_area();
    let r = rows.iter().find(|row| row.text.trim() == "关闭")?.region;
    // unique() checks the top left; require the entire text box inside the crop.
    let fits = r.w > 0.
        && r.h > 0.
        && r.x + r.w <= bounds.x + bounds.w
        && r.y + r.h <= bounds.y + bounds.h;
    // Observed on 1440p captures where the crop clips a background banner
    // below and to the right of 关闭. Ignore only that low-confidence corner
    // fragment regardless of resolution; never ignore another button.
    let labels = rows.iter().filter(|row| {
        let b = row.region;
        let corner = b.y >= r.y + r.h && b.x >= r.x + r.w;
        !(corner && row.ocr_confidence < 0.85 && row.text.trim() == "CA")
    });
    if !fits || labels.count() != 1 {
        return None;
    }
    unique(rows, "关闭", bounds)
}

pub(super) const RAID_AP_PAUSED: &str = "出现 AP 恢复弹窗，已暂停柱子战定位";

/// A popup cannot expose a quest row or a navigation button behind it.
pub(super) enum ActivityReading {
    Page(View),
    ApRecovery(Option<Point>),
}

impl ActivityReading {
    pub(super) fn into_page(self) -> Result<View, String> {
        match self {
            Self::Page(view) => Ok(view),
            Self::ApRecovery(_) => Err(RAID_AP_PAUSED.into()),
        }
    }
}

pub(super) fn read(
    cv: &mut SidecarClient,
    frame: Option<&Path>,
    target: Option<&ActivityQuest>,
    inspect_ap_close: bool,
) -> Result<ActivityReading, String> {
    let target_title = target.map(|q| q.title.as_str());
    let detected_screen = cv.detect(frame)?;
    let raid = target.is_some_and(|q| q.kind == "raid");
    if detected_screen == Screen::SupportSelect {
        let leave = if raid {
            let corner = area(0., 0., 0.14, 0.12);
            unique(&cv.ocr_region(frame, corner)?.fragments, "返回", corner)
        } else {
            None
        };
        return Ok(ActivityReading::Page(View {
            rows: Vec::new(),
            support: true,
            terminal: false,
            grand: false,
            back: None,
            leave,
            down: None,
            up: None,
        }));
    }
    if raid && detected_screen == Screen::APRecovery {
        let close = if inspect_ap_close {
            let rows = cv.ocr_region(frame, ap_recovery_close_area())?.fragments;
            ap_recovery_close_point(&rows)
        } else {
            None
        };
        return Ok(ActivityReading::ApRecovery(close));
    }
    let team_confirm_screen = detected_screen == Screen::TeamConfirm;
    let probe = |cv: &mut SidecarClient, screen, key| {
        cv.find_element_by_name(frame, screen, key)
            .map(|m| m.found.then_some(Point::new(m.x, m.y)))
            .map_err(|e| e.to_string())
    };
    let terminal_title = probe(cv, "Enhancement", "terminalTitle")?.is_some();
    let terminal_menu = probe(cv, "Enhancement", "terminalMenu")?.is_some();
    let bond = probe(cv, "Enhancement", "bondTitle")?.is_some();
    let enhancement = probe(cv, "ServantEnhancement", "detect")?.is_some()
        || probe(cv, "Enhancement", "synthesisMenuTitle")?.is_some();
    let mut rows = cv
        .ocr_activity(
            frame,
            if raid {
                area(0., 0., 1., 1.)
            } else {
                area(0.14, 0., 0.86, 0.88)
            },
            target_title,
        )?
        .fragments;
    let top = if team_confirm_screen
        || needs_top_ocr(
            terminal_title,
            terminal_menu,
            bond,
            enhancement,
            &rows,
            target_title,
        ) {
        cv.ocr_region(frame, area(0., 0., 0.14, 0.12))?.fragments
    } else {
        Vec::new()
    };
    let terminal = is_cn_terminal(terminal_title, terminal_menu, &top);
    let grand = unique(&rows, "冠位戴冠战", area(0.72, 0., 0.28, 0.12)).is_some();
    supplement_grand_class(
        &mut rows,
        grand,
        target.and_then(|q| q.war.lines().last()),
        |roi| Ok(cv.ocr_region(frame, roi)?.fragments),
    )?;
    let back = unique(&top, "返回", area(0., 0., 0.14, 0.12))
        .or_else(|| unique(&top, "关闭", area(0., 0., 0.14, 0.12)));
    let leave = if bond || enhancement {
        probe(cv, "ServantEnhancement", "backToEnhancementMenu")?.or(back)
    } else {
        prebattle_leave_point(&rows, &top, team_confirm_screen)
            .or_else(|| chaldea_gate_leave_point(&rows, &top))
    };
    let down = if grand {
        probe(cv, "ActivityNavigation", "grandDown")?
    } else {
        None
    };
    let up = if grand {
        probe(cv, "ActivityNavigation", "grandUp")?
    } else {
        None
    };
    Ok(ActivityReading::Page(View {
        rows,
        support: false,
        terminal,
        grand,
        back,
        leave,
        down,
        up,
    }))
}
