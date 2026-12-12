//! Async runtime loop, device adapters, and optional webhook alerts for FGO-Alas Scheduler.

use crate::sync_util::MutexExt;
use super::engine::{
    apply_task_outcome, compute_safe_cycle_runs, next_cn_daily_reset, pick_next_decision,
    projected_ap, SchedulerDecision, TaskOutcome,
};
use super::model::{
    ScheduledTaskEntry, ScheduledTaskKind, SchedulerPhase, SchedulerState, TaskStatus,
    TerminalHudSnapshot, SECONDS_PER_AP,
};
use super::{persist_and_emit, SchedulerStore};
use crate::commands::automation::{
    self, cn_bond_workflow, cn_chapter, cn_chapter_clear, cn_enhancement_entry,
    start_battle_with_completion, BattleCompletion, BattleStart, ChapterClearMode,
    ChapterClearStage, ChapterClearWorkflow, ChapterClearWorkflowStore,
};
use crate::commands::projects::read_projects;
use crate::commands::quest_guide::QuestGuideCache;
use crate::device_operation::DeviceOperationCoordinator;
use crate::friend_point_summon_runner::{
    FriendPointSummonRunnerHandle, FriendPointSummonRunnerState,
};
use crate::runner::{RunConfig, RunnerHandle, RunnerState};
use crate::server::Server;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::Manager;

pub(crate) async fn read_live_terminal_hud(
    app: crate::ProfileApp,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<TerminalHudSnapshot, String> {
    let reading = cn_enhancement_entry::with_cn_menu_linked(
        app,
        cancel,
        |cv, frame, _device, op_cancel| {
            op_cancel.check()?;
            cv.read_cn_terminal_hud(frame).map_err(|e| e.to_string())
        },
    )
    .await?;
    Ok(TerminalHudSnapshot::from_reading(
        reading,
        chrono::Utc::now().timestamp(),
    ))
}

fn is_safety_fatal_error(msg: &str) -> bool {
    msg.contains("败北")
        || msg.contains("续关")
        || msg.contains("AP 恢复")
        || msg.contains("圣晶石")
        || msg.contains("令咒")
}

pub(super) fn can_resume_existing_chapter_workflow(
    existing: &ChapterClearWorkflow,
    bound_workflow_id: Option<&str>,
    mode: ChapterClearMode,
    project_id: &str,
    chapter_id: Option<u32>,
    chapter_ids: &[u32],
    ignore_ledger: bool,
) -> bool {
    if bound_workflow_id != Some(existing.id.as_str())
        || existing.mode != mode
        || existing.project_id != project_id
        || existing.awaiting_manual_confirmation
        || !matches!(
            existing.stage,
            ChapterClearStage::Paused | ChapterClearStage::Interrupted
        )
    {
        return false;
    }
    match mode {
        ChapterClearMode::FreeQueue => {
            !chapter_ids.is_empty()
                && existing.queued_chapter_ids == chapter_ids
                && existing.ignore_ledger == ignore_ledger
        }
        ChapterClearMode::Free | ChapterClearMode::StoryChapter => {
            chapter_id.is_some() && Some(existing.chapter_id) == chapter_id
        }
        ChapterClearMode::StoryList => true,
    }
}

fn set_task_active_workflow_id(app: &crate::ProfileApp, task_id: &str, wf_id: Option<String>) {
    let store = app.state::<SchedulerStore>();
    let mut ctrl = store.0.lock_or_recover();
    if let Some(entry) = ctrl.state.tasks.iter_mut().find(|t| t.id == task_id) {
        if entry.active_workflow_id != wf_id {
            entry.active_workflow_id = wf_id;
            let _ = persist_and_emit(app, &ctrl.state);
        }
    }
}

pub(super) fn map_chapter_clear_pause_outcome(
    workflow: &ChapterClearWorkflow,
    now_ts: i64,
) -> TaskOutcome {
    if workflow.paused_by_activity_end {
        return TaskOutcome::Deferred {
            wake_at: next_cn_daily_reset(now_ts),
            reason: workflow.message.clone(),
        };
    }
    if is_safety_fatal_error(&workflow.message) {
        return TaskOutcome::FatalSafetyPause {
            reason: workflow.message.clone(),
        };
    }
    TaskOutcome::Failed {
        reason: workflow.message.clone(),
    }
}

async fn send_webhook_if_configured(url: Option<String>, message: String) {
    let Some(url) = url else {
        return;
    };
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return;
    }
    let payload = serde_json::json!({
        "msg_type": "text",
        "title": "FGO 自动调度提醒",
        "text": message,
        "content": { "text": format!("【FGO 自动调度】{message}") }
    });
    let client = reqwest::Client::new();
    let _ = client
        .post(trimmed)
        .timeout(Duration::from_secs(10))
        .json(&payload)
        .send()
        .await;
}

fn build_scheduled_battle_config(
    app: &crate::ProfileApp,
    project_id: &str,
    runs: u32,
    use_storm_pod: bool,
    allow_teapot: bool,
) -> Result<RunConfig, String> {
    let project = read_projects(app)?
        .into_iter()
        .find(|p| p.id == project_id)
        .ok_or("调度任务绑定的队伍已不存在，请重新配置")?;
    if project.advanced_mode {
        return Err("自动调度任务仅支持普通队伍配置".into());
    }
    let mut config = RunConfig::from_project(&project);
    config.max_mission_runs = Some(runs.max(1));
    config.repeat_mission = runs > 1;
    // Enforce global zero-waste invariants: NEVER auto-eat apples/SQ or consume unapproved props.
    config.ap_recovery_items.clear();
    config.use_teapot = allow_teapot && project.use_teapot;
    config.use_storm_pod = use_storm_pod;
    config.storm_pod_restock = None;
    config.bond_rotation = None;
    config.activity_quest = None;
    config.rank_up_quest = None;
    config.interlude = None;
    config.chapter_clear = false;
    config.story_clear = false;
    config.story_support_only = false;
    Ok(config)
}

async fn execute_battle_runs(
    app: &crate::ProfileApp,
    quest_id: u32,
    ap_cost: u32,
    config: RunConfig,
    cancel: Arc<AtomicBool>,
) -> Result<u32, String> {
    cn_chapter::return_to_cn_chapter_quest_controlled(
        app.clone(),
        quest_id,
        ap_cost,
        cancel.clone(),
    )
    .await?;
    let route_token = cn_bond_workflow::get_pending_bond_route(app.clone())?
        .filter(|r| r.quest_id == quest_id)
        .map(|r| r.token);

    let (tx, rx) = tokio::sync::oneshot::channel();
    let done: BattleCompletion = Box::new(move |_, run| {
        let _ = tx.send(run);
    });
    let _run_id = start_battle_with_completion(
        app,
        BattleStart::Desktop(config),
        Some(done),
        route_token,
    )?;

    let run_handle = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();

    // Forward scheduler cancellation to active battle run.
    let cancel_watch = cancel.clone();
    let battle_cancel = run_handle.cancel.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while !battle_cancel.load(Ordering::Relaxed) {
            if cancel_watch.load(Ordering::Relaxed) {
                battle_cancel.store(true, Ordering::Relaxed);
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    });

    let finished = rx
        .await
        .map_err(|_| "调度战斗结果未返回，请核对游戏画面".to_string())?;
    forwarder.abort();

    let state = finished.state.lock_or_recover().clone();
    let completed = finished.progress.lock_or_recover().completed_runs;
    let was_cancelled = finished.cancel.load(Ordering::Relaxed);
    if was_cancelled {
        return Err("已按要求停止当前战斗".into());
    }
    if state != RunnerState::Finished || completed == 0 {
        return Err(format!("本轮战斗未完整结束（状态：{state:?}，完成 {completed} 场）"));
    }
    Ok(completed)
}

async fn run_task_once(
    app: &crate::ProfileApp,
    task: &ScheduledTaskEntry,
    snapshot: &SchedulerState,
    cancel: Arc<AtomicBool>,
) -> (TaskOutcome, Option<TerminalHudSnapshot>) {
    let now = chrono::Utc::now().timestamp();
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return (
            TaskOutcome::FatalSafetyPause {
                reason: "当前区服不是国服，自动调度仅支持国服".into(),
            },
            None,
        );
    }

    match task.kind {
        ScheduledTaskKind::TerminalHudCheck => match read_live_terminal_hud(app.clone(), Some(cancel)).await {
            Ok(hud) if hud.on_terminal => {
                let next_at = now + i64::from(task.config.interval_minutes.max(5)) * 60;
                (
                    TaskOutcome::Succeeded {
                        message: hud.evidence.clone(),
                        next_run_at: Some(next_at),
                    },
                    Some(hud),
                )
            }
            Ok(hud) => (
                TaskOutcome::Failed {
                    reason: hud.evidence.clone(),
                },
                Some(hud),
            ),
            Err(err) => (TaskOutcome::Failed { reason: err }, None),
        },

        ScheduledTaskKind::StormPodClear => {
            let Some(project_id) = task.config.project_id.as_deref() else {
                return (TaskOutcome::Failed { reason: "未配置出击队伍".into() }, None);
            };
            let Some(quest_id) = task.config.quest_id else {
                return (TaskOutcome::Failed { reason: "未配置白纸化目标关卡".into() }, None);
            };
            let Some(hud) = snapshot.hud.as_ref() else {
                return (
                    TaskOutcome::Deferred {
                        wake_at: now + 10,
                        reason: "等待先读取终端体力与风暴罐".into(),
                    },
                    None,
                );
            };
            let Some((ap_cur, _)) = projected_ap(hud, now) else {
                return (
                    TaskOutcome::Failed {
                        reason: "未能读取当前自然体力".into(),
                    },
                    None,
                );
            };
            let Some(pods) = hud.storm_pods else {
                return (
                    TaskOutcome::Deferred {
                        wake_at: next_cn_daily_reset(now),
                        reason: "当前终端未读到风暴罐，等待次日 04:00 刷新".into(),
                    },
                    None,
                );
            };
            let ap_cost = task.config.ap_cost.max(1);
            let runs = compute_safe_cycle_runs(
                ap_cur,
                ap_cost,
                0,
                Some(pods),
                task.config.max_runs_per_cycle,
            );
            if runs == 0 {
                let wake_at = if pods < task.config.min_storm_pods.max(1) {
                    next_cn_daily_reset(now)
                } else {
                    now + i64::from(ap_cost.saturating_sub(ap_cur)) * SECONDS_PER_AP
                };
                return (
                    TaskOutcome::Deferred {
                        wake_at,
                        reason: format!("当前 AP {ap_cur} / 风暴罐 {pods} 不足一次出击，自动休眠"),
                    },
                    None,
                );
            }
            let config = match build_scheduled_battle_config(
                app,
                project_id,
                runs,
                true,
                snapshot.policy.allow_teapot,
            ) {
                Ok(c) => c,
                Err(reason) => return (TaskOutcome::Failed { reason }, None),
            };
            match execute_battle_runs(app, quest_id, ap_cost, config, cancel).await {
                Ok(completed) => {
                    let est_ap = ap_cur.saturating_sub(completed * ap_cost);
                    let est_pods = pods.saturating_sub(completed);
                    let updated_hud = TerminalHudSnapshot {
                        captured_at: now,
                        ap_current: Some(est_ap),
                        storm_pods: Some(est_pods),
                        estimated_ap_full_at: hud.ap_max.map(|cap| {
                            if est_ap < cap {
                                now + i64::from(cap - est_ap) * SECONDS_PER_AP
                            } else {
                                now
                            }
                        }),
                        ..hud.clone()
                    };
                    let next_at = if est_pods < task.config.min_storm_pods.max(1) {
                        Some(next_cn_daily_reset(now))
                    } else if est_ap < ap_cost {
                        Some(now + i64::from(ap_cost - est_ap) * SECONDS_PER_AP)
                    } else {
                        Some(now + 60)
                    };
                    (
                        TaskOutcome::Succeeded {
                            message: format!("已完成 {completed} 场风暴罐清理（预计余 {est_pods} 罐 / {est_ap} AP）"),
                            next_run_at: next_at,
                        },
                        Some(updated_hud),
                    )
                }
                Err(err) if is_safety_fatal_error(&err) => {
                    (TaskOutcome::FatalSafetyPause { reason: err }, None)
                }
                Err(err) => (TaskOutcome::Failed { reason: err }, None),
            }
        }

        ScheduledTaskKind::NaturalApFarm => {
            let Some(project_id) = task.config.project_id.as_deref() else {
                return (TaskOutcome::Failed { reason: "未配置出击队伍".into() }, None);
            };
            let Some(quest_id) = task.config.quest_id else {
                return (TaskOutcome::Failed { reason: "未配置目标关卡".into() }, None);
            };
            let Some(hud) = snapshot.hud.as_ref() else {
                return (
                    TaskOutcome::Deferred {
                        wake_at: now + 10,
                        reason: "等待先读取终端体力".into(),
                    },
                    None,
                );
            };
            let Some((ap_cur, _)) = projected_ap(hud, now) else {
                return (TaskOutcome::Failed { reason: "未能读取当前自然体力".into() }, None);
            };
            let ap_cost = task.config.ap_cost.max(1);
            let runs = compute_safe_cycle_runs(
                ap_cur,
                ap_cost,
                task.config.ap_reserve,
                None,
                task.config.max_runs_per_cycle,
            );
            if runs == 0 {
                let needed = task
                    .config
                    .min_ap_to_start
                    .max(ap_cost)
                    .saturating_add(task.config.ap_reserve);
                let wake_at = now + i64::from(needed.saturating_sub(ap_cur)) * SECONDS_PER_AP;
                return (
                    TaskOutcome::Deferred {
                        wake_at,
                        reason: format!("自然体 {ap_cur} 不足 {needed} AP，按 5 分钟/点休眠等待回体"),
                    },
                    None,
                );
            }
            let config = match build_scheduled_battle_config(
                app,
                project_id,
                runs,
                false,
                snapshot.policy.allow_teapot,
            ) {
                Ok(c) => c,
                Err(reason) => return (TaskOutcome::Failed { reason }, None),
            };
            match execute_battle_runs(app, quest_id, ap_cost, config, cancel).await {
                Ok(completed) => {
                    let est_ap = ap_cur.saturating_sub(completed * ap_cost);
                    let updated_hud = TerminalHudSnapshot {
                        captured_at: now,
                        ap_current: Some(est_ap),
                        estimated_ap_full_at: hud.ap_max.map(|cap| {
                            if est_ap < cap {
                                now + i64::from(cap - est_ap) * SECONDS_PER_AP
                            } else {
                                now
                            }
                        }),
                        ..hud.clone()
                    };
                    let needed = task
                        .config
                        .min_ap_to_start
                        .max(ap_cost)
                        .saturating_add(task.config.ap_reserve);
                    let next_at = if est_ap < needed {
                        Some(now + i64::from(needed - est_ap) * SECONDS_PER_AP)
                    } else {
                        Some(now + 60)
                    };
                    (
                        TaskOutcome::Succeeded {
                            message: format!("已完成 {completed} 场自然体清体（预计余 {est_ap} AP）"),
                            next_run_at: next_at,
                        },
                        Some(updated_hud),
                    )
                }
                Err(err) if is_safety_fatal_error(&err) => {
                    (TaskOutcome::FatalSafetyPause { reason: err }, None)
                }
                Err(err) => (TaskOutcome::Failed { reason: err }, None),
            }
        }

        ScheduledTaskKind::ZeroApChapterClear => {
            let Some(project_id) = task.config.project_id.as_deref() else {
                return (TaskOutcome::Failed { reason: "未配置清理队伍".into() }, None);
            };
            let config = match build_scheduled_battle_config(app, project_id, 1, false, false) {
                Ok(c) => c,
                Err(reason) => return (TaskOutcome::Failed { reason }, None),
            };
            let mode = match task.config.chapter_clear_mode.as_deref() {
                Some("free") => ChapterClearMode::Free,
                Some("freeQueue") => ChapterClearMode::FreeQueue,
                Some("storyList") => ChapterClearMode::StoryList,
                _ => ChapterClearMode::StoryChapter,
            };
            let existing = cn_chapter_clear::get_cn_chapter_clear_workflow(app.clone())
                .ok()
                .flatten();
            let started = if let Some(prev) = existing.filter(|wf| {
                can_resume_existing_chapter_workflow(
                    wf,
                    task.active_workflow_id.as_deref(),
                    mode,
                    project_id,
                    task.config.chapter_id,
                    &task.config.chapter_ids,
                    task.config.ignore_ledger,
                )
            }) {
                cn_chapter_clear::resume_cn_chapter_clear_workflow_auto(app.clone(), prev.id)
            } else {
                let global = app.global().clone();
                let cache = global.state::<QuestGuideCache>();
                match mode {
                    ChapterClearMode::Free => {
                        let Some(chapter_id) = task.config.chapter_id else {
                            return (TaskOutcome::Failed { reason: "未指定自由关首通章节".into() }, None);
                        };
                        cn_chapter_clear::start_cn_chapter_clear_workflow(
                            app.clone(),
                            cache,
                            config,
                            chapter_id,
                        )
                        .await
                    }
                    ChapterClearMode::FreeQueue => {
                        if task.config.chapter_ids.is_empty() {
                            return (TaskOutcome::Failed { reason: "未指定多章首通队列".into() }, None);
                        }
                        cn_chapter_clear::start_cn_chapter_clear_queue_workflow(
                            app.clone(),
                            cache,
                            config,
                            task.config.chapter_ids.clone(),
                            Some(task.config.ignore_ledger),
                        )
                        .await
                    }
                    ChapterClearMode::StoryChapter => {
                        let Some(chapter_id) = task.config.chapter_id else {
                            return (TaskOutcome::Failed { reason: "未指定主线物语章节".into() }, None);
                        };
                        cn_chapter_clear::start_cn_story_chapter_workflow(
                            app.clone(),
                            cache,
                            config,
                            chapter_id,
                            task.config.start_from_quest_id,
                            None,
                        )
                        .await
                    }
                    ChapterClearMode::StoryList => {
                        cn_chapter_clear::start_cn_story_list_workflow(
                            app.clone(),
                            config,
                            task.config.chapter_id,
                            task.config.chapter_label.clone(),
                            None,
                        )
                        .await
                    }
                }
            };
            let workflow = match started {
                Ok(wf) => wf,
                Err(reason) => return (TaskOutcome::Failed { reason }, None),
            };
            let wf_id = workflow.id.clone();
            set_task_active_workflow_id(app, &task.id, Some(wf_id.clone()));

            loop {
                if cancel.load(Ordering::Relaxed) {
                    let _ = cn_chapter_clear::stop_cn_chapter_clear_workflow(
                        app.clone(),
                        wf_id.clone(),
                    );
                    set_task_active_workflow_id(app, &task.id, None);
                    return (TaskOutcome::Failed { reason: "调度已停止".into() }, None);
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
                let store = app.state::<ChapterClearWorkflowStore>();
                let still_running = store.is_running();
                let current = cn_chapter_clear::get_cn_chapter_clear_workflow(app.clone())
                    .ok()
                    .flatten();
                let Some(cur) = current.filter(|w| w.id == wf_id) else {
                    if !still_running {
                        set_task_active_workflow_id(app, &task.id, None);
                        return (
                            TaskOutcome::Failed {
                                reason: "章节清理任务状态丢失".into(),
                            },
                            None,
                        );
                    }
                    continue;
                };
                match cur.stage {
                    ChapterClearStage::Completed => {
                        set_task_active_workflow_id(app, &task.id, None);
                        return (
                            TaskOutcome::Succeeded {
                                message: cur.message,
                                next_run_at: Some(next_cn_daily_reset(chrono::Utc::now().timestamp())),
                            },
                            None,
                        );
                    }
                    ChapterClearStage::Paused | ChapterClearStage::Interrupted => {
                        return (
                            map_chapter_clear_pause_outcome(
                                &cur,
                                chrono::Utc::now().timestamp(),
                            ),
                            None,
                        );
                    }
                    ChapterClearStage::Stopped => {
                        set_task_active_workflow_id(app, &task.id, None);
                        return (TaskOutcome::Failed { reason: cur.message }, None);
                    }
                    _ => {}
                }
            }
        }

        ScheduledTaskKind::DailyFriendSummon => {
            let started = automation::start_friend_point_summon_automation(
                app.clone(),
                app.command_state(),
                app.command_state(),
                app.command_state(),
            );
            if let Err(reason) = started {
                return (TaskOutcome::Failed { reason }, None);
            }
            loop {
                if cancel.load(Ordering::Relaxed) {
                    let _ = automation::stop_friend_point_summon_automation(app.command_state());
                    return (TaskOutcome::Failed { reason: "调度已停止".into() }, None);
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
                let state = {
                    let handle = app.state::<Mutex<FriendPointSummonRunnerHandle>>();
                    let locked = handle.lock_or_recover();
                    let s = locked.state.lock_or_recover().clone();
                    s
                };
                match state {
                    FriendPointSummonRunnerState::Finished => {
                        return (
                            TaskOutcome::Succeeded {
                                message: "每日友情点召唤已完成，等待次日 04:00 刷新".into(),
                                next_run_at: Some(next_cn_daily_reset(chrono::Utc::now().timestamp())),
                            },
                            None,
                        );
                    }
                    FriendPointSummonRunnerState::Error { message } => {
                        return (TaskOutcome::Failed { reason: message }, None);
                    }
                    FriendPointSummonRunnerState::Idle => {
                        return (
                            TaskOutcome::Failed {
                                reason: "友情点召唤未完成即退出".into(),
                            },
                            None,
                        );
                    }
                    _ => {}
                }
            }
        }
    }
}

pub(super) fn launch_loop(app: crate::ProfileApp, generation: u64, cancel: Arc<AtomicBool>) {
    tauri::async_runtime::spawn(async move {
        loop {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let now = chrono::Utc::now().timestamp();
            let snapshot = {
                let store = app.state::<SchedulerStore>();
                let state = store.0.lock_or_recover();
                if state.generation != generation {
                    break;
                }
                state.state.clone()
            };

            match pick_next_decision(&snapshot, now) {
                SchedulerDecision::CircuitBroken(_) => break,
                SchedulerDecision::Idle(reason) => {
                    let store = app.state::<SchedulerStore>();
                    let mut ctrl = store.0.lock_or_recover();
                    if ctrl.generation != generation {
                        break;
                    }
                    ctrl.state.phase = SchedulerPhase::Paused;
                    ctrl.state.active_task_id = None;
                    ctrl.state.next_wake_at = None;
                    ctrl.state.message = reason;
                    let _ = persist_and_emit(&app, &ctrl.state);
                    break;
                }
                SchedulerDecision::SleepUntil {
                    wake_at,
                    task_id,
                    reason,
                } => {
                    {
                        let store = app.state::<SchedulerStore>();
                        let mut ctrl = store.0.lock_or_recover();
                        if ctrl.generation != generation {
                            break;
                        }
                        ctrl.state.phase = SchedulerPhase::Sleeping;
                        ctrl.state.active_task_id = None;
                        ctrl.state.next_wake_at = Some(wake_at);
                        ctrl.state.message = reason;
                        if let Some(t) = ctrl.state.tasks.iter_mut().find(|t| t.id == task_id) {
                            t.status = TaskStatus::Waiting;
                        }
                        let _ = persist_and_emit(&app, &ctrl.state);
                    }
                    while !cancel.load(Ordering::Relaxed) {
                        let current_now = chrono::Utc::now().timestamp();
                        if current_now >= wake_at {
                            break;
                        }
                        // Wake immediately if user requested a manual task jump or config changed.
                        let wake_early = {
                            let store = app.state::<SchedulerStore>();
                            let ctrl = store.0.lock_or_recover();
                            ctrl.generation != generation
                                || ctrl.state.tasks.iter().any(|t| t.manual_run_requested)
                        };
                        if wake_early {
                            break;
                        }
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
                SchedulerDecision::RunNow { task_id, manual } => {
                    // Wait politely if a manual device operation (e.g. Chaldea sync) is running.
                    if let Err(busy_msg) = app.state::<DeviceOperationCoordinator>().require_idle()
                    {
                        {
                            let store = app.state::<SchedulerStore>();
                            let mut ctrl = store.0.lock_or_recover();
                            if ctrl.generation != generation {
                                break;
                            }
                            ctrl.state.phase = SchedulerPhase::Sleeping;
                            ctrl.state.message = format!("等待当前设备操作完成：{busy_msg}");
                            let _ = persist_and_emit(&app, &ctrl.state);
                        }
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        continue;
                    }

                    let (task_entry, run_snapshot) = {
                        let store = app.state::<SchedulerStore>();
                        let mut ctrl = store.0.lock_or_recover();
                        if ctrl.generation != generation {
                            break;
                        }
                        ctrl.state.phase = SchedulerPhase::Running;
                        ctrl.state.active_task_id = Some(task_id.clone());
                        ctrl.state.next_wake_at = None;
                        let Some(task) = ctrl.state.tasks.iter_mut().find(|t| t.id == task_id)
                        else {
                            continue;
                        };
                        task.status = TaskStatus::Running;
                        let title = task.title.clone();
                        let cloned = task.clone();
                        ctrl.state.message = if manual {
                            format!("手动优先执行「{title}」")
                        } else {
                            format!("正在执行「{title}」")
                        };
                        let _ = persist_and_emit(&app, &ctrl.state);
                        (cloned, ctrl.state.clone())
                    };

                    let (outcome, updated_hud) =
                        run_task_once(&app, &task_entry, &run_snapshot, cancel.clone()).await;

                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }

                    let webhook_alert = {
                        let store = app.state::<SchedulerStore>();
                        let mut ctrl = store.0.lock_or_recover();
                        if ctrl.generation != generation {
                            break;
                        }
                        if let Some(hud) = updated_hud {
                            ctrl.state.hud = Some(hud);
                        }
                        apply_task_outcome(
                            &mut ctrl.state,
                            &task_id,
                            outcome,
                            chrono::Utc::now().timestamp(),
                        );
                        let _ = persist_and_emit(&app, &ctrl.state);
                        if ctrl.state.phase == SchedulerPhase::CircuitBroken {
                            Some((
                                ctrl.state.policy.webhook_url.clone(),
                                ctrl.state.message.clone(),
                            ))
                        } else {
                            None
                        }
                    };

                    if let Some((url, msg)) = webhook_alert {
                        send_webhook_if_configured(url, msg).await;
                        break;
                    }
                }
            }
        }

        let store = app.state::<SchedulerStore>();
        let mut ctrl = store.0.lock_or_recover();
        if ctrl.generation == generation {
            ctrl.working = false;
        }
    });
}
