use super::*;

pub(in crate::commands::automation::cn_chapter_clear) fn sync_workflow_flags(saved: &mut Saved) {
    saved.workflow.ignore_ledger = saved.ignore_ledger;
    saved.workflow.bond_rotation = saved
        .bond_rotation
        .as_ref()
        .map(|r| r.summary(saved.workflow.stage));
    saved.workflow.awaiting_manual_confirmation = saved.rotation_blocked().is_some()
        || saved.pending_special_quest_id.is_some()
        || saved.pending_special_title.is_some();
    if saved.workflow.stage != ChapterClearStage::Paused {
        saved.workflow.paused_in_battle = false;
    }
    // The UI receives the live capability from Control only. A saved pause is never a token.
    saved.workflow.can_safe_retreat_zero_ap = false;
    if !saved.can_confirm_unread_ap() {
        saved.workflow.unread_ap_pause = None;
    }
    saved.workflow.can_force_enter_unread_ap = saved.workflow.unread_ap_pause.is_some();
    saved.workflow.can_skip_current_chapter = can_skip_current_chapter(saved);
}

pub(super) fn paused_free_index(saved: &Saved) -> Option<usize> {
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

pub(in crate::commands::automation::cn_chapter_clear) fn safe_retreat_target(
    saved: &Saved,
) -> Option<u32> {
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

pub(in crate::commands::automation::cn_chapter_clear) fn skip_current(
    saved: &mut Saved,
) -> Result<(), String> {
    if saved.needs_rotation_verification() {
        return Err("上次换人结果待核对，请先核对或清除任务后再跳过本关".into());
    }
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

pub(in crate::commands::automation::cn_chapter_clear) fn can_skip_current_chapter(
    saved: &Saved,
) -> bool {
    if saved.workflow.mode != ChapterClearMode::FreeQueue
        || saved.needs_rotation_verification()
        || saved.workflow.paused_in_battle
        || saved.awaiting_verification
        || !saved.pending_bond_observations.is_empty()
    {
        return false;
    }
    let Some(index) = paused_free_index(saved) else {
        return false;
    };
    let fallback_chapter = saved.workflow.chapter_id;
    let target_chapter = {
        let cid = saved.workflow.quests[index].chapter_id;
        if cid != 0 {
            cid
        } else {
            fallback_chapter
        }
    };
    let retry_scoped = !saved.retry_only_quest_ids.is_empty();
    saved.workflow.quests.iter().any(|q| {
        let qcid = if q.chapter_id != 0 {
            q.chapter_id
        } else {
            fallback_chapter
        };
        let in_scope = !retry_scoped || saved.retry_only_quest_ids.contains(&q.quest_id);
        qcid == target_chapter && !q.status.done() && in_scope
    })
}

pub(in crate::commands::automation::cn_chapter_clear) fn skip_current_chapter(
    saved: &mut Saved,
) -> Result<usize, String> {
    if saved.workflow.mode != ChapterClearMode::FreeQueue {
        return Err("仅多章自由关连清队列支持跳过整章".into());
    }
    if saved.needs_rotation_verification() {
        return Err("上次换人结果待核对，请先核对或清除任务后再跳过本章".into());
    }
    if saved.workflow.paused_in_battle {
        return Err("当前暂停在战斗中，请先完成或撤退本场战斗后再跳过本章".into());
    }
    if saved.awaiting_verification || !saved.pending_bond_observations.is_empty() {
        return Err("上一场战斗结果尚未核对，请先点「重新核对并继续」核对后再跳过本章".into());
    }
    let index = paused_free_index(saved).ok_or("只能跳过当前暂停且未完成的章节")?;
    let fallback_chapter = saved.workflow.chapter_id;
    let target_chapter = {
        let cid = saved.workflow.quests[index].chapter_id;
        if cid != 0 {
            cid
        } else {
            fallback_chapter
        }
    };
    let retry_scoped = !saved.retry_only_quest_ids.is_empty();
    let mut skipped = 0usize;
    for q in &mut saved.workflow.quests {
        let qcid = if q.chapter_id != 0 {
            q.chapter_id
        } else {
            fallback_chapter
        };
        let in_scope = !retry_scoped || saved.retry_only_quest_ids.contains(&q.quest_id);
        if qcid == target_chapter && !q.status.done() && in_scope {
            q.status = ChapterClearQuestStatus::Skipped;
            q.skip_reason = Some(ChapterClearSkipReason::UserSkipped);
            q.message = "已手动跳过本章剩余关卡".into();
            skipped += 1;
        }
    }
    if skipped == 0 {
        return Err("当前章节没有可跳过的未完成关卡".into());
    }
    saved.pending_bond_observations.clear();
    saved.awaiting_verification = false;
    saved.prior = None;
    saved.attempt_id = None;
    saved.workflow.current_quest_id = None;
    saved.workflow.paused_by_activity_end = false;
    reset_not_zero_ap_streak(saved);
    refresh_counts(&mut saved.workflow);
    Ok(skipped)
}

pub(super) fn skip_quest(
    saved: &mut Saved,
    index: usize,
    reason: ChapterClearSkipReason,
    message: String,
) {
    let q = &mut saved.workflow.quests[index];
    q.status = ChapterClearQuestStatus::Skipped;
    q.skip_reason = Some(reason);
    q.message = message;
    saved.pending_bond_observations.clear();
    saved.awaiting_verification = false;
    saved.prior = None;
    saved.attempt_id = None;
    refresh_counts(&mut saved.workflow);
}

pub(super) fn unmet_dependency(w: &ChapterClearWorkflow, index: usize) -> Option<String> {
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

pub(super) fn reset_not_zero_ap_streak(saved: &mut Saved) {
    saved.consecutive_not_zero_ap = 0;
    saved.consecutive_not_zero_ap_spots.clear();
}

pub(in crate::commands::automation::cn_chapter_clear) fn prepare_auto_resume(
    saved: &mut Saved,
) -> Result<(), String> {
    let resumable = if saved.workflow.mode == ChapterClearMode::StoryPush {
        saved.workflow.stage == ChapterClearStage::WaitingAp && saved.workflow.waiting_ap.is_some()
    } else {
        matches!(
            saved.workflow.stage,
            ChapterClearStage::Paused | ChapterClearStage::Interrupted
        )
    };
    if !resumable {
        return Err("当前章节清理流程已停止或状态已变化，调度器不再自动恢复".into());
    }
    if let Some(reason) = saved.rotation_blocked() {
        return Err(reason.to_owned());
    }
    if saved.pending_special_quest_id.is_some() || saved.pending_special_title.is_some() {
        return Err("当前章节流程正等待人工确认特殊/高难关卡，自动调度不会代为确认".into());
    }
    // A retry by hand may have allowed teapots. The scheduler never inherits that.
    saved.workflow.use_teapot = false;
    saved.workflow.waiting_ap = None;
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

pub(in crate::commands::automation::cn_chapter_clear) fn prepare_retry_skipped(
    saved: &mut Saved,
) -> Result<usize, String> {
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
    if saved.retry_resume_snapshot.is_none()
        && (has_other_unfinished || saved.awaiting_verification)
    {
        saved.retry_resume_snapshot = Some(RetryResumeSnapshot {
            pending_bond_observations: std::mem::take(&mut saved.pending_bond_observations),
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

pub(in crate::commands::automation::cn_chapter_clear) fn refresh_counts(
    w: &mut ChapterClearWorkflow,
) {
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
