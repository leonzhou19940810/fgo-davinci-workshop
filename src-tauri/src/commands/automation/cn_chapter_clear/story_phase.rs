//! CN Main Interlude (zero AP) and main story (natural AP) workflow.
//!
//! Operates directly on the currently open quest list in BlueStacks:
//! 1. Scans visible story rows (skipping Free Quests and cleared rows).
//! 2. Re-verifies the mode-specific AP ceiling and item price before every entry.
//! 3. Drives each phase through start-confirm, story skip, optional single battle,
//!    post-battle story skip, and completion notices back to the quest list.
//! 4. Verifies live progress advancement after every phase; immediately pauses on
//!    unsafe costs, defeat/revive prompts or unknown screens. StoryPush can wait for natural AP.

use super::{ChapterClearMode, StoryApPolicy, WaitingApStatus};
use super::workflow::{pause, single_story_battle_config, BattleOutcome};
use super::{
    is_non_story_activity_title, is_special_story_quest, ChapterClearQuestProgress,
    ChapterClearQuestStatus, ChapterClearStage, Saved, SPECIAL_QUEST_PAUSE_TOKEN,
};
use crate::runner::{RunConfig, StoryApRecoveryOutcome};
use crate::screen::{Point, Screen, StoryMapAction, StoryMapKind, StoryQuestListView, StoryQuestRow};

pub(super) fn canonical_title(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

pub(super) fn display_title(row: &StoryQuestRow) -> String {
    let trimmed = row.title.trim();
    if trimmed.is_empty() {
        format!("列表第 {} 像素行关卡", row.row_top)
    } else {
        trimmed.to_string()
    }
}

pub(super) fn story_quest_key(title: &str) -> u32 {
    let canon = canonical_title(title);
    let mut hash: u32 = 2_166_136_261;
    for byte in canon.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    if hash == 0 {
        1
    } else {
        hash
    }
}

impl StoryQuestListView {
    pub(in crate::commands::automation) fn scroll_signature(&self) -> Vec<(String, i32)> {
        self.rows
            .iter()
            .map(|row| {
                // Successive sub-quests can have the same title at the same Y.
                let key = format!(
                    "{}:{:?}/{:?}:{:?}:{}:{}:{}",
                    canonical_title(&row.title),
                    row.progress,
                    row.total,
                    row.cleared,
                    row.locked,
                    row.is_free_quest,
                    row.item_cost
                );
                (key, row.row_top / 20)
            })
            .collect()
    }

    pub(in crate::commands::automation) fn can_scroll_story(
        &self,
        visited: &[Vec<(String, i32)>],
    ) -> Result<bool, String> {
        if self.rows.is_empty() {
            return Err("未读清地点列表，未找到可核实的关卡，无法确认已到底，请核对后继续".into());
        }
        if self.at_bottom {
            return Ok(false);
        }
        if visited.len() >= 10 {
            return Err("已滑动 10 次仍未确认列表底部，请手动核对后继续".into());
        }
        // Retry a swallowed gesture once. A repeat before the last
        // page means either a cycle or a second failed swipe.
        if let Some((_, earlier)) = visited.split_last() {
            if earlier.contains(&self.scroll_signature()) {
                return Err("地点列表滑动无进展或回到旧页，未确认到底，请手动核对后继续".into());
            }
        }
        Ok(true)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum StoryListDecision {
    Enter(StoryQuestRow),
    UnreadableAp(StoryQuestRow, UnreadApPause, String),
    ScrollDown,
    Done,
    Pause(String),
}

// Persist the offer, never permission to tap. The id distinguishes two
// consecutive pauses in the same workflow, even for identical quest titles.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UnreadApPause {
    id: String,
    // Current-map progress keys are title hashes, never catalog identities.
    #[serde(default)]
    quest_id: Option<u32>,
    title: String,
    chapter_header: String,
    progress: u32,
    total: u32,
}

impl UnreadApPause {
    pub(super) fn for_row(
        row: &StoryQuestRow,
        view: &StoryQuestListView,
        policy: StoryApPolicy,
        catalog_ap: Option<u32>,
    ) -> Option<Self> {
        if row.ap.is_some() || policy == StoryApPolicy::ZeroOnly || story_ap_ceiling(policy, catalog_ap) == 0 {
            return None;
        }
        let pause = Self {
            id: uuid::Uuid::new_v4().to_string(),
            quest_id: None,
            title: row.title.clone(),
            chapter_header: canonical_story_title(&view.chapter_header),
            progress: row.progress?,
            total: row.total?,
        };
        pause.verify(view, policy, catalog_ap).ok()?;
        Some(pause)
    }

    fn matches_target(&self, workflow: &super::ChapterClearWorkflow) -> bool {
        let Some(id) = self.quest_id else { return false };
        let policy = workflow.story_policy();
        if !matches!(policy, StoryApPolicy::NaturalAp { .. }) {
            return false;
        }
        if workflow.chapter_id == 0 {
            return story_ap_ceiling(policy, None) > 0;
        }
        // Include completed and skipped predecessors. A manually cleared
        // same-name quest can be replaced by its successor while paused.
        let Some(target) = workflow.quests.iter().find(|q| !q.status.done()) else {
            return false;
        };
        target.quest_id == id
            && workflow.current_quest_id == Some(id)
            && unique_story_id(&self.title, workflow.quests.iter().map(|q| (q.quest_id, q.title.as_str()))) == Some(id)
            && story_ap_ceiling(policy, target.catalog_ap) > 0
    }

    pub(super) fn verify_bound<'a>(
        &self,
        view: &'a StoryQuestListView,
        workflow: &super::ChapterClearWorkflow,
        catalog_ap: Option<u32>,
    ) -> Result<&'a StoryQuestRow, String> {
        if !self.matches_target(workflow) {
            return Err("无法唯一核对原暂停节次或费用上限已变化，未点击关卡".into());
        }
        self.verify(view, workflow.story_policy(), catalog_ap)
    }

    fn verify<'a>(
        &self,
        view: &'a StoryQuestListView,
        policy: StoryApPolicy,
        catalog_ap: Option<u32>,
    ) -> Result<&'a StoryQuestRow, String> {
        let StoryApPolicy::NaturalAp {
            max_ap_per_phase, ..
        } = policy
        else {
            return Err("仅推主线可确认未读清的 AP".into());
        };
        if blocked_story_push_view(view, max_ap_per_phase.is_some())
            || canonical_story_title(&view.chapter_header) != self.chapter_header
        {
            return Err("当前章节、地图机关或点数条件已变化，未点击关卡".into());
        }
        let mut rows = view
            .rows
            .iter()
            .filter(|r| story_titles_fuzzy_same(&r.title, &self.title));
        let row = rows.next().ok_or("原暂停关卡已不在当前列表，未点击关卡")?;
        // The normal fuzzy matcher can treat Ⅱ -> Ⅲ as trailing ASCII
        // noise. For a manual exception it may veto ambiguity, never grant it.
        if rows.next().is_some()
            || canonical_story_title(&row.title) != canonical_story_title(&self.title)
            || row.restricted
            || row.progress != Some(self.progress)
            || row.total != Some(self.total)
        {
            return Err("关卡标题或阶段已变化、匹配不唯一或存在编成限制，未点击关卡".into());
        }
        validate_story_row(row, policy, catalog_ap, true)?;
        Ok(row)
    }
}

impl Saved {
    pub(super) fn can_confirm_unread_ap(&self) -> bool {
        let w = &self.workflow;
        w.stage == ChapterClearStage::Paused
            && w.mode == ChapterClearMode::StoryPush
            && matches!(w.story_policy(), StoryApPolicy::NaturalAp { .. })
            && !self.needs_manual_confirmation()
            && !w.paused_in_battle
            && w.waiting_ap.is_none()
            && w.unread_ap_pause.as_ref().is_some_and(|offer| offer.matches_target(w))
    }

    pub(super) fn take_unread_ap_pause(
        &mut self,
        requested: Option<&str>,
    ) -> Result<Option<UnreadApPause>, String> {
        if let Some(id) = requested {
            if !self.can_confirm_unread_ap()
                || !self.workflow.can_force_enter_unread_ap
                || !self
                    .workflow
                    .unread_ap_pause
                    .as_ref()
                    .is_some_and(|p| p.id == id)
            {
                return Err("本次未读清 AP 的确认已失效，请重新核对关卡".into());
            }
        }
        self.workflow.can_force_enter_unread_ap = false;
        Ok(self
            .workflow
            .unread_ap_pause
            .take()
            .filter(|_| requested.is_some()))
    }

    fn pause_unread_ap(&mut self, reason: String, mut offer: Option<UnreadApPause>) {
        pause(self, reason);
        if self.workflow.chapter_id != 0 {
            if let Some(offer) = &mut offer {
                offer.quest_id = self.workflow.current_quest_id;
            }
        }
        self.workflow.unread_ap_pause = offer;
        super::sync_workflow_flags(self);
    }
}

// This lookup runs only for an otherwise eligible quick-mode pause. A missing
// catalog or ambiguous title never blocks normal, price-verified progression.
async fn save_quick_pause(
    port: &mut impl StoryPort,
    mut saved: Saved,
    reason: String,
    mut offer: Option<UnreadApPause>,
) -> Result<(), String> {
    if let Some(offer) = &mut offer {
        offer.quest_id = port.unique_main_story_id(&offer.title).await;
    }
    saved.pause_unread_ap(reason, offer);
    port.save(saved)
}

pub(super) fn unique_story_id<'a>(
    title: &str,
    quests: impl Iterator<Item = (u32, &'a str)>,
) -> Option<u32> {
    let title = canonical_story_title(title);
    if title.is_empty() {
        return None;
    }
    let mut ids = quests.filter_map(|(id, name)| (canonical_story_title(name) == title).then_some(id));
    let first = ids.next()?;
    ids.next().is_none().then_some(first)
}

fn offer_after_phase(
    before: &StoryQuestRow,
    after: &StoryQuestListView,
    policy: StoryApPolicy,
    catalog_ap: Option<u32>,
) -> Option<UnreadApPause> {
    // Never authorize replay of an unverified settlement.
    find_matching_story_row(&after.rows, before)
        .filter(|r| r.total == before.total && r.progress > before.progress)
        .and_then(|r| UnreadApPause::for_row(r, after, policy, catalog_ap))
}

pub(super) fn story_ap_ceiling(policy: StoryApPolicy, catalog_ap: Option<u32>) -> u32 {
    let ceiling = catalog_ap.filter(|&cost| cost < 999).unwrap_or(40);
    match policy {
        StoryApPolicy::NaturalAp {
            max_ap_per_phase: Some(limit),
            ..
        } => ceiling.min(limit),
        _ => ceiling,
    }
}

/// Names what was read, so that a report shows whether the price is too high or
/// the reading is wrong.
fn unclear_price(label: &str, row: &StoryQuestRow, ceiling: u32) -> String {
    let mut seen = row.ap_observed.clone();
    seen.extend(row.ap);
    seen.sort_unstable();
    seen.dedup();
    let list = seen.iter().map(u32::to_string).collect::<Vec<_>>().join("、");
    if !row.ap_conflict && seen.len() == 1 && seen[0] > ceiling {
        return format!("关卡「{label}」读到 {list} AP，超过上限 {ceiling} AP，已安全暂停，请核对关卡");
    }
    let read = if seen.is_empty() {
        "没有读到完整数字".into()
    } else {
        format!("读到 {list}")
    };
    format!(
        "关卡「{label}」费用没读准（{read}，上限 {ceiling} AP），已安全暂停，没有进入关卡；请重新核对，仍不行请把关卡列表截图和诊断包一起反馈"
    )
}

/// A new quest card shines, and the light passing over the price makes it look
/// damaged. Such a page is read again, up to five times. A clean page replaces the
/// doubtful one only while nothing but 0 was seen: any other number is evidence of
/// a price, and no later reading may wipe it out.
pub(super) fn read_until_priced(
    mut read: impl FnMut() -> Result<StoryQuestListView, String>,
) -> Result<StoryQuestListView, String> {
    let doubtful = |r: &&StoryQuestRow| {
        !r.item_cost
            && !r.locked
            && !r.is_free_quest
            && r.cleared != Some(true)
            && (r.ap.is_none() || r.ap_conflict)
    };
    let priced = |r: &StoryQuestRow| r.ap.into_iter().chain(r.ap_observed.clone()).any(|ap| ap > 0);
    let first = read()?;
    if !first.rows.iter().any(|r| doubtful(&r)) {
        return Ok(first);
    }
    if first.rows.iter().filter(doubtful).any(priced) {
        return Ok(first);
    }
    // If the doubt lasts, return the page that shows it. An empty reading alone
    // would offer to enter without a price.
    let evident = |view: &StoryQuestListView| {
        view.rows
            .iter()
            .filter(doubtful)
            .any(|r| r.ap_conflict || !r.ap_observed.is_empty())
    };
    let mut held = first;
    for _ in 0..5 {
        let view = read()?;
        let mut left = view.rows.iter().filter(doubtful).peekable();
        if left.peek().is_none() || left.any(priced) {
            return Ok(view);
        }
        if !evident(&held) && evident(&view) {
            held = view;
        }
    }
    Ok(held)
}

pub(super) fn validate_story_row_eligible(
    row: &StoryQuestRow,
    policy: StoryApPolicy,
    catalog_ap: Option<u32>,
) -> Result<(), String> {
    validate_story_row(row, policy, catalog_ap, false)
}

fn validate_story_row(
    row: &StoryQuestRow,
    policy: StoryApPolicy,
    catalog_ap: Option<u32>,
    confirmed_unread: bool,
) -> Result<(), String> {
    let label = display_title(row);
    // An AP discount does not waive an event currency price.
    if row.item_cost {
        return Err(format!(
            "关卡「{label}」需消耗活动专属道具（非 0 AP），已安全暂停以防误耗；请确认并手动推进该关后点「重新核对并继续」"
        ));
    }
    if ["死胡同", "死路", "不明机关", "选择路线", "御铃行灯"]
        .iter()
        .any(|word| label.contains(word))
    {
        return Err(format!("「{label}」涉及道具、死路或机关，请手动核对"));
    }
    if row.is_free_quest {
        return Err(format!("「{label}」是自由关卡，剧情模式已跳过"));
    }
    if row.locked {
        return Err(format!("「{label}」尚未开放（前置条件未达成），已跳过"));
    }
    let ceiling = story_ap_ceiling(policy, catalog_ap);
    if row.ap_conflict || row.ap_observed.iter().any(|&ap| ap > ceiling || row.ap != Some(ap)) {
        return Err(unclear_price(&label, row, ceiling));
    }
    match row.ap {
        Some(0) => {}
        Some(ap) if matches!(policy, StoryApPolicy::NaturalAp { .. }) => {
            if ap > ceiling {
                return Err(format!(
                    "「{label}」实测 {ap} AP 超过预期上限 {ceiling} AP，已安全暂停，请核对关卡"
                ));
            }
        }
        Some(ap) => {
            return Err(format!(
                "关卡「{label}」当前消耗 {ap} AP，已安全暂停；本次只推 0 AP 剧情关卡，要打请重新开始并勾选「照常消耗体力」"
            ));
        }
        None if confirmed_unread && ceiling > 0 && matches!(policy, StoryApPolicy::NaturalAp { .. }) => {}
        None => {
            return Err(format!(
                "未能读清关卡「{label}」的当前 AP，已安全暂停；请核对画面后重试"
            ));
        }
    }
    if row.cleared != Some(false) {
        return Err(format!(
            "未能确认关卡「{label}」的未通关状态，请核对画面后重试"
        ));
    }
    match (row.progress, row.total) {
        (Some(progress), Some(total)) if total > 0 && progress < total => Ok(()),
        _ => Err(format!(
            "未能读清关卡「{label}」的剩余阶段数，请核对画面后重试"
        )),
    }
}

pub(in crate::commands::automation) fn blocked_story_push_view(
    view: &StoryQuestListView,
    quick: bool,
) -> bool {
    // The sidecar omits header fragments below 0.85. Empty maps still need
    // their Next marker, but an actionable row must carry a readable title.
    let header = canonical_title(&view.chapter_header)
        .to_ascii_lowercase()
        .replace('７', "7")
        .replace('樹', "树")
        .replace("返回", "")
        .replace("主线关卡", "")
        .replace("主线", "");
    let uncertain = quick
        && !view.rows.is_empty()
        && (header.chars().count() < 2
            || matches!(header.as_str(), "lb" | "lostbelt" | "lostbeltno")
            || "lostbeltno7黄金树海纪行纳维米克特兰".contains(&header)
            || "纳维米克特朗".contains(&header));
    uncertain
        || view.map_action.is_some()
        || !view.point_gate_text.is_empty()
        || view
            .rows
            .iter()
            .any(|r| is_non_story_activity_title(&r.title))
        || ["黄金树", "树海纪", "米克特", "lostbeltno7", "lostbelt7", "lb7"]
            .iter()
            .any(|kw| header.contains(kw))
}

pub(super) fn is_non_story_activity_screen(view: &StoryQuestListView) -> bool {
    !view.rows.is_empty()
        && view
            .rows
            .iter()
            .all(|r| is_non_story_activity_title(&r.title))
}

fn imaginary_point_gate(view: &StoryQuestListView) -> Option<String> {
    let text: String = view
        .point_gate_text
        .chars()
        .filter(|c| !c.is_whitespace() && !"！!。.—-·:：,，".contains(*c))
        .map(|c| match c {
            '０'..='９' => (b'0' + (c as u32 - '０' as u32) as u8) as char,
            _ => c,
        })
        .collect();
    let tail = text
        .split_once("虚数探查点数达")
        .or_else(|| text.split_once("到达下个局面所需点数"))?
        .1;
    let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
    let mut amount = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            amount.push(',');
        }
        amount.push(c);
    }
    if amount.is_empty() {
        amount.push_str("足够的");
    }
    Some(format!("虚数大海战下一关需累计 {amount} 虚数探查点数解锁。未确认可用的 0 AP 无消耗声呐「+」格，请手动扫描或清理探查点后点击「重新核对并继续」"))
}

pub(super) fn map_target(
    view: &StoryQuestListView,
    confirming: bool,
) -> Result<&StoryMapAction, String> {
    let action = view.map_action.as_ref().ok_or("地图目标已变化，未点击")?;
    if action.kind == StoryMapKind::Blocked {
        return Err(action.label.clone());
    }
    let p = action.tap.ok_or("未确认地图点击位置")?;
    let valid = match action.kind {
        StoryMapKind::SonarConfirm => {
            confirming && (0.5..0.82).contains(&p.x) && (0.68..0.91).contains(&p.y)
        }
        StoryMapKind::SonarCell => {
            !confirming
                && imaginary_point_gate(view).is_some()
                && (0.09..0.87).contains(&p.x)
                && (0.16..0.79).contains(&p.y)
        }
        StoryMapKind::OokuRoom => {
            !confirming
                && view.point_gate_text.is_empty()
                && view.rows.is_empty()
                && (0.10..0.87).contains(&p.x)
                && (0.17..0.76).contains(&p.y)
        }
        StoryMapKind::Blocked => false,
    };
    if !valid
        || action.ap != Some(0)
        || !action.no_item_cost
        || action.label.is_empty()
        || view
            .rows
            .iter()
            .any(|r| r.item_cost && r.cleared != Some(true))
    {
        return Err("地图目标或确认框未核实 0 AP 与无道具消耗，请手动核对".into());
    }
    Ok(action)
}

pub(super) fn verified_map_tap(
    expected: &StoryMapAction,
    live: &StoryQuestListView,
) -> Result<Point, String> {
    let fresh = map_target(live, expected.kind == StoryMapKind::SonarConfirm)?;
    let (Some(a), Some(b)) = (expected.tap, fresh.tap) else {
        return Err("地图位置不明".into());
    };
    if expected.kind != fresh.kind
        || expected.label != fresh.label
        || expected.ap != Some(0)
        || !expected.no_item_cost
        || (a.x - b.x).abs() > 0.01
        || (a.y - b.y).abs() > 0.01
    {
        return Err("地图目标或费用已变化，未点击".into());
    }
    Ok(b)
}

#[cfg(test)]
pub(super) fn select_next_story_row(
    view: &StoryQuestListView,
    active_title: Option<&str>,
    visited_scrolls: &[Vec<(String, i32)>],
) -> StoryListDecision {
    select_story_row_with_policy(view, active_title, visited_scrolls, StoryApPolicy::ZeroOnly)
}

fn select_story_row_with_policy(
    view: &StoryQuestListView,
    active_title: Option<&str>,
    visited_scrolls: &[Vec<(String, i32)>],
    policy: StoryApPolicy,
) -> StoryListDecision {
    let candidates = view.rows.iter().filter(|r| {
        !r.is_free_quest && (!r.locked || r.item_cost) && r.cleared != Some(true)
    });
    let gate = imaginary_point_gate(view);
    let pending_item = candidates.clone().find(|r| r.item_cost);
    // An unknown quote in a zero-AP spot needs review before a neighbouring
    // row can move us away from it. Preserve item-cost and map-gate handling.
    if policy == StoryApPolicy::ZeroOnly && pending_item.is_none() && gate.is_none() {
        if let Some(row) = candidates
            .clone()
            .find(|r| r.ap.is_none() && !is_non_story_activity_title(&r.title))
        {
            if let Err(reason) = validate_story_row_eligible(row, policy, None) {
                return StoryListDecision::Pause(reason);
            }
        }
    }
    let active = active_title.filter(|title| !canonical_story_title(title).is_empty());
    // An unreadable or paid neighbour must not mask a pending item cost.
    // Preserve the active phase and list order among genuinely playable rows.
    let picked = candidates
        .filter(|r| {
            (pending_item.is_none() && gate.is_none())
                || (!is_non_story_activity_title(&r.title)
                    && validate_story_row_eligible(r, policy, None).is_ok())
        })
        .min_by_key(|r| !active.is_some_and(|title| story_titles_fuzzy_same(&r.title, title)))
        .or(pending_item);
    if let Some(row) = picked {
        return match validate_story_row_eligible(row, policy, None) {
            Ok(()) => StoryListDecision::Enter(row.clone()),
            Err(reason) => match UnreadApPause::for_row(row, view, policy, None) {
                Some(offer) => StoryListDecision::UnreadableAp(row.clone(), offer, reason),
                None => StoryListDecision::Pause(reason),
            },
        };
    }
    if let Some(reason) = gate {
        return StoryListDecision::Pause(reason);
    }

    if view.rows.is_empty() && visited_scrolls.is_empty() {
        return StoryListDecision::Pause(
            if policy == StoryApPolicy::ZeroOnly {
                "当前画面未识别到剧情关卡列表，请先在游戏内打开主线物语的章节或地点列表后继续"
            } else {
                "未能核实当前地图的下一关，请打开主线地点列表后继续"
            }
            .into(),
        );
    }
    match view.can_scroll_story(visited_scrolls) {
        Ok(true) => StoryListDecision::ScrollDown,
        Ok(false) => StoryListDecision::Done,
        Err(reason) => StoryListDecision::Pause(reason),
    }
}

pub(super) fn story_titles_fuzzy_same(a: &str, b: &str) -> bool {
    let ca = canonical_story_title(a);
    let cb = canonical_story_title(b);
    if ca.is_empty() || cb.is_empty() {
        return false;
    }
    if ca == cb {
        return true;
    }
    // Only tolerate 1–2 trailing ASCII alphanumeric OCR-jitter characters
    // (such as closing bracket `」` misread as `I` or `J`). Never merge distinct
    // titles differing by CJK or Greek suffixes (e.g. `虚数属性：ε` vs `ε、γ、β`).
    let (short, long) = if ca.chars().count() <= cb.chars().count() {
        (&ca, &cb)
    } else {
        (&cb, &ca)
    };
    if short.chars().count() < 5 {
        return false;
    }
    let Some(suffix) = long.strip_prefix(short.as_str()) else {
        return false;
    };
    let suffix_len = suffix.chars().count();
    (1..=2).contains(&suffix_len) && suffix.chars().all(|c| c.is_ascii_alphanumeric())
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum StoryRowMatch<'a> {
    Unique(&'a StoryQuestRow),
    Absent,
    Ambiguous,
}

pub(super) fn match_story_row<'a>(
    rows: &'a [StoryQuestRow],
    target: &StoryQuestRow,
) -> StoryRowMatch<'a> {
    let canon = canonical_story_title(&target.title);
    if !canon.is_empty() {
        let mut exact = rows
            .iter()
            .filter(|r| !r.is_free_quest && canonical_story_title(&r.title) == canon);
        if let Some(first) = exact.next() {
            return if exact.next().is_some() {
                StoryRowMatch::Ambiguous
            } else {
                StoryRowMatch::Unique(first)
            };
        }
        // Tolerate 1-2 char trailing ASCII OCR jitter (e.g. `」` read as `I` or `J`)
        // ONLY when the fuzzy match is strictly unique across the entire list.
        let mut fuzzy = rows
            .iter()
            .filter(|r| !r.is_free_quest && story_titles_fuzzy_same(&r.title, &target.title));
        match (fuzzy.next(), fuzzy.next()) {
            (Some(first), None) => StoryRowMatch::Unique(first),
            (Some(_), Some(_)) => StoryRowMatch::Ambiguous,
            (None, _) => StoryRowMatch::Absent,
        }
    } else {
        let mut by_slot = rows
            .iter()
            .filter(|r| !r.is_free_quest && (r.row_top - target.row_top).abs() <= 24);
        match (by_slot.next(), by_slot.next()) {
            (Some(first), None) => StoryRowMatch::Unique(first),
            (Some(_), Some(_)) => StoryRowMatch::Ambiguous,
            (None, _) => StoryRowMatch::Absent,
        }
    }
}

pub(super) fn find_matching_story_row<'a>(
    rows: &'a [StoryQuestRow],
    target: &StoryQuestRow,
) -> Option<&'a StoryQuestRow> {
    match match_story_row(rows, target) {
        StoryRowMatch::Unique(row) => Some(row),
        StoryRowMatch::Absent | StoryRowMatch::Ambiguous => None,
    }
}

fn unseen_quest_message(title: &str) -> String {
    format!("「{title}」还有阶段没打，但列表里没有读到这一关，请核对游戏画面后继续")
}

/// The quest still has phases after the one just played.
fn phases_left_after(row: &StoryQuestRow) -> bool {
    row.progress
        .zip(row.total)
        .is_some_and(|(progress, total)| progress + 1 < total)
}

/// A covered ninth arrow leaves eight, and the quest would end one phase early. The
/// other lengths are read from the whole strip and need no second source.
pub(super) fn check_phase_count(
    row: &StoryQuestRow,
    catalog_phases: Option<u32>,
) -> Result<(), String> {
    match catalog_phases {
        Some(expected) if row.total == Some(8) && expected > 8 => Err(format!(
            "「{}」共 {expected} 段，画面只读到 8 段，请核对画面后点「重新核对并继续」",
            display_title(row)
        )),
        _ => Ok(()),
    }
}

pub(super) fn verify_story_progress_advanced(
    before: &StoryQuestRow,
    after: &StoryQuestListView,
    policy: StoryApPolicy,
    catalog_ap: Option<u32>,
) -> Result<bool, String> {
    // A modal can hide the card. Its disappearance in that frame does not
    // prove the previous quest was completed.
    if let Some(action) = &after.map_action {
        if matches!(action.kind, StoryMapKind::Blocked | StoryMapKind::SonarConfirm) {
            return Err(format!("{}，请手动核对「{}」的进度", action.label, display_title(before)));
        }
    }
    let row = match match_story_row(&after.rows, before) {
        StoryRowMatch::Unique(row) => row,
        StoryRowMatch::Ambiguous => {
            return Err(format!(
                "当前列表存在多个同名或近似标题剧情关卡（与「{}」匹配歧义），无法唯一核对进度，已安全暂停",
                display_title(before)
            ));
        }
        StoryRowMatch::Absent => {
            // Completed story quests typically vanish or are replaced by the next unlocked
            // section. A quest with more phases to go does not: its card was not read.
            return Ok(!phases_left_after(before));
        }
    };
    if row.cleared == Some(true) {
        return Ok(true);
    }
    // An unreadable quote is no evidence of a different same-title quest,
    // even when the previous tap was on the final phase.
    if row.item_cost || row.ap.is_none() {
        validate_story_row_eligible(row, StoryApPolicy::ZeroOnly, None)?;
    }
    if before
        .ap
        .zip(row.ap)
        .is_some_and(|(prev, curr)| prev != curr)
    {
        // A zero-cost story phase may unlock a paid battle under the same title.
        if policy != StoryApPolicy::ZeroOnly
            && before.total == row.total
            && before
                .progress
                .zip(row.progress)
                .is_some_and(|(prev, curr)| curr > prev)
        {
            validate_story_row_eligible(row, policy, catalog_ap)?;
            return Ok(false);
        }
        // For adjacent ordinary same-title quests with different AP, the
        // previous one can be complete only if it was on its final phase.
        if before
            .progress
            .zip(before.total)
            .is_some_and(|(p, t)| p + 1 >= t)
        {
            return Ok(true);
        }
        return Err(format!(
            "同标题关卡「{}」当前费用变化（{:?} -> {:?} AP），已安全暂停核对",
            display_title(before),
            before.ap,
            row.ap
        ));
    }
    if let (Some(prev), Some(curr)) = (before.progress, row.progress) {
        if curr > prev {
            return Ok(false);
        }
    }
    Err(format!(
        "尚未读到「{}」的剧情进度变化；请核对游戏画面后再点「重新核对并继续」",
        display_title(before)
    ))
}

#[derive(Debug, Clone)]
pub(super) struct StoryPhaseObservation {
    pub screen: Screen,
    pub defeat_prompt: bool,
    pub start_confirm: Option<Point>,
    pub story_skip: Option<Point>,
    pub story_skip_yes: Option<Point>,
    pub completion_tap: Option<(Point, &'static str)>,
    pub safe_modal_dismiss: Option<Point>,
    pub reward_continue_only: Option<Point>,
    pub list_visible: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum StoryPhaseAction {
    Tap { point: Point, message: &'static str },
    ApRecovery,
    RecoverApWithApples,
    /// An apple was used and the game went back to the list. Tap the card again.
    EnterAgain,
    HandOffBattle { direct_battle: bool },
    Wait(&'static str),
    Settled,
    Pause(String),
}

/// What the runner saw after confirming an apple. It knows no name for a chapter
/// quest list, so a dialog that closed onto one stays unproven until seen here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StoryRefill {
    Closed,
    Unproven,
}

#[derive(Default, Clone, Debug)]
pub(super) struct StoryPhaseRoute {
    pub(super) confirmed_unread_ap: Option<UnreadApPause>,
    apple_phase: Option<super::StoryApplePhase>,
    apples_used: u8,
    refill: Option<StoryRefill>,
    usage_before_run: crate::runner::BattleRunApRecoveryUsage,
    start_confirm_taps: u8,
    story_seen: bool,
    battle_started: bool,
    battle_completed: bool,
    completion_seen: bool,
    skip_confirm_sent: bool,
    story_skip_taps_without_confirm: u32,
    story_choice_taps: u32,
    verified_free_support_context: bool,
    support_modal_taps: u32,
    support_modal_waits: u8,
    support_modal_state: crate::runner::PrebattleSupportSelectionState,
    unknown_waits: u32,
    list_settle_waits: u32,
    total_steps: u32,
}

impl StoryPhaseRoute {
    pub(super) fn for_chapter(verified_free_support_context: bool) -> Self {
        Self {
            verified_free_support_context,
            ..Self::default()
        }
    }

    /// The card is about to be tapped, so an earlier refill explains nothing after it.
    pub(super) fn begin_entry(&mut self) {
        self.refill = None;
        self.list_settle_waits = 0;
        self.unknown_waits = 0;
    }

    pub(super) fn activity_seen(&self) -> bool {
        self.story_seen || self.battle_completed || self.completion_seen
    }

    pub(super) fn battle_completed(&self) -> bool {
        self.battle_completed
    }

    pub(super) fn allow_prebattle_support_modal(&self) -> bool {
        !self.battle_completed && !self.completion_seen
    }

    pub(super) fn support_modal_context(&self) -> crate::runner::PrebattleSupportModalContext {
        crate::runner::PrebattleSupportModalContext {
            verified_free_support_context: self.verified_free_support_context,
            selection_state: self.support_modal_state,
        }
    }

    pub(super) fn advance_support_modal(
        &mut self,
        decision: crate::runner::PrebattleSupportModalDecision,
    ) -> StoryPhaseAction {
        const MAX_SUPPORT_MODAL_TAPS: u32 = 4;
        self.list_settle_waits = 0;
        self.start_confirm_taps = 0;
        let decision = decision.bounded(&mut self.support_modal_waits);
        if let crate::runner::PrebattleSupportModalDecision::Pause(reason) = decision {
            return StoryPhaseAction::Pause(reason.into());
        }
        self.total_steps += 1;
        if self.total_steps > 160 || self.support_modal_taps >= MAX_SUPPORT_MODAL_TAPS {
            return StoryPhaseAction::Pause(
                "战前「支援请求」弹窗自动选择后仍未继续，已安全暂停，请手动确认".into(),
            );
        }
        let Some(point) = decision.point() else {
            return StoryPhaseAction::Wait("等待战前支援请求弹窗响应");
        };
        self.support_modal_taps += 1;
        self.support_modal_state.record_decision(&decision);
        self.unknown_waits = 0;
        self.list_settle_waits = 0;
        StoryPhaseAction::Tap {
            point,
            message: decision.message(),
        }
    }

    pub(super) fn mark_battle_completed(&mut self) {
        self.battle_completed = true;
        self.start_confirm_taps = 0;
        self.unknown_waits = 0;
        self.list_settle_waits = 0;
        self.skip_confirm_sent = false;
        self.story_skip_taps_without_confirm = 0;
        self.story_choice_taps = 0;
        self.support_modal_taps = 0;
        self.support_modal_waits = 0;
        self.support_modal_state = crate::runner::PrebattleSupportSelectionState::Idle;
    }

    pub(super) fn next(&mut self, obs: &StoryPhaseObservation) -> StoryPhaseAction {
        self.total_steps += 1;
        if self.total_steps > 160 {
            return StoryPhaseAction::Pause(
                "当前剧情阶段处理步数超出上限，已安全暂停，请查看游戏画面".into(),
            );
        }

        // Only the battle runner may act on a verified AP dialog.
        if obs.defeat_prompt {
            return StoryPhaseAction::Pause(
                "检测到战斗败北或续关提示，已安全暂停，绝不消耗圣晶石或令咒".into(),
            );
        }
        if obs.screen == Screen::APRecovery {
            // The dialog is still open, so the last confirmation may not have
            // landed. Confirming another apple here could spend two.
            if self.refill == Some(StoryRefill::Unproven) {
                return StoryPhaseAction::Pause(
                    StoryApRecoveryOutcome::UncertainOutcome.pause_reason().unwrap_or_default().into(),
                );
            }
            if self.apple_phase.is_some()
                && !self.battle_completed
                && !self.completion_seen
                && self.apples_used < crate::runner::STORY_APPLE_ATTEMPT_LIMIT
            {
                return StoryPhaseAction::RecoverApWithApples;
            }
            return StoryPhaseAction::ApRecovery;
        }

        if let Some(point) = obs.start_confirm {
            if self.start_confirm_taps >= 3 {
                return StoryPhaseAction::Pause(
                    "剧情开始确认弹窗连续点击 3 次后仍未消失，已安全暂停。请手动核对后点「重新核对并继续」".into(),
                );
            }
            self.start_confirm_taps += 1;
            self.unknown_waits = 0;
            self.list_settle_waits = 0;
            return StoryPhaseAction::Tap {
                point,
                message: "确认开始 0 AP 剧情关卡",
            };
        }
        self.start_confirm_taps = 0;

        if obs.screen == Screen::InterludeStory {
            self.story_seen = true;
            self.unknown_waits = 0;
            self.list_settle_waits = 0;
            if let Some(point) = obs.story_skip_yes {
                self.story_skip_taps_without_confirm = 0;
                self.story_choice_taps = 0;
                if !self.skip_confirm_sent {
                    self.skip_confirm_sent = true;
                    return StoryPhaseAction::Tap {
                        point,
                        message: "确认跳过剧情",
                    };
                }
                return StoryPhaseAction::Wait("等待跳过剧情生效");
            }
            self.skip_confirm_sent = false;
            if let Some(point) = obs.story_skip {
                if self.story_skip_taps_without_confirm >= 3 {
                    self.story_skip_taps_without_confirm = 0;
                    let point = crate::runner::STORY_CHOICE_POINTS
                        [self.story_choice_taps as usize % crate::runner::STORY_CHOICE_POINTS.len()];
                    self.story_choice_taps += 1;
                    return StoryPhaseAction::Tap {
                        point,
                        message: "检测到剧情分支选项，自动选择后继续跳过",
                    };
                }
                self.story_skip_taps_without_confirm += 1;
                return StoryPhaseAction::Tap {
                    point,
                    message: "跳过剧情",
                };
            }
            return StoryPhaseAction::Wait("等待剧情按钮就绪");
        }
        self.story_skip_taps_without_confirm = 0;

        if matches!(
            obs.screen,
            Screen::SupportSelect | Screen::TeamConfirm | Screen::Battle | Screen::Attack
        ) {
            self.unknown_waits = 0;
            self.list_settle_waits = 0;
            if self.battle_completed {
                return StoryPhaseAction::Pause(
                    "本阶段战斗已完成但再次回到助战、编队或战斗页，已安全暂停".into(),
                );
            }
            self.battle_started = true;
            return StoryPhaseAction::HandOffBattle {
                direct_battle: matches!(obs.screen, Screen::Battle | Screen::Attack),
            };
        }

        if let Some((point, message)) = obs.completion_tap {
            self.completion_seen = true;
            self.unknown_waits = 0;
            self.list_settle_waits = 0;
            return StoryPhaseAction::Tap { point, message };
        }

        if obs.list_visible {
            if self.activity_seen() {
                return StoryPhaseAction::Settled;
            }
            self.list_settle_waits += 1;
            if self.list_settle_waits >= 8 {
                if self.refill.is_some() {
                    return StoryPhaseAction::EnterAgain;
                }
                return StoryPhaseAction::Pause(
                    "点选剧情关卡后未进入剧情或助战，请核对游戏画面与 AP 后重试".into(),
                );
            }
            return StoryPhaseAction::Wait("等待剧情关卡打开");
        }

        if obs.screen == Screen::Unknown {
            if let Some(point) = obs.safe_modal_dismiss {
                self.unknown_waits = 0;
                self.list_settle_waits = 0;
                return StoryPhaseAction::Tap {
                    point,
                    message: "关闭安全提示弹窗",
                };
            }
            if let Some(point) = obs.reward_continue_only {
                self.completion_seen = true;
                self.unknown_waits = 0;
                return StoryPhaseAction::Tap {
                    point,
                    message: "按通关提示继续",
                };
            }
        }

        if self.refill.is_some() {
            // Only a list that stays is one the game went back to.
            self.list_settle_waits = 0;
        }
        self.unknown_waits += 1;
        if self.unknown_waits >= 44 {
            return StoryPhaseAction::Pause(
                "遇到未识别画面或特殊过场演出，已安全暂停，请手动推进到关卡列表后点「重新核对并继续」"
                    .into(),
            );
        }
        StoryPhaseAction::Wait("等待剧情或过场画面切换")
    }
}

pub(super) enum PhaseSegmentOutcome {
    ApRecovery,
    RecoverApWithApples,
    EnterAgain,
    HandOffBattle { direct_battle: bool },
    Settled(StoryQuestListView),
    UnreadableAp(UnreadApPause, String),
    Paused(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StoryStartupCheck {
    Clear,
    ApRecovery,
    SafeStrategyTip,
    InProgressBattle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StoryListScan {
    SettleRewards,
    Current,
    ConfirmUnreadAp,
}

pub(super) trait StoryPort {
    async fn unique_main_story_id(&self, title: &str) -> Option<u32>;
    fn read(&self) -> Result<Saved, String>;
    fn save(&mut self, saved: Saved) -> Result<(), String>;
    async fn advance_map(&mut self, target: &StoryMapAction) -> Result<StoryQuestListView, String>;
    async fn scan_list(&mut self, scan: StoryListScan) -> Result<StoryQuestListView, String>;
    /// Inspect the live screen on workflow start/resume using the unified modal
    /// & battle safety classifier (immediately errors on AP recovery or real
    /// defeat/continue; never silently hijacks an in-progress battle).
    async fn inspect_startup_screen(&mut self) -> Result<StoryStartupCheck, String> {
        Ok(StoryStartupCheck::Clear)
    }
    /// When the initial screen has no uncleared story quests (e.g. still on a
    /// Free Quest spot or chapter map), step back via the fixed top-left
    /// 关闭 / 返回 button to Terminal, open 主线物语, and enter an uncompleted
    /// chapter automatically.
    async fn auto_locate_story_list(&mut self) -> Result<Option<StoryQuestListView>, String> {
        Ok(None)
    }
    async fn scroll_list_down(&mut self) -> Result<(), String>;
    /// Hold one warm sidecar session for entering (when `row_to_tap` is Some)
    /// and driving `route` through story/completion until battle handoff,
    /// settled list return, or safe pause.
    async fn drive_phase_segment(
        &mut self,
        row_to_tap: Option<&StoryQuestRow>,
        route: &mut StoryPhaseRoute,
        label: &str,
    ) -> Result<PhaseSegmentOutcome, String>;
    async fn battle(
        &mut self,
        config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String>;
}

fn entry_cost(row: &StoryQuestRow) -> String {
    row.ap.map_or_else(
        || "AP 未读清，已手动确认本阶段".into(),
        |ap| format!("{ap} AP"),
    )
}

fn upsert_story_quest_progress(
    saved: &mut Saved,
    row: &StoryQuestRow,
    status: ChapterClearQuestStatus,
    message: String,
) -> usize {
    let base_key = story_quest_key(&row.title);
    let title = display_title(row);
    let remaining = row
        .progress
        .zip(row.total)
        .and_then(|(p, t)| (p <= t).then_some(t - p));
    // Never overwrite an already-Completed entry when a distinct same-title
    // successor quest appears (e.g. Ooku 94071981 -> 94071982, both「冰冷的走廊」).
    if let Some(idx) = saved.workflow.quests.iter().position(|q| {
        q.status != ChapterClearQuestStatus::Completed
            && (q.quest_id == base_key || story_titles_fuzzy_same(&q.title, &row.title))
    }) {
        saved.workflow.quests[idx].title = title;
        saved.workflow.quests[idx].status = status;
        saved.workflow.quests[idx].observed_remaining = remaining;
        saved.workflow.quests[idx].message = message;
        return idx;
    }
    let mut key = base_key;
    while saved.workflow.quests.iter().any(|q| q.quest_id == key) {
        key = key.wrapping_add(1).max(1);
    }
    let special_quest = is_special_story_quest(&title, false, false, None);
    saved.workflow.quests.push(ChapterClearQuestProgress {
        catalog_ap: None,
        catalog_phases: None,
        special_reason: None,
        clear_dependencies: Vec::new(),
        quest_id: key,
        chapter_id: saved.workflow.chapter_id,
        chapter_name: saved.workflow.chapter_name.clone(),
        title,
        spot: "当前剧情列表".into(),
        status,
        completed_runs: 0,
        observed_remaining: remaining,
        message,
        skip_reason: None,
        special_quest,
        assigned_team_name: None,
    });
    saved.workflow.quests.len() - 1
}

impl Saved {
    // A wake time is an appointment to measure AP again, never a balance.
    pub(super) fn recheck_story_balance(
        &mut self,
        balance: Option<u32>,
        reserve: u32,
        changing_team: bool,
    ) -> Result<bool, String> {
        let needed = self.workflow.waiting_ap.as_ref().map(|w| w.needed_ap);
        if reserve > 0
            && !balance.is_some_and(|ap| {
                ap.checked_sub(reserve)
                    .is_some_and(|available| available >= needed.unwrap_or(0))
            })
        {
            // Returning an IPC error also keeps the user's unsubmitted team selection.
            if self.workflow.stage != ChapterClearStage::WaitingAp
                || self.needs_manual_confirmation()
                || changing_team
            {
                return Err(format!(
                    "未能核实同设备可用体力（需保留 {reserve} AP），已保留原任务和队伍选择。请返回终端核对体力后重试"
                ));
            }
            self.story_ap_balance = balance;
            self.story_phase_ap = needed;
            self.workflow.ap_policy = StoryApPolicy::NaturalAp {
                max_ap_per_phase: (self.workflow.chapter_id == 0).then_some(40),
                reserve,
            };
            self.wait_for_ap(balance);
            return Ok(false);
        }
        self.story_ap_balance = balance;
        self.story_phase_ap = None;
        Ok(true)
    }

    pub(super) fn wait_for_ap(&mut self, observed: Option<u32>) {
        let cost = self
            .story_phase_ap
            .or_else(|| self.workflow.next_story_ap())
            .unwrap_or_else(|| story_ap_ceiling(self.workflow.story_policy(), None));
        let reserve = match self.workflow.story_policy() {
            StoryApPolicy::NaturalAp { reserve, .. } => reserve,
            _ => 0,
        };
        let missing = observed.map_or(cost, |ap| cost.saturating_add(reserve).saturating_sub(ap));
        let status = if observed.is_none() && reserve > 0 {
            "未能核实同设备实时体力，请返回终端"
        } else {
            "自然体不足"
        };
        let reason = format!("{status}，本阶段需要 {cost} AP，保留 {reserve} AP。等待自然恢复，或手动点「重新核对并继续」");
        pause(self, reason.clone());
        self.workflow.stage = ChapterClearStage::WaitingAp;
        self.workflow.waiting_ap = Some(WaitingApStatus {
            needed_ap: cost,
            observed_ap: observed,
            wake_at: Some(chrono::Utc::now().timestamp() + i64::from(missing) * 300),
            reason,
        });
    }

    // Reserve against the verified phase price once, never per battle in a multi-fight phase.
    fn prepare_story_entry(&mut self, row: &StoryQuestRow, route: &mut StoryPhaseRoute) -> bool {
        if self.workflow.story_policy() == StoryApPolicy::ZeroOnly {
            return true;
        }
        self.migrate_story_apple_count();
        if self.allows_apples() {
            let (Some(quest), Some(progress), Some(total)) =
                (self.workflow.current_quest_id, row.progress, row.total)
            else {
                pause(self, "未能核对主线苹果额度所属阶段".into());
                return false;
            };
            // A repeated entry (including a restart) must reuse the journal.
            // A conflicting or regressed counter is not evidence of advancement.
            if let Some((previous, done, count)) = self.story_phase_apple_key {
                if previous == quest && (total != count || progress < done) {
                    pause(self, "主线阶段进度与已记录的苹果额度不一致，请核对后继续".into());
                    return false;
                }
            }
            let key = (quest, progress, total);
            route.apple_phase = Some(key);
            route.apples_used = self.story_apple_count(key);
        }
        self.story_phase_ap = None;
        match row.ap {
            Some(actual) => self.reprice_story_entry(actual),
            // Never record an unknown cost as zero. The final frame will
            // reprice any recovered quote, or reserve the full phase ceiling.
            None => route.confirmed_unread_ap.is_some(),
        }
    }

    // A discount can change between the scan and the final pre-tap frame.
    // Replace the provisional debit instead of charging the same phase twice.
    pub(super) fn reprice_story_entry(&mut self, actual: u32) -> bool {
        let StoryApPolicy::NaturalAp { reserve, .. } = self.workflow.story_policy() else {
            return actual == 0;
        };
        let previous = self.story_phase_ap.replace(actual).unwrap_or_default();
        if let Some(balance) = self.story_ap_balance {
            let available = balance.saturating_add(previous);
            if available
                .checked_sub(reserve)
                .is_none_or(|spendable| actual > spendable)
            {
                self.story_ap_balance = Some(available);
                self.wait_for_ap(Some(available));
                return false;
            }
            self.story_ap_balance = Some(available - actual);
        } else if reserve > 0 {
            self.wait_for_ap(None);
            return false;
        }
        true
    }

    pub(super) fn allows_apples(&self) -> bool {
        self.workflow.allow_apple_recovery
            && !self.config.scheduler_zero_spend
            && match self.workflow.mode {
                ChapterClearMode::StoryPush
                | ChapterClearMode::StoryList
                | ChapterClearMode::StoryChapter => matches!(
                    self.workflow.story_policy(),
                    StoryApPolicy::NaturalAp { .. }
                ),
                ChapterClearMode::Free | ChapterClearMode::FreeQueue => {
                    self.workflow.allow_natural_ap
                }
            }
    }

    pub(super) fn free_refill_route(&mut self, key: super::StoryApplePhase) -> StoryPhaseRoute {
        self.migrate_story_apple_count();
        let mut route = StoryPhaseRoute::for_chapter(false);
        route.apple_phase = Some(key);
        route.apples_used = self.story_apple_count(key);
        route
    }

    fn retire_verified_story_phase(&mut self, route: &StoryPhaseRoute) {
        if let Some(key) = route.apple_phase {
            self.story_phase_apple_counts.remove(&super::apple_phase_key(key));
            if self.story_phase_apple_key == Some(key) {
                self.story_phase_apple_key = None;
            }
        }
    }

    fn story_battle_config(
        &mut self,
        mut base: RunConfig,
        support_only: bool,
        route: &mut StoryPhaseRoute,
    ) -> RunConfig {
        route.usage_before_run = self.ap_recovery_usage.clone();
        // A special quest override changes the formation, not the authorized fruit budget.
        self.story_phase_apple_key = route.apple_phase;
        base.story_push_allow_apple_recovery =
            route.apple_phase.is_some() && self.allows_apples() && !base.scheduler_zero_spend;
        if base.story_push_allow_apple_recovery {
            base.ap_recovery_items = self.config.ap_recovery_items.clone();
            base.ap_recovery_limits = self
                .config
                .ap_recovery_limits
                .remaining_apples(&self.ap_recovery_usage);
            base.ap_recovery_items
                .retain(|item| base.ap_recovery_limits.get(*item) != Some(0));
        }
        let mut config = single_story_battle_config(&base, support_only);
        config.story_apple_attempts = route.apples_used;
        config
    }

    fn wait_after_recovery(&mut self) {
        self.wait_for_ap(None);
        if self.allows_apples() {
            let reason = "已配置苹果已用完或达到上限，已切换为等待自然回体";
            self.workflow.message = reason.into();
            if let Some(wait) = &mut self.workflow.waiting_ap {
                wait.reason = reason.into();
            }
        }
    }

    fn story_recovery_step(&mut self, route: &mut StoryPhaseRoute) -> Option<RunConfig> {
        let config = self.apple_step_config(route);
        if config.is_none() {
            self.wait_after_recovery();
        }
        config
    }

    /// None once this phase or the whole run has no apple left to spend.
    pub(super) fn apple_step_config(&mut self, route: &mut StoryPhaseRoute) -> Option<RunConfig> {
        let mut config = self.story_battle_config(self.config.clone(), false, route);
        if config.ap_recovery_items.is_empty()
            || route.apples_used >= crate::runner::STORY_APPLE_ATTEMPT_LIMIT
        {
            return None;
        }
        config.story_recovery_only = true;
        Some(config)
    }

    pub(super) fn finish_story_recovery(
        &mut self,
        route: &mut StoryPhaseRoute,
        outcome: &BattleOutcome,
    ) -> bool {
        // The runner only recognises pages it has a name for. A slow page or a
        // chapter quest list has none, so look at the game before pausing.
        if outcome.story_ap_recovery == Some(StoryApRecoveryOutcome::UncertainOutcome)
            && outcome.ap_recovery_usage.apples() == 1
            && !outcome.manually_stopped()
        {
            self.journal_story_apples(route, outcome);
            route.refill = Some(StoryRefill::Unproven);
            route.list_settle_waits = 0;
            self.workflow.message = "已使用 1 个苹果，正在核对游戏画面".into();
            return true;
        }
        if !self.account_story_recovery(route, outcome) {
            return false;
        }
        if !outcome.finished
            || outcome.manually_stopped()
            || outcome.story_ap_recovery != Some(StoryApRecoveryOutcome::ConsumedAndClosed)
            || outcome.ap_recovery_usage.apples() != 1
        {
            pause(
                self,
                outcome
                    .error_message
                    .clone()
                    .unwrap_or_else(|| "未确认苹果回复结果，请核对游戏画面".into()),
            );
            return false;
        }
        route.refill = Some(StoryRefill::Closed);
        route.list_settle_waits = 0;
        self.workflow.message = "已使用 1 个苹果，继续推进当前剧情阶段".into();
        true
    }

    fn journal_story_apples(&mut self, route: &mut StoryPhaseRoute, outcome: &BattleOutcome) {
        // The live device also journals each confirmation. Reconcile from
        // the original run balance so a late callback never double-charges.
        let mut total = route.usage_before_run.clone();
        total.add_apples(&outcome.ap_recovery_usage);
        self.ap_recovery_usage.merge_apples(&total);
        route.apples_used = route
            .apples_used
            .saturating_add(outcome.ap_recovery_usage.apples().min(u8::MAX.into()) as u8);
        if let Some(key) = route.apple_phase {
            route.apples_used = self.record_story_apples(key, route.apples_used);
        }
    }

    pub(super) fn account_story_recovery(
        &mut self,
        route: &mut StoryPhaseRoute,
        outcome: &BattleOutcome,
    ) -> bool {
        self.journal_story_apples(route, outcome);
        if self.workflow.waits_for_ap() {
            if let Some(reason) = outcome.error_message.as_deref().or_else(|| {
                outcome.story_ap_recovery.as_ref().and_then(StoryApRecoveryOutcome::pause_reason)
            }) {
                pause(self, reason.to_owned());
                return false;
            }
            let depleted = matches!(outcome.story_ap_recovery, Some(StoryApRecoveryOutcome::DepletedOrLimitReached));
            let disabled = !self.allows_apples()
                && matches!(outcome.story_ap_recovery, Some(StoryApRecoveryOutcome::Disabled));
            if (depleted || disabled) && outcome.finished && !outcome.manually_stopped()
                && outcome.completed == 0 && !outcome.reached_settlement
            {
                self.wait_after_recovery();
                return false;
            }
        }
        true
    }

    fn pause_story_segment(&mut self, reason: String) {
        // A verified price change can already have committed a natural AP wait.
        if self.workflow.stage != ChapterClearStage::WaitingAp {
            pause(self, reason);
        }
    }

    fn observed_ap_recovery(&mut self, capped: bool) {
        if self.workflow.waits_for_ap() && (!self.allows_apples() || capped) {
            self.wait_after_recovery();
        } else {
            pause(self, "出现 AP 恢复弹窗，已安全暂停，绝不消耗苹果或圣晶石".into());
        }
    }
}

fn story_battle_message(
    title: &str,
    config: &RunConfig,
    restricted: bool,
    is_special: bool,
    assigned_team: Option<&str>,
) -> String {
    if config.story_support_only {
        return format!(
            "「{title}」进入仅限助战剧情战斗，自动编队并按宝具优先打完后继续跳过战后剧情"
        );
    }
    let entry = match assigned_team {
        Some(team) if is_special => format!("特殊关卡「{title}」使用自选队伍「{team}」"),
        Some(team) => format!("「{title}」使用自选队伍「{team}」"),
        None => format!("「{title}」进入战斗"),
    };
    let strategy = if config.story_universal_auto {
        "使用主线通用自动打法（忽略队伍指令）"
    } else {
        "按已配置队伍流程出击（未配/超时自动兜底）"
    };
    if restricted {
        format!("{entry}，带有编成限制，{strategy}。遇到仅限助战或特殊编成时自动切换")
    } else {
        format!("{entry}，{strategy}，打完本场后继续跳过战后剧情")
    }
}

#[cfg(test)]
pub(super) async fn drive_story_list(port: &mut impl StoryPort) -> Result<(), String> {
    drive_story_list_with_confirmation(port, None).await
}

pub(super) async fn drive_story_list_with_confirmation(
    port: &mut impl StoryPort,
    mut confirmed: Option<UnreadApPause>,
) -> Result<(), String> {
    const MAX_CONSECUTIVE_SAME_QUEST_PHASES: u32 = 16;

    let mut active_title: Option<String> = None;
    let mut consecutive_same_title: (Option<String>, u32) = (None, 0);
    let mut visited_scrolls: Vec<Vec<(String, i32)>> = Vec::new();
    let mut first_scan = true;
    let mut relocations_since_progress: usize = 0;
    let mut relocated_cross_chapter = false;
    let mut prefetched_view: Option<StoryQuestListView> = None;
    let mut explored = Vec::<Point>::new();
    // A quest with phases left whose card was not on the list after a phase.
    let mut unseen: Option<String> = None;

    // Inspect the startup/resume screen through the unified safety classifier.
    // Generic Battle/Attack screens carry no quest-ID proof, so StoryList MUST
    // NEVER silently hijack an in-progress battle (nor credit it to battle_runs).
    match port.inspect_startup_screen().await? {
        StoryStartupCheck::ApRecovery if confirmed.is_some() => {
            let mut saved = port.read()?;
            pause(
                &mut saved,
                "出现 AP 恢复弹窗，已取消本次确认，未点击".into(),
            );
            return port.save(saved);
        }
        StoryStartupCheck::ApRecovery => {
            let mut saved = port.read()?;
            saved.attempt_id = None;
            saved.observed_ap_recovery(false);
            return port.save(saved);
        }
        StoryStartupCheck::InProgressBattle => {
            let mut saved = port.read()?;
            saved.attempt_id = None;
            pause(
                &mut saved,
                "检测到游戏当前正处于战斗画面，为避免误接管其他关卡战斗或误记剧情进度，主线物语模式不会自动接管战中画面；请先结束当前战斗并回到关卡列表后再点「重新核对并继续」"
                    .into(),
            );
            return port.save(saved);
        }
        StoryStartupCheck::SafeStrategyTip => {
            let mut saved = port.read()?;
            saved.attempt_id = None;
            pause(
                &mut saved,
                "当前停留在战前「攻略提示」弹窗（安全提示，未触发战败）；请确认页面或返回关卡列表后再点「重新核对并继续」"
                    .into(),
            );
            return port.save(saved);
        }
        StoryStartupCheck::Clear => {
            let mut saved = port.read()?;
            if saved.attempt_id.take().is_some() {
                port.save(saved)?;
            }
        }
    }

    loop {
        let mut saved = port.read()?;
        saved.workflow.stage = ChapterClearStage::Scanning;
        let push = saved.workflow.mode == ChapterClearMode::StoryPush;
        saved.workflow.message = if push {
            "正在扫描当前地图的主线剧情关卡"
        } else {
            "正在扫描当前画面的剧情关卡"
        }
        .into();
        port.save(saved)?;

        let mut view = match prefetched_view.take() {
            Some(v) => v,
            None => {
                let scan = if confirmed.is_some() {
                    StoryListScan::ConfirmUnreadAp
                } else if first_scan {
                    StoryListScan::SettleRewards
                } else {
                    StoryListScan::Current
                };
                port.scan_list(scan).await?
            }
        };
        if !visited_scrolls.is_empty()
            && view.rows.is_empty()
            && view.point_gate_text.is_empty()
            && view.map_action.is_none()
        {
            view = port.scan_list(StoryListScan::Current).await?;
        }
        first_scan = false;
        saved = port.read()?;

        if push && blocked_story_push_view(&view, true) {
            pause(
                &mut saved,
                "当前地图标题不清或涉及机关、非主线关卡、LB7，请手动核对后继续".into(),
            );
            return port.save(saved);
        }
        let decision = if let Some(offer) = &confirmed {
            if offer.quest_id.is_none() || port.unique_main_story_id(&offer.title).await != offer.quest_id {
                pause(&mut saved, "无法唯一核对原暂停节次，未点击关卡".into());
                return port.save(saved);
            }
            match offer.verify_bound(&view, &saved.workflow, None) {
                Ok(row) => StoryListDecision::Enter(row.clone()),
                Err(reason) => {
                    pause(&mut saved, reason);
                    return port.save(saved);
                }
            }
        } else {
            select_story_row_with_policy(
                &view,
                active_title.as_deref(),
                &visited_scrolls,
                saved.workflow.story_policy(),
            )
        };
        if view.map_action.is_some()
            && (!matches!(decision, StoryListDecision::Enter(_))
                || view.map_action.as_ref().is_some_and(|a| {
                    matches!(a.kind, StoryMapKind::SonarConfirm | StoryMapKind::Blocked)
                }))
        {
            let next = match map_target(&view, false) {
                Ok(target) => target,
                Err(reason) => {
                    pause(&mut saved, reason);
                    return port.save(saved);
                }
            };
            let point = next.tap.ok_or("地图目标已变化")?;
            if explored
                .iter()
                .any(|p| (p.x - point.x).abs() < 0.015 && (p.y - point.y).abs() < 0.015)
            {
                pause(
                    &mut saved,
                    "探索后地图没有明确进展，请手动核对，未重复点击".into(),
                );
                return port.save(saved);
            }
            explored.push(point);
            saved.workflow.message = format!("核对 0 AP 与道具消耗后打开「{}」", next.label);
            let policy = saved.workflow.story_policy();
            port.save(saved)?;
            let after = port.advance_map(next).await?;
            let has_battle = after
                .rows
                .iter()
                .any(|r| validate_story_row_eligible(r, policy, None).is_ok());
            if next.kind == StoryMapKind::SonarCell
                && !has_battle
                && after.map_action.is_none()
                && after.point_gate_text.is_empty()
            {
                let mut paused = port.read()?;
                pause(
                    &mut paused,
                    "未确认探索结果或可推进的房间，请手动核对地图".into(),
                );
                return port.save(paused);
            }
            if next.kind == StoryMapKind::OokuRoom && !has_battle {
                let mut paused = port.read()?;
                pause(
                    &mut paused,
                    "大奥房间无明确可推进的未清节点，可能有御铃行灯消耗、死路或机关，请手动核对"
                        .into(),
                );
                return port.save(paused);
            }
            prefetched_view = Some(after);
            continue;
        }
        if view.point_gate_text.is_empty() && is_non_story_activity_screen(&view) {
            if relocations_since_progress == 0 {
                relocations_since_progress += 1;
                relocated_cross_chapter = true;
                visited_scrolls.clear();
                active_title = None;
                saved.workflow.chapter_id = 0;
                saved.workflow.stage = ChapterClearStage::Scanning;
                saved.workflow.message =
                    "当前位于戴冠战/日常等非主线物语页面，正在自动返回终端并进入「主线物语」…"
                        .into();
                port.save(saved)?;
                if let Some(relocated) = port.auto_locate_story_list().await? {
                    prefetched_view = Some(relocated);
                    continue;
                }
                saved = port.read()?;
            }
            pause(
                &mut saved,
                "当前位于戴冠战/日常等非主线物语页面，自动返回主线物语未找到未通关章节，请核对游戏画面后重试"
                    .into(),
            );
            return port.save(saved);
        }

        // Confirm formation first, so an unread-AP confirmation can never
        // be consumed by the subsequent special-quest pause.
        if let StoryListDecision::Enter(row) | StoryListDecision::UnreadableAp(row, ..) = &decision {
            let label = display_title(row);
            let canon_label = canonical_story_title(&row.title);
            let special_quest = is_special_story_quest(&label, false, false, None);
            if saved.pause_on_special_quests
                && special_quest
                && !saved.confirmed_special_titles.contains(&canon_label)
            {
                let idx = upsert_story_quest_progress(
                    &mut saved,
                    row,
                    ChapterClearQuestStatus::Paused,
                    "特殊关卡：等待确认或切换队伍".into(),
                );
                saved.workflow.current_quest_id = Some(saved.workflow.quests[idx].quest_id);
                saved.pending_special_title = Some(canon_label);
                pause(
                    &mut saved,
                    format!(
                        "检测到特殊关卡「{label}」，已按设置暂停；请确认或切换专用队伍后点「重新核对并继续」"
                    ),
                );
                return port.save(saved);
            }
        }
        match decision {
            StoryListDecision::Done => {
                if relocations_since_progress == 0 {
                    relocations_since_progress += 1;
                    relocated_cross_chapter = true;
                    visited_scrolls.clear();
                    active_title = None;
                    saved.workflow.chapter_id = 0;
                    saved.workflow.stage = ChapterClearStage::Scanning;
                    saved.workflow.message = if push {
                        "当前列表已无待推剧情关，正在寻找当前地图的「下一个」指引"
                    } else {
                        "当前列表已无待推剧情关，正在自动寻找地图「下一个」指引或下一章主线物语…"
                    }
                    .into();
                    port.save(saved)?;
                    match port.auto_locate_story_list().await {
                        Ok(Some(relocated)) => {
                            prefetched_view = Some(relocated);
                            continue;
                        }
                        Ok(None) => saved = port.read()?,
                        Err(reason) if push => {
                            // Only a settled, empty search can finish the current map.
                            saved = port.read()?;
                            pause(&mut saved, reason);
                            return port.save(saved);
                        }
                        Err(reason) => return Err(reason),
                    }
                }
                if let Some(title) = &unseen {
                    pause(&mut saved, unseen_quest_message(title));
                    return port.save(saved);
                }
                saved.workflow.stage = ChapterClearStage::Completed;
                saved.workflow.current_quest_id = None;
                saved.workflow.message = if push {
                    "当前地图未发现更多可推进的主线关卡".into()
                } else if saved.workflow.quests.is_empty() {
                    "当前没有可推进的未通关主线物语剧情关卡".into()
                } else {
                    "主线物语可推进的剧情关卡已全部完成".into()
                };
                return port.save(saved);
            }
            StoryListDecision::ScrollDown => {
                visited_scrolls.push(view.scroll_signature());
                saved.workflow.message = "当前页未找到待推进剧情关，向下滚动列表".into();
                port.save(saved)?;
                port.scroll_list_down().await?;
                continue;
            }
            StoryListDecision::UnreadableAp(_, offer, reason) => {
                return save_quick_pause(port, saved, reason, Some(offer)).await;
            }
            StoryListDecision::Pause(reason) => {
                if visited_scrolls.is_empty()
                    && view.rows.is_empty()
                    && view.point_gate_text.is_empty()
                    && relocations_since_progress == 0
                {
                    relocations_since_progress += 1;
                    relocated_cross_chapter = true;
                    visited_scrolls.clear();
                    active_title = None;
                    saved.workflow.chapter_id = 0;
                    saved.workflow.stage = ChapterClearStage::Scanning;
                    saved.workflow.message = if push {
                        "正在核对当前主线地图的「下一个」指引"
                    } else {
                        "当前处于地图或非列表页，正在自动点「下一个」指引或进入「主线物语」…"
                    }
                    .into();
                    port.save(saved)?;
                    if let Some(relocated) = port.auto_locate_story_list().await? {
                        prefetched_view = Some(relocated);
                        continue;
                    }
                    saved = port.read()?;
                }
                pause(&mut saved, reason);
                return port.save(saved);
            }
            StoryListDecision::Enter(row) => {
                visited_scrolls.clear();
                let label = display_title(&row);
                let canon_label = canonical_story_title(&row.title);
                if consecutive_same_title.0.as_deref() == Some(canon_label.as_str()) {
                    consecutive_same_title.1 = consecutive_same_title.1.saturating_add(1);
                } else {
                    consecutive_same_title = (Some(canon_label), 1);
                }
                if consecutive_same_title.1 > MAX_CONSECUTIVE_SAME_QUEST_PHASES {
                    pause(
                        &mut saved,
                        format!(
                            "同一关卡「{label}」连续进入超过 {MAX_CONSECUTIVE_SAME_QUEST_PHASES} 次仍未完结，为防死循环已安全暂停"
                        ),
                    );
                    return port.save(saved);
                }
                active_title = Some(row.title.clone());
                if unseen.as_deref().is_some_and(|title| story_titles_fuzzy_same(title, &row.title)) {
                    unseen = None;
                }
                let idx = upsert_story_quest_progress(
                    &mut saved,
                    &row,
                    ChapterClearQuestStatus::Running,
                    format!(
                        "核对费用后进入（{}，{}）",
                        entry_cost(&row),
                        row.evidence
                    ),
                );
                saved.workflow.current_quest_id = Some(saved.workflow.quests[idx].quest_id);
                saved.workflow.stage = ChapterClearStage::Entering;
                saved.workflow.message = format!("进入「{label}」的剧情阶段（{}）", entry_cost(&row));
                let visible_titles: Vec<&str> = view.rows.iter().map(|r| r.title.as_str()).collect();
                let allow_verified_free_support =
                    crate::runner::story_list_verifies_free_prebattle_support(
                        saved.workflow.chapter_id,
                        relocated_cross_chapter,
                        &view.chapter_header,
                        &row.title,
                        &visible_titles,
                    );
                let mut route = StoryPhaseRoute::for_chapter(allow_verified_free_support);
                route.confirmed_unread_ap = confirmed.take();
                if !saved.prepare_story_entry(&row, &mut route) {
                    return port.save(saved);
                }
                port.save(saved)?;
                let mut phase_battles: u32 = 0;
                let mut pending_tap = Some(&row);

                let after = loop {
                    match port
                        .drive_phase_segment(pending_tap.take(), &mut route, &label)
                        .await?
                    {
                        PhaseSegmentOutcome::Settled(after_view) => break after_view,
                        PhaseSegmentOutcome::UnreadableAp(offer, reason) => {
                            let saved = port.read()?;
                            return save_quick_pause(port, saved, reason, Some(offer)).await;
                        }
                        PhaseSegmentOutcome::Paused(reason) => {
                            let mut saved = port.read()?;
                            saved.pause_story_segment(reason);
                            return port.save(saved);
                        }
                        PhaseSegmentOutcome::ApRecovery => {
                            let mut saved = port.read()?;
                            saved.observed_ap_recovery(route.apples_used >= crate::runner::STORY_APPLE_ATTEMPT_LIMIT);
                            return port.save(saved);
                        }
                        PhaseSegmentOutcome::EnterAgain => pending_tap = Some(&row),
                        PhaseSegmentOutcome::RecoverApWithApples => {
                            let mut saved = port.read()?;
                            let Some(config) = saved.story_recovery_step(&mut route) else {
                                return port.save(saved);
                            };
                            port.save(saved)?;
                            let outcome = port
                                .battle(config, uuid::Uuid::new_v4().to_string())
                                .await?;
                            let mut saved = port.read()?;
                            let resume = saved.finish_story_recovery(&mut route, &outcome);
                            port.save(saved)?;
                            if !resume {
                                return Ok(());
                            }
                        }
                        PhaseSegmentOutcome::HandOffBattle { direct_battle } => {
                            let mut saved = port.read()?;
                            let attempt = uuid::Uuid::new_v4().to_string();
                            saved.attempt_id = Some(attempt.clone());
                            saved.workflow.stage = ChapterClearStage::Battling;
                            let support_only = row.support_only || direct_battle;
                            let mut config =
                                saved.story_battle_config(saved.config.clone(), support_only, &mut route);
                            saved.workflow.message = story_battle_message(
                                &label,
                                &config,
                                row.restricted,
                                saved.workflow.quests[idx].special_quest,
                                None,
                            );
                            saved.workflow.quests[idx].message = "本阶段战斗中".into();
                            config.skip_team_verification = !push && saved.skip_team_verification;
                            config.story_free_prebattle_support = allow_verified_free_support;
                            port.save(saved)?;

                            let outcome = match port.battle(config, attempt).await {
                                Ok(o) => o,
                                Err(err) => {
                                    if let Ok(mut saved) = port.read() {
                                        saved.attempt_id = None;
                                        let _ = port.save(saved);
                                    }
                                    return Err(err);
                                }
                            };
                            let mut saved = port.read()?;
                            saved.skip_team_verification |= outcome.team_verification_skipped;
                            saved.attempt_id = None;
                            if !saved.account_story_recovery(&mut route, &outcome) {
                                return port.save(saved);
                            }
                            if !outcome.finished || outcome.completed != 1 || outcome.cancelled {
                                let detail = outcome
                                    .error_message
                                    .as_deref()
                                    .filter(|m| !m.trim().is_empty())
                                    .map(|m| format!("本场剧情战斗已暂停（{m}）；请核对游戏画面后再决定是否继续"))
                                    .unwrap_or_else(|| {
                                        "本场剧情战斗未正常完成或已停止；请核对游戏画面后再决定是否继续"
                                            .into()
                                    });
                                pause(&mut saved, detail);
                                return port.save(saved);
                            }
                            phase_battles += 1;
                            saved.workflow.battle_runs += 1;
                            saved.workflow.quests[idx].completed_runs += 1;
                            route.mark_battle_completed();
                            if outcome.stop_after {
                                pause(
                                    &mut saved,
                                    "已完成本场战斗并按要求暂停；继续时会先核对剧情列表进度".into(),
                                );
                                return port.save(saved);
                            }
                            saved.workflow.stage = ChapterClearStage::Verifying;
                            saved.workflow.message =
                                format!("「{label}」战斗完成，处理战后剧情与奖励");
                            port.save(saved)?;
                        }
                    }
                };

                let mut saved = port.read()?;
                saved.workflow.stage = ChapterClearStage::Verifying;
                saved.workflow.message = format!("正在核对「{label}」的阶段进度");
                port.save(saved)?;

                saved = port.read()?;
                match verify_story_progress_advanced(
                    &row,
                    &after,
                    saved.workflow.story_policy(),
                    None,
                ) {
                    Ok(quest_completed) => {
                        // Keep the apple count until the card itself shows the progress.
                        if quest_completed || find_matching_story_row(&after.rows, &row).is_some() {
                            saved.retire_verified_story_phase(&route);
                        } else {
                            unseen = Some(row.title.clone());
                        }
                        explored.clear();
                        relocations_since_progress = 0;
                        if quest_completed {
                            saved.workflow.quests[idx].status = ChapterClearQuestStatus::Completed;
                            saved.workflow.quests[idx].observed_remaining = Some(0);
                            saved.workflow.quests[idx].message = if phase_battles > 0 {
                                "本节剧情与战斗已完成".into()
                            } else {
                                "本节纯剧情已完成".into()
                            };
                            saved.workflow.current_quest_id = None;
                            active_title = None;
                        } else {
                            let updated_rem = find_matching_story_row(&after.rows, &row).and_then(
                                |r| {
                                    r.progress
                                        .zip(r.total)
                                        .and_then(|(p, t)| (p <= t).then_some(t - p))
                                },
                            );
                            saved.workflow.quests[idx].observed_remaining = updated_rem;
                            saved.workflow.quests[idx].message = "本阶段已推进，继续下一阶段".into();
                        }
                        port.save(saved)?;
                        if !after.point_gate_text.is_empty() || after.map_action.is_some() {
                            prefetched_view = Some(after);
                        }
                    }
                    Err(reason) => {
                        let offer = offer_after_phase(&row, &after, saved.workflow.story_policy(), None);
                        return save_quick_pause(port, saved, reason, offer).await;
                    }
                }
            }
        }
    }
}

pub(super) fn canonical_story_title(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            'Ⅰ' => out.push('i'),
            'Ⅱ' => out.push_str("ii"),
            'Ⅲ' => out.push_str("iii"),
            'Ⅳ' => out.push_str("iv"),
            'Ⅴ' => out.push('v'),
            'Ⅵ' => out.push_str("vi"),
            'Ⅶ' => out.push_str("vii"),
            'Ⅷ' => out.push_str("viii"),
            'Ⅸ' => out.push_str("ix"),
            'Ⅹ' => out.push('x'),
            c if c.is_alphanumeric() => {
                for lower in c.to_lowercase() {
                    out.push(lower);
                }
            }
            _ => {}
        }
    }
    out
}

pub(super) fn find_story_row_for_catalog_title<'a>(
    rows: &'a [StoryQuestRow],
    target_title: &str,
    other_titles: &[String],
) -> Option<&'a StoryQuestRow> {
    let target = canonical_story_title(target_title);
    if target.is_empty() {
        return None;
    }
    let non_free: Vec<&StoryQuestRow> = rows.iter().filter(|r| !r.is_free_quest).collect();
    if let Some(exact) = non_free
        .iter()
        .copied()
        .find(|r| canonical_story_title(&r.title) == target)
    {
        return Some(exact);
    }
    if target.chars().count() < 5 {
        return None;
    }
    let others: Vec<String> = other_titles
        .iter()
        .map(|t| canonical_story_title(t))
        .filter(|t| !t.is_empty() && *t != target)
        .collect();
    let mut fuzzy = non_free.into_iter().filter(|r| {
        let obs = canonical_story_title(&r.title);
        if obs.chars().count() < 4 {
            return false;
        }
        let matches_target = target.contains(&obs) || obs.contains(&target);
        if !matches_target {
            return false;
        }
        !others.iter().any(|other| {
            obs == *other
                || (other.chars().count() >= 5 && (other.contains(&obs) || obs.contains(other)))
        })
    });
    let first = fuzzy.next()?;
    if fuzzy.next().is_some() {
        return None;
    }
    Some(first)
}

/// Whether the game opens `from` only after `target` has been cleared.
fn quest_needs(quests: &[ChapterClearQuestProgress], from: u32, target: u32) -> bool {
    let (mut left, mut seen) = (vec![from], std::collections::HashSet::new());
    while let Some(id) = left.pop() {
        for &before in quests.iter().filter(|q| q.quest_id == id).flat_map(|q| &q.clear_dependencies) {
            if before == target {
                return true;
            }
            if seen.insert(before) {
                left.push(before);
            }
        }
    }
    false
}

/// An open quest proves that everything it depends on has been cleared. One that merely
/// stands later in the list proves nothing: side stories open on their own.
fn open_quest_needs(
    rows: &[StoryQuestRow],
    quests: &[ChapterClearQuestProgress],
    target: u32,
) -> bool {
    quests
        .iter()
        .filter(|q| q.quest_id != target && quest_needs(quests, q.quest_id, target))
        .any(|q| {
            let others: Vec<String> = quests
                .iter()
                .filter(|other| other.quest_id != q.quest_id)
                .map(|other| other.title.clone())
                .collect();
            find_story_row_for_catalog_title(rows, &q.title, &others).is_some_and(|row| !row.locked)
        })
}

impl Saved {
    fn skip_story_quest(&mut self, id: u32, message: &str) {
        if let Some(q) = self.workflow.quests.iter_mut().find(|q| q.quest_id == id) {
            q.status = ChapterClearQuestStatus::Skipped;
            q.observed_remaining = Some(0);
            q.message = message.into();
        }
    }

    /// Nothing proves that it was played, and nothing in this run depends on it. Go on,
    /// and name it at the end.
    fn leave_unconfirmed(&mut self, id: u32) {
        self.skip_story_quest(id, "没找到入口，不能确认打过没有，请到游戏里看一眼");
        if let Some(q) = self.workflow.quests.iter().find(|q| q.quest_id == id) {
            self.unconfirmed_story.push(format!("{} {}", self.workflow.chapter_name, q.title));
        }
    }

    pub(super) fn unconfirmed_note(&self) -> String {
        match self.unconfirmed_story.as_slice() {
            [] => String::new(),
            titles => format!("；没能确认打过没有，请到游戏里看一眼：{}", titles.join("、")),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum StoryChapterLocateOutcome {
    List(StoryQuestListView),
    /// The quest has no place on the map, and nothing there is marked 「下一个」.
    NothingNext,
    /// Seen on the way there: the game marks the whole chapter finished.
    ChapterCleared(String),
    ApRecovery,
}

pub(super) trait StoryChapterPort {
    fn read(&self) -> Result<Saved, String>;
    fn save(&mut self, saved: Saved) -> Result<(), String>;
    fn resolve_project_config(&self, _project_id: &str) -> Result<RunConfig, String> {
        Err("未配置特殊关卡自选队伍解析器".into())
    }
    async fn inspect_startup_screen(&mut self) -> Result<StoryStartupCheck, String> {
        Ok(StoryStartupCheck::Clear)
    }
    async fn locate_quest_list(
        &mut self,
        quest_id: u32,
        chapter_quest_titles: &[String],
        settle_rewards: bool,
    ) -> Result<StoryChapterLocateOutcome, String>;
    async fn scan_current_list(&mut self, scan: StoryListScan) -> Result<StoryQuestListView, String>;
    async fn scroll_list_down(&mut self) -> Result<(), String>;
    async fn drive_phase_segment(
        &mut self,
        row_to_tap: Option<&StoryQuestRow>,
        route: &mut StoryPhaseRoute,
        label: &str,
    ) -> Result<PhaseSegmentOutcome, String>;
    async fn battle(
        &mut self,
        config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String>;
}

impl Saved {
    // Called only after all rows of the active chapter have been verified or skipped.
    fn advance_interlude(&mut self) -> Result<bool, String> {
        let workflow = &mut self.workflow;
        let Some(&next) = workflow.queued_chapter_ids.first() else {
            return Ok(false);
        };
        let quests = self.queued_story_quests.remove(&next)
            .filter(|rows| !rows.is_empty())
            .ok_or("下一章清单缺失，请刷新目录后重新开始")?;
        // Replace only chapter-local progress. The device, team and apple budget
        // belong to this run, including after a restart.
        workflow.chapter_id = next;
        workflow.chapter_name = quests[0].chapter_name.clone();
        workflow.quests = quests;
        workflow.queued_chapter_ids.remove(0);
        workflow.current_quest_id = None;
        workflow.stage = ChapterClearStage::Scanning;
        workflow.message = format!("正在核对「{}」", workflow.chapter_name);
        self.start_from_quest_id = None;
        self.story_phase_ap = None;
        self.story_phase_apple_key = None;
        self.confirmed_special_quests.clear();
        Ok(true)
    }
}

#[cfg(test)]
pub(super) async fn drive_story_chapter(port: &mut impl StoryChapterPort) -> Result<(), String> {
    drive_story_chapter_with_confirmation(port, None).await
}

pub(super) async fn drive_story_chapter_with_confirmation(
    port: &mut impl StoryChapterPort,
    mut confirmed: Option<UnreadApPause>,
) -> Result<(), String> {
    let mut settle_first = true;

    match port.inspect_startup_screen().await? {
        StoryStartupCheck::ApRecovery if confirmed.is_some() => {
            let mut saved = port.read()?;
            pause(
                &mut saved,
                "出现 AP 恢复弹窗，已取消本次确认，未点击".into(),
            );
            return port.save(saved);
        }
        StoryStartupCheck::ApRecovery => {
            let mut saved = port.read()?;
            saved.attempt_id = None;
            saved.observed_ap_recovery(false);
            return port.save(saved);
        }
        StoryStartupCheck::InProgressBattle => {
            let mut saved = port.read()?;
            saved.attempt_id = None;
            pause(
                &mut saved,
                "检测到游戏当前正处于战斗画面，为避免误接管其他关卡战斗或误记剧情进度，主线物语模式不会自动接管战中画面；请先结束当前战斗并回到关卡列表后再点「重新核对并继续」"
                    .into(),
            );
            return port.save(saved);
        }
        StoryStartupCheck::SafeStrategyTip => {
            let mut saved = port.read()?;
            saved.attempt_id = None;
            pause(
                &mut saved,
                "当前停留在战前「攻略提示」弹窗（安全提示，未触发战败）；请确认页面或返回关卡列表后再点「重新核对并继续」"
                    .into(),
            );
            return port.save(saved);
        }
        StoryStartupCheck::Clear => {
            let mut saved = port.read()?;
            if saved.attempt_id.take().is_some() {
                port.save(saved)?;
            }
        }
    }

    // Without a place and without a marker. The quests that need them will tell.
    let mut deferred: Vec<u32> = Vec::new();
    loop {
        let mut saved = port.read()?;
        let next = |q: &ChapterClearQuestProgress| !q.status.done() && !deferred.contains(&q.quest_id);
        let Some(idx) = saved.workflow.quests.iter().position(next) else {
            for id in deferred.drain(..) {
                saved.leave_unconfirmed(id);
            }
            if saved.workflow.mode == ChapterClearMode::StoryChapter && saved.advance_interlude()? {
                // The checked journal write must succeed before the next navigation.
                port.save(saved)?;
                settle_first = true;
                continue;
            }
            saved.workflow.stage = ChapterClearStage::Completed;
            saved.workflow.current_quest_id = None;
            saved.workflow.message = if saved.workflow.mode == ChapterClearMode::StoryPush {
                "本章主线剧情队列已完成"
            } else if saved.workflow.story_chapter_count.is_some() {
                "主线物语连推完成"
            } else {
                "本章主线物语队列已完成（已通关或跳过的节次已略过）"
            }
            .to_owned()
                + &saved.unconfirmed_note();
            return port.save(saved);
        };

        let push = saved.workflow.mode == ChapterClearMode::StoryPush;
        let policy = saved.workflow.story_policy();
        let catalog_ap = saved.workflow.quests[idx].catalog_ap;
        let catalog_phases = saved.workflow.quests[idx].catalog_phases;
        saved.story_phase_ap = None;
        let quest_id = saved.workflow.quests[idx].quest_id;
        let target_title = saved.workflow.quests[idx].title.clone();
        let target_spot = saved.workflow.quests[idx].spot.clone();
        let all_titles: Vec<String> = saved.workflow.quests.iter().map(|q| q.title.clone()).collect();
        let other_titles: Vec<String> = saved
            .workflow
            .quests
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != idx)
            .map(|(_, q)| q.title.clone())
            .collect();
        let later_titles: Vec<String> = saved
            .workflow
            .quests
            .iter()
            .skip(idx + 1)
            .map(|q| q.title.clone())
            .collect();
        let non_later_titles: Vec<String> = saved
            .workflow
            .quests
            .iter()
            .take(idx + 1)
            .map(|q| q.title.clone())
            .collect();

        saved.workflow.current_quest_id = Some(quest_id);
        saved.workflow.quests[idx].status = ChapterClearQuestStatus::Running;
        saved.workflow.stage = ChapterClearStage::Scanning;
        let spot_hint = if target_spot.trim().is_empty() || target_spot.trim() == "0" {
            "当前列表"
        } else {
            target_spot.trim()
        };
        saved.workflow.message = format!("正在寻路至「{spot_hint}」核对「{target_title}」");
        saved.workflow.quests[idx].message = format!("核对「{spot_hint}」的剧情列表");
        port.save(saved)?;

        // A confirmation applies only to the visible row. No navigation,
        // scrolling, reward dismissal, or automatic skip before revalidation.
        let located = if confirmed.is_some() {
            StoryChapterLocateOutcome::List(port.scan_current_list(StoryListScan::ConfirmUnreadAp).await?)
        } else {
            port.locate_quest_list(quest_id, &all_titles, settle_first)
                .await?
        };
        let mut view = match located {
            StoryChapterLocateOutcome::List(view) => view,
            StoryChapterLocateOutcome::ChapterCleared(message) => {
                let mut saved = port.read()?;
                let left: Vec<u32> =
                    saved.workflow.quests.iter().filter(|q| !q.status.done()).map(|q| q.quest_id).collect();
                for id in left {
                    saved.skip_story_quest(id, &message);
                }
                deferred.clear();
                port.save(saved)?;
                continue;
            }
            StoryChapterLocateOutcome::NothingNext => {
                let mut saved = port.read()?;
                // A quest finished just now moves the marker on, so it has to be there.
                if saved.workflow.quests.iter().any(|q| q.status == ChapterClearQuestStatus::Completed) {
                    pause(&mut saved, format!("「{target_title}」没有固定地点，地图上也没看到「下一个」。请在游戏里打开这一节的列表，再点「重新核对并继续」"));
                    return port.save(saved);
                }
                let quests = &saved.workflow.quests;
                if quests.iter().any(|q| !q.status.done() && quest_needs(quests, q.quest_id, quest_id)) {
                    deferred.push(quest_id);
                    saved.workflow.quests[idx].status = ChapterClearQuestStatus::Pending;
                } else {
                    saved.leave_unconfirmed(quest_id);
                }
                port.save(saved)?;
                continue;
            }
            StoryChapterLocateOutcome::ApRecovery => {
                let mut saved = port.read()?;
                saved.attempt_id = None;
                saved.observed_ap_recovery(false);
                return port.save(saved);
            }
        };
        settle_first = false;
        if let Some(offer) = &confirmed {
            let check = offer.verify_bound(&view, &port.read()?.workflow, catalog_ap).and_then(|row| {
                if find_story_row_for_catalog_title(&view.rows, &target_title, &other_titles)
                    != Some(row)
                {
                    return Err("当前关卡与原章节目标不符，未点击关卡".into());
                }
                Ok(())
            });
            if let Err(reason) = check {
                let mut saved = port.read()?;
                pause(&mut saved, reason);
                return port.save(saved);
            }
        }
        if view.rows.is_empty() && view.point_gate_text.is_empty() && view.map_action.is_none() {
            view = port.scan_current_list(StoryListScan::Current).await?;
        }

        let mut visited_scrolls: Vec<Vec<(String, i32)>> = Vec::new();
        let mut saw_later_quest = false;
        let found_row: Option<StoryQuestRow> = loop {
            if let Some(row) = find_story_row_for_catalog_title(&view.rows, &target_title, &other_titles) {
                break Some(row.clone());
            }
            saw_later_quest |= if push {
                later_titles.iter().any(|title| {
                    !non_later_titles.contains(title)
                        && find_story_row_for_catalog_title(&view.rows, title, &non_later_titles)
                            .is_some_and(|r| !r.locked && r.cleared == Some(false))
                })
            } else {
                open_quest_needs(&view.rows, &port.read()?.workflow.quests, quest_id)
            };
            match view.can_scroll_story(&visited_scrolls) {
                Ok(true) => {}
                Ok(false) => break None,
                Err(reason) => {
                    let mut saved = port.read()?;
                    pause(&mut saved, reason);
                    return port.save(saved);
                }
            }
            visited_scrolls.push(view.scroll_signature());
            let mut saved = port.read()?;
            saved.workflow.message = format!("在「{spot_hint}」向下滚动查找「{target_title}」");
            port.save(saved)?;
            port.scroll_list_down().await?;
            view = port.scan_current_list(StoryListScan::Current).await?;
            if view.rows.is_empty() && view.point_gate_text.is_empty() && view.map_action.is_none()
            {
                view = port.scan_current_list(StoryListScan::Current).await?;
            }
        };

        let Some(mut active_row) = found_row else {
            let mut saved = port.read()?;
            if saw_later_quest {
                saved.workflow.quests[idx].status = ChapterClearQuestStatus::Skipped;
                saved.workflow.quests[idx].observed_remaining = Some(0);
                saved.workflow.quests[idx].message = "已检测到后续剧情节开放，自动跳过本节".into();
                saved.workflow.message = format!("「{target_title}」后续剧情已开放，自动跳过");
                port.save(saved)?;
                continue;
            }
            pause(
                &mut saved,
                format!(
                    "在「{spot_hint}」未找到「{target_title}」；若本节已通关，请在清单中选择当前实际进度节次重新启动，否则请核对前置解锁进度"
                ),
            );
            return port.save(saved);
        };

        if !active_row.locked && !deferred.is_empty() {
            let mut saved = port.read()?;
            deferred.retain(|&id| {
                let proven = quest_needs(&saved.workflow.quests, quest_id, id);
                if proven {
                    saved.skip_story_quest(id, "后面的关已经开放，按已通关处理");
                }
                !proven
            });
            port.save(saved)?;
        }

        if active_row.cleared == Some(true) {
            let mut saved = port.read()?;
            saved.workflow.quests[idx].status = ChapterClearQuestStatus::Skipped;
            saved.workflow.quests[idx].observed_remaining = Some(0);
            saved.workflow.quests[idx].message = "已确认本节通关，自动跳过".into();
            port.save(saved)?;
            continue;
        }

        let mut quest_battles: u32 = 0;
        {
            let mut saved = port.read()?;
            let assignment = saved.quest_team_overrides.get(&quest_id);
            let special = saved.pause_on_special_quests && saved.workflow.quests[idx].special_quest;
            if (assignment.is_some_and(|v| v == SPECIAL_QUEST_PAUSE_TOKEN)
                || (special && assignment.is_none()))
                && !saved.confirmed_special_quests.contains(&quest_id)
            {
                saved.pending_special_quest_id = Some(quest_id);
                let reason = saved.workflow.quests[idx]
                    .special_reason
                    .as_deref()
                    .unwrap_or("按设置暂停");
                let message = if push {
                    format!("高难关卡「{target_title}」（{reason}），请手动通关或切换专用队伍后点「重新核对并继续」")
                } else {
                    format!("即将进入特殊关卡「{target_title}」，已按设置暂停；请确认或切换专用队伍后点「重新核对并继续」")
                };
                pause(&mut saved, message);
                return port.save(saved);
            }
        }
        loop {
            if let Err(reason) = check_phase_count(&active_row, catalog_phases) {
                let mut saved = port.read()?;
                pause(&mut saved, reason);
                return port.save(saved);
            }
            if let Err(reason) =
                validate_story_row(&active_row, policy, catalog_ap, confirmed.is_some())
            {
                let mut saved = port.read()?;
                let offer = UnreadApPause::for_row(&active_row, &view, policy, catalog_ap);
                saved.pause_unread_ap(reason, offer);
                return port.save(saved);
            }

            let mut saved = port.read()?;
            let remaining = active_row
                .progress
                .zip(active_row.total)
                .and_then(|(p, t)| (p <= t).then_some(t - p));
            saved.workflow.stage = ChapterClearStage::Entering;
            saved.workflow.quests[idx].observed_remaining = remaining;
            saved.workflow.quests[idx].message = format!(
                "核对费用后进入（{}，{}）",
                entry_cost(&active_row),
                active_row.evidence
            );
            saved.workflow.message = format!(
                "进入「{target_title}」的剧情阶段（{}）",
                entry_cost(&active_row)
            );
            let allow_verified_free_support =
                crate::runner::chapter_has_verified_free_prebattle_support(
                    saved.workflow.chapter_id,
                );
            let mut route = StoryPhaseRoute::for_chapter(allow_verified_free_support);
            route.confirmed_unread_ap = confirmed.take();
            if !saved.prepare_story_entry(&active_row, &mut route) {
                return port.save(saved);
            }
            port.save(saved)?;
            let mut pending_tap = Some(&active_row);

            let mut after = loop {
                match port
                    .drive_phase_segment(pending_tap.take(), &mut route, &target_title)
                    .await?
                {
                    PhaseSegmentOutcome::Settled(after_view) => break after_view,
                    PhaseSegmentOutcome::UnreadableAp(offer, reason) => {
                        let mut saved = port.read()?;
                        saved.pause_unread_ap(reason, Some(offer));
                        return port.save(saved);
                    }
                    PhaseSegmentOutcome::Paused(reason) => {
                        let mut saved = port.read()?;
                        saved.pause_story_segment(reason);
                        return port.save(saved);
                    }
                    PhaseSegmentOutcome::ApRecovery => {
                        let mut saved = port.read()?;
                        saved.observed_ap_recovery(route.apples_used >= crate::runner::STORY_APPLE_ATTEMPT_LIMIT);
                        return port.save(saved);
                    }
                    PhaseSegmentOutcome::EnterAgain => pending_tap = Some(&active_row),
                    PhaseSegmentOutcome::RecoverApWithApples => {
                        let mut saved = port.read()?;
                        let Some(config) = saved.story_recovery_step(&mut route) else {
                            return port.save(saved);
                        };
                        port.save(saved)?;
                        let outcome = port
                            .battle(config, uuid::Uuid::new_v4().to_string())
                            .await?;
                        let mut saved = port.read()?;
                        let resume = saved.finish_story_recovery(&mut route, &outcome);
                        port.save(saved)?;
                        if !resume {
                            return Ok(());
                        }
                    }
                    PhaseSegmentOutcome::HandOffBattle { direct_battle } => {
                        let mut saved = port.read()?;
                        let attempt = uuid::Uuid::new_v4().to_string();
                        saved.attempt_id = Some(attempt.clone());
                        saved.workflow.stage = ChapterClearStage::Battling;
                        let support_only = active_row.support_only || direct_battle;
                        let override_pid = saved
                            .quest_team_overrides
                            .get(&quest_id)
                            .filter(|pid| pid.as_str() != SPECIAL_QUEST_PAUSE_TOKEN)
                            .cloned();
                        let mut base_config = match override_pid.as_deref() {
                            Some(pid) => port.resolve_project_config(pid)?,
                            None => saved.config.clone(),
                        };
                        base_config.story_universal_auto =
                            override_pid.is_none() && saved.config.story_universal_auto;
                        let mut config =
                            saved.story_battle_config(base_config, support_only, &mut route);
                        let assigned_label = override_pid
                            .as_ref()
                            .and(saved.workflow.quests[idx].assigned_team_name.as_deref());
                        saved.workflow.message = story_battle_message(
                            &target_title,
                            &config,
                            active_row.restricted,
                            saved.workflow.quests[idx].special_quest,
                            assigned_label,
                        );
                        saved.workflow.quests[idx].message = "本阶段战斗中".into();
                        config.skip_team_verification = !push && saved.skip_team_verification;
                        config.story_free_prebattle_support = allow_verified_free_support;
                        port.save(saved)?;

                        let outcome = match port.battle(config, attempt).await {
                            Ok(o) => o,
                            Err(err) => {
                                if let Ok(mut saved) = port.read() {
                                    saved.attempt_id = None;
                                    let _ = port.save(saved);
                                }
                                return Err(err);
                            }
                        };
                        let mut saved = port.read()?;
                        saved.skip_team_verification |= outcome.team_verification_skipped;
                        saved.attempt_id = None;
                        if !saved.account_story_recovery(&mut route, &outcome) {
                            return port.save(saved);
                        }
                        if !outcome.finished || outcome.completed != 1 || outcome.cancelled {
                            let detail = outcome
                                .error_message
                                .as_deref()
                                .filter(|m| !m.trim().is_empty())
                                .map(|m| format!("本场剧情战斗已暂停（{m}）；请核对游戏画面后再决定是否继续"))
                                .unwrap_or_else(|| {
                                    "本场剧情战斗未正常完成或已停止；请核对游戏画面后再决定是否继续"
                                        .into()
                                });
                            pause(&mut saved, detail);
                            return port.save(saved);
                        }
                        quest_battles += 1;
                        saved.workflow.battle_runs += 1;
                        saved.workflow.quests[idx].completed_runs += 1;
                        route.mark_battle_completed();
                        if outcome.stop_after {
                            pause(
                                &mut saved,
                                "已完成本场战斗并按要求暂停；继续时会先核对章节进度".into(),
                            );
                            return port.save(saved);
                        }
                        saved.workflow.stage = ChapterClearStage::Verifying;
                        saved.workflow.message =
                            format!("「{target_title}」战斗完成，处理战后剧情与奖励");
                        port.save(saved)?;
                    }
                }
            };

            let mut saved = port.read()?;
            saved.workflow.stage = ChapterClearStage::Verifying;
            saved.workflow.message = format!("正在核对「{target_title}」的阶段进度");
            port.save(saved)?;

            // If a multi-phase quest returned to the chapter map or its card was not read before
            // its final phase, re-open the spot once to read the remaining arrows.
            if phases_left_after(&active_row)
                && matches!(match_story_row(&after.rows, &active_row), StoryRowMatch::Absent)
            {
                after = match port.locate_quest_list(quest_id, &all_titles, false).await? {
                    StoryChapterLocateOutcome::List(view) => view,
                    StoryChapterLocateOutcome::NothingNext
                    | StoryChapterLocateOutcome::ChapterCleared(_) => after,
                    StoryChapterLocateOutcome::ApRecovery => {
                        let mut saved = port.read()?;
                        saved.attempt_id = None;
                        saved.observed_ap_recovery(false);
                        return port.save(saved);
                    }
                };
            }

            let mut saved = port.read()?;
            match verify_story_progress_advanced(&active_row, &after, policy, catalog_ap) {
                Ok(quest_completed) => {
                    if quest_completed {
                        saved.retire_verified_story_phase(&route);
                        saved.workflow.quests[idx].status = ChapterClearQuestStatus::Completed;
                        saved.workflow.quests[idx].observed_remaining = Some(0);
                        saved.workflow.quests[idx].message = if quest_battles > 0 {
                            "本节剧情与战斗已完成".into()
                        } else {
                            "本节纯剧情已完成".into()
                        };
                        saved.workflow.current_quest_id = None;
                        port.save(saved)?;
                        break;
                    }
                    let next_row = find_matching_story_row(&after.rows, &active_row)
                        .or_else(|| {
                            find_story_row_for_catalog_title(&after.rows, &target_title, &other_titles)
                        })
                        .cloned();
                    let Some(next_row) = next_row else {
                        pause(&mut saved, unseen_quest_message(&target_title));
                        return port.save(saved);
                    };
                    if next_row.cleared == Some(true)
                        || active_row
                            .progress
                            .zip(next_row.progress)
                            .is_some_and(|(before, now)| now > before)
                    {
                        saved.retire_verified_story_phase(&route);
                    }
                    let updated_rem = next_row
                        .progress
                        .zip(next_row.total)
                        .and_then(|(p, t)| (p <= t).then_some(t - p));
                    saved.workflow.quests[idx].observed_remaining = updated_rem;
                    saved.workflow.quests[idx].message = "本阶段已推进，继续下一阶段".into();
                    port.save(saved)?;
                    active_row = next_row;
                }
                Err(reason) => {
                    saved.pause_unread_ap(reason, offer_after_phase(&active_row, &after, policy, catalog_ap));
                    return port.save(saved);
                }
            }
        }
    }
}
