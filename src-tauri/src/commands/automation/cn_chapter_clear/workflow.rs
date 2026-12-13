//! First-clear eligibility, queue progress and resource-free workflow decisions.
use super::{
    is_special_story_quest_entry, ChapterClearChapterSummary, ChapterClearMode,
    ChapterClearQuestProgress, ChapterClearQuestStatus, ChapterClearSkipReason, ChapterClearStage,
    ChapterClearWorkflow, RetryResumeSnapshot, Saved, SPECIAL_QUEST_PAUSE_TOKEN,
};
use crate::commands::automation::cn_chapter::{ChapterQuestObservation, NavError};
use crate::commands::quest_guide::{ChapterClearPlan, MainInterludePlan, MainInterludeRouteMode};
use crate::runner::RunConfig;
use std::collections::{BTreeMap, HashSet};

const CONSECUTIVE_NOT_ZERO_AP_LIMIT: u32 = 3;

pub(super) fn sync_workflow_flags(saved: &mut Saved) {
    saved.workflow.ignore_ledger = saved.ignore_ledger;
    saved.workflow.awaiting_manual_confirmation =
        saved.pending_special_quest_id.is_some() || saved.pending_special_title.is_some();
    if saved.workflow.stage != ChapterClearStage::Paused {
        saved.workflow.paused_in_battle = false;
    }
    // The UI receives the live capability from Control only. A saved pause is never a token.
    saved.workflow.can_safe_retreat_zero_ap = false;
}

fn paused_free_index(saved: &Saved) -> Option<usize> {
    let w = &saved.workflow;
    if !matches!(w.mode, ChapterClearMode::Free | ChapterClearMode::FreeQueue)
        || w.stage != ChapterClearStage::Paused
        || w.awaiting_manual_confirmation
        || saved.pending_special_quest_id.is_some()
        || saved.pending_special_title.is_some()
    {
        return None;
    }
    let id = w.current_quest_id?;
    w.quests
        .iter()
        .position(|q| q.quest_id == id && !q.status.done())
}

pub(super) fn safe_retreat_target(saved: &Saved) -> Option<u32> {
    let index = paused_free_index(saved)?;
    let id = saved.workflow.quests[index].quest_id;
    let prior = saved.prior.as_ref()?;
    (saved.workflow.paused_in_battle
        && !saved.awaiting_verification
        && saved.attempt_id.as_ref().is_some_and(|id| !id.is_empty())
        && saved.attempt_id != saved.counted_attempt
        && prior.quest_id == id
        && prior.ap == Some(0))
    .then_some(id)
}

pub(super) fn skip_current(saved: &mut Saved) -> Result<(), String> {
    let index = paused_free_index(saved).ok_or("只能跳过当前暂停且未完成的自由关")?;
    skip_quest(
        saved,
        index,
        ChapterClearSkipReason::UserSkipped,
        "已手动跳过本关".into(),
    );
    saved.workflow.current_quest_id = None;
    saved.workflow.paused_by_activity_end = false;
    reset_not_zero_ap_streak(saved);
    Ok(())
}

fn skip_quest(saved: &mut Saved, index: usize, reason: ChapterClearSkipReason, message: String) {
    let q = &mut saved.workflow.quests[index];
    q.status = ChapterClearQuestStatus::Skipped;
    q.skip_reason = Some(reason);
    q.message = message;
    saved.awaiting_verification = false;
    saved.prior = None;
    saved.attempt_id = None;
    refresh_counts(&mut saved.workflow);
}

fn unmet_dependency(w: &ChapterClearWorkflow, index: usize) -> Option<String> {
    let quest = &w.quests[index];
    w.quests
        .iter()
        .find(|dep| {
            dep.chapter_id == quest.chapter_id
                && quest.clear_dependencies.contains(&dep.quest_id)
                && (!dep.status.done()
                    || (dep.status == ChapterClearQuestStatus::Skipped
                        && matches!(
                            dep.skip_reason,
                            Some(
                                ChapterClearSkipReason::NotZeroAp
                                    | ChapterClearSkipReason::Locked
                                    | ChapterClearSkipReason::UserSkipped
                            )
                        )))
        })
        .map(|dep| format!("前置自由关「{}」尚未首通完成，暂未开放", dep.title))
}

fn reset_not_zero_ap_streak(saved: &mut Saved) {
    saved.consecutive_not_zero_ap = 0;
    saved.consecutive_not_zero_ap_spots.clear();
}

pub(super) fn prepare_auto_resume(saved: &mut Saved) -> Result<(), String> {
    if !matches!(
        saved.workflow.stage,
        ChapterClearStage::Paused | ChapterClearStage::Interrupted
    ) {
        return Err("当前章节清理流程已停止或状态已变化，调度器不再自动恢复".into());
    }
    if saved.pending_special_quest_id.is_some() || saved.pending_special_title.is_some() {
        return Err("当前章节流程正等待人工确认特殊/高难关卡，自动调度不会代为确认".into());
    }
    let was_activity_end_pause = saved.workflow.paused_by_activity_end;
    reset_not_zero_ap_streak(saved);
    saved.workflow.paused_by_activity_end = false;
    if was_activity_end_pause
        && saved.workflow.mode == ChapterClearMode::FreeQueue
        && !saved.workflow.quests.iter().any(|q| !q.status.done())
    {
        for q in &mut saved.workflow.quests {
            if q.status == ChapterClearQuestStatus::Skipped
                && q.skip_reason == Some(ChapterClearSkipReason::NotZeroAp)
            {
                q.status = ChapterClearQuestStatus::Pending;
                q.skip_reason = None;
                q.message = "待重新核对 0 AP 活动状态".into();
            }
        }
    }
    saved.workflow.stage = ChapterClearStage::Scanning;
    saved.workflow.message = "调度器恢复队列，重新读取关卡进度后继续".into();
    refresh_counts(&mut saved.workflow);
    sync_workflow_flags(saved);
    Ok(())
}

pub(super) fn prepare_retry_skipped(saved: &mut Saved) -> Result<usize, String> {
    let mut reopened_ids = Vec::new();
    for q in &mut saved.workflow.quests {
        if q.status == ChapterClearQuestStatus::Skipped
            && matches!(
                q.skip_reason,
                Some(
                    ChapterClearSkipReason::NotZeroAp
                        | ChapterClearSkipReason::Locked
                        | ChapterClearSkipReason::ChapterNotFound
                )
            )
        {
            q.status = ChapterClearQuestStatus::Pending;
            q.skip_reason = None;
            q.message = "待重新核对首通进度".into();
            reopened_ids.push(q.quest_id);
        }
    }
    if reopened_ids.is_empty() {
        return Err("当前队列没有可重试的非 0 AP / 未开放跳过关卡".into());
    }
    let already_in_retry = !saved.retry_only_quest_ids.is_empty();
    if already_in_retry {
        // Keep the existing retry scope (including any paused/awaiting_verification
        // quest inside this retry pass) and preserve the outer `retry_resume_snapshot`,
        // merging newly reopened skipped IDs without wiping active verification state.
        for qid in &reopened_ids {
            if !saved.retry_only_quest_ids.contains(qid) {
                saved.retry_only_quest_ids.push(*qid);
            }
        }
        reset_not_zero_ap_streak(saved);
        saved.workflow.paused_by_activity_end = false;
        return Ok(reopened_ids.len());
    }
    let has_other_unfinished = saved
        .workflow
        .quests
        .iter()
        .any(|q| !q.status.done() && !reopened_ids.contains(&q.quest_id));
    if saved.retry_resume_snapshot.is_none() && (has_other_unfinished || saved.awaiting_verification)
    {
        saved.retry_resume_snapshot = Some(RetryResumeSnapshot {
            stage: saved.workflow.stage,
            message: saved.workflow.message.clone(),
            current_quest_id: saved.workflow.current_quest_id,
            paused_by_activity_end: saved.workflow.paused_by_activity_end,
            awaiting_verification: saved.awaiting_verification,
            prior: saved.prior.clone(),
            attempt_id: saved.attempt_id.clone(),
            counted_attempt: saved.counted_attempt.clone(),
        });
    }
    saved.retry_only_quest_ids = reopened_ids;
    reset_not_zero_ap_streak(saved);
    saved.workflow.paused_by_activity_end = false;
    saved.awaiting_verification = false;
    saved.prior = None;
    saved.attempt_id = None;
    saved.counted_attempt = None;
    Ok(saved.retry_only_quest_ids.len())
}

pub(super) fn refresh_counts(w: &mut ChapterClearWorkflow) {
    w.completed_quests = w
        .quests
        .iter()
        .filter(|q| q.status == ChapterClearQuestStatus::Completed)
        .count();
    w.skipped_quests = w
        .quests
        .iter()
        .filter(|q| q.status == ChapterClearQuestStatus::Skipped)
        .count();
    w.total_quests = w.quests.len();

    if w.mode != ChapterClearMode::FreeQueue {
        w.chapters.clear();
        w.current_chapter_index = 0;
        return;
    }

    let mut chapter_order: Vec<(u32, String)> = Vec::new();
    for q in &w.quests {
        let cid = if q.chapter_id != 0 {
            q.chapter_id
        } else {
            w.chapter_id
        };
        if !chapter_order.iter().any(|(id, _)| *id == cid) {
            let cname = if !q.chapter_name.is_empty() {
                q.chapter_name.clone()
            } else {
                w.chapter_name.clone()
            };
            chapter_order.push((cid, cname));
        }
    }

    let mut summaries = Vec::with_capacity(chapter_order.len());
    for (cid, cname) in &chapter_order {
        let mut total = 0usize;
        let mut completed = 0usize;
        let mut skipped = 0usize;
        let mut skipped_claimed = 0usize;
        let mut skipped_not_zero_ap = 0usize;
        let mut skipped_locked = 0usize;
        let mut skipped_not_found = 0usize;
        let mut has_running = false;
        let mut has_paused = false;
        let mut has_pending = false;

        for q in w.quests.iter().filter(|q| {
            let qcid = if q.chapter_id != 0 {
                q.chapter_id
            } else {
                w.chapter_id
            };
            qcid == *cid
        }) {
            total += 1;
            match q.status {
                ChapterClearQuestStatus::Completed => completed += 1,
                ChapterClearQuestStatus::Skipped => {
                    skipped += 1;
                    match q.skip_reason {
                        Some(ChapterClearSkipReason::NotZeroAp) => skipped_not_zero_ap += 1,
                        Some(ChapterClearSkipReason::Locked) => skipped_locked += 1,
                        Some(ChapterClearSkipReason::ChapterNotFound) => skipped_not_found += 1,
                        Some(
                            ChapterClearSkipReason::AlreadyClaimed
                            | ChapterClearSkipReason::ClaimedLedger,
                        )
                        | None => skipped_claimed += 1,
                        Some(
                            ChapterClearSkipReason::UserStart | ChapterClearSkipReason::UserSkipped,
                        ) => {}
                    }
                }
                ChapterClearQuestStatus::Running => has_running = true,
                ChapterClearQuestStatus::Paused => has_paused = true,
                ChapterClearQuestStatus::Pending => has_pending = true,
            }
        }
        let status = if has_running {
            ChapterClearQuestStatus::Running
        } else if has_paused {
            ChapterClearQuestStatus::Paused
        } else if has_pending {
            ChapterClearQuestStatus::Pending
        } else if completed > 0 {
            ChapterClearQuestStatus::Completed
        } else {
            ChapterClearQuestStatus::Skipped
        };
        summaries.push(ChapterClearChapterSummary {
            chapter_id: *cid,
            chapter_name: cname.clone(),
            status,
            total_quests: total,
            completed_quests: completed,
            skipped_quests: skipped,
            skipped_claimed,
            skipped_not_zero_ap,
            skipped_locked,
            skipped_not_found,
        });
    }

    let active_cid = w
        .current_quest_id
        .and_then(|qid| w.quests.iter().find(|q| q.quest_id == qid))
        .map(|q| {
            if q.chapter_id != 0 {
                q.chapter_id
            } else {
                w.chapter_id
            }
        })
        .or_else(|| {
            summaries
                .iter()
                .find(|c| !c.status.done())
                .map(|c| c.chapter_id)
        })
        .or_else(|| summaries.last().map(|c| c.chapter_id));

    if let Some(cid) = active_cid {
        if let Some((idx, summary)) = summaries
            .iter()
            .enumerate()
            .find(|(_, c)| c.chapter_id == cid)
        {
            w.current_chapter_index = idx;
            w.chapter_id = summary.chapter_id;
            w.chapter_name = summary.chapter_name.clone();
        }
    }
    w.chapters = summaries;
}

pub(super) fn new_saved(
    config: RunConfig,
    plan: ChapterClearPlan,
    serial: Option<String>,
) -> Saved {
    let total_quests = plan.quests.len();
    let chapter_id = plan.chapter_id;
    let chapter_name = plan.chapter_name.clone();
    Saved {
        workflow: ChapterClearWorkflow {
            id: uuid::Uuid::new_v4().to_string(),
            mode: ChapterClearMode::Free,
            chapter_id,
            chapter_name: chapter_name.clone(),
            project_id: config.project_id.clone(),
            stage: ChapterClearStage::Scanning,
            quests: plan
                .quests
                .into_iter()
                .map(|q| ChapterClearQuestProgress {
                    clear_dependencies: q.clear_dependencies,
                    quest_id: q.quest_id,
                    chapter_id,
                    chapter_name: chapter_name.clone(),
                    title: q.name,
                    spot: q.spot,
                    status: ChapterClearQuestStatus::Pending,
                    completed_runs: 0,
                    observed_remaining: None,
                    message: "待读取首通进度".into(),
                    skip_reason: None,
                    special_quest: false,
                    assigned_team_name: None,
                })
                .collect(),
            chapters: Vec::new(),
            current_chapter_index: 0,
            queued_chapter_ids: vec![chapter_id],
            paused_by_activity_end: false,
            ignore_ledger: false,
            awaiting_manual_confirmation: false,
            paused_in_battle: false,
            can_safe_retreat_zero_ap: false,
            current_quest_id: None,
            completed_quests: 0,
            skipped_quests: 0,
            total_quests,
            battle_runs: 0,
            message: "正在读取章节首通状态".into(),
        },
        config,
        serial,
        prior: None,
        awaiting_verification: false,
        attempt_id: None,
        counted_attempt: None,
        quest_team_overrides: BTreeMap::new(),
        confirmed_special_quests: Vec::new(),
        pause_on_special_quests: false,
        confirmed_special_titles: Vec::new(),
        pending_special_quest_id: None,
        pending_special_title: None,
        ignore_ledger: false,
        consecutive_not_zero_ap: 0,
        consecutive_not_zero_ap_spots: Vec::new(),
        retry_only_quest_ids: Vec::new(),
        retry_resume_snapshot: None,
    }
}

pub(super) fn new_free_queue_saved(
    config: RunConfig,
    plans: Vec<ChapterClearPlan>,
    serial: Option<String>,
    claimed_ledger: &HashSet<u32>,
    ignore_ledger: bool,
) -> Result<Saved, String> {
    if plans.is_empty() {
        return Err("所选章节没有可清理的自由关卡".into());
    }
    let queued_chapter_ids: Vec<u32> = plans.iter().map(|p| p.chapter_id).collect();
    let first_chapter_id = plans[0].chapter_id;
    let first_chapter_name = plans[0].chapter_name.clone();
    let mut quests = Vec::new();
    for plan in plans {
        let cid = plan.chapter_id;
        let cname = plan.chapter_name;
        for q in plan.quests {
            let pre_skipped = !ignore_ledger && claimed_ledger.contains(&q.quest_id);
            quests.push(ChapterClearQuestProgress {
                clear_dependencies: q.clear_dependencies,
                quest_id: q.quest_id,
                chapter_id: cid,
                chapter_name: cname.clone(),
                title: q.name,
                spot: q.spot,
                status: if pre_skipped {
                    ChapterClearQuestStatus::Skipped
                } else {
                    ChapterClearQuestStatus::Pending
                },
                completed_runs: 0,
                observed_remaining: pre_skipped.then_some(0),
                message: if pre_skipped {
                    "已领台账命中，跳过".into()
                } else {
                    "待读取首通进度".into()
                },
                skip_reason: pre_skipped.then_some(ChapterClearSkipReason::ClaimedLedger),
                special_quest: false,
                assigned_team_name: None,
            });
        }
    }
    if quests.is_empty() {
        return Err("所选章节没有可清理的自由关卡".into());
    }
    let mut workflow = ChapterClearWorkflow {
        id: uuid::Uuid::new_v4().to_string(),
        mode: ChapterClearMode::FreeQueue,
        chapter_id: first_chapter_id,
        chapter_name: first_chapter_name,
        project_id: config.project_id.clone(),
        stage: ChapterClearStage::Scanning,
        quests,
        chapters: Vec::new(),
        current_chapter_index: 0,
        queued_chapter_ids,
        paused_by_activity_end: false,
        ignore_ledger,
        awaiting_manual_confirmation: false,
        paused_in_battle: false,
        can_safe_retreat_zero_ap: false,
        current_quest_id: None,
        completed_quests: 0,
        skipped_quests: 0,
        total_quests: 0,
        battle_runs: 0,
        message: "正在读取多章 0 AP 首通队列进度".into(),
    };
    refresh_counts(&mut workflow);
    Ok(Saved {
        workflow,
        config,
        serial,
        prior: None,
        awaiting_verification: false,
        attempt_id: None,
        counted_attempt: None,
        quest_team_overrides: BTreeMap::new(),
        confirmed_special_quests: Vec::new(),
        pause_on_special_quests: false,
        confirmed_special_titles: Vec::new(),
        pending_special_quest_id: None,
        pending_special_title: None,
        ignore_ledger,
        consecutive_not_zero_ap: 0,
        consecutive_not_zero_ap_spots: Vec::new(),
        retry_only_quest_ids: Vec::new(),
        retry_resume_snapshot: None,
    })
}

pub(super) fn new_story_list_saved(
    config: RunConfig,
    chapter_id: u32,
    chapter_name: String,
    serial: Option<String>,
) -> Saved {
    Saved {
        workflow: ChapterClearWorkflow {
            id: uuid::Uuid::new_v4().to_string(),
            mode: ChapterClearMode::StoryList,
            chapter_id,
            chapter_name,
            project_id: config.project_id.clone(),
            stage: ChapterClearStage::Scanning,
            quests: Vec::new(),
            chapters: Vec::new(),
            current_chapter_index: 0,
            queued_chapter_ids: Vec::new(),
            paused_by_activity_end: false,
            ignore_ledger: false,
            awaiting_manual_confirmation: false,
            paused_in_battle: false,
            can_safe_retreat_zero_ap: false,
            current_quest_id: None,
            completed_quests: 0,
            skipped_quests: 0,
            total_quests: 0,
            battle_runs: 0,
            message: "正在扫描当前画面的 0 AP 剧情关卡".into(),
        },
        config,
        serial,
        prior: None,
        awaiting_verification: false,
        attempt_id: None,
        counted_attempt: None,
        quest_team_overrides: BTreeMap::new(),
        confirmed_special_quests: Vec::new(),
        pause_on_special_quests: false,
        confirmed_special_titles: Vec::new(),
        pending_special_quest_id: None,
        pending_special_title: None,
        ignore_ledger: false,
        consecutive_not_zero_ap: 0,
        consecutive_not_zero_ap_spots: Vec::new(),
        retry_only_quest_ids: Vec::new(),
        retry_resume_snapshot: None,
    }
}

pub(super) fn new_story_chapter_saved(
    config: RunConfig,
    plan: MainInterludePlan,
    start_from_quest_id: Option<u32>,
    serial: Option<String>,
    quest_team_overrides: BTreeMap<u32, String>,
    team_names: &BTreeMap<String, String>,
) -> Result<Saved, String> {
    if plan.auto_route_mode == MainInterludeRouteMode::ListOnly {
        return Err(
            "该主线物语含多层地图或迷宫机关，不支持全自动跨地点寻路，请先在游戏内打开目标列表后使用「仅推当前列表」"
                .into(),
        );
    }
    if plan.quests.is_empty() {
        return Err("该主线物语清单为空，请刷新目录".into());
    }
    let start_idx = match start_from_quest_id {
        Some(target) => plan
            .quests
            .iter()
            .position(|q| q.quest_id == target)
            .ok_or("所选起始节次不在该主线物语清单中")?,
        None => 0,
    };
    let chapter_id = plan.chapter_id;
    let chapter_name = plan.chapter_name.clone();
    let mut workflow = ChapterClearWorkflow {
        id: uuid::Uuid::new_v4().to_string(),
        mode: ChapterClearMode::StoryChapter,
        chapter_id,
        chapter_name: chapter_name.clone(),
        project_id: config.project_id.clone(),
        stage: ChapterClearStage::Scanning,
        quests: plan
            .quests
            .into_iter()
            .enumerate()
            .map(|(i, q)| {
                let skipped = i < start_idx;
                let special = is_special_story_quest_entry(&q);
                let assigned_team_name = quest_team_overrides.get(&q.quest_id).map(|pid| {
                    if pid == SPECIAL_QUEST_PAUSE_TOKEN {
                        "到本关暂停选队".into()
                    } else {
                        team_names
                            .get(pid)
                            .cloned()
                            .unwrap_or_else(|| pid.clone())
                    }
                });
                ChapterClearQuestProgress {
                    clear_dependencies: q.clear_dependencies,
                    quest_id: q.quest_id,
                    chapter_id,
                    chapter_name: chapter_name.clone(),
                    title: q.name,
                    spot: if q.spot.trim().is_empty() || q.spot.trim() == "0" {
                        "章节入口".into()
                    } else {
                        q.spot
                    },
                    status: if skipped {
                        ChapterClearQuestStatus::Skipped
                    } else {
                        ChapterClearQuestStatus::Pending
                    },
                    completed_runs: 0,
                    observed_remaining: if skipped { Some(0) } else { q.phase_count },
                    message: if skipped {
                        "已按所选起始节次跳过".into()
                    } else {
                        "待自动寻路核对".into()
                    },
                    skip_reason: skipped.then_some(ChapterClearSkipReason::UserStart),
                    special_quest: special,
                    assigned_team_name,
                }
            })
            .collect(),
        chapters: Vec::new(),
        current_chapter_index: 0,
        queued_chapter_ids: Vec::new(),
        paused_by_activity_end: false,
        ignore_ledger: false,
        awaiting_manual_confirmation: false,
        paused_in_battle: false,
        can_safe_retreat_zero_ap: false,
        current_quest_id: None,
        completed_quests: 0,
        skipped_quests: 0,
        total_quests: 0,
        battle_runs: 0,
        message: "正在自动寻路并核对主线物语进度".into(),
    };
    refresh_counts(&mut workflow);
    Ok(Saved {
        workflow,
        config,
        serial,
        prior: None,
        awaiting_verification: false,
        attempt_id: None,
        counted_attempt: None,
        quest_team_overrides,
        confirmed_special_quests: Vec::new(),
        pause_on_special_quests: false,
        confirmed_special_titles: Vec::new(),
        pending_special_quest_id: None,
        pending_special_title: None,
        ignore_ledger: false,
        consecutive_not_zero_ap: 0,
        consecutive_not_zero_ap_spots: Vec::new(),
        retry_only_quest_ids: Vec::new(),
        retry_resume_snapshot: None,
    })
}

pub(super) fn single_battle_config(config: &RunConfig) -> RunConfig {
    let mut config = config.clone();
    config.max_mission_runs = Some(1);
    config.repeat_mission = false;
    config.ap_recovery_items.clear();
    config.use_teapot = false;
    config.use_storm_pod = false;
    config.activity_quest = None;
    config.storm_pod_restock = None;
    config.bond_rotation = None;
    config.rank_up_quest = None;
    config.interlude = None;
    config.chapter_clear = true;
    config.story_clear = false;
    config.story_support_only = false;
    // Unattended multi-battle chapter clearing must retry once if a Wave-1
    // intro settle frame or transient emulator touch drops a skill tap.
    config.verify_skill_activation = true;
    config
}

pub(super) fn single_story_battle_config(config: &RunConfig, support_only: bool) -> RunConfig {
    let mut config = single_battle_config(config);
    config.story_clear = true;
    config.story_support_only = support_only;
    if support_only {
        config.party_order = None;
        config.servant_selections.clear();
        config.mystic_code_id = None;
        config.support_class_filter = None;
        config.support_servant_name = None;
        config.support_servant_id = None;
        config.support_servant_variant_key = None;
        config.support_craft_essence_id = None;
        config.support_craft_essence_ids.clear();
        config.support_grand_mode = false;
        config.support_grand_craft_essence_ids = Default::default();
        config.support_grand_craft_essence_id_lists = Default::default();
        config.support_servant_level_min = None;
        config.support_noble_phantasm_level_min = None;
        config.support_star_map_score_min = None;
        config.support_grand_star_map_score_min = None;
        config.support_skill_level_mins = Default::default();
        config.support_append_skill_level_mins = Default::default();
        config.grand_servants.clear();
        config.prefer_higher_critical_chance = false;
    }
    config
}
pub(super) fn remaining(observation: &ChapterQuestObservation) -> Option<u32> {
    observation
        .progress
        .zip(observation.total)
        .and_then(|(progress, total)| (progress <= total).then_some(total - progress))
}
pub(super) fn eligible(observation: &ChapterQuestObservation) -> Result<(), String> {
    if observation.ap != Some(0) {
        return Err(match observation.ap {
            Some(ap) => format!("此关当前消耗 {ap} AP，已暂停；只清理 0 AP 首通关卡"),
            None => "未读清当前 AP，请核对后重试".into(),
        });
    }
    if observation.reward_claimed != Some(false) || observation.first_clear_crystal != Some(true) {
        return Err("未确认尚未领取的圣晶石首通奖励，请核对后重试".into());
    }
    if remaining(observation).is_none_or(|n| n == 0) {
        return Err("未读清剩余首通阶段，请核对后重试".into());
    }
    Ok(())
}
pub(super) fn pause(saved: &mut Saved, message: String) {
    saved.workflow.stage = ChapterClearStage::Paused;
    saved.workflow.message = message.clone();
    if let Some(row) = saved
        .workflow
        .quests
        .iter_mut()
        .find(|q| Some(q.quest_id) == saved.workflow.current_quest_id)
    {
        row.status = ChapterClearQuestStatus::Paused;
        row.message = message;
    }
    refresh_counts(&mut saved.workflow);
    sync_workflow_flags(saved);
}
#[derive(Clone)]
pub(super) struct BattleOutcome {
    pub(super) attempt_id: String,
    pub(super) finished: bool,
    pub(super) returned_to_map: bool,
    pub(super) reached_settlement: bool,
    pub(super) completed: u32,
    pub(super) cancelled: bool,
    pub(super) stop_after: bool,
    pub(super) error_message: Option<String>,
}
impl BattleOutcome {
    pub(super) fn failed_before_settlement(&self) -> bool {
        !self.finished && self.completed == 0 && !self.reached_settlement
    }
}

pub(super) fn account_battle(saved: &mut Saved, outcome: &BattleOutcome) -> bool {
    if saved.attempt_id.as_ref() != Some(&outcome.attempt_id)
        || saved.attempt_id == saved.counted_attempt
    {
        return false;
    }
    saved.awaiting_verification = !outcome.failed_before_settlement();
    if outcome.completed > 0 {
        count_verified_attempt(saved);
    }
    outcome.finished && outcome.completed == 1 && !outcome.cancelled
}

// A result-page failure can precede the runner's counter. Confirm the same
// attempt once the live card proves advancement, including after a restart.
fn count_verified_attempt(saved: &mut Saved) {
    if !saved.awaiting_verification
        || saved.attempt_id.is_none()
        || saved.attempt_id == saved.counted_attempt
    {
        return;
    }
    saved.counted_attempt = saved.attempt_id.clone();
    saved.workflow.battle_runs += 1;
    if let Some(q) = saved
        .workflow
        .quests
        .iter_mut()
        .find(|q| Some(q.quest_id) == saved.workflow.current_quest_id)
    {
        q.completed_runs += 1;
    }
}

pub(super) trait Port {
    fn read(&self) -> Result<Saved, String>;
    fn save(&mut self, saved: Saved) -> Result<(), String>;
    fn record_claimed(&mut self, _quest_id: u32) {}
    fn release_navigation(&mut self) {}
    async fn in_battle(&mut self) -> Result<bool, String> { Ok(false) }
    async fn probe(
        &mut self,
        quest_id: u32,
        settle: bool,
    ) -> Result<ChapterQuestObservation, NavError>;
    async fn enter(&mut self, quest_id: u32) -> Result<ChapterQuestObservation, String>;
    async fn battle(&mut self, config: RunConfig, attempt: String)
        -> Result<BattleOutcome, String>;
}

fn format_queue_completion_message(w: &ChapterClearWorkflow) -> String {
    let mut manual = 0usize;
    let mut claimed = 0usize;
    let mut not_zero_ap = 0usize;
    let mut locked = 0usize;
    let mut not_found = 0usize;
    for q in &w.quests {
        if q.status != ChapterClearQuestStatus::Skipped {
            continue;
        }
        match q.skip_reason {
            Some(ChapterClearSkipReason::NotZeroAp) => not_zero_ap += 1,
            Some(ChapterClearSkipReason::Locked) => locked += 1,
            Some(ChapterClearSkipReason::ChapterNotFound) => not_found += 1,
            Some(
                ChapterClearSkipReason::AlreadyClaimed | ChapterClearSkipReason::ClaimedLedger,
            )
            | None => claimed += 1,
            Some(ChapterClearSkipReason::UserSkipped) => manual += 1,
            Some(ChapterClearSkipReason::UserStart) => {}
        }
    }
    let mut parts = vec![format!(
        "多章 0 AP 首通完成（{} 章）：本轮首通 {} 关",
        w.chapters.len(),
        w.completed_quests
    )];
    if manual > 0 {
        parts.push(format!("手动跳过 {manual} 关"));
    }
    if claimed > 0 {
        parts.push(format!("已领跳过 {claimed} 关"));
    }
    if not_zero_ap > 0 {
        parts.push(format!("非 0 AP 跳过 {not_zero_ap} 关"));
    }
    if locked > 0 {
        parts.push(format!("未开放跳过 {locked} 关"));
    }
    if not_found > 0 {
        parts.push(format!("终端未找到章节跳过 {not_found} 关"));
    }
    parts.join("，")
}

pub(super) async fn drive(port: &mut impl Port) -> Result<(), String> {
    let result = drive_queue(port).await;
    port.release_navigation();
    result
}

async fn drive_queue(port: &mut impl Port) -> Result<(), String> {
    loop {
        let mut saved = port.read()?;
        let is_queue = saved.workflow.mode == ChapterClearMode::FreeQueue;
        let retry_scoped = !saved.retry_only_quest_ids.is_empty();
        let in_scope = |q: &ChapterClearQuestProgress| {
            !q.status.done() && (!retry_scoped || saved.retry_only_quest_ids.contains(&q.quest_id))
        };
        let next_index = if saved.awaiting_verification {
            saved
                .workflow
                .current_quest_id
                .and_then(|qid| {
                    saved
                        .workflow
                        .quests
                        .iter()
                        .position(|q| q.quest_id == qid && in_scope(q))
                })
                .or_else(|| saved.workflow.quests.iter().position(&in_scope))
        } else {
            saved.workflow.quests.iter().position(&in_scope)
        };
        let Some(index) = next_index else {
            if retry_scoped {
                saved.retry_only_quest_ids.clear();
                let has_other_unfinished = saved.workflow.quests.iter().any(|q| !q.status.done());
                if let Some(snap) = saved.retry_resume_snapshot.take() {
                    if snap.awaiting_verification || has_other_unfinished {
                        saved.awaiting_verification = snap.awaiting_verification;
                        saved.prior = snap.prior;
                        saved.attempt_id = snap.attempt_id;
                        saved.counted_attempt = snap.counted_attempt;
                        saved.workflow.current_quest_id = snap.current_quest_id;
                        saved.workflow.paused_by_activity_end = snap.paused_by_activity_end;
                        saved.workflow.stage = match snap.stage {
                            ChapterClearStage::Stopped => ChapterClearStage::Stopped,
                            ChapterClearStage::Interrupted => ChapterClearStage::Interrupted,
                            _ => ChapterClearStage::Paused,
                        };
                        saved.workflow.message =
                            format!("已完成跳过关卡重试，已恢复原状态：{}", snap.message);
                        refresh_counts(&mut saved.workflow);
                        sync_workflow_flags(&mut saved);
                        return port.save(saved);
                    }
                } else if has_other_unfinished {
                    saved.workflow.stage = ChapterClearStage::Paused;
                    saved.workflow.current_quest_id = saved
                        .workflow
                        .quests
                        .iter()
                        .find(|q| !q.status.done())
                        .map(|q| q.quest_id);
                    saved.workflow.message = "已完成跳过关卡重试，其余待清理关卡保持暂停".into();
                    refresh_counts(&mut saved.workflow);
                    sync_workflow_flags(&mut saved);
                    return port.save(saved);
                }
            }
            saved.workflow.stage = ChapterClearStage::Completed;
            saved.workflow.current_quest_id = None;
            saved.workflow.paused_by_activity_end = false;
            refresh_counts(&mut saved.workflow);
            sync_workflow_flags(&mut saved);
            saved.workflow.message = if is_queue {
                format_queue_completion_message(&saved.workflow)
            } else if saved.workflow.quests.iter().any(|q| {
                matches!(q.skip_reason, Some(ChapterClearSkipReason::UserSkipped | ChapterClearSkipReason::Locked))
            }) {
                format!(
                    "本章队列已结束，本轮首通 {} 关，跳过 {} 关",
                    saved.workflow.completed_quests, saved.workflow.skipped_quests
                )
            } else {
                "本章首通奖励清理完成，已领取的关卡已跳过".into()
            };
            return port.save(saved);
        };
        let quest_id = saved.workflow.quests[index].quest_id;
        let quest_chapter_id = if saved.workflow.quests[index].chapter_id != 0 {
            saved.workflow.quests[index].chapter_id
        } else {
            saved.workflow.chapter_id
        };
        saved.workflow.current_quest_id = Some(quest_id);
        // Explicit retry probes real availability, even if a skipped prerequisite
        // was cleared manually and is outside this retry's scope.
        if !retry_scoped && !saved.awaiting_verification {
            if let Some(reason) = unmet_dependency(&saved.workflow, index) {
                skip_quest(&mut saved, index, ChapterClearSkipReason::Locked, reason);
                port.save(saved)?;
                continue;
            }
        }
        saved.workflow.stage = if saved.awaiting_verification {
            ChapterClearStage::Verifying
        } else {
            ChapterClearStage::Scanning
        };
        saved.workflow.quests[index].status = ChapterClearQuestStatus::Running;
        refresh_counts(&mut saved.workflow);
        saved.workflow.message = if is_queue {
            format!(
                "第 {}/{} 章 {} · 核对「{}」的首通状态",
                saved.workflow.current_chapter_index + 1,
                saved.workflow.chapters.len().max(1),
                saved.workflow.chapter_name,
                saved.workflow.quests[index].title
            )
        } else {
            format!("核对「{}」的首通状态", saved.workflow.quests[index].title)
        };
        port.save(saved.clone())?;
        let settle = saved.awaiting_verification || saved.attempt_id.is_some();
        let observation = match port.probe(quest_id, settle).await {
            Ok(obs) => obs,
            Err(NavError::ChapterAlreadyCleared(msg)) => {
                saved = port.read()?;
                count_verified_attempt(&mut saved);
                let retry_ids = saved.retry_only_quest_ids.clone();
                for q in &mut saved.workflow.quests {
                    let qcid = if q.chapter_id != 0 {
                        q.chapter_id
                    } else {
                        saved.workflow.chapter_id
                    };
                    let in_scope = retry_ids.is_empty() || retry_ids.contains(&q.quest_id);
                    if qcid == quest_chapter_id && !q.status.done() && in_scope {
                        let was_completed =
                            (Some(q.quest_id) == saved.workflow.current_quest_id
                                && saved.awaiting_verification)
                                || q.completed_runs > 0;
                        q.status = if was_completed {
                            ChapterClearQuestStatus::Completed
                        } else {
                            ChapterClearQuestStatus::Skipped
                        };
                        q.skip_reason =
                            (!was_completed).then_some(ChapterClearSkipReason::AlreadyClaimed);
                        q.observed_remaining = Some(0);
                        q.message = msg.clone();
                        // Never write Terminal-banner fast-skips to the permanent
                        // first-clear ledger: only per-quest verified
                        // `reward_claimed == Some(true)` persists to `first-clear-ledger.json`.
                    }
                }
                reset_not_zero_ap_streak(&mut saved);
                saved.workflow.paused_by_activity_end = false;
                saved.awaiting_verification = false;
                saved.prior = None;
                saved.attempt_id = None;
                refresh_counts(&mut saved.workflow);
                port.save(saved)?;
                continue;
            }
            Err(NavError::ChapterNotFound(msg)) if is_queue => {
                saved = port.read()?;
                let retry_ids = saved.retry_only_quest_ids.clone();
                for q in &mut saved.workflow.quests {
                    let qcid = if q.chapter_id != 0 {
                        q.chapter_id
                    } else {
                        saved.workflow.chapter_id
                    };
                    let in_scope = retry_ids.is_empty() || retry_ids.contains(&q.quest_id);
                    if qcid == quest_chapter_id && !q.status.done() && in_scope {
                        q.status = ChapterClearQuestStatus::Skipped;
                        q.skip_reason = Some(ChapterClearSkipReason::ChapterNotFound);
                        q.message = msg.clone();
                    }
                }
                reset_not_zero_ap_streak(&mut saved);
                saved.awaiting_verification = false;
                saved.prior = None;
                saved.attempt_id = None;
                refresh_counts(&mut saved.workflow);
                port.save(saved)?;
                continue;
            }
            Err(NavError::SpotLocked(msg)) if is_queue => {
                saved = port.read()?;
                saved.workflow.quests[index].status = ChapterClearQuestStatus::Skipped;
                saved.workflow.quests[index].skip_reason = Some(ChapterClearSkipReason::Locked);
                saved.workflow.quests[index].message = msg;
                reset_not_zero_ap_streak(&mut saved);
                saved.awaiting_verification = false;
                saved.prior = None;
                saved.attempt_id = None;
                refresh_counts(&mut saved.workflow);
                port.save(saved)?;
                continue;
            }
            Err(NavError::InBattle) => {
                saved = port.read()?;
                saved.workflow.paused_in_battle = true;
                pause(&mut saved, NavError::InBattle.into_message());
                return port.save(saved);
            }
            Err(err) => return Err(err.into_message()),
        };
        // Reload after every await; cancellation and stale workflow guards own the result.
        saved = port.read()?;
        if observation.quest_id != quest_id {
            return Err("返回的关卡身份与清理队列不一致".into());
        }
        saved.workflow.quests[index].observed_remaining = remaining(&observation);
        saved.workflow.quests[index].message = observation.evidence.clone();
        if observation.reward_claimed == Some(true) {
            count_verified_attempt(&mut saved);
            let was_completed =
                saved.awaiting_verification || saved.workflow.quests[index].completed_runs > 0;
            saved.workflow.quests[index].status = if was_completed {
                ChapterClearQuestStatus::Completed
            } else {
                ChapterClearQuestStatus::Skipped
            };
            saved.workflow.quests[index].skip_reason =
                (!was_completed).then_some(ChapterClearSkipReason::AlreadyClaimed);
            saved.workflow.quests[index].observed_remaining = Some(0);
            saved.workflow.quests[index].message = "已确认首通奖励领取状态".into();
            saved.awaiting_verification = false;
            saved.prior = None;
            saved.attempt_id = None;
            reset_not_zero_ap_streak(&mut saved);
            saved.workflow.paused_by_activity_end = false;
            port.record_claimed(quest_id);
            refresh_counts(&mut saved.workflow);
            port.save(saved)?;
            continue;
        }
        if let Err(error) = eligible(&observation) {
            // A new unknown/paid reading invalidates any stale authorization,
            // but keep the old progress for a pending successful-battle check.
            if observation.ap != Some(0) {
                if let Some(prior) = saved.prior.as_mut() {
                    prior.ap = observation.ap;
                }
            }
            if is_queue {
                if let Some(ap) = observation.ap.filter(|&v| v > 0) {
                    saved.workflow.quests[index].status = ChapterClearQuestStatus::Skipped;
                    saved.workflow.quests[index].skip_reason =
                        Some(ChapterClearSkipReason::NotZeroAp);
                    saved.workflow.quests[index].message =
                        format!("当前消耗 {ap} AP（非 0 AP），已跳过");
                    saved.awaiting_verification = false;
                    saved.prior = None;
                    saved.attempt_id = None;
                    saved.consecutive_not_zero_ap = saved.consecutive_not_zero_ap.saturating_add(1);
                    let spot_key = format!("{quest_chapter_id}:{}", observation.spot);
                    if !saved.consecutive_not_zero_ap_spots.contains(&spot_key) {
                        saved.consecutive_not_zero_ap_spots.push(spot_key);
                    }
                    refresh_counts(&mut saved.workflow);
                    if saved.consecutive_not_zero_ap >= CONSECUTIVE_NOT_ZERO_AP_LIMIT
                        && saved.consecutive_not_zero_ap_spots.len() >= 2
                    {
                        saved.workflow.paused_by_activity_end = true;
                        saved.workflow.current_quest_id = saved
                            .workflow
                            .quests
                            .iter()
                            .find(|q| {
                                !q.status.done()
                                    && (saved.retry_only_quest_ids.is_empty()
                                        || saved.retry_only_quest_ids.contains(&q.quest_id))
                            })
                            .map(|q| q.quest_id)
                            .or(Some(quest_id));
                        saved.workflow.stage = ChapterClearStage::Paused;
                        saved.workflow.message =
                            "连续 3 关确认非 0 AP，疑似 0 AP 活动已结束或尚未开启，已暂停以防误跳"
                                .into();
                        refresh_counts(&mut saved.workflow);
                        sync_workflow_flags(&mut saved);
                        return port.save(saved);
                    }
                    port.save(saved)?;
                    continue;
                }
            }
            pause(&mut saved, error);
            return port.save(saved);
        }
        if saved.awaiting_verification {
            let advanced = saved
                .prior
                .as_ref()
                .and_then(remaining)
                .zip(remaining(&observation))
                .is_some_and(|(before, after)| after < before);
            if advanced {
                count_verified_attempt(&mut saved);
            }
            saved.awaiting_verification = false;
            if !advanced {
                saved.prior = Some(observation.clone());
                pause(
                    &mut saved,
                    "尚未读到首通进度变化；请核对游戏结果，再重试本关".into(),
                );
                return port.save(saved);
            }
        }
        reset_not_zero_ap_streak(&mut saved);
        saved.workflow.paused_by_activity_end = false;
        saved.workflow.stage = ChapterClearStage::Entering;
        saved.workflow.message = format!("进入「{}」的 0 AP 首通阶段", observation.title);
        // Only a verified entry can authorize a future retreat. A failed
        // support-list handoff must not leave an old 0 AP authorization.
        saved.prior = None;
        saved.attempt_id = None;
        port.save(saved)?;
        let entered = port.enter(quest_id).await?;
        saved = port.read()?;
        eligible(&entered)?;
        if entered.quest_id != quest_id {
            return Err("进入的关卡身份与清理队列不一致".into());
        }
        saved.prior = Some(entered);
        saved.awaiting_verification = true;
        saved.attempt_id = Some(uuid::Uuid::new_v4().to_string());
        saved.workflow.stage = ChapterClearStage::Battling;
        saved.workflow.message = "按已配置队伍完成当前一场，结束后重新核对首通奖励".into();
        let config = single_battle_config(&saved.config);
        let attempt = saved.attempt_id.clone().unwrap();
        port.save(saved)?;
        port.release_navigation();
        let outcome = port.battle(config, attempt).await?;
        saved = port.read()?;
        if !account_battle(&mut saved, &outcome) {
            let in_battle = if outcome.finished {
                false
            } else {
                match port.in_battle().await {
                    Ok(observed) => observed,
                    Err(error) => {
                        pause(&mut saved, error.clone());
                        port.save(saved)?;
                        return Err(error);
                    }
                }
            };
            saved.workflow.paused_in_battle = in_battle;
            let reason = if in_battle {
                NavError::InBattle.into_message()
            } else {
                outcome.error_message.unwrap_or_else(|| {
                    "本场未正常完成或已按要求停止；继续前先核对游戏中的首通进度".into()
                })
            };
            pause(&mut saved, reason);
            refresh_counts(&mut saved.workflow);
            return port.save(saved);
        }
        if outcome.stop_after {
            pause(
                &mut saved,
                "已完成本场并按要求暂停；继续时先核对首通进度".into(),
            );
            refresh_counts(&mut saved.workflow);
            return port.save(saved);
        }
        saved.workflow.stage = ChapterClearStage::Verifying;
        port.save(saved)?;
    }
}
