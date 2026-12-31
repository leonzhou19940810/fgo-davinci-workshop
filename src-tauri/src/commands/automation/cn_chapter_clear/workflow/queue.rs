use super::refill::{refill_for_entry, Refill};
use super::*;
use crate::commands::automation::cn_chapter::CardEntry;

impl ChapterClearWorkflow {
    // new_free_queue_saved pre-skips ledger hits before drive_queue can navigate.
    // AlreadyClaimed, by contrast, requires an in-game inspection.
    pub(crate) fn completed_from_ledger(&self) -> bool {
        self.mode == ChapterClearMode::FreeQueue
            && self.stage == ChapterClearStage::Completed
            && self.battle_runs == 0
            && !self.quests.is_empty()
            && self.quests.iter().all(|q| {
                q.status == ChapterClearQuestStatus::Skipped
                    && q.skip_reason == Some(ChapterClearSkipReason::ClaimedLedger)
            })
    }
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
        "多章 {} 首通完成（{} 章）：本轮首通 {} 关",
        if w.allow_natural_ap { "自然体" } else { "0 AP" },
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

pub(in crate::commands::automation::cn_chapter_clear) async fn drive(
    port: &mut impl Port,
) -> Result<(), String> {
    let result = drive_queue(port).await;
    port.release_navigation();
    result
}

const QUEUE_LOCKED: &str = "本章节连续多处自由关未开放，可能主线剧情尚未通关，已跳过本章剩余自由关";
const SINGLE_LOCKED: &str = "本章节连续多处自由关未开放，可能主线剧情尚未通关，请先在「主线物语 0 AP 剧情」推进主线后再重试";

/// 危险地带 and 大江山盗贼团: free quests of a single phase, gone from the list for good
/// once they are cleared. All others stay there to be repeated.
pub(crate) const ONE_TIME_QUESTS: [u32; 2] = [93000009, 93000715];

/// A one-time quest that is missing although nothing known still blocks it.
fn has_left_the_list(saved: &Saved, index: usize) -> bool {
    ONE_TIME_QUESTS.contains(&saved.workflow.quests[index].quest_id)
        && (saved.awaiting_verification || unmet_dependency(&saved.workflow, index).is_none())
}

/// Closes a quest whose first clear is over, by this run or an earlier one.
fn settle_cleared(saved: &mut Saved, index: usize, message: &str) {
    count_verified_attempt(saved);
    let quest = &mut saved.workflow.quests[index];
    let was_completed = saved.awaiting_verification || quest.completed_runs > 0;
    quest.status = if was_completed {
        ChapterClearQuestStatus::Completed
    } else {
        ChapterClearQuestStatus::Skipped
    };
    quest.skip_reason = (!was_completed).then_some(ChapterClearSkipReason::AlreadyClaimed);
    quest.observed_remaining = Some(0);
    quest.message = message.into();
    saved.awaiting_verification = false;
    saved.prior = None;
    saved.attempt_id = None;
    reset_not_zero_ap_streak(saved);
    saved.workflow.paused_by_activity_end = false;
    refresh_counts(&mut saved.workflow);
}

fn skip_locked_spot(
    saved: &mut Saved,
    index: usize,
    chapter: u32,
    message: String,
    locked_spots: &mut HashSet<String>,
) -> bool {
    let w = &mut saved.workflow;
    let spot = w.quests[index].spot.clone();
    let fallback = w.chapter_id;
    let same_chapter = |q: &ChapterClearQuestProgress| {
        (if q.chapter_id == 0 {
            fallback
        } else {
            q.chapter_id
        }) == chapter
    };
    // Only real navigation failures count. Dependency and snapshot skips
    // are not independent observations of a locked location.
    if !spot.trim().is_empty() {
        locked_spots.insert(spot.clone());
    }
    let skip_chapter = locked_spots.len() >= 3
        && !saved.awaiting_verification
        && saved.attempt_id.is_none()
        && !w.quests.iter().any(|q| {
            same_chapter(q)
                && (q.completed_runs > 0
                    || q.status == ChapterClearQuestStatus::Completed
                    || (q.status == ChapterClearQuestStatus::Skipped
                        && q.skip_reason != Some(ChapterClearSkipReason::Locked)))
        });
    let reason = if w.mode == ChapterClearMode::FreeQueue {
        QUEUE_LOCKED
    } else {
        SINGLE_LOCKED
    };
    for (i, q) in w.quests.iter_mut().enumerate() {
        if q.status.done()
            || !same_chapter(q)
            || (!saved.retry_only_quest_ids.is_empty()
                && !saved.retry_only_quest_ids.contains(&q.quest_id))
        {
            continue;
        }
        let same_spot = i == index || (!spot.trim().is_empty() && q.spot == spot);
        if same_spot || skip_chapter {
            q.status = ChapterClearQuestStatus::Skipped;
            q.skip_reason = Some(ChapterClearSkipReason::Locked);
            q.message = if same_spot {
                message.clone()
            } else {
                reason.into()
            };
        }
    }
    reset_not_zero_ap_streak(saved);
    saved.pending_bond_observations.clear();
    saved.awaiting_verification = false;
    saved.prior = None;
    saved.attempt_id = None;
    refresh_counts(&mut saved.workflow);
    skip_chapter
}

/// Extra read-only looks at a card that does not show the last battle yet.
const EXTRA_CARD_LOOKS: u32 = 2;

async fn drive_queue(port: &mut impl Port) -> Result<(), String> {
    let mut locked_spots = HashSet::new();
    let mut last_chapter = None;
    let mut single_locked = false;
    let mut looks_left = EXTRA_CARD_LOOKS;
    loop {
        let mut saved = port.read()?;
        // The selector only runs before Start. A blocked scan or outstanding
        // receipt cannot be a lost in-battle checkpoint or a completed stage.
        if saved
            .bond_rotation
            .as_ref()
            .is_some_and(|r| r.return_from_team)
        {
            saved.awaiting_verification = false;
            saved.attempt_id = None;
            saved.prior = None;
        }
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
                        saved.pending_bond_observations = snap.pending_bond_observations;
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
            } else if single_locked {
                SINGLE_LOCKED.into()
            } else if saved.workflow.quests.iter().any(|q| {
                matches!(
                    q.skip_reason,
                    Some(ChapterClearSkipReason::UserSkipped | ChapterClearSkipReason::Locked)
                )
            }) {
                format!(
                    "本章队列已结束，本轮首通 {} 关，跳过 {} 关",
                    saved.workflow.completed_quests, saved.workflow.skipped_quests
                )
            } else {
                "本章首通奖励清理完成，已领取的关卡已跳过".into()
            };
            if let Some(note) = saved
                .bond_rotation
                .as_ref()
                .and_then(|s| s.completion_note.as_ref())
            {
                saved.workflow.message.push_str(&format!("。{note}"));
            }
            return port.save(saved);
        };
        let quest_id = saved.workflow.quests[index].quest_id;
        let quest_chapter_id = if saved.workflow.quests[index].chapter_id != 0 {
            saved.workflow.quests[index].chapter_id
        } else {
            saved.workflow.chapter_id
        };
        if last_chapter != Some(quest_chapter_id) {
            locked_spots.clear();
            last_chapter = Some(quest_chapter_id);
        }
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
                        let was_completed = (Some(q.quest_id) == saved.workflow.current_quest_id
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
                if saved.after_verified_progress() {
                    return port.save(saved);
                }
                port.save(saved)?;
                continue;
            }
            Err(NavError::ChapterNotFound(msg)) if is_queue => {
                saved = port.read()?;
                if saved.awaiting_verification || !saved.pending_bond_observations.is_empty() {
                    pause(&mut saved, msg);
                    return port.save(saved);
                }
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
                saved.pending_bond_observations.clear();
                saved.awaiting_verification = false;
                saved.prior = None;
                saved.attempt_id = None;
                refresh_counts(&mut saved.workflow);
                port.save(saved)?;
                continue;
            }
            // Its list was read to both ends without it. A later free quest may need
            // this one, and finds out by itself whether it is open.
            Err(NavError::SpotLocked(_)) if has_left_the_list(&saved, index) => {
                saved = port.read()?;
                settle_cleared(&mut saved, index, "一次性关卡，列表里已经没有，按打过处理");
                if saved.after_verified_progress() {
                    return port.save(saved);
                }
                port.save(saved)?;
                continue;
            }
            Err(NavError::SpotLocked(msg)) => {
                saved = port.read()?;
                if saved.awaiting_verification || !saved.pending_bond_observations.is_empty() {
                    pause(&mut saved, msg);
                    return port.save(saved);
                }
                let skipped_chapter =
                    skip_locked_spot(&mut saved, index, quest_chapter_id, msg, &mut locked_spots);
                if skipped_chapter {
                    single_locked = !is_queue;
                    saved.workflow.message = if is_queue {
                        QUEUE_LOCKED
                    } else {
                        SINGLE_LOCKED
                    }
                    .into();
                }
                port.save(saved)?;
                continue;
            }
            Err(NavError::InBattle) => {
                saved = port.read()?;
                let check = if !saved.awaiting_verification && saved.attempt_id.is_some() {
                    port.confirm_resume(&saved).await
                } else {
                    Ok(false)
                };
                saved = port.read()?;
                if matches!(check, Ok(true)) {
                    saved.awaiting_verification = true;
                    saved.workflow.stage = ChapterClearStage::Battling;
                    saved.workflow.message = "已核对原战斗，继续未完成的技能".into();
                    if run_attempt(port, saved).await? {
                        continue;
                    }
                    return Ok(());
                }
                saved.workflow.paused_in_battle = true;
                pause(
                    &mut saved,
                    check
                        .err()
                        .unwrap_or_else(|| NavError::InBattle.into_message()),
                );
                return port.save(saved);
            }
            Err(err) => return Err(err.into_message()),
        };
        locked_spots.clear();
        // Reload after every await; cancellation and stale workflow guards own the result.
        saved = port.read()?;
        if observation.quest_id != quest_id {
            return Err("返回的关卡身份与清理队列不一致".into());
        }
        if let Some(rotation) = &mut saved.bond_rotation {
            rotation.return_from_team = false;
        }
        saved.workflow.quests[index].observed_remaining = remaining(&observation);
        saved.workflow.quests[index].message = observation.evidence.clone();
        if observation.reward_claimed == Some(true) {
            settle_cleared(&mut saved, index, "已确认首通奖励领取状态");
            port.record_claimed(quest_id);
            looks_left = EXTRA_CARD_LOOKS;
            if saved.after_verified_progress() {
                return port.save(saved);
            }
            port.save(saved)?;
            continue;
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
                saved.awaiting_verification = false;
                saved.prior = None;
                saved.attempt_id = None;
                if saved.after_verified_progress() {
                    return port.save(saved);
                }
            }
        }
        // The list can come back before the game has moved the progress on, or
        // while a mark on it still shines. Looking again enters nothing and
        // spends nothing; only a card that stays the same is a reason to stop.
        let price_allowed = observation
            .ap
            .is_some_and(|ap| ap == 0 || saved.workflow.allow_natural_ap);
        if looks_left > 0
            && price_allowed
            && (saved.awaiting_verification || remaining(&observation).is_none())
        {
            looks_left -= 1;
            port.save(saved)?;
            port.wait_for_card().await;
            continue;
        }
        if let Err(error) = eligible(&observation, saved.workflow.allow_natural_ap) {
            // A new unknown/paid reading invalidates any stale authorization,
            // but keep the old progress for a pending successful-battle check.
            if observation.ap != Some(0) {
                if let Some(prior) = saved.prior.as_mut() {
                    prior.ap = observation.ap;
                }
            }
            if is_queue
                && !saved.workflow.allow_natural_ap
                && !saved.awaiting_verification
                && saved.pending_bond_observations.is_empty()
            {
                if let Some(ap) = observation.ap.filter(|&v| v > 0) {
                    saved.workflow.quests[index].status = ChapterClearQuestStatus::Skipped;
                    saved.workflow.quests[index].skip_reason =
                        Some(ChapterClearSkipReason::NotZeroAp);
                    saved.workflow.quests[index].message =
                        format!("当前消耗 {ap} AP（非 0 AP），已跳过");
                    saved.pending_bond_observations.clear();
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
                            "连续 3 关确认非 0 AP，当前没有首通 0 AP 活动，已暂停。要继续请重新开始并勾选「照常消耗体力」"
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
            // A delayed card update must not discard a pending bond
            // decision or attach it to a later battle.
            if saved.pending_bond_observations.is_empty() {
                saved.awaiting_verification = false;
                saved.prior = Some(observation.clone());
            }
            pause(
                &mut saved,
                "尚未读到首通进度变化；请核对游戏结果，再重试本关".into(),
            );
            return port.save(saved);
        }
        reset_not_zero_ap_streak(&mut saved);
        saved.workflow.paused_by_activity_end = false;
        looks_left = EXTRA_CARD_LOOKS;
        saved.workflow.stage = ChapterClearStage::Entering;
        let ap = observation.ap.ok_or("未读清当前 AP")?;
        saved.workflow.message = format!("进入「{}」的 {ap} AP 首通阶段", observation.title);
        // Only a verified entry can authorize a future retreat. A failed
        // support-list handoff must not leave an old 0 AP authorization.
        saved.prior = None;
        saved.attempt_id = None;
        port.save(saved)?;
        let (entered, entry) = port.enter(quest_id, ap).await?;
        if entry == CardEntry::OutOfAp {
            match refill_for_entry(port, &entered, ap).await? {
                Refill::Arrived => {}
                Refill::Relist => continue,
                Refill::Halted => return Ok(()),
            }
        }
        saved = port.read()?;
        eligible(&entered, saved.workflow.allow_natural_ap)?;
        if entered.ap != observation.ap {
            return Err("关卡 AP 已变化，请重新核对".into());
        }
        if entered.quest_id != quest_id {
            return Err("进入的关卡身份与清理队列不一致".into());
        }
        saved.prior = Some(entered);
        saved.awaiting_verification = true;
        saved.attempt_id = Some(uuid::Uuid::new_v4().to_string());
        saved.workflow.stage = ChapterClearStage::Battling;
        saved.workflow.message = "按已配置队伍完成当前一场，结束后重新核对首通奖励".into();
        if !run_attempt(port, saved).await? {
            return Ok(());
        }
    }
}

// Fresh entries and verified local continuations share exactly the same
// accounting, cancellation, error and post-battle verification path.
async fn run_attempt(port: &mut impl Port, saved: Saved) -> Result<bool, String> {
    let mut config = single_battle_config(&saved.config);
    config.use_teapot = saved.workflow.use_teapot && !config.scheduler_zero_spend;
    config.skip_team_verification = saved.skip_team_verification;
    let attempt = saved.attempt_id.clone().ok_or("本场战斗身份缺失")?;
    port.save(saved)?;
    port.release_navigation();
    let outcome = port.battle(config, attempt).await?;
    let mut saved = port.read()?;
    saved.skip_team_verification |= outcome.team_verification_skipped;
    if !account_battle(&mut saved, &outcome) {
        if let Some(reason) = saved.rotation_blocked().map(str::to_owned) {
            pause(&mut saved, reason);
            port.save(saved)?;
            return Ok(false);
        }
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
            let in_battle_msg = NavError::InBattle.into_message();
            match outcome.error_message {
                Some(err) if !err.is_empty() && !err.contains("战斗局内") => {
                    format!("{err}；{in_battle_msg}")
                }
                _ => in_battle_msg,
            }
        } else {
            outcome.error_message.unwrap_or_else(|| {
                "本场未正常完成或已按要求停止；继续前先核对游戏中的首通进度".into()
            })
        };
        pause(&mut saved, reason);
        refresh_counts(&mut saved.workflow);
        port.save(saved)?;
        return Ok(false);
    }
    if outcome.stop_after {
        pause(
            &mut saved,
            "已完成本场并按要求暂停；继续时先核对首通进度".into(),
        );
        refresh_counts(&mut saved.workflow);
        port.save(saved)?;
        return Ok(false);
    }
    saved.workflow.stage = ChapterClearStage::Verifying;
    port.save(saved)?;
    Ok(true)
}
