//! Incremental declarative Safe Modal Registry for CN automation flows.
//!
//! Policy (incremental migration — do NOT rewrite legacy modal functions en masse):
//! - Any NEW safe read-only / optional-cancel modal MUST be declared as an entry
//!   in [`SAFE_MODAL_REGISTRY`] accompanied by a fixture/unit regression test.
//! - Legacy modal handlers in `runner::results::modals` migrate here only when
//!   touched by a real bug fix; calendar opt-in (`日历提醒订阅`) is unified here.
//! - Structural safety invariant: ANY danger/spend/revive/AP/maintenance/error
//!   marker in `body_fragments` or `title_fragments` (at ANY OCR confidence,
//!   including Traditional/CJK OCR variants, backed by `minScore = 0.0` safety
//!   re-scan in `cn_nav::probe_cn_modal_with_fragments`) ALWAYS vetoes safe
//!   dismissal so no safe rule can ever tap through a dangerous prompt.

use crate::screen::ocr_text::canonical_alnum;
use super::{fragments_in_rect, STORY_OPTIONAL_LEFT_BUTTON_AREA};
use crate::runner::STORY_INFO_MODAL_BUTTON_AREA;
use crate::screen::{NormRect, OcrFragment, Point};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SafeModalAction {
    /// Non-completion read-only notice dismissed via centered `关闭`.
    /// Must NOT be treated as quest/battle completion evidence.
    DismissSafeNotice,
    /// Optional non-spending opt-in modal dismissed strictly via left `取消`.
    DismissOptionalCancel,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SafeModalRule {
    pub(crate) id: &'static str,
    pub(crate) action: SafeModalAction,
    /// At least one marker must appear in normalized high-confidence title/body text.
    pub(crate) title_or_body_any: &'static [&'static str],
    /// Exact canonical label required on the unique dismiss button (`关闭` or `取消`).
    pub(crate) button_label: &'static str,
    /// Normalized screen area where the unique dismiss button must reside.
    pub(crate) button_area: NormRect,
    /// Minimum OCR confidence for matching title/body text.
    pub(crate) min_text_conf: f64,
    /// Minimum OCR confidence for matching the unique dismiss button.
    pub(crate) min_button_conf: f64,
    /// When true, reject if any other action button (`决定`/`确定`/`开始`/`是`/`兑换` etc.)
    /// appears anywhere inside `button_area` at confidence >= 0.50.
    pub(crate) forbid_other_actions: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RegisteredModalMatch {
    pub(crate) rule_id: &'static str,
    pub(crate) action: SafeModalAction,
    pub(crate) point: Point,
}

/// Global veto markers checked at ANY OCR confidence (`>= 0.0`) after CJK variant
/// normalization and ASCII uppercasing. If ANY marker appears in body or title
/// fragments, EVERY rule in [`SAFE_MODAL_REGISTRY`] and non-exempt legacy info
/// modals are unconditionally vetoed.
pub(crate) const GLOBAL_DANGER_FORBIDDEN_MARKERS: &[&str] = &[
    "AP",
    "恢复",
    "回复",
    "圣晶石",
    "令咒",
    "苹果",
    "果实",
    "树苗",
    "体力",
    "行动",
    "败北",
    "战败",
    "失败",
    "全灭",
    "续关",
    "是否续关",
    "继续战斗",
    "是否继续",
    "复活",
    "撤退",
    "购买",
    "消耗",
    "消费",
    "使用道具",
    "重试",
    "通信",
    "错误",
    "维护",
    "出击不可",
    "无法出击",
    "编制需符合",
    "编成不足",
    "人数不足",
    "道具自动使用",
    "自动使用设定",
];

/// Scoped danger markers for verified pre-battle strategy tips (`攻略提示` etc.),
/// which may legitimately mention `"视为败北"` in gimmick explanations, while
/// still forbidding any spend/revive/AP/network/error wording at `>= 0.0` conf
/// after CJK variant normalization.
pub(crate) const STRATEGY_TIP_FORBIDDEN_MARKERS: &[&str] = &[
    "圣晶石",
    "令咒",
    "苹果",
    "果实",
    "树苗",
    "续关",
    "是否续关",
    "继续战斗",
    "是否继续",
    "复活",
    "撤退",
    "购买",
    "消耗",
    "消费",
    "使用道具",
    "AP恢复",
    "恢复AP",
    "行动力回复",
    "通信错误",
    "维护",
    "出击不可",
    "无法出击",
    "道具自动使用",
    "自动使用设定",
];

/// Scoped danger markers for verified reward receipts (`领取结果` / `礼物领取结果` /
/// `报酬领取结果`), which may legitimately list received `圣晶石` or `果实`,
/// while still forbidding any explicit spend/revive/AP/network/error wording
/// (`消耗`/`使用圣晶石`/`使用令咒` etc.) at `>= 0.0` conf after CJK normalization.
pub(crate) const REWARD_RECEIPT_FORBIDDEN_MARKERS: &[&str] = &[
    "续关",
    "是否续关",
    "继续战斗",
    "是否继续",
    "复活",
    "撤退",
    "购买",
    "消耗",
    "消费",
    "使用圣晶石",
    "使用1个圣晶石",
    "使用令咒",
    "使用果实",
    "使用苹果",
    "使用道具",
    "AP恢复",
    "恢复AP",
    "行动力回复",
    "通信错误",
    "维护",
    "出击不可",
    "无法出击",
    "道具自动使用",
    "自动使用设定",
];

const OTHER_ACTION_BUTTONS: &[&str] = &[
    "决定",
    "确定",
    "确认",
    "开始",
    "开启",
    "购买",
    "交换",
    "兑换",
    "是",
    "否",
    "取消",
    "任务开始",
];

/// Declarative registry of verified safe CN modals.
/// New safe modals belong here with unit + fixture coverage.
pub(crate) const SAFE_MODAL_REGISTRY: &[SafeModalRule] = &[
    SafeModalRule {
        id: "cn_read_only_guide_notice_close",
        action: SafeModalAction::DismissSafeNotice,
        title_or_body_any: &["活动期间通知", "活动公告", "功能介绍", "玩法说明", "操作说明"],
        button_label: "关闭",
        button_area: STORY_INFO_MODAL_BUTTON_AREA,
        min_text_conf: 0.85,
        min_button_conf: 0.90,
        forbid_other_actions: true,
    },
    // Opens over the terminal on the first login of a day. It only lists what
    // has already been put into the present box.
    SafeModalRule {
        id: "cn_login_bonus_close",
        action: SafeModalAction::DismissSafeNotice,
        title_or_body_any: &["连续登录奖励"],
        button_label: "关闭",
        button_area: STORY_INFO_MODAL_BUTTON_AREA,
        min_text_conf: 0.85,
        min_button_conf: 0.90,
        forbid_other_actions: true,
    },
    SafeModalRule {
        id: "cn_optional_calendar_reminder_cancel",
        action: SafeModalAction::DismissOptionalCancel,
        title_or_body_any: &["日历提醒订阅功能已实装", "日历提醒订阅", "活动日历提醒订阅"],
        button_label: "取消",
        button_area: STORY_OPTIONAL_LEFT_BUTTON_AREA,
        min_text_conf: 0.85,
        min_button_conf: 0.90,
        forbid_other_actions: false,
    },
];

fn joined_canonical_upper(fragments: &[OcrFragment], min_conf: f64) -> String {
    fragments
        .iter()
        .filter(|f| f.ocr_confidence >= min_conf)
        .map(|f| canonical_alnum(&f.text))
        .collect::<String>()
        .to_uppercase()
}

fn contains_any_marker(
    body_fragments: &[OcrFragment],
    title_fragments: &[OcrFragment],
    markers: &[&str],
) -> bool {
    let body_all = joined_canonical_upper(body_fragments, 0.0);
    let title_all = joined_canonical_upper(title_fragments, 0.0);
    markers
        .iter()
        .any(|marker| body_all.contains(marker) || title_all.contains(marker))
}

/// Returns true if ANY global danger/spend/revive/error marker appears in either
/// `body_fragments` or `title_fragments` at any confidence (`>= 0.0`).
pub(crate) fn contains_global_modal_danger(
    body_fragments: &[OcrFragment],
    title_fragments: &[OcrFragment],
) -> bool {
    contains_any_marker(body_fragments, title_fragments, GLOBAL_DANGER_FORBIDDEN_MARKERS)
}

pub(crate) fn contains_strategy_tip_danger(
    body_fragments: &[OcrFragment],
    title_fragments: &[OcrFragment],
) -> bool {
    contains_any_marker(body_fragments, title_fragments, STRATEGY_TIP_FORBIDDEN_MARKERS)
}

pub(crate) fn contains_reward_receipt_danger(
    body_fragments: &[OcrFragment],
    title_fragments: &[OcrFragment],
) -> bool {
    contains_any_marker(
        body_fragments,
        title_fragments,
        REWARD_RECEIPT_FORBIDDEN_MARKERS,
    )
}

pub(crate) fn is_verified_reward_receipt_header(title_fragments: &[OcrFragment]) -> bool {
    title_fragments.iter().any(|f| {
        if f.ocr_confidence < 0.90 || f.region.y >= 0.22 {
            return false;
        }
        let canon = canonical_alnum(&f.text);
        matches!(canon.as_str(), "领取结果" | "礼物领取结果" | "报酬领取结果")
    })
}

/// Returns true if `button_fragments` contains ANY non-dismiss action button
/// (`决定`/`确定`/`开始`/`兑换`/`购买` etc., normalized via CJK variants so
/// Traditional `兌換`/`開始`/`決定` are caught uniformly) at confidence `>= 0.50`.
pub(crate) fn has_other_action_button(
    button_fragments: &[OcrFragment],
    allowed_label: &str,
) -> bool {
    let target = canonical_alnum(allowed_label);
    button_fragments.iter().any(|f| {
        if f.ocr_confidence < 0.50 {
            return false;
        }
        let canon = canonical_alnum(&f.text);
        canon != target && OTHER_ACTION_BUTTONS.contains(&canon.as_str())
    })
}

/// Returns true when the modal matches any registered `DismissSafeNotice` marker
/// (e.g. `玩法说明` / `功能介绍` / `活动公告`), used so registered non-completion
/// notices take precedence over legacy generic info rules and never fall through
/// into `DismissInfo` / `completion_seen` if vetoed (e.g. by a dual button).
pub(crate) fn matches_registered_safe_notice_text(
    body_fragments: &[OcrFragment],
    title_fragments: &[OcrFragment],
) -> bool {
    SAFE_MODAL_REGISTRY
        .iter()
        .filter(|rule| rule.action == SafeModalAction::DismissSafeNotice)
        .any(|rule| {
            let title_text = joined_canonical_upper(title_fragments, rule.min_text_conf);
            let body_text = joined_canonical_upper(body_fragments, rule.min_text_conf);
            rule.title_or_body_any.iter().any(|marker| {
                let norm = canonical_alnum(marker).to_uppercase();
                !norm.is_empty() && (title_text.contains(&norm) || body_text.contains(&norm))
            })
        })
}

fn match_unique_button(
    candidates: &[OcrFragment],
    rule: &SafeModalRule,
) -> Option<Point> {
    let scoped = fragments_in_rect(candidates, rule.button_area);
    let target_label = canonical_alnum(rule.button_label);
    if rule.forbid_other_actions && has_other_action_button(&scoped, rule.button_label) {
        return None;
    }
    let mut matched = scoped.iter().filter(|f| {
        f.ocr_confidence >= rule.min_button_conf && canonical_alnum(&f.text) == target_label
    });
    let btn = matched.next()?;
    matched.next().is_none().then_some(Point::new(
        btn.region.x + btn.region.w / 2.0,
        btn.region.y + btn.region.h / 2.0,
    ))
}

/// Evaluate [`SAFE_MODAL_REGISTRY`] against partitioned modal OCR fragments.
/// Strictly returns `None` whenever [`contains_global_modal_danger`] is true.
pub(crate) fn evaluate_registered_safe_modals(
    body_fragments: &[OcrFragment],
    title_fragments: &[OcrFragment],
    center_button_fragments: &[OcrFragment],
    left_button_fragments: &[OcrFragment],
) -> Option<RegisteredModalMatch> {
    if contains_global_modal_danger(body_fragments, title_fragments) {
        return None;
    }

    for rule in SAFE_MODAL_REGISTRY {
        let title_text = joined_canonical_upper(title_fragments, rule.min_text_conf);
        let body_text = joined_canonical_upper(body_fragments, rule.min_text_conf);
        if title_text.is_empty() && body_text.is_empty() {
            continue;
        }
        let text_matched = rule.title_or_body_any.iter().any(|marker| {
            let norm = canonical_alnum(marker).to_uppercase();
            !norm.is_empty() && (title_text.contains(&norm) || body_text.contains(&norm))
        });
        if !text_matched {
            continue;
        }

        let button_pool = match rule.action {
            SafeModalAction::DismissSafeNotice => center_button_fragments,
            SafeModalAction::DismissOptionalCancel => left_button_fragments,
        };
        if let Some(point) = match_unique_button(button_pool, rule) {
            return Some(RegisteredModalMatch {
                rule_id: rule.id,
                action: rule.action,
                point,
            });
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::HashSet;

    fn frag(text: &str, x: f64, y: f64, conf: f64) -> OcrFragment {
        OcrFragment {
            text: text.to_string(),
            region: NormRect {
                x,
                y,
                w: 0.16,
                h: 0.06,
            },
            ocr_confidence: conf,
        }
    }

    #[test]
    fn registry_rules_satisfy_structural_hygiene_invariants() {
        let mut ids = HashSet::new();
        for rule in SAFE_MODAL_REGISTRY {
            assert!(!rule.id.is_empty());
            assert!(ids.insert(rule.id), "duplicate modal rule id: {}", rule.id);
            assert!(
                !rule.title_or_body_any.is_empty(),
                "rule {} must declare at least one title/body marker",
                rule.id
            );
            assert!(
                matches!(rule.button_label, "关闭" | "取消"),
                "safe modal rule {} may only tap 关闭 or 取消, got {}",
                rule.id,
                rule.button_label
            );
            assert!(rule.min_text_conf >= 0.85, "rule {} text conf too low", rule.id);
            assert!(
                rule.min_button_conf >= 0.90,
                "rule {} button conf too low",
                rule.id
            );
            for marker in rule.title_or_body_any {
                let norm = canonical_alnum(marker).to_uppercase();
                assert!(
                    !GLOBAL_DANGER_FORBIDDEN_MARKERS.iter().any(|d| norm.contains(d)),
                    "safe rule {} marker {:?} overlaps global danger marker",
                    rule.id,
                    marker
                );
            }
        }
    }

    #[test]
    fn registered_guide_notice_matches_simplified_and_cjk_variant_ocr() {
        let title = vec![frag("功能介紹", 0.42, 0.14, 0.96)];
        let body = vec![frag("可点击右上角查看说明", 0.32, 0.40, 0.95)];
        let close = vec![frag("關閉", 0.42, 0.78, 0.97)];
        let matched = evaluate_registered_safe_modals(&body, &title, &close, &[])
            .expect("expected registered guide notice match");
        assert_eq!(matched.rule_id, "cn_read_only_guide_notice_close");
        assert_eq!(matched.action, SafeModalAction::DismissSafeNotice);
        assert!((matched.point.x - 0.50).abs() < 1e-6);
        assert!((matched.point.y - 0.81).abs() < 1e-6);
    }

    #[test]
    fn registered_single_close_rejects_other_action_buttons_including_cjk_variants_and_duplicates() {
        let title = vec![frag("玩法说明", 0.42, 0.14, 0.96)];
        for other_btn in ["决定", "兌换", "兑换", "開始", "購買"] {
            let with_other = vec![
                frag("关闭", 0.36, 0.78, 0.97),
                frag(other_btn, 0.48, 0.78, 0.60),
            ];
            assert_eq!(
                evaluate_registered_safe_modals(&[], &title, &with_other, &[]),
                None,
                "dual button with {other_btn:?} must be rejected"
            );
        }

        let duplicate_close = vec![
            frag("关闭", 0.36, 0.78, 0.97),
            frag("关闭", 0.48, 0.78, 0.97),
        ];
        assert_eq!(
            evaluate_registered_safe_modals(&[], &title, &duplicate_close, &[]),
            None
        );
    }

    #[test]
    fn low_confidence_and_traditional_danger_markers_veto_every_safe_rule() {
        let title = vec![frag("玩法说明", 0.42, 0.14, 0.99)];
        let close = vec![frag("关闭", 0.42, 0.78, 0.99)];
        let cancel = vec![frag("取消", 0.24, 0.76, 0.99)];

        for (danger, conf) in [
            ("聖晶石", 0.35),
            ("敗北", 0.35),
            ("恢復AP", 0.35),
            ("道具自动使用设定", 0.35),
            ("購買", 0.35),
            ("是否继续战斗", 0.60),
            ("是否繼續戰鬥", 0.40),
        ] {
            let body = vec![frag(danger, 0.30, 0.45, conf)];
            assert_eq!(
                evaluate_registered_safe_modals(&body, &title, &close, &cancel),
                None,
                "danger text {danger:?} at {conf} conf must veto registered safe rules"
            );
        }
    }

    proptest! {
        #[test]
        fn prop_global_danger_markers_always_veto_every_registered_safe_rule(
            danger_idx in 0usize..GLOBAL_DANGER_FORBIDDEN_MARKERS.len(),
            rule_idx in 0usize..SAFE_MODAL_REGISTRY.len(),
            danger_conf in 0.0f64..1.0f64,
            in_title in any::<bool>(),
        ) {
            let danger = GLOBAL_DANGER_FORBIDDEN_MARKERS[danger_idx];
            let rule = &SAFE_MODAL_REGISTRY[rule_idx];
            let safe_marker = rule.title_or_body_any[0];

            let mut title = vec![frag(safe_marker, 0.42, 0.14, 0.99)];
            let mut body = vec![frag("普通说明文本", 0.32, 0.42, 0.99)];
            if in_title {
                title.push(frag(danger, 0.42, 0.22, danger_conf));
            } else {
                body.push(frag(danger, 0.32, 0.50, danger_conf));
            }
            let close = vec![frag("关闭", 0.42, 0.78, 0.99)];
            let cancel = vec![frag("取消", 0.24, 0.76, 0.99)];

            prop_assert_eq!(
                evaluate_registered_safe_modals(&body, &title, &close, &cancel),
                None
            );
        }
    }
}
