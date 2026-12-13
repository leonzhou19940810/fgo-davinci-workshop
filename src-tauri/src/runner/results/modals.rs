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
    const SAFE_INFO_TITLE_MARKERS: [&str; 30] = [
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
    ];
    if !SAFE_INFO_TITLE_MARKERS
        .iter()
        .any(|m| joined_title.contains(m))
    {
        return None;
    }
    let has_other_action = button_rows.iter().any(|f| {
        if f.ocr_confidence < 0.85 {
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

/// Detect non-spending optional feature opt-in announcements that can appear on
/// CN Terminal (such as `日历提醒订阅功能已实装` with `[取消]` / `[开启]`).
/// Always dismisses via the left-side `取消` button without enabling any OS
/// permission or spending any resource, and strictly rejects AP/SQ/defeat modals.
pub(crate) fn story_optional_feature_prompt_cancel_button(
    title_rows: &[crate::screen::OcrFragment],
    left_button_rows: &[crate::screen::OcrFragment],
) -> Option<Point> {
    let joined: String = title_rows
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined.is_empty() {
        return None;
    }
    const ALLOWED_FEATURE_NOTICES: [&str; 3] =
        ["日历提醒订阅功能已实装", "日历提醒订阅", "活动日历提醒订阅"];
    if !ALLOWED_FEATURE_NOTICES.iter().any(|m| joined.contains(m)) {
        return None;
    }
    const FORBIDDEN: [&str; 15] = [
        "AP恢复",
        "恢复AP",
        "行动力回复",
        "道具自动使用设定",
        "自动使用设定",
        "圣晶石",
        "令咒",
        "果实",
        "苹果",
        "败北",
        "续关",
        "撤退",
        "购买",
        "消费",
        "消耗",
    ];
    let upper = joined.to_uppercase();
    if FORBIDDEN.iter().any(|m| upper.contains(m)) {
        return None;
    }
    let mut cancels = left_button_rows.iter().filter(|f| {
        f.ocr_confidence >= 0.90
            && f.text
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
                == "取消"
    });
    let cancel = cancels.next()?;
    cancels.next().is_none().then_some(Point::new(
        cancel.region.x + cancel.region.w / 2.0,
        cancel.region.y + cancel.region.h / 2.0,
    ))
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
    const FORBIDDEN: [&str; 8] = [
        "圣晶石",
        "令咒",
        "苹果",
        "败北",
        "撤退",
        "恢复",
        "购买",
        "消耗",
    ];
    if FORBIDDEN.iter().any(|m| joined.contains(m)) {
        return false;
    }
    joined.contains("该任务没有战斗")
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
