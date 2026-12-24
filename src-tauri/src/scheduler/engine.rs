//! Pure deterministic FGO-Alas scheduling, AP sleep calculation, and circuit-breaker logic.

use super::model::{
    BattleRoute, ScheduledTaskEntry, ScheduledTaskKind, SchedulerPhase, SchedulerState, TaskStatus,
    TerminalHudSnapshot, HUD_FRESHNESS_SECS, SECONDS_PER_AP,
};

const CN_UTC_OFFSET_SECS: i64 = 8 * 3600;
const CN_DAILY_RESET_SECS_IN_DAY: i64 = 4 * 3600;
const DAY_SECS: i64 = 86_400;

/// Next FGO CN daily reset at 04:00 UTC+8 (20:00 UTC), strictly greater than `now_ts`.
pub(crate) fn next_cn_daily_reset(now_ts: i64) -> i64 {
    next_cn_reset_at(now_ts, CN_DAILY_RESET_SECS_IN_DAY)
}

/// Daily free friend summons refresh at midnight. Allow five minutes for rollover.
pub(crate) fn next_cn_midnight_reset(now_ts: i64) -> i64 {
    next_cn_reset_at(now_ts, 5 * 60)
}

fn next_cn_reset_at(now_ts: i64, seconds_in_day: i64) -> i64 {
    let cst = now_ts + CN_UTC_OFFSET_SECS;
    let day_start_cst = cst.div_euclid(DAY_SECS) * DAY_SECS;
    let today_reset_cst = day_start_cst + seconds_in_day;
    let next_reset_cst = if cst < today_reset_cst {
        today_reset_cst
    } else {
        today_reset_cst + DAY_SECS
    };
    next_reset_cst - CN_UTC_OFFSET_SECS
}

/// Exact natural-AP recovery timestamp (5 min / AP) needed to reach `ap_needed`.
/// Returns `None` when `ap_current >= ap_needed` (ready immediately).
pub(crate) fn ap_recovery_ready_at(now_ts: i64, ap_current: u32, ap_needed: u32) -> Option<i64> {
    if ap_current >= ap_needed {
        return None;
    }
    Some(now_ts + i64::from(ap_needed - ap_current) * SECONDS_PER_AP)
}

/// Project current natural AP from the last observed Terminal HUD snapshot at 5 min/AP.
/// Preserves overflow AP when `ap_current >= ap_max`; never extrapolates above `ap_max`.
pub(crate) fn projected_ap(hud: &TerminalHudSnapshot, now_ts: i64) -> Option<(u32, u32)> {
    let cur = hud.ap_current?;
    let cap = hud.ap_max?;
    if cur >= cap || now_ts <= hud.captured_at {
        return Some((cur, cap));
    }
    let gained = ((now_ts - hud.captured_at) / SECONDS_PER_AP) as u32;
    Some((cur.saturating_add(gained).min(cap), cap))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TaskReadiness {
    Ready,
    NeedsHudRefresh,
    WaitUntil { wake_at: i64, reason: String },
    Blocked(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SchedulerDecision {
    RunNow {
        task_id: String,
        manual: bool,
    },
    SleepUntil {
        wake_at: i64,
        task_id: String,
        reason: String,
    },
    Idle(String),
    CircuitBroken(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TaskOutcome {
    Succeeded {
        message: String,
        next_run_at: Option<i64>,
    },
    Deferred {
        wake_at: i64,
        reason: String,
    },
    InventoryFull {
        reason: String,
    },
    ReselectActivity {
        quest_id: u32,
        reason: String,
    },
    Failed {
        reason: String,
    },
    FatalSafetyPause {
        reason: String,
    },
    ManualChapterStop,
    /// The player stopped this battle, not the schedule. Not a failure.
    ManualBattleStop,
}

pub(super) fn hud_is_fresh(hud: &TerminalHudSnapshot, now_ts: i64) -> bool {
    hud.on_terminal && (0..=HUD_FRESHNESS_SECS).contains(&now_ts.saturating_sub(hud.captured_at))
}

fn wait_for_reading(hud: &TerminalHudSnapshot, field: &str) -> TaskReadiness {
    TaskReadiness::WaitUntil {
        wake_at: hud.captured_at + HUD_FRESHNESS_SECS + 1,
        reason: format!("暂未读到{field}，等待下一次终端巡检"),
    }
}

pub(crate) fn evaluate_task_readiness(
    task: &ScheduledTaskEntry,
    state: &SchedulerState,
    now_ts: i64,
) -> TaskReadiness {
    if !task.enabled {
        return TaskReadiness::Blocked("任务未启用".into());
    }
    if task.status == TaskStatus::DisabledByBreaker {
        return TaskReadiness::Blocked("任务连续失败已熔断，请检查后重置".into());
    }
    if task.kind == ScheduledTaskKind::StoryPush {
        if task
            .config
            .project_id
            .as_deref()
            .is_none_or(|p| p.trim().is_empty())
        {
            return TaskReadiness::Blocked("未绑定主线队伍".into());
        }
        let Some(chapter) = task.config.chapter_id.filter(|id| *id > 0) else {
            return TaskReadiness::Blocked("未选择主线章节".into());
        };
        if let Err(reason) = crate::commands::quest_guide::validate_story_push_chapter(chapter) {
            return TaskReadiness::Blocked(reason);
        }
    } else if task.manual_run_requested {
        return TaskReadiness::Ready;
    }
    if let Some(next_at) = task.next_run_at {
        if now_ts < next_at {
            return TaskReadiness::WaitUntil {
                wake_at: next_at,
                // Keep P50's receipt or inventory warning visible while sleeping.
                reason: if matches!(task.kind, ScheduledTaskKind::DailyFriendSummon | ScheduledTaskKind::StoryPush)
                    && task.status == TaskStatus::Waiting
                    && !task.last_message.is_empty()
                {
                    task.last_message.clone()
                } else {
                    format!("「{}」等待排程时间到达", task.title)
                },
            };
        }
    }

    match task.kind {
        ScheduledTaskKind::TerminalHudCheck => TaskReadiness::Ready,
        ScheduledTaskKind::StormPodClear => {
            if task.config.project_id.as_deref().is_none_or(str::is_empty) {
                return TaskReadiness::Blocked("未绑定出击队伍".into());
            }
            if task.config.quest_id.is_none() {
                return TaskReadiness::Blocked("未指定白纸化或戴冠目标关卡".into());
            }
            let Some(hud) = state.hud.as_ref() else {
                return TaskReadiness::NeedsHudRefresh;
            };
            if !hud_is_fresh(hud, now_ts) {
                return TaskReadiness::NeedsHudRefresh;
            }
            let cost = task.pods_per_run();
            if cost > 0 {
                let min_pods = task.config.min_storm_pods.max(cost);
                let Some(pods) = hud.storm_pods else {
                    return wait_for_reading(hud, "风暴罐");
                };
                if pods < min_pods {
                    return TaskReadiness::WaitUntil {
                        wake_at: next_cn_daily_reset(now_ts),
                        reason: format!("风暴罐余量 {pods} 不足 {min_pods}，等待次日 04:00 刷新"),
                    };
                }
            }
            let needed_ap = task.config.min_ap_to_start.max(task.config.ap_cost.max(1));
            let Some((ap_cur, _ap_max)) = projected_ap(hud, now_ts) else {
                return wait_for_reading(hud, "自然体力");
            };
            if let Some(wake_at) = ap_recovery_ready_at(now_ts, ap_cur, needed_ap) {
                return TaskReadiness::WaitUntil {
                    wake_at,
                    reason: format!(
                        "自然体 {ap_cur} 不足 {needed_ap} AP，按 5 分钟/点休眠等待回体"
                    ),
                };
            }
            TaskReadiness::Ready
        }
        ScheduledTaskKind::StoryPush => {
            let Some(hud) = state.story_hud(now_ts) else {
                return TaskReadiness::NeedsHudRefresh;
            };
            let Some((ap, _)) = projected_ap(hud, now_ts) else {
                return wait_for_reading(hud, "自然体");
            };
            let needed = task
                .story_next_ap
                .unwrap_or(task.config.ap_cost)
                .saturating_add(task.config.ap_reserve);
            // Preserve the partial recovery interval since the last HUD observation.
            let elapsed = (now_ts - hud.captured_at).max(0);
            let tick = now_ts - elapsed % SECONDS_PER_AP;
            if let Some(wake_at) = ap_recovery_ready_at(tick, ap, needed) {
                return TaskReadiness::WaitUntil {
                    wake_at,
                    reason: format!(
                        "主线自然体 {ap} 不足 {needed} AP（含预留 {}），等待回体",
                        task.config.ap_reserve
                    ),
                };
            }
            TaskReadiness::Ready
        }
        ScheduledTaskKind::NaturalApFarm => {
            if task.config.project_id.as_deref().is_none_or(str::is_empty) {
                return TaskReadiness::Blocked("未绑定出击队伍".into());
            }
            if task.config.quest_id.is_none() {
                return TaskReadiness::Blocked("未指定日常清体目标关卡".into());
            }
            let Some(hud) = state.hud.as_ref() else {
                return TaskReadiness::NeedsHudRefresh;
            };
            if !hud_is_fresh(hud, now_ts) {
                return TaskReadiness::NeedsHudRefresh;
            }
            let Some((ap_cur, _ap_max)) = projected_ap(hud, now_ts) else {
                return wait_for_reading(hud, "自然体力");
            };
            let ap_cost = task.config.ap_cost.max(1);
            let needed_total = task
                .config
                .min_ap_to_start
                .max(ap_cost)
                .saturating_add(task.config.ap_reserve);
            if let Some(wake_at) = ap_recovery_ready_at(now_ts, ap_cur, needed_total) {
                return TaskReadiness::WaitUntil {
                    wake_at,
                    reason: format!(
                        "自然体 {ap_cur} 低于阈值 {needed_total} AP（含预留 {}），按 5 分钟/点休眠回体",
                        task.config.ap_reserve
                    ),
                };
            }
            TaskReadiness::Ready
        }
        ScheduledTaskKind::ZeroApChapterClear => {
            if task.config.project_id.as_deref().is_none_or(str::is_empty) {
                return TaskReadiness::Blocked("未绑定清理队伍".into());
            }
            let mode = task
                .config
                .chapter_clear_mode
                .as_deref()
                .unwrap_or("storyChapter");
            if mode == "freeQueue" {
                if task.config.chapter_ids.is_empty() {
                    return TaskReadiness::Blocked("未指定 0 AP 多章首通队列".into());
                }
            } else if mode != "storyList" && task.config.chapter_id.is_none() {
                return TaskReadiness::Blocked("未指定 0 AP 目标章节".into());
            }
            TaskReadiness::Ready
        }
        ScheduledTaskKind::DailyFriendSummon => TaskReadiness::Ready,
    }
}

pub(super) fn recovers_activity(task: &ScheduledTaskEntry, pending: Option<u32>) -> bool {
    pending.is_some()
        && task.config.quest_id == pending
        && matches!(task.battle_route(), BattleRoute::Activity { .. })
        && task
            .config
            .project_id
            .as_deref()
            .is_some_and(|id| !id.is_empty())
}

/// A task that needs fresh AP may bring the patrol forward, but not past the
/// backoff of a patrol that just failed on the same page.
fn required_patrol(state: &SchedulerState, now_ts: i64) -> Option<SchedulerDecision> {
    let patrol = state.tasks.iter().find(|t| {
        t.kind == ScheduledTaskKind::TerminalHudCheck && t.status != TaskStatus::DisabledByBreaker
    })?;
    let task_id = patrol.id.clone();
    let backoff = patrol
        .next_run_at
        .filter(|at| *at > now_ts && patrol.consecutive_failures > 0);
    Some(match backoff {
        Some(wake_at) => SchedulerDecision::SleepUntil {
            wake_at,
            task_id,
            reason: "上次终端巡检失败，等待重试".into(),
        },
        None => SchedulerDecision::RunNow {
            task_id,
            manual: false,
        },
    })
}

pub(crate) fn pick_next_decision(
    state: &SchedulerState,
    now_ts: i64,
    pending: Option<u32>,
) -> SchedulerDecision {
    if state.phase == SchedulerPhase::CircuitBroken {
        return SchedulerDecision::CircuitBroken(state.message.clone());
    }

    // 1. Explicit manual jump ("立即执行") wins immediately through the single channel.
    if let Some(manual) = state
        .tasks
        .iter()
        .find(|t| t.manual_run_requested && t.status != TaskStatus::DisabledByBreaker)
    {
        if manual.kind == ScheduledTaskKind::StoryPush
            && state.story_hud(now_ts).is_none()
        {
            if let Some(hud) = state.tasks.iter().find(|t| {
                t.kind == ScheduledTaskKind::TerminalHudCheck
                    && t.status != TaskStatus::DisabledByBreaker
            }) {
                return SchedulerDecision::RunNow {
                    task_id: hud.id.clone(),
                    manual: false,
                };
            }
        }
        return SchedulerDecision::RunNow {
            task_id: manual.id.clone(),
            manual: true,
        };
    }

    if let Some(wake_at) = state.hold_until.filter(|at| *at > now_ts) {
        if let Some(task) = state.tasks.iter().find(|t| t.enabled) {
            return SchedulerDecision::SleepUntil {
                wake_at,
                task_id: task.id.clone(),
                reason: "已手动停止单场战斗，暂不操作游戏，稍后重新评估".into(),
            };
        }
    }

    // A submitted entry owns the current screen. P10 cannot read the terminal
    // here. Honour failure backoff without routing away from the support page.
    if let Some(task) = state.tasks.iter().find(|t| {
        t.enabled && t.status != TaskStatus::DisabledByBreaker && recovers_activity(t, pending)
    }) {
        if let Some(wake_at) = task
            .next_run_at
            .filter(|at| *at > now_ts && task.consecutive_failures > 0)
        {
            return SchedulerDecision::SleepUntil {
                wake_at,
                task_id: task.id.clone(),
                reason: "等待重新核对已提交的活动入场结果".into(),
            };
        }
        return SchedulerDecision::RunNow {
            task_id: task.id.clone(),
            manual: false,
        };
    }

    let mut needs_hud = false;
    let mut earliest_wait: Option<(i64, String, String)> = None;
    let mut enabled_count = 0usize;

    for task in &state.tasks {
        if !task.enabled || task.status == TaskStatus::DisabledByBreaker {
            continue;
        }
        enabled_count += 1;
        match evaluate_task_readiness(task, state, now_ts) {
            TaskReadiness::Ready => {
                // If an AP task needed a fresh HUD reading and we haven't checked HUD yet,
                // run HUD check first when available.
                if needs_hud && task.kind != ScheduledTaskKind::TerminalHudCheck {
                    if let Some(patrol) = required_patrol(state, now_ts) {
                        return patrol;
                    }
                }
                return SchedulerDecision::RunNow {
                    task_id: task.id.clone(),
                    manual: false,
                };
            }
            TaskReadiness::NeedsHudRefresh => {
                needs_hud = true;
            }
            TaskReadiness::WaitUntil { wake_at, reason } => {
                let replace = earliest_wait
                    .as_ref()
                    .is_none_or(|(best, _, _)| wake_at < *best);
                if replace {
                    earliest_wait = Some((wake_at, task.id.clone(), reason));
                }
            }
            TaskReadiness::Blocked(_) => {}
        }
    }

    if needs_hud {
        if let Some(patrol) = required_patrol(state, now_ts) {
            return patrol;
        }
    }

    if let Some((wake_at, task_id, reason)) = earliest_wait {
        return SchedulerDecision::SleepUntil {
            wake_at,
            task_id,
            reason,
        };
    }

    if enabled_count == 0 {
        SchedulerDecision::Idle("尚未启用任何调度任务，请在任务队列中开启并配置队伍/关卡".into())
    } else {
        SchedulerDecision::Idle(
            "已启用的任务尚缺少队伍或目标关卡配置，请点对应任务的「配置」完善参数".into(),
        )
    }
}

/// Reflect current readiness reasons onto idle/waiting enabled tasks (excluding
/// `terminal_hud_check`, which preserves its latest HUD summary) so the UI
/// never leaves stale placeholder copy like "请先配置队伍与目标关卡后启用" when a
/// configured task is waiting on Storm Pods, AP recovery, or page preconditions.
pub(crate) fn sync_waiting_task_messages(state: &mut SchedulerState, now_ts: i64) {
    let updates: Vec<(usize, String)> = state
        .tasks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            t.enabled
                && t.kind != ScheduledTaskKind::TerminalHudCheck
                && matches!(t.status, TaskStatus::Idle | TaskStatus::Waiting)
        })
        .filter_map(|(idx, task)| match evaluate_task_readiness(task, state, now_ts) {
            TaskReadiness::WaitUntil { reason, .. } | TaskReadiness::Blocked(reason) => {
                Some((idx, reason))
            }
            _ => None,
        })
        .collect();
    for (idx, reason) in updates {
        state.tasks[idx].last_message = reason;
    }
}

pub(crate) fn apply_task_outcome(
    state: &mut SchedulerState,
    task_id: &str,
    outcome: TaskOutcome,
    now_ts: i64,
) {
    state.active_task_id = None;
    let task_limit = state.policy.max_consecutive_task_failures.max(1);
    let global_limit = state.policy.max_consecutive_global_failures.max(1);

    let Some(idx) = state.tasks.iter().position(|t| t.id == task_id) else {
        return;
    };
    state.tasks[idx].manual_run_requested = false;
    state.tasks[idx].last_run_at = Some(now_ts);
    let title = state.tasks[idx].title.clone();

    match outcome {
        TaskOutcome::Succeeded {
            message,
            next_run_at,
        } => {
            state.tasks[idx].consecutive_failures = 0;
            state.tasks[idx].total_runs += 1;
            state.tasks[idx].next_run_at = next_run_at;
            state.tasks[idx].status = if next_run_at.is_some() {
                TaskStatus::Waiting
            } else {
                TaskStatus::Completed
            };
            state.tasks[idx].last_message = message.clone();
            state.consecutive_global_failures = 0;
            state.message = format!("「{title}」完成：{message}");
            state.push_log(now_ts, "info", Some(task_id), format!("「{title}」{message}"));
        }
        TaskOutcome::Deferred { wake_at, reason } => {
            state.tasks[idx].next_run_at = Some(wake_at);
            state.tasks[idx].status = TaskStatus::Waiting;
            state.tasks[idx].last_message = reason.clone();
            state.message = format!("「{title}」挂起：{reason}");
            state.push_log(
                now_ts,
                "info",
                Some(task_id),
                format!("「{title}」{reason}"),
            );
        }
        TaskOutcome::InventoryFull { reason } => {
            // The unhandled modal remains on screen. Do not give another
            // scheduled action the device, and invalidate the pre-battle HUD.
            state.hud = None;
            state.tasks[idx].status = TaskStatus::Waiting;
            state.tasks[idx].next_run_at = Some(now_ts.saturating_add(3600));
            state.tasks[idx].last_message = reason.clone();
            state.set_phase(SchedulerPhase::Paused);
            state.next_wake_at = None;
            state.message =
                format!("「{title}」{reason}。排程未使用种火或 QP，清理后请返回终端再恢复");
            state.push_log(now_ts, "warn", Some(task_id), state.message.clone());
        }
        TaskOutcome::ReselectActivity { quest_id, reason } => {
            let task = &mut state.tasks[idx];
            task.status = TaskStatus::Idle;
            // Never retire a replacement selected while the lookup was pending.
            if task.kind == ScheduledTaskKind::StormPodClear
                && task.config.quest_id == Some(quest_id)
                && task.config.activity_storm_pods.is_some()
            {
                task.enabled = false;
                task.next_run_at = None;
                task.last_message = reason.clone();
                state.message = format!("「{title}」{reason}");
                state.push_log(now_ts, "warn", Some(task_id), state.message.clone());
            }
        }
        TaskOutcome::Failed { reason } => {
            if state.tasks[idx].kind == ScheduledTaskKind::TerminalHudCheck {
                // A manual story run starts with this patrol. One request buys
                // one attempt; repeating it at once would trip the breaker.
                let story = state.tasks.iter_mut().find(|t| {
                    t.kind == ScheduledTaskKind::StoryPush && t.manual_run_requested
                });
                if let Some(story) = story {
                    story.manual_run_requested = false;
                    story.last_message = format!("终端巡检失败，已取消本次立即执行：{reason}");
                }
            }
            if matches!(
                state.tasks[idx].kind,
                ScheduledTaskKind::StormPodClear | ScheduledTaskKind::NaturalApFarm
            ) {
                // Battles before the failure may have spent AP. The next task
                // must not plan its reserve from the old balance.
                state.hud = None;
            }
            state.tasks[idx].consecutive_failures += 1;
            state.consecutive_global_failures += 1;
            let count = state.tasks[idx].consecutive_failures;
            state.tasks[idx].last_message = reason.clone();
            if count >= task_limit {
                state.tasks[idx].status = TaskStatus::DisabledByBreaker;
                state.tasks[idx].enabled = false;
                state.push_log(
                    now_ts,
                    "error",
                    Some(task_id),
                    format!("「{title}」连续失败 {count} 次已触发任务级熔断禁用：{reason}"),
                );
            } else {
                // Back off 5 minutes before retrying a failed task.
                state.tasks[idx].status = TaskStatus::Waiting;
                state.tasks[idx].next_run_at = Some(now_ts + 300);
                state.push_log(
                    now_ts,
                    "warn",
                    Some(task_id),
                    format!("「{title}」失败（第 {count}/{task_limit} 次），5 分钟后重试：{reason}"),
                );
            }

            if state.consecutive_global_failures >= global_limit {
                state.set_phase(SchedulerPhase::CircuitBroken);
                state.next_wake_at = None;
                state.message = format!(
                    "连续失败达到 {global_limit} 次，触发全局熔断保护并挂起，请检查模拟器画面后恢复：{reason}"
                );
                state.push_log(now_ts, "error", None, state.message.clone());
            } else {
                state.message = format!("「{title}」失败：{reason}");
            }
        }
        TaskOutcome::ManualBattleStop => {
            // Battles before the stop may have spent AP or Storm Pods.
            state.hud = None;
            state.hold_until = Some(now_ts + 300);
            state.tasks[idx].status = TaskStatus::Waiting;
            state.tasks[idx].next_run_at = Some(now_ts + 300);
            state.tasks[idx].last_message = "已手动停止本次战斗，5 分钟后重新评估".into();
            state.message = format!("「{title}」已手动停止本次战斗，不计入失败，5 分钟后重新评估");
            state.push_log(now_ts, "info", Some(task_id), state.message.clone());
        }
        TaskOutcome::ManualChapterStop => {
            state.tasks[idx].status = TaskStatus::Idle;
            state.tasks[idx].next_run_at = None;
            state.set_phase(SchedulerPhase::Stopped);
            state.next_wake_at = None;
            state.message = "已手动停止推图和本次调度，章节进度已保留".into();
            state.tasks[idx].last_message = state.message.clone();
            state.push_log(now_ts, "info", Some(task_id), state.message.clone());
        }
        TaskOutcome::FatalSafetyPause { reason } => {
            state.tasks[idx].last_message = reason.clone();
            state.tasks[idx].status = TaskStatus::Idle;
            state.set_phase(SchedulerPhase::CircuitBroken);
            state.next_wake_at = None;
            state.message = format!("安全闸触发暂停（零误耗保护）：{reason}");
            state.push_log(now_ts, "error", Some(task_id), state.message.clone());
        }
    }
}

/// Never auto-resume after app crash/restart without explicit user approval.
pub(crate) fn mark_interrupted_on_load(state: &mut SchedulerState) -> bool {
    if !state.phase.active() {
        return false;
    }
    state.set_phase(SchedulerPhase::Paused);
    state.active_task_id = None;
    state.next_wake_at = None;
    for task in &mut state.tasks {
        if task.status == TaskStatus::Running {
            task.status = TaskStatus::Idle;
        }
        task.manual_run_requested = false;
    }
    state.message =
        "上次自动调度会话已中断；重新启动前会先核对终端体力与任务状态，不重放未确认操作".into();
    true
}

/// Pure helper computing safe run count for an AP/Storm-Pod cycle without overspending.
pub(crate) fn compute_safe_cycle_runs(
    ap_current: u32,
    ap_cost: u32,
    ap_reserve: u32,
    storm_pods: Option<u32>,
    max_runs_per_cycle: u32,
) -> u32 {
    let cost = ap_cost.max(1);
    let usable_ap = ap_current.saturating_sub(ap_reserve);
    let ap_runs = usable_ap / cost;
    let cap = max_runs_per_cycle.max(1);
    let pod_runs = storm_pods.unwrap_or(cap);
    ap_runs.min(pod_runs).min(cap)
}
