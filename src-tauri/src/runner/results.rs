//! Battle-result screen constants and handlers.
//!
//! This module owns the post-battle settlement flow: dismissing bond/EXP/loot
//! pages, skipping friend requests, and deciding whether to repeat a quest.

use crate::sync_util::MutexExt;
use super::*;
use crate::commands::runtime::resolve_resource_image_path;
use crate::paths::profile_data_dir;

mod friend_request;
pub(crate) use friend_request::FriendRequestProgress;

// ---------------------------------------------------------------------------
// Battle-result tap targets. Each post-battle page has a single forward
// button; constants are kept here so the debug page (and future overlay)
// can introspect them without crawling the match arm.
// ---------------------------------------------------------------------------

/// "Next" arrow on the bond-points result page.
pub(crate) const BATTLE_RESULT_BOND_NEXT: Point = Point::new(0.041, 0.945);
/// "Next" arrow on the EXP-gain result page (same physical button as bond).
pub(crate) const BATTLE_RESULT_EXP_NEXT: Point = Point::new(0.041, 0.945);
/// "Next" button on the loot/drops summary page.
pub(crate) const BATTLE_RESULT_LOOT_NEXT: Point = Point::new(0.874, 0.890);
/// "Skip / Close" on the optional friend-request prompt that appears
/// after using a non-friend support.
pub(crate) const BATTLE_RESULT_FRIEND_SKIP: Point = Point::new(0.254, 0.854);
pub(crate) const BATTLE_RESULT_FRIEND_REQUEST: Point = Point::new(0.746, 0.854);
/// "Continue / Repeat" button on the final continue page — taps this when
/// `RunConfig::repeat_mission` is true.
pub(crate) const BATTLE_RESULT_CONTINUE_REPEAT: Point = Point::new(0.657, 0.809);
/// "Close / Stop" button on the final continue page — taps this when
/// `RunConfig::repeat_mission` is false. The runner finishes after.
pub(crate) const BATTLE_RESULT_CONTINUE_STOP: Point = Point::new(0.348, 0.809);
/// Generic skip/close target for transient battle-result popups that can
/// obscure the settlement page and make screen detection return Unknown.
/// Same physical position as the battle animation-skip button, but kept as
/// a separate semantic constant so result-popup behavior can be tuned alone.
pub(crate) const BATTLE_RESULT_POPUP_SKIP: Point = Point::new(0.685, 0.095);

/// Cadence used by `tap_until_screen_changes` when dismissing post-battle
/// result pages. Slow enough for the device to register each tap and for
/// `detect()` to read a fresh frame, fast enough that a 3–5 s bond /
/// EXP animation only absorbs a few wasted taps before the page actually
/// transitions.
pub(crate) const BATTLE_RESULT_TAP_INTERVAL: Duration = Duration::from_millis(160);
/// Hard ceiling for how long any single result page is allowed to absorb
/// taps before the runner emits a timeout warning. Comfortably above the
/// longest measured bond / EXP animation (~5 s for a multi-servant
/// level-up cascade).
pub(crate) const BATTLE_RESULT_TAP_TIMEOUT: Duration = Duration::from_secs(10);
const BATTLE_RESULT_BOND_LEVEL_UP_LABEL: &str = "BattleResultBondLevelUp";
const FIVE_STAR_CE_TEMPLATE_FILE_NAME: &str = "stars_5.png";
const FIVE_STAR_CE_THRESHOLD: f64 = 0.55;
const FIVE_STAR_CE_REFERENCE_W: f64 = 1920.0;
const FIVE_STAR_CE_REFERENCE_H: f64 = 1080.0;
const FIVE_STAR_CE_GRID_COLS: usize = 7;
const FIVE_STAR_CE_GRID_ROWS_TO_CHECK: usize = 2;
const FIVE_STAR_CE_CELL_W: f64 = 177.0;
const FIVE_STAR_CE_CELL_H: f64 = 194.0;
const FIVE_STAR_CE_GRID_X0: f64 = 232.0;
const FIVE_STAR_CE_GRID_Y0: f64 = 131.0;
const FIVE_STAR_CE_GRID_X_GAPS: [f64; 6] = [29.0, 29.0, 30.0, 29.0, 29.0, 29.0];
const FIVE_STAR_CE_GRID_Y_GAP: f64 = 19.0;
const FIVE_STAR_CE_SEARCH_IN_CELL: NormRect = NormRect {
    x: 0.435,
    y: 0.737,
    w: 0.548,
    h: 0.160,
};
const FIVE_STAR_CE_TEMPLATE_REFERENCE_SIZE: (u32, u32) = (88, 20);
const FULL_TEMPLATE_CROP: NormRect = NormRect {
    x: 0.0,
    y: 0.0,
    w: 1.0,
    h: 1.0,
};
const LOOT_SCREENSHOT_WAIT_SECONDS: f64 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FiveStarCeDropStopAction {
    Continue,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BondResultStopAction {
    Continue,
    StopOnLevelUp,
    StopOnMaxLevel,
}

impl BattleRunProgressEvent {
    pub(crate) fn observe_battle_screen(&mut self, screen: Screen) {
        self.reached_settlement |= is_battle_result_screen(screen) || self.completed_runs > 0;
    }
}

pub(crate) fn is_battle_result_screen(screen: Screen) -> bool {
    matches!(
        screen,
        Screen::BattleResultBond
            | Screen::BattleResultExp
            | Screen::BattleResultLoot
            | Screen::BattleResultFriendRequest
            | Screen::BattleResultContinue
    )
}

/// Latch the most recent battle-result screen across the post-loot transition
/// so a single false-positive `Screen::Battle` fade frame between
/// `BattleResultLoot` and the returned chapter map / reward screen cannot wipe
/// post-result probes (`chapter_clear_returned_to_map_probe`,
/// `chapter_clear_reward_probe`, `story_clear_post_battle_handoff`,
/// `story_clear_returned_to_list_probe`).
///
/// Resets immediately whenever a genuine pre-battle / active-attack screen is
/// observed (`SupportSelect`, `TeamConfirm`, `TeamChange`, `ServantSelect`,
/// `RankUpQuest`, `APRecovery`, `Attack`), so stale latches from a prior run
/// never trigger post-result probes during mid-battle `Battle -> Unknown`.
pub(crate) fn update_post_result_latch(
    latched: Option<Screen>,
    screen: Screen,
) -> Option<Screen> {
    if is_battle_result_screen(screen) {
        Some(screen)
    } else if matches!(
        screen,
        Screen::SupportSelect
            | Screen::TeamConfirm
            | Screen::TeamChange
            | Screen::ServantSelect
            | Screen::RankUpQuest
            | Screen::APRecovery
            | Screen::Attack
    ) {
        None
    } else {
        latched
    }
}

pub(crate) fn chapter_clear_reward_probe(
    enabled: bool,
    server: Server,
    previous: Screen,
    current: Screen,
    completed: u32,
) -> bool {
    enabled
        && server == Server::Cn
        && completed == 0
        && is_battle_result_screen(previous)
        && matches!(current, Screen::Unknown | Screen::InterludeCompletion)
}

pub(crate) fn story_clear_post_battle_handoff(
    enabled: bool,
    server: Server,
    previous: Screen,
    current: Screen,
    completed: u32,
) -> bool {
    enabled
        && server == Server::Cn
        && completed == 0
        && is_battle_result_screen(previous)
        && matches!(current, Screen::InterludeStory | Screen::InterludeCompletion)
}

pub(crate) fn chapter_clear_returned_to_map_probe(
    enabled: bool,
    server: Server,
    previous: Screen,
    current: Screen,
    completed: u32,
) -> bool {
    enabled
        && server == Server::Cn
        && completed == 0
        && matches!(
            previous,
            Screen::BattleResultLoot
                | Screen::BattleResultExp
                | Screen::BattleResultFriendRequest
        )
        && current == Screen::Unknown
}

pub(crate) fn story_clear_returned_to_list_probe(
    enabled: bool,
    server: Server,
    previous: Screen,
    current: Screen,
    completed: u32,
) -> bool {
    enabled
        && server == Server::Cn
        && completed == 0
        && matches!(
            previous,
            Screen::BattleResultLoot
                | Screen::BattleResultExp
                | Screen::BattleResultFriendRequest
        )
        && current == Screen::Unknown
}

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
    const ALLOWED_FEATURE_NOTICES: [&str; 3] = [
        "日历提醒订阅功能已实装",
        "日历提醒订阅",
        "活动日历提醒订阅",
    ];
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
        "AP", "恢复", "圣晶石", "令咒", "苹果", "果实", "消耗", "消费", "购买", "败北", "撤退",
        "复活", "失败", "重试",
    ];
    if FORBIDDEN.iter().any(|m| joined_title.to_uppercase().contains(m)) {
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
        "AP", "恢复", "圣晶石", "令咒", "苹果", "果实", "消耗", "消费", "购买", "败北", "撤退",
        "复活", "失败", "重试",
    ];
    if FORBIDDEN.iter().any(|m| joined_hdr.to_uppercase().contains(m)) {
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
        "圣晶石", "令咒", "苹果", "败北", "撤退", "恢复", "购买", "消耗",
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
        "AP", "恢复", "圣晶石", "令咒", "苹果", "果实", "消耗", "消费", "购买", "败北", "撤退",
        "复活", "失败", "重试",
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

#[cfg(test)]
pub(crate) fn check_cn_dangerous_resource_screen(
    screen: Option<Screen>,
    body_fragments: &[crate::screen::OcrFragment],
) -> Result<(), String> {
    if screen == Some(Screen::APRecovery) || contains_ap_recovery_prompt(body_fragments) {
        return Err("出现 AP 恢复弹窗，已安全暂停，绝不消耗苹果或圣晶石".into());
    }
    if contains_explicit_revive_prompt(body_fragments) {
        return Err("检测到战斗败北或续关提示，已安全暂停，绝不消耗圣晶石或令咒".into());
    }
    Ok(())
}

/// Shared pure classifier for bottom-right multi-page tutorial `[前进]` button.
/// Requires `terminalMenu` to be absent, a unique exact `"前进"` fragment at
/// `>= 0.90` confidence, and zero dangerous resource/action keywords nearby.
pub(crate) fn detect_cn_tutorial_forward_button(
    fragments: &[crate::screen::OcrFragment],
    terminal_menu_visible: bool,
) -> Option<Point> {
    if terminal_menu_visible {
        return None;
    }
    if contains_ap_recovery_prompt(fragments) || contains_explicit_revive_prompt(fragments) {
        return None;
    }
    let mut hits = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.90 && f.text.replace(' ', "") == "前进");
    let first = hits.next()?;
    hits.next().is_none().then_some(Point::new(
        first.region.x + first.region.w * 0.5,
        first.region.y + first.region.h * 0.5,
    ))
}

/// Pure classifier for no-skip story narration overlays (`记录` + `自动` in the
/// right-hand control column) — rejects when any modal/menu/resource text is present.
pub(crate) fn is_cn_no_skip_dialogue_overlay(
    control_fragments: &[crate::screen::OcrFragment],
    center_fragments: &[crate::screen::OcrFragment],
    terminal_menu_visible: bool,
) -> bool {
    if terminal_menu_visible
        || contains_ap_recovery_prompt(center_fragments)
        || contains_explicit_revive_prompt(center_fragments)
    {
        return false;
    }
    let center_joined: String = center_fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if ["取消", "决定", "确定", "关闭", "撤退", "续关", "是否执行"]
        .iter()
        .any(|w| center_joined.contains(w))
    {
        return false;
    }
    let controls: String = control_fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    controls.contains("记录") && controls.contains("自动")
}

/// Pure classifier for welfare-servant summon voice dialogue overlays shown
/// immediately after the gold card reveal. Requires `terminalMenu` absent,
/// zero modal/menu/resource keywords, AND explicit servant summon greeting cues
/// (not an arbitrary 4-character sentence with punctuation).
pub(crate) fn is_cn_summon_dialogue_overlay(
    lower_fragments: &[crate::screen::OcrFragment],
    terminal_menu_visible: bool,
) -> bool {
    if terminal_menu_visible
        || lower_fragments.is_empty()
        || contains_ap_recovery_prompt(lower_fragments)
        || contains_defeat_revive_prompt(lower_fragments)
    {
        return false;
    }
    let joined: String = lower_fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    const FORBIDDEN_DIALOG_WORDS: [&str; 15] = [
        "取消", "决定", "确定", "关闭", "返回", "使用", "撤退", "续关", "圣晶石", "令咒", "果实",
        "苹果", "AP", "进行度", "任务",
    ];
    let upper = joined.to_uppercase();
    if FORBIDDEN_DIALOG_WORDS.iter().any(|w| upper.contains(w)) {
        return false;
    }
    const SUMMON_CUES: [&str; 12] = [
        "从者", "Servant", "SERVANT", "职阶", "响应召唤", "应召唤", "御主", "Master", "MASTER",
        "请多关照", "多多指教", "真名",
    ];
    let has_summon_cue = SUMMON_CUES
        .iter()
        .any(|cue| joined.contains(cue) || upper.contains(cue));
    let has_punctuation =
        joined.contains('。') || joined.contains('！') || joined.contains('？') || joined.contains("……");
    joined.chars().count() >= 6 && has_summon_cue && has_punctuation
}

pub(crate) fn contains_ap_recovery_prompt(fragments: &[crate::screen::OcrFragment]) -> bool {
    let joined: String = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.70)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined.is_empty() {
        return false;
    }
    let upper = joined.to_uppercase();
    upper.contains("行动力回复")
        || upper.contains("回复行动力")
        || upper.contains("恢复行动力")
        || upper.contains("行动力恢复")
        || upper.contains("AP恢复")
        || upper.contains("恢复AP")
        || upper.contains("黄金果实")
        || upper.contains("白银果实")
        || upper.contains("赤铜果实")
        || upper.contains("青铜果实")
        || upper.contains("青铜树苗")
        || upper.contains("使用果实")
        || ((upper.contains("果实") || upper.contains("圣晶石") || upper.contains("行动力"))
            && (upper.contains("回复") || upper.contains("恢复")))
}

pub(crate) fn contains_explicit_revive_prompt(fragments: &[crate::screen::OcrFragment]) -> bool {
    let joined: String = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.75)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined.is_empty() {
        return false;
    }
    let has_revive_cost = joined.contains("使用圣晶石")
        || joined.contains("使用令咒")
        || joined.contains("消耗圣晶石")
        || joined.contains("消耗令咒")
        || ((joined.contains("圣晶石") || joined.contains("令咒"))
            && (joined.contains("继续") || joined.contains("复活") || joined.contains("撤退")));
    let has_continue_retreat = joined.contains("是否续关")
        || joined.contains("是否继续战斗")
        || ((joined.contains("继续战斗") || joined.contains("续关")) && joined.contains("撤退"));
    has_revive_cost || has_continue_retreat
}

pub(crate) fn contains_defeat_revive_prompt(fragments: &[crate::screen::OcrFragment]) -> bool {
    let joined: String = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.75)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined.is_empty() {
        return false;
    }
    let has_defeat = joined.contains("败北")
        || joined.contains("战斗失败")
        || joined.contains("全灭")
        || joined.contains("战败");
    has_defeat || contains_explicit_revive_prompt(fragments)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CnStoryModalVerdict {
    DangerousPrompt,
    SafeStrategyTipClose(Point),
    SafeInfoClose(Point),
    None,
}

/// Unified priority classifier for CN Unknown-screen overlays:
/// 1. Explicit revive (`续关`/`使用令咒`/`使用圣晶石`) or AP recovery (`行动力回复`/`果实`)
///    ALWAYS pauses immediately with zero taps.
/// 2. Verified pre-battle strategy tips (`攻略提示`/`战斗提示`/`关卡提示`/`关卡情报` header
///    at y < 0.22 + single centered `关闭` button, zero resource words) are allowed even if
///    their gimmick body mentions `"视为败北"`.
/// 3. Any other defeat wording (`败北`/`战斗失败`/`全灭`/`战败`) pauses immediately.
/// 4. Safe informational modals (`编成限制`/`编成条件`/`新地点开放` etc.) return their close button.
pub(crate) fn classify_cn_story_modal(
    body_fragments: &[crate::screen::OcrFragment],
    title_fragments: &[crate::screen::OcrFragment],
    button_fragments: &[crate::screen::OcrFragment],
) -> CnStoryModalVerdict {
    if contains_explicit_revive_prompt(body_fragments)
        || contains_ap_recovery_prompt(body_fragments)
        || contains_explicit_revive_prompt(title_fragments)
        || contains_ap_recovery_prompt(title_fragments)
    {
        return CnStoryModalVerdict::DangerousPrompt;
    }

    let is_strategy_tip_header = title_fragments.iter().any(|f| {
        if f.ocr_confidence < 0.90 || f.region.y >= 0.22 {
            return false;
        }
        let canon: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        matches!(
            canon.as_str(),
            "攻略提示" | "战斗提示" | "关卡提示" | "关卡情报" | "特攻情报" | "活动加成"
        )
    });
    if is_strategy_tip_header {
        if let Some(close_pt) = story_info_modal_close_button(title_fragments, button_fragments) {
            return CnStoryModalVerdict::SafeStrategyTipClose(close_pt);
        }
    }

    if contains_defeat_revive_prompt(body_fragments) || contains_defeat_revive_prompt(title_fragments)
    {
        return CnStoryModalVerdict::DangerousPrompt;
    }

    if let Some(close_pt) = story_info_modal_close_button(title_fragments, button_fragments) {
        return CnStoryModalVerdict::SafeInfoClose(close_pt);
    }

    CnStoryModalVerdict::None
}

pub(crate) const CN_REWARD_CONTINUE_OCR_AREA: crate::screen::NormRect = crate::screen::NormRect {
    x: 0.28,
    y: 0.82,
    w: 0.44,
    h: 0.16,
};

/// Detect CN's bottom `"请点击游戏界面"` prompt via OCR when template matching
/// misses (e.g. dimmed, animated, or non-standard chapter/section reward banners).
pub(crate) fn cn_reward_continue_ocr_point(
    bottom_fragments: &[crate::screen::OcrFragment],
) -> Option<Point> {
    if contains_ap_recovery_prompt(bottom_fragments)
        || contains_defeat_revive_prompt(bottom_fragments)
    {
        return None;
    }
    bottom_fragments.iter().find_map(|f| {
        if f.ocr_confidence < 0.88 {
            return None;
        }
        let clean: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        (clean.contains("请点击游戏界面")
            || clean.contains("点击游戏界面")
            || clean.contains("请点击画面")
            || clean.contains("请点击屏幕"))
        .then(|| {
            Point::new(
                f.region.x + f.region.w / 2.0,
                f.region.y + f.region.h / 2.0,
            )
        })
    })
}

impl Runner {
    /// Only chapter-clear runs recognize this reward page. The queue still
    /// verifies the actual node state before calling its reward completed.
    pub(crate) fn handle_chapter_clear_reward(&mut self) -> AutomationResult<bool> {
        let next = self
            .sidecar()
            .find_element_by_name(None, "InterludeCompletion", "reward_continue")?;
        let tap_point = if next.found {
            let title = self
                .sidecar()
                .find_element_by_name(None, "InterludeCompletion", "reward_title")?;
            if title.found {
                Some(Point::new(next.x, next.y))
            } else {
                // Section / chapter reward variants (e.g. `获得小节 通关报酬`) have
                // different header layouts whose template scores below 0.82 even
                // when `reward_continue` (`请点击游戏界面`) matches at >0.99.
                if self.check_chapter_clear_defeat_guard()? {
                    return Ok(false);
                }
                let bot = self
                    .sidecar()
                    .ocr_region(None, CN_REWARD_CONTINUE_OCR_AREA)
                    .map(|r| r.fragments)
                    .unwrap_or_default();
                cn_reward_continue_ocr_point(&bot).map(|_| Point::new(next.x, next.y))
            }
        } else {
            None
        };
        let Some(point) = tap_point else {
            return Ok(false);
        };
        if !self.tap_at("ChapterClearReward", point) {
            return Ok(false);
        }
        // The hook is gated to a single run whose count is still zero. The
        // ordinary continue handler has already ended any counted run.
        self.completed_mission_runs = 1;
        self.emit_run_progress();
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        Ok(true)
    }

    /// Hand control back to `cn_chapter_clear::story_phase` once a story battle
    /// has clearly moved past battle results into a reward/cutscene/unlock screen
    /// (`请点击游戏界面`, `获得小节 通关报酬`, holy grail, welfare servant reveal,
    /// credits, map unlock, etc.) instead of timing out 100 ticks in `Unknown`.
    pub(crate) fn probe_story_clear_post_battle_completion(
        &mut self,
        after_battle_result: bool,
        unknown_count: u32,
    ) -> AutomationResult<bool> {
        let has_reward_continue = self
            .sidecar()
            .find_element_by_name(None, "InterludeCompletion", "reward_continue")
            .is_ok_and(|m| m.found);
        let has_tutorial_close = !has_reward_continue
            && self
                .sidecar()
                .find_element_by_name(None, "InterludeCompletion", "tutorial_close")
                .is_ok_and(|m| m.found);
        let has_ocr_continue = !has_reward_continue
            && !has_tutorial_close
            && after_battle_result
            && unknown_count >= 2
            && unknown_count % 3 == 2
            && self
                .sidecar()
                .ocr_region(None, CN_REWARD_CONTINUE_OCR_AREA)
                .is_ok_and(|r| cn_reward_continue_ocr_point(&r.fragments).is_some());
        let sustained_post_result_unknown = after_battle_result && unknown_count >= 12;

        if !(has_reward_continue
            || has_tutorial_close
            || has_ocr_continue
            || sustained_post_result_unknown)
        {
            return Ok(false);
        }
        if self.check_chapter_clear_defeat_guard()? {
            return Ok(true);
        }
        let reason = if has_reward_continue || has_ocr_continue {
            "本场剧情战斗已进入通关报酬/继续画面，交回主线物语流程处理"
        } else if has_tutorial_close {
            "本场剧情战斗已进入战后说明弹窗，交回主线物语流程处理"
        } else {
            "本场剧情战斗已结算并离开结算页，交回主线物语流程继续处理后续过场与奖励"
        };
        self.finish_story_clear_post_battle_handoff(reason);
        Ok(true)
    }

    /// Free Quest first-clear stages 1/3 and 2/3 return straight from battle
    /// results to the chapter map without a repeat dialog or crystal popup.
    pub(crate) fn probe_chapter_clear_map_return(&mut self) -> AutomationResult<bool> {
        let menu = self
            .sidecar()
            .find_element_by_name(None, "Enhancement", "terminalMenu")?
            .found;
        if !menu {
            return Ok(false);
        }
        self.completed_mission_runs = 1;
        self.emit_run_progress();
        self.progress.lock_or_recover().returned_to_map = true;
        self.emit("ChapterClear", "本场首通已返回关卡地图，交回核对进度");
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        Ok(true)
    }

    pub(crate) fn finish_story_clear_post_battle_handoff(&mut self, reason: &str) {
        self.completed_mission_runs = 1;
        self.emit_run_progress();
        self.emit("StoryClear", reason);
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
    }

    pub(crate) fn probe_story_clear_list_return(&mut self) -> AutomationResult<bool> {
        let menu = self
            .sidecar()
            .find_element_by_name(None, "Enhancement", "terminalMenu")?
            .found;
        if !menu {
            return Ok(false);
        }
        self.finish_story_clear_post_battle_handoff("本场剧情战斗已返回关卡列表，交回核对进度");
        Ok(true)
    }

    pub(crate) fn check_chapter_clear_defeat_guard(&mut self) -> AutomationResult<bool> {
        let ocr = self.sidecar().ocr_region(
            None,
            crate::screen::NormRect {
                x: 0.16,
                y: 0.12,
                w: 0.68,
                h: 0.76,
            },
        )?;
        if contains_ap_recovery_prompt(&ocr.fragments) {
            let message = "检测到 AP 恢复弹窗，已安全暂停，绝不消耗苹果或圣晶石";
            self.transition_lifecycle(RunnerLifecycleEvent::Failed {
                message: message.into(),
            });
            self.emit("Unknown", message);
            return Ok(true);
        }
        if contains_explicit_revive_prompt(&ocr.fragments) {
            let message = "检测到战斗败北或续关提示，已安全暂停，绝不消耗圣晶石或令咒";
            self.transition_lifecycle(RunnerLifecycleEvent::Failed {
                message: message.into(),
            });
            self.emit("Unknown", message);
            return Ok(true);
        }
        if !contains_defeat_revive_prompt(&ocr.fragments) {
            return Ok(false);
        }
        // Only `"败北"`-style text appeared without explicit revive/AP buttons:
        // verify it is not a safe pre-battle `攻略提示` gimmick tip modal before pausing.
        let button_frags = self
            .sidecar()
            .ocr_region(None, STORY_INFO_MODAL_BUTTON_AREA)
            .map(|r| r.fragments)
            .unwrap_or_default();
        if matches!(
            classify_cn_story_modal(&ocr.fragments, &ocr.fragments, &button_frags),
            CnStoryModalVerdict::SafeStrategyTipClose(_)
        ) {
            return Ok(false);
        }
        let message = "检测到战斗败北或续关提示，已安全暂停，绝不消耗圣晶石或令咒";
        self.transition_lifecycle(RunnerLifecycleEvent::Failed {
            message: message.into(),
        });
        self.emit("Unknown", message);
        Ok(true)
    }

    pub(crate) fn handle_battle_result_exp(&mut self) -> AutomationResult<()> {
        self.emit("BattleResultExp", "经验结算，前往下一画面");
        self.tap_until_screen_changes(
            "BattleResultExp",
            Screen::BattleResultExp,
            BATTLE_RESULT_EXP_NEXT,
            BATTLE_RESULT_TAP_INTERVAL,
            BATTLE_RESULT_TAP_TIMEOUT,
        )?;
        Ok(())
    }

    /// Final continue page. Branches on `RunConfig::repeat_mission`:
    ///
    /// * `true` — tap "Next" so FGO re-queues the same quest. Per-run
    ///   bookkeeping (team-change flag, battle turn counters, placed-
    ///   servant set) is reset so the next loop reuses pre-battle handlers
    ///   from a clean slate. The pinned support metadata is intentionally
    ///   kept since the same servant is still desired.
    /// * `false` — tap "Close" and transition to `Finished`. The main
    ///   loop's post-handler check exits cleanly so the user sees the
    ///   "已完成" toast.
    pub(crate) fn handle_battle_result_continue(&mut self) -> AutomationResult<()> {
        if self.interlude.is_some() {
            let screen = "BattleResultContinue";
            self.emit(screen, "关闭战斗结算");
            if self.tap_until_screen_changes(
                screen,
                Screen::BattleResultContinue,
                BATTLE_RESULT_CONTINUE_STOP,
                BATTLE_RESULT_TAP_INTERVAL,
                BATTLE_RESULT_TAP_TIMEOUT,
            )? {
                self.finish_interlude_takeover_after_settlement();
            } else if !self.is_cancelled()
                && !matches!(*self.state.lock_or_recover(), RunnerState::Error { .. })
            {
                self.fail_action(screen, "关闭战斗结算", "请在游戏内手动关闭结算页".into());
            }
            return Ok(());
        }

        if self.battle_result_continue_handled {
            self.emit("BattleResultContinue", "等待结算页切换…");
            thread::sleep(ACTION_DELAY);
            return Ok(());
        }
        self.battle_result_continue_handled = true;

        if self.rank_up_quest_active() {
            self.record_quest_battle_completion();
            self.emit("BattleResultContinue", "结束当前强化关卡，返回任务列表");
            if !self.tap_at("BattleResultContinue", BATTLE_RESULT_CONTINUE_STOP) {
                return Ok(());
            }
            self.mark_rank_up_quest_return_pending();
            thread::sleep(ACTION_DELAY);
            return Ok(());
        }

        self.completed_mission_runs += 1;
        self.emit_run_progress();
        self.maintenance_checkpoint()?;

        let reached_run_cap = self
            .config
            .max_mission_runs
            .is_some_and(|max| self.completed_mission_runs >= max);
        let should_repeat = self.config.max_mission_runs.is_some() || self.config.repeat_mission;

        let may_repeat = should_repeat && !reached_run_cap;
        if may_repeat
            && !self.should_stop_after_current()
            && self.maintenance_restock_if_needed(true)?
        {
            return Ok(());
        }
        if may_repeat
            && !self.should_stop_after_current()
            && self.maintenance_return_for_rotation()?
        {
            return Ok(());
        }
        if may_repeat
            && !self.should_stop_after_current()
            && self.server == Server::Cn
            && !self.sync_cn_quest_items(true)?
        {
            return Ok(());
        }
        if self.is_cancelled() {
            return Ok(());
        }
        if may_repeat && !self.should_stop_after_current() {
            self.emit("BattleResultContinue", "继续重复任务");
            if !self.tap_at("BattleResultContinue", BATTLE_RESULT_CONTINUE_REPEAT) {
                return Ok(());
            }
            self.team_changed = false;
            self.servants_placed.clear();
            self.battle = BattleState::new();
            thread::sleep(ACTION_DELAY);
        } else {
            self.emit(
                "BattleResultContinue",
                &format!("结束任务（已完成 {} 轮）", self.completed_mission_runs),
            );
            if !self.tap_at("BattleResultContinue", BATTLE_RESULT_CONTINUE_STOP) {
                return Ok(());
            }
            self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        }
        Ok(())
    }
}

#[cfg(test)]
mod chapter_clear_reward_tests {
    use super::*;

    #[test]
    fn first_result_frame_or_count_latches_even_when_the_next_frame_is_battle() {
        for screen in [
            Screen::BattleResultBond,
            Screen::BattleResultExp,
            Screen::BattleResultLoot,
            Screen::BattleResultFriendRequest,
            Screen::BattleResultContinue,
        ] {
            let mut progress = BattleRunProgressEvent::default();
            progress.observe_battle_screen(Screen::Battle);
            assert!(!progress.reached_settlement);
            progress.observe_battle_screen(screen);
            assert!(progress.reached_settlement);
            progress.observe_battle_screen(Screen::Unknown);
            progress.observe_battle_screen(Screen::Battle);
            assert!(progress.reached_settlement);
        }
        let mut progress = BattleRunProgressEvent {
            completed_runs: 1,
            ..Default::default()
        };
        progress.observe_battle_screen(Screen::Unknown);
        assert!(progress.reached_settlement);
    }
    #[test]
    fn reward_hook_is_scoped_to_confirmed_single_battle_settlement() {
        assert!(chapter_clear_reward_probe(
            true,
            Server::Cn,
            Screen::BattleResultLoot,
            Screen::Unknown,
            0
        ));
        assert!(chapter_clear_reward_probe(
            true,
            Server::Cn,
            Screen::BattleResultExp,
            Screen::InterludeCompletion,
            0
        ));
        assert!(!chapter_clear_reward_probe(
            false,
            Server::Cn,
            Screen::BattleResultLoot,
            Screen::Unknown,
            0
        ));
        assert!(!chapter_clear_reward_probe(
            true,
            Server::Jp,
            Screen::BattleResultLoot,
            Screen::Unknown,
            0
        ));
        assert!(!chapter_clear_reward_probe(
            true,
            Server::Cn,
            Screen::Battle,
            Screen::Unknown,
            0
        ));
        assert!(!chapter_clear_reward_probe(
            true,
            Server::Cn,
            Screen::SupportSelect,
            Screen::Unknown,
            0
        ));
        assert!(!chapter_clear_reward_probe(
            true,
            Server::Cn,
            Screen::BattleResultContinue,
            Screen::Unknown,
            1
        ));
        assert!(!chapter_clear_reward_probe(
            true,
            Server::Cn,
            Screen::BattleResultLoot,
            Screen::BattleResultContinue,
            0
        ));
    }

    #[test]
    fn chapter_clear_map_return_probe_accepts_post_loot_return_only() {
        assert!(chapter_clear_returned_to_map_probe(
            true,
            Server::Cn,
            Screen::BattleResultLoot,
            Screen::Unknown,
            0
        ));
        assert!(chapter_clear_returned_to_map_probe(
            true,
            Server::Cn,
            Screen::BattleResultFriendRequest,
            Screen::Unknown,
            0
        ));
        assert!(!chapter_clear_returned_to_map_probe(
            false,
            Server::Cn,
            Screen::BattleResultLoot,
            Screen::Unknown,
            0
        ));
        assert!(!chapter_clear_returned_to_map_probe(
            true,
            Server::Jp,
            Screen::BattleResultLoot,
            Screen::Unknown,
            0
        ));
        assert!(!chapter_clear_returned_to_map_probe(
            true,
            Server::Cn,
            Screen::Battle,
            Screen::Unknown,
            0
        ));
        assert!(!chapter_clear_returned_to_map_probe(
            true,
            Server::Cn,
            Screen::BattleResultLoot,
            Screen::Unknown,
            1
        ));
    }

    #[test]
    fn post_result_latch_survives_phantom_post_loot_battle_frame_and_resets_on_new_entry() {
        // Live OC4 regression: BattleResultBond -> Exp -> Loot -> 1 phantom
        // Screen::Battle glitch during fade -> Unknown (spot quest list with 菜单).
        let mut latch = None;
        for screen in [
            Screen::SupportSelect,
            Screen::TeamConfirm,
            Screen::Battle,
            Screen::Attack,
            Screen::Battle,
        ] {
            latch = update_post_result_latch(latch, screen);
            assert_eq!(latch, None, "must stay unlatched before settlement");
        }
        latch = update_post_result_latch(latch, Screen::BattleResultBond);
        assert_eq!(latch, Some(Screen::BattleResultBond));
        latch = update_post_result_latch(latch, Screen::BattleResultExp);
        assert_eq!(latch, Some(Screen::BattleResultExp));
        latch = update_post_result_latch(latch, Screen::BattleResultLoot);
        assert_eq!(latch, Some(Screen::BattleResultLoot));

        // Phantom non-actionable Screen::Battle glitch during post-loot fade
        // must NOT erase BattleResultLoot.
        latch = update_post_result_latch(latch, Screen::Battle);
        assert_eq!(latch, Some(Screen::BattleResultLoot));
        let effective = latch.unwrap_or(Screen::Battle);
        assert!(chapter_clear_returned_to_map_probe(
            true,
            Server::Cn,
            effective,
            Screen::Unknown,
            0
        ));
        assert!(chapter_clear_reward_probe(
            true,
            Server::Cn,
            effective,
            Screen::Unknown,
            0
        ));
        assert!(story_clear_returned_to_list_probe(
            true,
            Server::Cn,
            effective,
            Screen::Unknown,
            0
        ));

        // Transitioning into BattleResultContinue updates the latch so map-return
        // does not fire prematurely, and entering SupportSelect / TeamConfirm /
        // Attack clears it for the next battle.
        latch = update_post_result_latch(latch, Screen::BattleResultContinue);
        assert_eq!(latch, Some(Screen::BattleResultContinue));
        assert!(!chapter_clear_returned_to_map_probe(
            true,
            Server::Cn,
            latch.unwrap(),
            Screen::Unknown,
            0
        ));
        for reset_screen in [
            Screen::SupportSelect,
            Screen::TeamConfirm,
            Screen::TeamChange,
            Screen::ServantSelect,
            Screen::RankUpQuest,
            Screen::Attack,
            Screen::APRecovery,
        ] {
            let cleared = update_post_result_latch(Some(Screen::BattleResultLoot), reset_screen);
            assert_eq!(cleared, None, "expected latch clear on {reset_screen:?}");
        }
    }

    #[test]
    fn story_clear_handoff_accepts_post_battle_story_and_completion_only() {
        assert!(story_clear_post_battle_handoff(
            true,
            Server::Cn,
            Screen::BattleResultLoot,
            Screen::InterludeStory,
            0
        ));
        assert!(story_clear_post_battle_handoff(
            true,
            Server::Cn,
            Screen::BattleResultExp,
            Screen::InterludeCompletion,
            0
        ));
        assert!(!story_clear_post_battle_handoff(
            false,
            Server::Cn,
            Screen::BattleResultLoot,
            Screen::InterludeStory,
            0
        ));
        assert!(!story_clear_post_battle_handoff(
            true,
            Server::Cn,
            Screen::Battle,
            Screen::InterludeStory,
            0
        ));
        assert!(!story_clear_post_battle_handoff(
            true,
            Server::Cn,
            Screen::BattleResultLoot,
            Screen::InterludeStory,
            1
        ));
        assert!(story_clear_returned_to_list_probe(
            true,
            Server::Cn,
            Screen::BattleResultLoot,
            Screen::Unknown,
            0
        ));
        assert!(!story_clear_returned_to_list_probe(
            true,
            Server::Cn,
            Screen::Battle,
            Screen::Unknown,
            0
        ));
    }

    #[test]
    fn story_info_modal_close_button_matches_formation_notice_and_rejects_spend_dialogs() {
        let frag = |text: &str, x: f64, y: f64| crate::screen::OcrFragment {
            text: text.into(),
            region: crate::screen::NormRect {
                x,
                y,
                w: 0.08,
                h: 0.06,
            },
            ocr_confidence: 0.99,
        };
        let pt = story_info_modal_close_button(&[frag("编成限制", 0.43, 0.09)], &[frag("关闭", 0.46, 0.80)])
            .expect("should match 编成限制 + 关闭");
        assert!((pt.x - 0.50).abs() < 0.01);
        assert!((pt.y - 0.83).abs() < 0.01);

        assert!(story_info_modal_close_button(&[frag("AP恢复", 0.43, 0.09)], &[frag("关闭", 0.46, 0.80)]).is_none());
        assert!(story_info_modal_close_button(&[frag("战斗败北", 0.43, 0.09)], &[frag("关闭", 0.46, 0.80)]).is_none());
        assert!(story_info_modal_close_button(&[frag("编成限制", 0.43, 0.09)], &[frag("确定", 0.46, 0.80)]).is_none());

        let yes_pt = story_abort_quest_confirm_yes_button(
            &[
                frag("关卡中断", 0.44, 0.33),
                frag("将返回关卡选择界面。", 0.36, 0.37),
                frag("将不消耗道具。", 0.40, 0.56),
            ],
            &[frag("是", 0.63, 0.73)],
        )
        .expect("should match 关卡中断 + 是");
        assert!((yes_pt.x - 0.67).abs() < 0.02);
        assert!((yes_pt.y - 0.76).abs() < 0.02);

        assert!(story_abort_quest_confirm_yes_button(
            &[frag("使用圣晶石继续战斗", 0.36, 0.37)],
            &[frag("是", 0.63, 0.73)],
        )
        .is_none());

        assert!(is_cn_story_start_confirm_body(&[
            frag("该任务没有战斗", 0.41, 0.41),
            frag("是否开始任务？", 0.39, 0.65),
        ]));
        assert!(is_cn_story_start_confirm_body(&[
            frag("本关卡的战斗内容会随着对话时的剧情选择而发生变化。", 0.28, 0.36),
            frag("是否开始关卡？", 0.39, 0.51),
        ]));
        assert!(!is_cn_story_start_confirm_body(&[
            frag("消耗圣晶石恢复AP", 0.41, 0.41),
            frag("是否开始任务？", 0.39, 0.65),
        ]));
        assert!(story_reward_replacement_start_button(
            &[
                frag("关于灵衣的替换", 0.40, 0.31),
                frag("已获得过灵衣开放权时，", 0.30, 0.46),
                frag("将会被替换成稀有魔力棱镜1个。", 0.28, 0.52),
            ],
            &[frag("开始", 0.63, 0.77)],
        )
        .is_some());
        assert!(story_reward_replacement_start_button(
            &[frag("消耗圣晶石替换", 0.40, 0.31)],
            &[frag("开始", 0.63, 0.77)],
        )
        .is_none());
        assert!(story_info_modal_close_button(
            &[frag("新地点开放", 0.45, 0.12)],
            &[frag("关闭", 0.48, 0.80)],
        )
        .is_some());
        assert!(story_info_modal_close_button(
            &[
                frag("在「市中心」", 0.43, 0.33),
                frag("出现了特别观光关卡。", 0.40, 0.38),
                frag("通关特别观光关卡，", 0.40, 0.47),
                frag("提升幸福计数值吧！", 0.40, 0.52),
            ],
            &[frag("关闭", 0.48, 0.77)],
        )
        .is_some());
        assert!(story_info_modal_close_button(
            &[frag("出击不可：编制需符合要求", 0.40, 0.38)],
            &[frag("关闭", 0.48, 0.77)],
        )
        .is_none());
        assert!(story_info_modal_close_button(
            &[frag("消耗圣晶石开放", 0.45, 0.12)],
            &[frag("关闭", 0.48, 0.80)],
        )
        .is_none());
        assert!(story_info_modal_close_button(
            &[frag("编成条件", 0.46, 0.11), frag("需要设置3骑从者", 0.44, 0.48)],
            &[frag("关闭", 0.46, 0.80)],
        )
        .is_some());
        assert!(story_info_modal_close_button(
            &[
                frag("攻略提示", 0.46, 0.13),
                frag("如果不在8回合内击败所有敌人就视为败北。", 0.25, 0.34),
                frag("敌人无法进行普通行动。", 0.25, 0.55),
            ],
            &[frag("关闭", 0.46, 0.75)],
        )
        .is_some());
        assert!(story_info_modal_close_button(
            &[frag("攻略提示", 0.46, 0.13), frag("使用圣晶石续关", 0.25, 0.34)],
            &[frag("关闭", 0.46, 0.75)],
        )
        .is_none());
        assert!(story_info_modal_close_button(
            &[
                frag("领取结果", 0.44, 0.13),
                frag("占星茶壶×1", 0.42, 0.21),
                frag("圣晶石×3", 0.42, 0.26),
            ],
            &[frag("关闭", 0.46, 0.75)],
        )
        .is_some());
        assert!(story_info_modal_close_button(
            &[frag("领取结果", 0.44, 0.13), frag("AP恢复", 0.42, 0.21)],
            &[frag("关闭", 0.46, 0.75)],
        )
        .is_none());
        assert!(story_info_modal_close_button(
            &[
                frag("道具自动使用设定", 0.36, 0.14),
                frag("任务开始时自动使用道具", 0.32, 0.30),
            ],
            &[frag("关闭", 0.46, 0.76)],
        )
        .is_none());
        assert!(story_optional_feature_prompt_cancel_button(
            &[frag("日历提醒订阅功能已实装", 0.34, 0.16)],
            &[frag("取消", 0.31, 0.74)],
        )
        .is_some());
        assert!(story_optional_feature_prompt_cancel_button(
            &[frag("日历提醒订阅功能已实装", 0.34, 0.16), frag("消耗圣晶石", 0.34, 0.30)],
            &[frag("取消", 0.31, 0.74)],
        )
        .is_none());
        assert!(story_optional_feature_prompt_cancel_button(
            &[frag("日历提醒订阅功能已实装", 0.34, 0.16)],
            &[frag("开启", 0.62, 0.74)],
        )
        .is_none());
        assert!(cn_reward_continue_ocr_point(&[frag("请点击游戏界面", 0.39, 0.85)]).is_some());
        assert!(cn_reward_continue_ocr_point(&[
            frag("请点击游戏界面", 0.39, 0.85),
            frag("AP恢复", 0.39, 0.80),
        ])
        .is_none());
        assert!(cn_reward_continue_ocr_point(&[
            frag("请点击游戏界面", 0.39, 0.85),
            frag("战斗败北", 0.39, 0.80),
        ])
        .is_none());

        let auto_pt = story_auto_formation_confirm_button(
            &[
                frag("自动编成执行确认", 0.44, 0.10),
                frag("该关卡为不使用通常编队设置的特殊关卡", 0.32, 0.21),
                frag("是否进行自动编队？", 0.42, 0.42),
            ],
            &[frag("自动编成", 0.68, 0.81)],
        )
        .expect("should match special-quest auto-formation confirm");
        assert!((auto_pt.x - 0.72).abs() < 0.02);
        assert!(story_auto_formation_confirm_button(
            &[frag("是否进行自动编队？", 0.42, 0.42)],
            &[frag("自动编成", 0.68, 0.81)],
        )
        .is_none());
        assert!(story_auto_formation_confirm_button(
            &[frag("自动编成执行确认", 0.44, 0.10), frag("消耗圣晶石", 0.42, 0.42)],
            &[frag("自动编成", 0.68, 0.81)],
        )
        .is_none());

        let apply_pt = story_auto_formation_apply_button(
            &[frag("编成限制", 0.46, 0.03), frag("请将玛修设置为首发队员。", 0.40, 0.09)],
            &[frag("决定", 0.87, 0.90)],
        )
        .expect("should match restricted formation preview 决定");
        assert!((apply_pt.x - 0.91).abs() < 0.02);
        assert!(story_auto_formation_apply_button(
            &[frag("撤退", 0.46, 0.20)],
            &[frag("决定", 0.87, 0.90)],
        )
        .is_none());
    }

    #[test]
    fn defeat_revive_guard_flags_saint_quartz_and_command_spell_continue_dialogs() {
        let make = |texts: &[&str]| {
            texts
                .iter()
                .map(|text| crate::screen::OcrFragment {
                    text: (*text).to_string(),
                    ocr_confidence: 0.96,
                    region: crate::screen::NormRect {
                        x: 0.3,
                        y: 0.4,
                        w: 0.3,
                        h: 0.05,
                    },
                })
                .collect::<Vec<_>>()
        };
        assert!(contains_defeat_revive_prompt(&make(&[
            "是否使用圣晶石继续战斗？",
            "撤退"
        ])));
        assert!(contains_defeat_revive_prompt(&make(&[
            "使用3划令咒复活",
            "撤退"
        ])));
        assert!(contains_defeat_revive_prompt(&make(&[
            "是否使用3划令咒或1个圣晶石续关？",
            "撤退",
            "使用令咒",
            "使用圣晶石"
        ])));
        assert!(contains_defeat_revive_prompt(&make(&["战斗失败"])));
        assert!(contains_defeat_revive_prompt(&make(&["败北"])));
        assert!(!contains_defeat_revive_prompt(&make(&[
            "任务完成",
            "获得报酬",
            "获得圣晶石×1"
        ])));
        assert!(!contains_defeat_revive_prompt(&make(&[
            "首次报酬",
            "消耗AP0"
        ])));
    }

    #[test]
    fn classify_cn_story_modal_distinguishes_strategy_tip_from_defeat_and_ap_recovery() {
        let make_at = |text: &str, x: f64, y: f64| crate::screen::OcrFragment {
            text: text.into(),
            ocr_confidence: 0.97,
            region: crate::screen::NormRect {
                x,
                y,
                w: 0.2,
                h: 0.05,
            },
        };
        let close_btn = vec![make_at("关闭", 0.45, 0.80)];

        // Positive: `攻略提示` header (y < 0.22) whose body explains gimmick using `"视为败北"`.
        let tip_title = vec![
            make_at("攻略提示", 0.44, 0.14),
            make_at("如果不在8回合内击败所有敌人就视为败北", 0.28, 0.45),
        ];
        assert!(matches!(
            classify_cn_story_modal(&tip_title, &tip_title, &close_btn),
            CnStoryModalVerdict::SafeStrategyTipClose(_)
        ));

        // Negative 1: real defeat / continue dialog MUST ALWAYS return DangerousPrompt.
        let revive_body = vec![
            make_at("续关", 0.46, 0.16),
            make_at("是否使用3划令咒或1个圣晶石续关？", 0.30, 0.32),
            make_at("撤退", 0.22, 0.44),
            make_at("使用令咒", 0.45, 0.44),
            make_at("使用圣晶石", 0.70, 0.44),
        ];
        assert_eq!(
            classify_cn_story_modal(&revive_body, &revive_body, &close_btn),
            CnStoryModalVerdict::DangerousPrompt
        );

        // Negative 2: CN AP recovery fruit dialogs MUST ALWAYS return DangerousPrompt.
        let apple_body = vec![
            make_at("行动力回复", 0.44, 0.16),
            make_at("是否消耗1个白银果实回复行动力？", 0.30, 0.40),
        ];
        assert!(contains_ap_recovery_prompt(&apple_body));
        assert_eq!(
            classify_cn_story_modal(&apple_body, &apple_body, &close_btn),
            CnStoryModalVerdict::DangerousPrompt
        );
    }

    #[test]
    fn tutorial_forward_no_skip_and_summon_classifiers_reject_negative_cases() {
        let mk = |text: &str, x: f64, y: f64| crate::screen::OcrFragment {
            text: text.into(),
            ocr_confidence: 0.96,
            region: crate::screen::NormRect { x, y, w: 0.10, h: 0.05 },
        };

        // Tutorial `[前进]` requires terminalMenu absent and unique exact match.
        assert!(detect_cn_tutorial_forward_button(&[mk("前进", 0.85, 0.91)], false).is_some());
        assert!(detect_cn_tutorial_forward_button(&[mk("前进", 0.85, 0.91)], true).is_none());
        assert!(detect_cn_tutorial_forward_button(&[mk("前进道路", 0.85, 0.91)], false).is_none());
        assert!(
            detect_cn_tutorial_forward_button(&[mk("前进", 0.82, 0.91), mk("前进", 0.90, 0.91)], false)
                .is_none()
        );

        // No-skip dialogue (`记录` + `自动`) MUST reject when occluded by a modal dialog.
        let controls = vec![mk("记录", 0.93, 0.78), mk("自动", 0.93, 0.84)];
        assert!(is_cn_no_skip_dialogue_overlay(&controls, &[], false));
        assert!(!is_cn_no_skip_dialogue_overlay(&controls, &[mk("是否执行？", 0.45, 0.45)], false));
        assert!(!is_cn_no_skip_dialogue_overlay(&controls, &[mk("确定", 0.65, 0.75)], false));
        assert!(!is_cn_no_skip_dialogue_overlay(&controls, &[], true));

        // Summon dialogue MUST reject ordinary 4-char sentences without summon cues.
        assert!(!is_cn_summon_dialogue_overlay(&[mk("今天天气真好。", 0.2, 0.82)], false));
        assert!(!is_cn_summon_dialogue_overlay(&[mk("通信连接失败。", 0.2, 0.82)], false));
        assert!(!is_cn_summon_dialogue_overlay(
            &[mk("从者，请多关照。", 0.2, 0.82), mk("决定", 0.65, 0.80)],
            false
        ));
        assert!(is_cn_summon_dialogue_overlay(
            &[mk("从者Archer，响应召唤而来。请多关照，御主！", 0.15, 0.82)],
            false
        ));

        // Real CN `ap_recovery_cn_enabled_row.png` text MUST abort dangerous resource check.
        let ap_row_ocr = vec![
            mk("物品", 0.22, 0.20),
            mk("自银果实202个持有消耗1个，回复行动力50%", 0.35, 0.25),
            mk("青铜果实104个持有消耗1个，回复行动力+40", 0.35, 0.45),
        ];
        assert!(check_cn_dangerous_resource_screen(Some(Screen::APRecovery), &ap_row_ocr).is_err());
        assert!(check_cn_dangerous_resource_screen(None, &ap_row_ocr).is_err());
    }
}

mod bond;
pub(crate) use bond::*;
mod loot;
// Retain the original result-policy API for callers and domain regression tests.
#[allow(unused_imports)]
pub(crate) use loot::*;
