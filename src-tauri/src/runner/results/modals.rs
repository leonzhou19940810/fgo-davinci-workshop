use super::*;

pub(crate) const STORY_INFO_MODAL_TITLE_AREA: crate::screen::NormRect = crate::screen::NormRect {
    x: 0.22,
    y: 0.08,
    w: 0.56,
    h: 0.58,
};
pub(crate) const STORY_INFO_MODAL_BUTTON_AREA: crate::screen::NormRect = crate::screen::NormRect {
    x: 0.35,
    y: 0.72,
    w: 0.30,
    h: 0.19,
};
pub(crate) const STORY_AUTO_FORMATION_BUTTON_AREA: crate::screen::NormRect =
    crate::screen::NormRect {
        x: 0.56,
        y: 0.77,
        w: 0.30,
        h: 0.15,
    };
pub(crate) const STORY_AUTO_FORMATION_HEADER_AREA: crate::screen::NormRect =
    crate::screen::NormRect {
        x: 0.35,
        y: 0.00,
        w: 0.35,
        h: 0.16,
    };
pub(crate) const STORY_AUTO_FORMATION_APPLY_AREA: crate::screen::NormRect =
    crate::screen::NormRect {
        x: 0.80,
        y: 0.84,
        w: 0.20,
        h: 0.16,
    };
/// Screen body above the bottom story dialogue box, read to rule out modals.
pub(crate) const STORY_DIALOGUE_BODY_AREA: crate::screen::NormRect = crate::screen::NormRect {
    x: 0.18,
    y: 0.16,
    w: 0.64,
    h: 0.68,
};
/// Inside the bottom dialogue text box, clear of the `记录` / `自动` controls
/// on the right, so advancing a line never toggles auto-play or opens the log.
pub(crate) const STORY_DIALOGUE_ADVANCE: Point = Point::new(0.40, 0.87);
/// Title band of the centred `是否跳过该段剧情？` confirmation.
pub(crate) const STORY_SKIP_CONFIRM_BODY_AREA: crate::screen::NormRect =
    crate::screen::NormRect {
        x: 0.22,
        y: 0.34,
        w: 0.56,
        h: 0.18,
    };
/// First, second, and third option coordinates of an in-story branch choice
/// (covering both 2-option and 3-option pre-battle buff/story prompts).
pub(crate) const STORY_CHOICE_POINTS: [Point; 3] = [
    Point::new(0.50, 0.30),
    Point::new(0.50, 0.46),
    Point::new(0.50, 0.60),
];

/// Detect a safe informational story/map modal (such as `编成限制`, `新地点开放`,
/// or body-only notices like `在「市中心」出现了特别观光关卡。`) that has a
/// single centered `关闭` dismiss button. Strictly rejects any AP / SQ /
/// Command Spell / defeat / spending / error / hard-restriction dialog.
pub(crate) fn story_info_modal_close_button(
    title_rows: &[crate::screen::OcrFragment],
    button_rows: &[crate::screen::OcrFragment],
) -> Option<Point> {
    let joined_title: String = title_rows
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined_title.is_empty() {
        return None;
    }
    let is_strategy_tip_header = title_rows.iter().any(|f| {
        if f.ocr_confidence < 0.90 || f.region.y >= 0.22 {
            return false;
        }
        let canon: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        matches!(
            canon.as_str(),
            "攻略提示" | "战斗提示" | "关卡提示" | "关卡情报" | "特攻情报" | "活动加成"
        )
    });
    let is_reward_receipt_header = title_rows.iter().any(|f| {
        if f.ocr_confidence < 0.90 || f.region.y >= 0.22 {
            return false;
        }
        let canon: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        matches!(canon.as_str(), "领取结果" | "礼物领取结果" | "报酬领取结果")
    });
    if is_strategy_tip_header || is_reward_receipt_header {
        const HEADER_SAFE_MODAL_FORBIDDEN: [&str; 14] = [
            "圣晶石",
            "令咒",
            "苹果",
            "果实",
            "续关",
            "撤退",
            "购买",
            "消费",
            "AP恢复",
            "恢复AP",
            "通信错误",
            "维护",
            "出击不可",
            "无法出击",
        ];
        const REWARD_RECEIPT_FORBIDDEN: [&str; 10] = [
            "续关",
            "撤退",
            "购买",
            "消费",
            "AP恢复",
            "恢复AP",
            "通信错误",
            "维护",
            "出击不可",
            "无法出击",
        ];
        let upper = joined_title.to_uppercase();
        let forbidden: &[&str] = if is_reward_receipt_header {
            &REWARD_RECEIPT_FORBIDDEN
        } else {
            &HEADER_SAFE_MODAL_FORBIDDEN
        };
        if forbidden.iter().any(|m| upper.contains(m)) {
            return None;
        }
    } else {
        const FORBIDDEN_TITLE_MARKERS: [&str; 26] = [
            "AP",
            "恢复",
            "圣晶石",
            "令咒",
            "苹果",
            "果实",
            "体力",
            "行动",
            "败北",
            "失败",
            "撤退",
            "购买",
            "消耗",
            "消费",
            "复活",
            "重试",
            "通信",
            "错误",
            "维护",
            "出击不可",
            "无法出击",
            "编制需符合",
            "编成不足",
            "人数不足",
            "道具自动使用设定",
            "自动使用设定",
        ];
        if FORBIDDEN_TITLE_MARKERS
            .iter()
            .any(|m| joined_title.to_uppercase().contains(m))
        {
            return None;
        }
    }
    const SAFE_INFO_TITLE_MARKERS: [&str; 36] = [
        "编成限制",
        "编成条件",
        "编制限制",
        "出击限制",
        "编队限制",
        "提示",
        "确认",
        "关卡情报",
        "活动加成",
        "特攻情报",
        "注意",
        "开放",
        "解锁",
        "新地点",
        "新关卡",
        "报酬",
        "出现",
        "特别观光",
        "剧情",
        "主线",
        "幸福",
        "任务",
        "关卡",
        "达成",
        "获得",
        "暂时加入",
        "正式加入",
        "限定加入",
        "领取结果",
        "统一领取",
        "活动道具兑换中",
        "活动道具兌换中",
        "已可进行兑换",
        "已可进行兌换",
        "已可兑换",
        "已可兌换",
    ];
    if !SAFE_INFO_TITLE_MARKERS
        .iter()
        .any(|m| joined_title.contains(m))
    {
        return None;
    }
    let has_other_action = button_rows.iter().any(|f| {
        if f.ocr_confidence < 0.50 {
            return false;
        }
        let canon: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        matches!(
            canon.as_str(),
            "决定"
                | "确定"
                | "确认"
                | "开始"
                | "开启"
                | "购买"
                | "交换"
                | "兑换"
                | "兌换"
                | "是"
                | "否"
                | "取消"
                | "任务开始"
        )
    });
    if has_other_action {
        return None;
    }
    let mut closes = button_rows.iter().filter(|f| {
        f.ocr_confidence >= 0.90
            && f.text
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
                == "关闭"
    });
    let close = closes.next()?;
    closes.next().is_none().then_some(Point::new(
        close.region.x + close.region.w / 2.0,
        close.region.y + close.region.h / 2.0,
    ))
}

/// Test-only shim preserving legacy unit/property test entry points while delegating
/// directly to the single-source-of-truth `cn_nav::modal_registry`.
#[cfg(test)]
pub(crate) fn story_optional_feature_prompt_cancel_button(
    title_rows: &[crate::screen::OcrFragment],
    left_button_rows: &[crate::screen::OcrFragment],
) -> Option<Point> {
    use crate::commands::automation::cn_nav::modal_registry::{
        evaluate_registered_safe_modals, SafeModalAction,
    };
    evaluate_registered_safe_modals(&[], title_rows, &[], left_button_rows)
        .filter(|m| m.action == SafeModalAction::DismissOptionalCancel)
        .map(|m| m.point)
}

/// Detect FGO's special-quest auto-formation confirmation dialog
/// (`自动编成执行确认 / 该关卡为不使用通常编队设置的特殊关卡 ... [自动编成]`).
/// Strictly requires explicit special-party auto-formation copy so the player's
/// normal saved parties are never modified, and rejects any AP/SQ/defeat modal.
pub(crate) fn story_auto_formation_confirm_button(
    title_rows: &[crate::screen::OcrFragment],
    button_rows: &[crate::screen::OcrFragment],
) -> Option<Point> {
    let joined_title: String = title_rows
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined_title.is_empty() {
        return None;
    }
    const FORBIDDEN: [&str; 14] = [
        "AP",
        "恢复",
        "圣晶石",
        "令咒",
        "苹果",
        "果实",
        "消耗",
        "消费",
        "购买",
        "败北",
        "撤退",
        "复活",
        "失败",
        "重试",
    ];
    if FORBIDDEN
        .iter()
        .any(|m| joined_title.to_uppercase().contains(m))
    {
        return None;
    }
    let is_special_auto_form = joined_title.contains("自动编成执行确认")
        || (joined_title.contains("不使用通常编队")
            && (joined_title.contains("自动编队") || joined_title.contains("自动编成")));
    if !is_special_auto_form {
        return None;
    }
    let mut matches = button_rows.iter().filter(|f| {
        if f.ocr_confidence < 0.90 {
            return false;
        }
        let canon: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        matches!(canon.as_str(), "自动编成" | "自动编队")
    });
    let btn = matches.next()?;
    matches.next().is_none().then_some(Point::new(
        btn.region.x + btn.region.w / 2.0,
        btn.region.y + btn.region.h / 2.0,
    ))
}

/// Detect the bottom-right `决定` button on FGO's special-quest `编成限制 / 编成条件`
/// formation preview screen right after `自动编成` populates the temporary party.
pub(crate) fn story_auto_formation_apply_button(
    header_rows: &[crate::screen::OcrFragment],
    button_rows: &[crate::screen::OcrFragment],
) -> Option<Point> {
    let joined_hdr: String = header_rows
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined_hdr.is_empty() {
        return None;
    }
    const FORBIDDEN: [&str; 14] = [
        "AP",
        "恢复",
        "圣晶石",
        "令咒",
        "苹果",
        "果实",
        "消耗",
        "消费",
        "购买",
        "败北",
        "撤退",
        "复活",
        "失败",
        "重试",
    ];
    if FORBIDDEN
        .iter()
        .any(|m| joined_hdr.to_uppercase().contains(m))
    {
        return None;
    }
    if !(joined_hdr.contains("编成限制") || joined_hdr.contains("编成条件")) {
        return None;
    }
    let mut matches = button_rows.iter().filter(|f| {
        if f.ocr_confidence < 0.90 {
            return false;
        }
        let canon: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        canon == "决定"
    });
    let btn = matches.next()?;
    matches.next().is_none().then_some(Point::new(
        btn.region.x + btn.region.w / 2.0,
        btn.region.y + btn.region.h / 2.0,
    ))
}

pub(crate) fn has_cn_story_start_blocker(fragments: &[crate::screen::OcrFragment]) -> bool {
    let beside_notice = beside_loss_allowed_notice(fragments);
    let fragments = beside_notice.as_deref().unwrap_or(fragments);
    // Never discard weak matches for danger words, including split OCR boxes.
    let text: String = reading_order_joined(fragments, 0.0)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_uppercase();
    [
        "圣晶石", "令咒", "苹果", "果实", "败北", "撤退", "恢复", "购买", "消耗",
        "消费", "AP", "无法出击", "出击不可", "编成不足", "人数不足", "道具自动使用",
        "续关", "复活", "自动使用道具",
    ]
    .iter()
    .any(|word| text.contains(word))
}

pub(crate) fn has_cn_story_support_only_text(fragments: &[crate::screen::OcrFragment]) -> bool {
    let text: String = reading_order_joined(fragments, 0.85)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    [
        "只有选中的支援角色可出击", "只有选中的支援从者可出击",
        "只有选中的助战角色可出击", "只有选中的助战从者可出击",
        "仅限所选支援", "仅限选中的支援", "仅限所选助战", "仅限选中的助战",
        "仅可使用所选支援", "只能使用所选支援", "仅限支援角色出击", "仅限助战可出击",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
}

pub(crate) fn is_cn_story_support_only_confirm_body(fragments: &[crate::screen::OcrFragment]) -> bool {
    has_cn_story_support_only_text(fragments)
        && !has_cn_story_start_blocker(fragments)
        && !has_forbidden_support_modal_text(fragments)
}

/// Confirm a CN pure-story quest start dialog (`该任务没有战斗 / 是否开始任务？`
/// with the matched `任务开始` button) while strictly rejecting any spending,
/// AP recovery, or defeat/revive dialog.
pub(crate) fn is_cn_story_start_confirm_body(fragments: &[crate::screen::OcrFragment]) -> bool {
    let joined: String = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined.is_empty() {
        return false;
    }
    if has_cn_story_start_blocker(fragments) {
        return false;
    }
    beside_loss_allowed_notice(fragments).is_some()
        || joined.contains("该任务没有战斗")
        || joined.contains("是否开始任务")
        || joined.contains("是否开始关卡")
        || joined.contains("将在战斗前进行编队")
        || joined.contains("随着对话时的剧情选择")
        || joined.contains("剧情选择而发生变化")
        || joined.contains("没有战斗")
        || joined.contains("不含战斗")
}

pub(crate) fn is_cn_story_reward_replacement_body(
    body_rows: &[crate::screen::OcrFragment],
) -> bool {
    let joined: String = body_rows
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined.is_empty() {
        return false;
    }
    const FORBIDDEN: [&str; 14] = [
        "AP",
        "恢复",
        "圣晶石",
        "令咒",
        "苹果",
        "果实",
        "消耗",
        "消费",
        "购买",
        "败北",
        "撤退",
        "复活",
        "失败",
        "重试",
    ];
    if FORBIDDEN.iter().any(|m| joined.to_uppercase().contains(m)) {
        return false;
    }
    (joined.contains("替换成") || joined.contains("的替换"))
        && (joined.contains("已获得")
            || joined.contains("获得过")
            || joined.contains("棱镜")
            || joined.contains("灵衣"))
}

/// Confirm a CN Main Interlude duplicate-reward replacement dialog (e.g.
/// `关于灵衣的替换 / 已获得过...将会被替换成『稀有魔力棱镜 1个』 [取消] [开始]`)
/// while strictly rejecting any AP / SQ / Command Spell / spending / defeat dialog.
pub(crate) fn story_reward_replacement_start_button(
    body_rows: &[crate::screen::OcrFragment],
    start_btn_rows: &[crate::screen::OcrFragment],
) -> Option<Point> {
    if !is_cn_story_reward_replacement_body(body_rows) {
        return None;
    }
    let mut starts = start_btn_rows.iter().filter(|f| {
        if f.ocr_confidence < 0.90 {
            return false;
        }
        let clean: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        clean == "开始" || clean == "任务开始"
    });
    let start = starts.next()?;
    starts.next().is_none().then_some(Point::new(
        start.region.x + start.region.w / 2.0,
        start.region.y + start.region.h / 2.0,
    ))
}

/// Detect FGO CN's zero-cost pre-battle quest-abort confirmation dialog
/// (`关卡中断 / 将返回关卡选择界面 / 将不消耗道具 [否] [是]`) shown when
/// tapping `返回` on `助战选择` inside a `战斗前编队` story quest.
/// Only returns the right-side `是` button when the body explicitly confirms
/// `关卡中断` and `将返回关卡选择界面` (and never matches spending/revive prompts).
pub(crate) fn story_abort_quest_confirm_yes_button(
    body_rows: &[crate::screen::OcrFragment],
    yes_rows: &[crate::screen::OcrFragment],
) -> Option<Point> {
    let joined_body: String = body_rows
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if !joined_body.contains("关卡中断") || !joined_body.contains("返回关卡选择界面") {
        return None;
    }
    if joined_body.contains("圣晶石")
        || joined_body.contains("令咒")
        || joined_body.contains("败北")
        || joined_body.contains("苹果")
    {
        return None;
    }
    let mut yes_hits = yes_rows.iter().filter(|f| {
        f.ocr_confidence >= 0.90
            && f.text
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
                == "是"
    });
    let yes = yes_hits.next()?;
    yes_hits.next().is_none().then_some(Point::new(
        yes.region.x + yes.region.w / 2.0,
        yes.region.y + yes.region.h / 2.0,
    ))
}

/// Official permanent CN Main Interlude chapter ID for 虚数大海战, where
/// pre-battle 「支援请求」 buffs are permanently zero-cost.
pub(crate) const CN_IMAGINARY_SCRAMBLE_MAIN_INTERLUDE_CHAPTER_ID: u32 = 9145;

/// Minimum OCR confidence requested from RapidOCR when scanning safety-critical
/// pre-battle support/confirm modals so 0.30..0.49 danger/cost words are never
/// silently dropped before Rust guards see them.
pub(crate) const SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE: f64 = 0.30;

pub(crate) fn chapter_has_verified_free_prebattle_support(chapter_id: u32) -> bool {
    chapter_id == CN_IMAGINARY_SCRAMBLE_MAIN_INTERLUDE_CHAPTER_ID
}

/// Verify on-screen whether a `StoryList` (`ListOnly`) quest screen genuinely
/// belongs to permanent Main Interlude 9145 (虚数大海战), including re-verification
/// after cross-chapter auto-relocation so stale chapter authorization never leaks.
pub(crate) fn story_list_verifies_free_prebattle_support(
    saved_chapter_id: u32,
    relocated_cross_chapter: bool,
    chapter_header: &str,
    active_row_title: &str,
    visible_row_titles: &[&str],
) -> bool {
    let norm_header: String = chapter_header
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_uppercase();

    const CONTRADICTING_CHAPTER_MARKERS: [&str; 25] = [
        "大奥",
        "通古斯卡",
        "深海电脑乐土",
        "SERAPH",
        "圣诞",
        "迪拜",
        "奥林波斯",
        "亚特兰蒂斯",
        "平安京",
        "死想显现",
        "TRAUM",
        "奏章",
        "永久冻土",
        "无间冰焰",
        "人智统合",
        "创世灭亡",
        "妖精圆桌",
        "阿瓦隆",
        "黄金树海",
        "米克特兰",
        "戴冠",
        "冠位",
        "迦勒底之门",
        "强化任务",
        "幕间物语",
    ];
    if CONTRADICTING_CHAPTER_MARKERS
        .iter()
        .any(|m| norm_header.contains(m))
    {
        return false;
    }

    const IMAGINARY_HEADER_MARKERS: [&str; 7] = [
        "凹型虚数怪理",
        "幻想海沟",
        "幻想急航",
        "虚数大海战",
        "鹦鹉螺号",
        "海域探查",
        "海域探査",
    ];
    if IMAGINARY_HEADER_MARKERS
        .iter()
        .any(|m| norm_header.contains(m))
    {
        return true;
    }

    let matches_imaginary_title = |title: &str| -> bool {
        let norm: String = title.chars().filter(|c| c.is_alphanumeric()).collect();
        const IMAGINARY_TITLE_MARKERS: [&str; 14] = [
            "虚数属性",
            "不可知的暗礁",
            "鱼雷手的渔场",
            "极静域的鲸波",
            "潮解的怪理",
            "盛然绽放的水底",
            "献给深渊的礼炮",
            "异神们的海域",
            "混沌兼善",
            "潜航深邃而悠远",
            "回收漂流物",
            "攻击大型鱼影",
            "攻击巨大鱼影",
            "攻击令人食指大动的敌人",
        ];
        IMAGINARY_TITLE_MARKERS
            .iter()
            .chain(IMAGINARY_HEADER_MARKERS.iter())
            .any(|m| norm.contains(m))
    };
    if matches_imaginary_title(active_row_title)
        || visible_row_titles.iter().any(|t| matches_imaginary_title(t))
    {
        return true;
    }

    // Generic 9145 exploration rows (`攻击？？？`) only inherit authorization when
    // the workflow explicitly started on 9145 and has NOT relocated across chapters.
    if !relocated_cross_chapter && chapter_has_verified_free_prebattle_support(saved_chapter_id) {
        let compact = active_row_title.replace(' ', "");
        if compact.contains("攻击？？？") || compact.contains("攻击???") {
            return true;
        }
    }

    false
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PrebattleSupportSelectionState {
    #[default]
    Idle,
    /// A recommendation tap was sent; waiting for an observable receipt
    /// (explicit positive selection marker, separate confirmation popup, or a
    /// confirm button that had ZERO candidate matches—even at 0.30—before the tap)
    /// before any confirm tap is permitted.
    SelectionSent {
        confirm_candidate_seen_before_tap: bool,
        select_attempts: u32,
    },
    /// Selection receipt was positively observed and confirmation started.
    SelectionVerified,
}

impl PrebattleSupportSelectionState {
    pub(crate) fn record_decision(&mut self, decision: &PrebattleSupportModalDecision) {
        match *decision {
            PrebattleSupportModalDecision::SelectRecommended {
                confirm_candidate_visible_now,
                ..
            } => {
                let (prev_confirm, prev_attempts) = match *self {
                    Self::SelectionSent {
                        confirm_candidate_seen_before_tap,
                        select_attempts,
                    } => (confirm_candidate_seen_before_tap, select_attempts),
                    Self::Idle | Self::SelectionVerified => (false, 0),
                };
                *self = Self::SelectionSent {
                    confirm_candidate_seen_before_tap: prev_confirm
                        || confirm_candidate_visible_now,
                    select_attempts: prev_attempts.saturating_add(1),
                };
            }
            PrebattleSupportModalDecision::Confirm(_) => {
                *self = Self::SelectionVerified;
            }
            PrebattleSupportModalDecision::SkipUnused(_)
            | PrebattleSupportModalDecision::WaitForOptions
            | PrebattleSupportModalDecision::Pause(_) => {}
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PrebattleSupportModalContext {
    pub(crate) verified_free_support_context: bool,
    pub(crate) selection_state: PrebattleSupportSelectionState,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PrebattleSupportModalDecision {
    SelectRecommended {
        point: Point,
        confirm_candidate_visible_now: bool,
    },
    Confirm(Point),
    SkipUnused(Point),
    WaitForOptions,
    Pause(&'static str),
}

impl PrebattleSupportModalDecision {
    pub(crate) fn bounded(self, waits: &mut u8) -> Self {
        if self != Self::WaitForOptions {
            *waits = 0;
            return self;
        }
        *waits = waits.saturating_add(1);
        if *waits >= 3 {
            Self::Pause("援护请求页未找到可安全选择的「推荐」或「不使用援护」按钮，已暂停，请手动处理后继续")
        } else {
            self
        }
    }

    pub(crate) fn point(self) -> Option<Point> {
        match self {
            Self::SelectRecommended { point, .. }
            | Self::Confirm(point)
            | Self::SkipUnused(point) => Some(point),
            Self::Pause(_) | Self::WaitForOptions => None,
        }
    }

    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::SelectRecommended { .. } => "检测到战前无消耗支援请求弹窗，点选「推荐」支援",
            Self::Confirm(_) => "已确认战前无消耗支援选中状态，确认发动支援请求",
            Self::SkipUnused(_) => "战前支援请求弹窗未见可确认免费的推荐项，选择不使用支援继续",
            Self::WaitForOptions => "等待援护请求选项显示",
            Self::Pause(reason) => reason,
        }
    }
}

/// Detect item-quantity cost notations like `×10`, `x 20`, `10个`, `20個`
/// while ignoring zero quantities (`×0`, `0个`) and battle-effect durations/counts
/// (`×2次`, `×3回合`, `×50%`).
fn contains_nonzero_item_quantity(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if matches!(ch, '×' | '✕' | '✖' | 'x' | 'X') {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let num_start = j;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            if j > num_start {
                let digits: String = chars[num_start..j].iter().collect();
                let nonzero = digits.chars().any(|d| d != '0');
                let unit = chars.get(j).copied();
                let is_battle_effect_unit = matches!(
                    unit,
                    Some('次' | '回' | 'T' | 't' | '%' | '％' | '倍')
                );
                if nonzero && !is_battle_effect_unit {
                    return true;
                }
            }
        }
        if ch.is_ascii_digit() {
            let num_start = i;
            let mut j = i;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            let digits: String = chars[num_start..j].iter().collect();
            let nonzero = digits.chars().any(|d| d != '0');
            if nonzero && matches!(chars.get(j), Some('个' | '個')) {
                return true;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    false
}

/// Strip standalone `"0消耗"` (NOT preceded by an ASCII digit, so `"持有10消耗5"`
/// stays untouched) and standalone `"消耗0"` (NOT followed by an ASCII digit, so
/// `"消耗05"` stays untouched).
fn strip_standalone_zero_consumption(compact: &str) -> String {
    let base = compact
        .replace("无消耗", "")
        .replace("無消耗", "")
        .replace("不消耗", "");

    // Strip `0消耗` only when NOT preceded by an ASCII digit (`10消耗` stays blocked).
    let mut after_prefix = String::with_capacity(base.len());
    let mut rest = base.as_str();
    while let Some(pos) = rest.find("0消耗") {
        let before = &rest[..pos];
        let prev_is_digit = before
            .chars()
            .next_back()
            .or_else(|| after_prefix.chars().next_back())
            .is_some_and(|c| c.is_ascii_digit());
        after_prefix.push_str(before);
        if prev_is_digit {
            after_prefix.push_str("0消耗");
        }
        rest = &rest[pos + "0消耗".len()..];
    }
    after_prefix.push_str(rest);

    // Strip `消耗0` only when NOT followed by an ASCII digit (`消耗05` stays blocked).
    let mut final_out = String::with_capacity(after_prefix.len());
    let mut rest2 = after_prefix.as_str();
    while let Some(pos) = rest2.find("消耗0") {
        final_out.push_str(&rest2[..pos]);
        let after = &rest2[pos + "消耗0".len()..];
        if after.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            final_out.push_str("消耗0");
        }
        rest2 = after;
    }
    final_out.push_str(rest2);
    final_out
}

/// Returns true if `"消耗"` appears anywhere except as a standalone zero-cost
/// marker (`无消耗`, `無消耗`, `不消耗`, standalone `0消耗`, or standalone `消耗0`).
fn contains_positive_consumption_word(compact: &str) -> bool {
    strip_standalone_zero_consumption(compact).contains("消耗")
}

fn has_explicit_zero_cost_in_text(compact: &str) -> bool {
    if compact.contains("无消耗")
        || compact.contains("無消耗")
        || compact.contains("不消耗")
        || compact.contains("免费")
        || compact.contains("免費")
    {
        return true;
    }
    // Check standalone `0消耗` (not preceded by an ASCII digit, e.g. `10消耗` is false).
    let mut offset = 0;
    while let Some(rel) = compact[offset..].find("0消耗") {
        let pos = offset + rel;
        let prev_is_digit = compact[..pos]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_digit());
        if !prev_is_digit {
            return true;
        }
        offset = pos + "0消耗".len();
    }
    // Check standalone `消耗0` (not followed by an ASCII digit, e.g. `消耗05` is false).
    let mut rest = compact;
    while let Some(pos) = rest.find("消耗0") {
        let after = &rest[pos + "消耗0".len()..];
        if !after.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
        rest = after;
    }
    false
}

fn reading_order_joined(fragments: &[crate::screen::OcrFragment], min_conf: f64) -> String {
    let mut ordered: Vec<&crate::screen::OcrFragment> = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= min_conf)
        .collect();
    ordered.sort_by(|a, b| {
        let ay = (a.region.y * 25.0).round() as i32;
        let by = (b.region.y * 25.0).round() as i32;
        ay.cmp(&by).then_with(|| {
            a.region
                .x
                .partial_cmp(&b.region.x)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    ordered
        .into_iter()
        .map(|f| f.text.replace(' ', ""))
        .collect()
}

fn has_forbidden_support_modal_text(fragments: &[crate::screen::OcrFragment]) -> bool {
    if contains_ap_recovery_prompt(fragments)
        || contains_explicit_revive_prompt(fragments)
        || contains_defeat_revive_prompt(fragments)
    {
        return true;
    }

    const FORBIDDEN_UNCONDITIONAL: [&str; 32] = [
        "圣晶石",
        "令咒",
        "苹果",
        "果实",
        "行动力",
        "体力",
        "AP",
        "KP",
        "风暴",
        "消费",
        "购买",
        "交换",
        "兑换",
        "兌换",
        "撤退",
        "续关",
        "复活",
        "復活",
        "败北",
        "全灭",
        "御铃行灯",
        "御鈴行燈",
        "虚数之",
        "虚数道具",
        "道具自动使用设定",
        "自动使用设定",
        "所需",
        "不足",
        "所持数",
        "持有数",
        "费用",
        "花费",
    ];
    let check_text = |compact: &str| -> bool {
        let upper = compact.to_uppercase();
        if FORBIDDEN_UNCONDITIONAL.iter().any(|w| upper.contains(w)) {
            return true;
        }
        if contains_positive_consumption_word(compact) {
            return true;
        }
        contains_nonzero_item_quantity(compact)
    };

    for f in fragments {
        if f.ocr_confidence < SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE {
            continue;
        }
        let compact = f.text.replace(' ', "");
        if check_text(&compact) {
            return true;
        }
    }
    let joined = reading_order_joined(fragments, SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE);
    if !joined.is_empty() && check_text(&joined) {
        return true;
    }
    false
}

fn has_explicit_zero_cost_proof(fragments: &[crate::screen::OcrFragment]) -> bool {
    if fragments.iter().any(|f| {
        f.ocr_confidence >= 0.85 && has_explicit_zero_cost_in_text(&f.text.replace(' ', ""))
    }) {
        return true;
    }
    // Also check fragments on the same horizontal row joined left-to-right (all >= 0.85)
    // in case OCR split `无` and `消耗` across adjacent boxes.
    let mut high: Vec<&crate::screen::OcrFragment> = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .collect();
    high.sort_by(|a, b| {
        let ay = (a.region.y * 25.0).round() as i32;
        let by = (b.region.y * 25.0).round() as i32;
        ay.cmp(&by).then_with(|| {
            a.region
                .x
                .partial_cmp(&b.region.x)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    let mut idx = 0;
    while idx < high.len() {
        let row_y = high[idx].region.y;
        let mut row_text = String::new();
        while idx < high.len() && (high[idx].region.y - row_y).abs() <= 0.04 {
            row_text.push_str(&high[idx].text.replace(' ', ""));
            idx += 1;
        }
        if has_explicit_zero_cost_in_text(&row_text) {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InRunStoryYesPrompt {
    SkipCutscene,
    ZeroCostSupportConfirm,
    Blocked,
}

/// Shared classifier for the `InterludeStory` skip-stall `yes` confirmation prompt
/// (`STORY_SKIP_CONFIRM_BODY_AREA`). Always enforces the full low-confidence danger/cost
/// guard first, and requires positive zero-cost proof before confirming any support/buff
/// dialog (`援护`/`支援`/`强化`).
pub(crate) fn classify_in_run_story_skip_yes_prompt(
    fragments: &[crate::screen::OcrFragment],
    verified_free_support_context: bool,
) -> InRunStoryYesPrompt {
    if has_forbidden_support_modal_text(fragments) {
        return InRunStoryYesPrompt::Blocked;
    }
    let confident_joined = reading_order_joined(fragments, 0.85);
    if confident_joined.is_empty() {
        return InRunStoryYesPrompt::Blocked;
    }
    if confident_joined.contains("跳过") {
        return InRunStoryYesPrompt::SkipCutscene;
    }
    let inro = confident_joined.contains("印笼") || confident_joined.contains("印籠");
    let mentions_support = inro
        || confident_joined.contains("援护")
        || confident_joined.contains("援護")
        || confident_joined.contains("支援")
        || confident_joined.contains("强化")
        || confident_joined.contains("強化");
    if mentions_support
        && ((verified_free_support_context && !inro) || has_explicit_zero_cost_proof(fragments))
    {
        return InRunStoryYesPrompt::ZeroCostSupportConfirm;
    }
    InRunStoryYesPrompt::Blocked
}

pub(crate) fn is_support_request_header(fragments: &[crate::screen::OcrFragment]) -> bool {
    fragments.iter().any(|f| {
        f.ocr_confidence >= 0.88
            && f.region.y < 0.25
            && matches!(
                f.text.replace(' ', "").as_str(),
                "援护请求" | "支援请求" | "援護請求" | "支援請求"
            )
    })
}

fn is_support_modal_list_header(fragments: &[crate::screen::OcrFragment]) -> bool {
    fragments.iter().any(|f| {
        if f.ocr_confidence < 0.88 || f.region.y >= 0.25 {
            return false;
        }
        let compact = f.text.replace(' ', "").replace('籠', "笼");
        [
            "支援请求",
            "支援請求",
            "援护请求",
            "援護請求",
            "选择支援",
            "支援选择",
            "支援要请",
            "援护要请",
            "选择印笼",
            "印笼选择",
            "印笼技能",
            "印笼效果",
        ]
        .iter()
        .any(|k| compact.contains(k))
    })
}

fn is_support_modal_confirm_body(fragments: &[crate::screen::OcrFragment]) -> bool {
    !is_support_modal_list_header(fragments)
        && fragments.iter().any(|f| {
            let cy = f.region.y + f.region.h / 2.0;
            if f.ocr_confidence < 0.88 || !(0.16..=0.68).contains(&cy) {
                return false;
            }
            let compact = f.text.replace(' ', "").replace('籠', "笼");
            [
                "支援请求",
                "支援請求",
                "援护请求",
                "援護請求",
                "请求支援",
                "发动支援",
                "发动援护",
                "使用支援",
                "使用该支援",
                "发动印笼",
                "使用印笼",
            ]
            .iter()
            .any(|k| compact.contains(k))
        })
}

/// Fast pre-filter on default-threshold OCR fragments to decide whether a
/// dedicated `0.30`-threshold safety re-scan is warranted for pre-battle support
/// modals (zero extra OCR cost on ordinary non-support frames).
pub(crate) fn has_prebattle_support_modal_candidate(
    fragments: &[crate::screen::OcrFragment],
) -> bool {
    is_support_modal_list_header(fragments) || is_support_modal_confirm_body(fragments)
}

fn is_confirm_button_label(canon: &str) -> bool {
    matches!(
        canon,
        "决定"
            | "确定"
            | "确认"
            | "开始任务"
            | "任务开始"
            | "战斗开始"
            | "是"
            | "发动"
            | "使用"
    )
}

/// Existence check for whether ANY confirm-button candidate (including low-conf
/// `0.30..0.89` or multi-candidate buttons) is already present on screen before
/// tapping `推荐`. Strictly separated from the high-confidence unique click target
/// so OCR jitter (e.g. `0.887 -> 0.929`) can NEVER forge a "newly appeared button"
/// selection receipt.
fn any_confirm_candidate_present(fragments: &[crate::screen::OcrFragment]) -> bool {
    fragments.iter().any(|f| {
        let cx = f.region.x + f.region.w / 2.0;
        let cy = f.region.y + f.region.h / 2.0;
        if f.ocr_confidence < SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE || cx < 0.40 || cy < 0.60 {
            return false;
        }
        let canon: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        is_confirm_button_label(canon.as_str())
            || ["决定", "确定", "确认", "开始任务", "任务开始", "战斗开始", "发动"]
                .iter()
                .any(|k| canon.contains(k))
    })
}

fn is_positive_selection_marker_text(compact: &str) -> bool {
    const NEGATIVE_OR_ZERO_MARKERS: [&str; 22] = [
        "未选择",
        "未選擇",
        "未选",
        "未選",
        "没有选择",
        "沒有選擇",
        "尚未选择",
        "尚未選擇",
        "请选择",
        "請選擇",
        "无选择",
        "無選擇",
        "选择0",
        "選擇0",
        "已选择0",
        "已選擇0",
        "已选0",
        "已選0",
        "选中0",
        "選中0",
        "0个",
        "0项",
    ];
    if NEGATIVE_OR_ZERO_MARKERS
        .iter()
        .any(|neg| compact.contains(neg))
        || compact.contains("0/1")
        || compact.contains("0/2")
        || compact.contains("0/3")
    {
        return false;
    }
    const POSITIVE_SELECTION_MARKERS: [&str; 12] = [
        "已选择",
        "已選擇",
        "已选",
        "已選",
        "选择中",
        "選擇中",
        "选中",
        "選中",
        "当前选择",
        "已设定",
        "已設定",
        "生效中",
    ];
    POSITIVE_SELECTION_MARKERS
        .iter()
        .any(|m| compact.contains(m))
}

/// Detect CN Main Interlude zero-cost pre-battle support-buff modals (such as
/// 虚数大海战 「支援请求」 / 「援护请求」) purely from OCR fragments.
///
/// Safety invariants:
/// 1. Strictly rejects ANY spendable resource, item quantity (`×10`, `10个`),
///    positive consumption word, AP recovery, revive (`复活`), retreat, defeat,
///    or `道具自动使用设定` — including low-confidence (`>= 0.30`) and split fragments.
/// 2. Selecting `推荐` or tapping `Confirm` requires positive zero-cost proof:
///    either explicit OCR zero-cost text (`无消耗`/`不消耗`/`免费`/standalone `0消耗`/`消耗0`)
///    OR a verified permanent free-support Main Interlude chapter context (`9145`).
///    When cost is unproven, only an explicit non-spending `不使用` button may be tapped.
/// 3. Never escalates from `SelectRecommended` to `Confirm` on an unchanged or
///    confidence-jittered list frame: an observable selection receipt (positive
///    non-negated selection marker, separate confirm dialog, or confirm button that
///    had ZERO candidates down to `0.30` before tapping) is required first; otherwise
///    retries selection once and safely pauses.
pub(crate) fn story_prebattle_support_modal_decision(
    fragments: &[crate::screen::OcrFragment],
    ctx: PrebattleSupportModalContext,
) -> Option<PrebattleSupportModalDecision> {
    const MAX_SELECT_ATTEMPTS_WITHOUT_RECEIPT: u32 = 2;

    if has_forbidden_support_modal_text(fragments) {
        return None;
    }

    let is_list_header = is_support_modal_list_header(fragments);
    let is_confirm_body = is_support_modal_confirm_body(fragments);

    if !is_list_header && !is_confirm_body {
        return None;
    }

    let explicit_zero_cost = has_explicit_zero_cost_proof(fragments);
    // The 9145 exception must never authorize an Ooku selection.
    let text = reading_order_joined(fragments, SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE);
    let inro = text.contains("印笼") || text.contains("印籠");
    let verified_support = ctx.verified_free_support_context && !inro;
    let zero_cost_proven = verified_support || explicit_zero_cost;

    let unique_confirm = {
        let mut confirms = fragments.iter().filter_map(|f| {
            let cx = f.region.x + f.region.w / 2.0;
            let cy = f.region.y + f.region.h / 2.0;
            if f.ocr_confidence < 0.90 || cx < 0.45 || !(0.68..=0.94).contains(&cy) {
                return None;
            }
            let canon: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
            is_confirm_button_label(&canon).then_some((Point::new(cx, cy), canon))
        });
        confirms.next().and_then(|btn| confirms.next().is_none().then_some(btn))
    };
    let unique_confirm_btn = unique_confirm.as_ref().map(|(point, _)| *point);
    let confirm_candidate_visible_now = any_confirm_candidate_present(fragments);

    let unique_skip_btn = {
        let mut skips = fragments.iter().filter(|f| {
            let cy = f.region.y + f.region.h / 2.0;
            if f.ocr_confidence < 0.90 || !(0.68..=0.94).contains(&cy) {
                return false;
            }
            let canon: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
            matches!(
                canon.as_str(),
                "不使用"
                    | "不请求"
                    | "不使用支援"
                    | "不需要支援"
                    | "不发动"
                    | "不使用印笼"
                    | "不使用援护"
                    | "不请求援护"
                    | "不需要援护"
                    | "不接受援护"
                    | "跳过援护"
            )
        });
        skips.next().and_then(|btn| {
            skips.next().is_none().then_some(Point::new(
                btn.region.x + btn.region.w / 2.0,
                btn.region.y + btn.region.h / 2.0,
            ))
        })
    };

    // Case 1: Separate confirmation dialog (`是否发动支援请求？` + `取消` / `是`).
    // Never tap confirm unless either:
    // - explicit zero-cost text is visible on this confirm screen, OR
    // - we are inside a verified free-support chapter AND we already sent a selection
    //   from the list screen (transitioning into this confirm dialog is our receipt).
    if is_confirm_body {
        let (point, label) = unique_confirm?;
        // Even an explicit free label cannot authorize a start button
        // without a preceding selection. Use the same normalized button text.
        let start_button = matches!(label.as_str(), "任务开始" | "战斗开始");
        let selection_sent = ctx.selection_state != PrebattleSupportSelectionState::Idle;
        return ((explicit_zero_cost && !start_button) || (zero_cost_proven && selection_sent))
            .then_some(PrebattleSupportModalDecision::Confirm(point));
    }

    // Case 2: Support list screen (`支援请求` / `选择支援`).

    let has_selection_marker = fragments.iter().any(|f| {
        let cy = f.region.y + f.region.h / 2.0;
        if f.ocr_confidence < 0.85 || !(0.14..=0.82).contains(&cy) {
            return false;
        }
        let compact = f.text.replace(' ', "");
        is_positive_selection_marker_text(&compact)
    });

    let recommended_point = fragments
        .iter()
        .find(|f| {
            let cy = f.region.y + f.region.h / 2.0;
            if f.ocr_confidence < 0.85 || !(0.18..=0.78).contains(&cy) {
                return false;
            }
            let compact = f.text.replace(' ', "");
            compact.contains("推荐") || compact.contains("推奨")
        })
        .map(|rec| {
            let cx = (rec.region.x + rec.region.w / 2.0).clamp(0.22, 0.78);
            let cy = (rec.region.y + rec.region.h / 2.0).clamp(0.20, 0.76);
            Point::new(cx, cy)
        });

    let skip_or_wait = unique_skip_btn
        .map(PrebattleSupportModalDecision::SkipUnused)
        .or_else(|| {
            (recommended_point.is_none() && is_support_request_header(fragments))
                .then_some(PrebattleSupportModalDecision::WaitForOptions)
        });
    if !zero_cost_proven {
        return skip_or_wait;
    }

    match ctx.selection_state {
        PrebattleSupportSelectionState::Idle => {
            if has_selection_marker {
                if let Some(btn) = unique_confirm_btn {
                    return Some(PrebattleSupportModalDecision::Confirm(btn));
                }
            }
            if let Some(point) = recommended_point {
                return Some(PrebattleSupportModalDecision::SelectRecommended {
                    point,
                    confirm_candidate_visible_now,
                });
            }
            skip_or_wait
        }
        PrebattleSupportSelectionState::SelectionSent {
            confirm_candidate_seen_before_tap,
            select_attempts,
        } => {
            let selection_receipt_observed = has_selection_marker
                || (!confirm_candidate_seen_before_tap && unique_confirm_btn.is_some());
            if selection_receipt_observed {
                if let Some(btn) = unique_confirm_btn {
                    return Some(PrebattleSupportModalDecision::Confirm(btn));
                }
            }
            if select_attempts < MAX_SELECT_ATTEMPTS_WITHOUT_RECEIPT {
                if let Some(point) = recommended_point {
                    return Some(PrebattleSupportModalDecision::SelectRecommended {
                        point,
                        confirm_candidate_visible_now: confirm_candidate_seen_before_tap
                            || confirm_candidate_visible_now,
                    });
                }
            }
            Some(PrebattleSupportModalDecision::Pause(
                "战前「支援请求」点选推荐后未检测到选中回执，已安全暂停，请手动确认",
            ))
        }
        PrebattleSupportSelectionState::SelectionVerified => {
            if has_selection_marker {
                if let Some(btn) = unique_confirm_btn {
                    return Some(PrebattleSupportModalDecision::Confirm(btn));
                }
            }
            Some(PrebattleSupportModalDecision::Pause(
                "战前「支援请求」确认后仍停留在未选中状态，已安全暂停，请手动确认",
            ))
        }
    }
}
