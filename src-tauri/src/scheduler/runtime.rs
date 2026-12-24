//! Async runtime loop, device adapters, and optional webhook alerts for FGO-Alas Scheduler.

// Private to P50. The independent batch runner has its own IPC and lifecycle.
#[path = "../commands/automation/cn_daily_friend_summon.rs"]
pub(super) mod cn_daily_friend_summon;

use cn_daily_friend_summon::DailyResult;
use crate::sync_util::MutexExt;
use super::engine::{
    apply_task_outcome, compute_safe_cycle_runs, hud_is_fresh, next_cn_daily_reset,
    next_cn_midnight_reset, pick_next_decision, projected_ap, recovers_activity, sync_waiting_task_messages,
    SchedulerDecision, TaskOutcome,
};
use super::model::{
    BattleRoute, ScheduledTaskEntry, ScheduledTaskKind, SchedulerPhase, SchedulerState, TaskStatus,
    TerminalHudSnapshot, HUD_FRESHNESS_SECS, SECONDS_PER_AP,
};
use super::{persist_and_emit, SchedulerStore};
use crate::commands::automation::{
    self, cn_activity, cn_bond_workflow, cn_chapter, cn_chapter_clear, cn_enhancement_entry,
    start_battle_with_completion, BattleCompletion, BattleStart, ChapterClearMode,
    ChapterClearStage, ChapterClearWorkflow, ChapterClearWorkflowStore,
};
use crate::commands::projects::{read_config_snapshot, read_projects, ConfigExportEntry};
use crate::commands::quest_guide::{
    activity_quest_for, resolve_cn_activity_quest_rollover, ActivityQuestRollover, QuestGuideCache,
};
use crate::device_operation::{DeviceOperationCoordinator, OperationCancellation};
use crate::models::{Action, AdvancedAction};
use crate::runner::{
    advanced_turn_actions, uses_advanced_strategy_flow, RunConfig, RunnerHandle, RunnerState,
};
use crate::server::Server;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::Manager;

impl SchedulerStore {
    /// Both scheduler stop paths set the original flag while holding this lock.
    /// Serialize only the final input submission with stop, never OCR or waits.
    pub(crate) fn input_if_active(
        &self,
        stop: &AtomicBool,
        lease: &OperationCancellation,
        submit: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let _guard = self.0.lock_or_recover();
        if stop.load(Ordering::Acquire) || lease.cancel_flag().load(Ordering::Acquire) {
            return Err("操作已停止".into());
        }
        submit()
    }
}

pub(crate) async fn read_live_terminal_hud(
    app: crate::ProfileApp,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<TerminalHudSnapshot, String> {
    crate::commands::adb::resolve_effective_adb_serial(&app).await;
    let (selected, revision) = super::selected_device(&app);
    let reader = app.clone();
    let (reading, serial) = cn_enhancement_entry::with_cn_menu_linked(
        app.clone(),
        cancel,
        move |cv, frame, device, op_cancel| {
            use crate::commands::settings::storm_pods::{observe, PodEvidence};
            op_cancel.check()?;
            let serial = device.serial().ok_or("无法核实终端设备")?;
            if selected.as_deref() != Some(serial) {
                return Err("设备已切换，请重新读取终端体力".into());
            }
            let hud = cv.read_cn_terminal_hud(frame).map_err(|e| e.to_string())?;
            if let Some(evidence) = PodEvidence::from_hud(&hud) {
                observe(&reader, serial, evidence);
            }
            Ok((hud, serial.to_owned()))
        },
    )
    .await?;
    if super::selected_device(&app) != (Some(serial.clone()), revision) {
        return Err("设备已切换，请重新读取终端体力".into());
    }
    Ok(TerminalHudSnapshot::from_reading(
        reading,
        chrono::Utc::now().timestamp(),
        serial,
        revision,
    ))
}

pub(super) fn friend_summon_outcome(result: Result<DailyResult, String>, now: i64) -> TaskOutcome {
    match result {
        Ok(DailyResult::Completed {
            claimed,
            already_claimed,
        }) => {
            let message = if claimed > 0 {
                format!("已领取 {claimed} 个友情池的免费 10 连，另有 {already_claimed} 个已领取")
            } else if already_claimed > 0 {
                format!("今日检查的 {already_claimed} 个友情池均已领取免费 10 连")
            } else {
                return TaskOutcome::Failed {
                    reason: "未核实任何友情点召唤池".into(),
                };
            };
            TaskOutcome::Succeeded {
                message: format!("{message}，已返回终端，下次检查时间为国服 00:05"),
                next_run_at: Some(next_cn_midnight_reset(now)),
            }
        }
        Ok(DailyResult::InventoryFull { return_error: None }) => TaskOutcome::Deferred {
            wake_at: now + 3600,
            reason: "仓库已满，已返回终端。请清理仓库，1 小时后重试每日免费友情点召唤".into(),
        },
        Ok(DailyResult::InventoryFull { return_error: Some(error) }) => TaskOutcome::FatalSafetyPause {
            reason: format!("仓库已满，未能确认返回终端（{error}）。已暂停全部调度，请清理仓库并手动返回终端后恢复"),
        },
        Err(reason) => TaskOutcome::Failed { reason },
    }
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
    if existing.allow_natural_ap
        || mode == ChapterClearMode::StoryPush
        || bound_workflow_id != Some(existing.id.as_str())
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
        ChapterClearMode::StoryPush => false,
    }
}

pub(super) fn bound_story_push(
    task: &ScheduledTaskEntry,
    view: &cn_chapter_clear::ScheduledView,
) -> bool {
    let wf = &view.workflow;
    task.kind == ScheduledTaskKind::StoryPush
        && wf.mode == ChapterClearMode::StoryPush
        && task.active_workflow_id.as_ref() == Some(&wf.id)
        && task.config.project_id.as_ref() == Some(&wf.project_id)
        && task.config.chapter_id == Some(wf.chapter_id)
        && task.config.start_from_quest_id == view.start_from_quest_id
        && task.config.story_universal_auto == view.story_universal_auto
        && task
            .config
            .pause_on_special_quests
            .or(super::model::TaskConfig::story_push().pause_on_special_quests)
            == Some(view.pause_on_special_quests)
        && wf.chapter_id != 0
        && crate::commands::quest_guide::validate_story_push_chapter(wf.chapter_id).is_ok()
}

async fn story_next_cost(app: &crate::ProfileApp, task: &ScheduledTaskEntry) -> Option<u32> {
    let chapter = task.config.chapter_id.filter(|id| *id != 0)?;
    crate::commands::quest_guide::validate_story_push_chapter(chapter).ok()?;
    if task.config.project_id.as_deref().is_none_or(str::is_empty) {
        return None;
    }
    if let Ok(Some(wf)) = cn_chapter_clear::scheduled_view(app, task.active_workflow_id.as_deref())
    {
        if bound_story_push(task, &wf) {
            return wf.workflow.next_story_ap();
        }
    }
    let global = app.global().clone();
    let plan = crate::commands::quest_guide::get_cn_main_story_plan(
        app.clone(),
        global.state::<QuestGuideCache>(),
        chapter,
    )
    .await
    .ok()?;
    plan.quests
        .iter()
        .find(|q| {
            task.config
                .start_from_quest_id
                .is_none_or(|id| q.quest.quest_id == id)
        })?
        .ap
}

fn set_task_active_workflow_id(
    app: &crate::ProfileApp,
    cancel: &Arc<AtomicBool>,
    task_id: &str,
    wf_id: Option<String>,
) {
    let store = app.state::<SchedulerStore>();
    let mut ctrl = store.0.lock_or_recover();
    if !Arc::ptr_eq(cancel, &ctrl.cancel) || cancel.load(Ordering::Acquire) {
        return;
    }
    if let Some(id) = wf_id.as_deref() {
        // A full device reset may have discarded the journal just after launch.
        if !matches!(cn_chapter_clear::scheduled_view(app, Some(id)), Ok(Some(_))) {
            return;
        }
    }
    if let Some(entry) = ctrl.state.tasks.iter_mut().find(|t| t.id == task_id) {
        if entry.active_workflow_id != wf_id {
            entry.active_workflow_id = wf_id;
            let _ = persist_and_emit(app, &ctrl.state);
        }
    }
}

pub(super) fn chapter_start_error(reason: String, now: i64) -> TaskOutcome {
    match reason.as_str() {
        cn_chapter_clear::CHAPTER_BUSY | cn_chapter_clear::DEVICE_CHANGED => {
            TaskOutcome::Deferred {
                wake_at: now + 10,
                reason,
            }
        }
        _ => TaskOutcome::Failed { reason },
    }
}

pub(super) fn map_chapter_clear_pause_outcome(
    workflow: &ChapterClearWorkflow,
    now_ts: i64,
) -> TaskOutcome {
    if let Some(reason) = workflow
        .bond_rotation
        .as_ref()
        .and_then(|b| b.blocked.as_ref())
    {
        return TaskOutcome::FatalSafetyPause {
            reason: reason.clone(),
        };
    }
    if workflow.awaiting_manual_confirmation {
        return TaskOutcome::FatalSafetyPause {
            reason: format!("章节任务等待人工确认。{}", workflow.message),
        };
    }
    if workflow.mode == ChapterClearMode::StoryPush {
        if let Some(wait) = workflow
            .waiting_ap
            .as_ref()
            .filter(|_| workflow.stage == ChapterClearStage::WaitingAp)
        {
            return TaskOutcome::Deferred {
                wake_at: wait
                    .wake_at
                    .unwrap_or(now_ts + i64::from(wait.needed_ap) * SECONDS_PER_AP),
                reason: wait.reason.clone(),
            };
        }
        return TaskOutcome::FatalSafetyPause {
            reason: format!("主线推进已暂停，需手动核对。{}", workflow.message),
        };
    }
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

// An old journal can contain both a pending special quest and a wake time.
// Resolve the human decision before requesting a P10 read or spending P25's budget.
fn story_safety_pause(
    app: &crate::ProfileApp,
    task: &ScheduledTaskEntry,
    now: i64,
) -> Option<TaskOutcome> {
    let id = task.active_workflow_id.as_deref()?;
    let wf = cn_chapter_clear::scheduled_view(app, Some(id))
        .ok()??
        .workflow;
    (wf.mode == ChapterClearMode::StoryPush
        && (wf.awaiting_manual_confirmation
            || matches!(
                wf.stage,
                ChapterClearStage::Paused | ChapterClearStage::Interrupted
            )))
    .then(|| map_chapter_clear_pause_outcome(&wf, now))
}

fn load_scheduled_battle_config(
    app: &crate::ProfileApp,
    project_id: &str,
    task: &ScheduledTaskEntry,
    runs: u32,
    allow_teapot: bool,
) -> Result<RunConfig, String> {
    let project = read_projects(app)?
        .into_iter()
        .find(|p| p.id == project_id)
        .ok_or("调度任务绑定的队伍已不存在，请重新配置")?;
    build_scheduled_battle_config(&project, task, runs, allow_teapot)
}

pub(super) fn build_scheduled_battle_config(
    project: &crate::Project,
    task: &ScheduledTaskEntry,
    runs: u32,
    allow_teapot: bool,
) -> Result<RunConfig, String> {
    if project.advanced_mode && task.kind != ScheduledTaskKind::StormPodClear {
        return Err("此调度任务仅支持普通队伍配置".into());
    }
    let mut config = RunConfig::from_project(project);
    config.scheduler_zero_spend = true;
    if project.advanced_mode {
        automation::validate_grand_lineup(&mut config)?;
    }
    config.max_mission_runs = Some(runs.max(1));
    config.repeat_mission = runs > 1;
    // Enforce global zero-waste invariants: NEVER auto-eat apples/SQ or consume unapproved props.
    config.ap_recovery_items.clear();
    config.use_teapot = allow_teapot && project.use_teapot;
    // Activity admission already accounts for its mandatory pods. Only chapter
    // farming needs the separate optional item switch on TeamConfirm / repeat.
    config.use_storm_pod = task.kind == ScheduledTaskKind::StormPodClear
        && task.battle_route() == BattleRoute::Chapter;
    config.storm_pod_restock = None;
    config.bond_rotation = None;
    config.auto_dreamfire = None;
    config.inventory_enhance = false;
    // The scheduler navigates once and hands the verified route token to battle startup.
    config.activity_quest = None;
    config.rank_up_quest = None;
    config.interlude = None;
    config.chapter_clear = false;
    config.story_clear = false;
    config.story_support_only = false;
    config.story_universal_auto =
        task.kind == ScheduledTaskKind::StoryPush && task.config.story_universal_auto;
    Ok(config)
}

pub(super) fn verified_activity_route(
    pending: Option<cn_bond_workflow::BondRoute>,
    quest_id: u32,
    ap_cost: u32,
    expected_pods: u32,
) -> Result<(String, u32, u32), String> {
    let route = pending
        .filter(|r| r.quest_id == quest_id && !r.awaiting_entry && r.ap == ap_cost)
        .ok_or("未核对到所选活动的助战入场记录，请检查关卡及费用")?;
    let activity = route
        .activity
        .filter(|a| matches!(a.kind.as_str(), "grand" | "raid") && a.storm_pods == expected_pods)
        .ok_or("活动入场记录与选关费用不符，请重新核对")?;
    // Bind only the verified (possibly discounted) quote, never the saved ceiling.
    Ok((route.token, route.ap, activity.storm_pods))
}

// AP recovery policy does not cover command spells scripted as battle actions.
// Read the same normalized turns and active advanced branch as the battle starter.
pub(crate) fn check_scheduled_commands(snapshot: &ConfigExportEntry) -> Result<(), String> {
    let is_spell = |action: &Action| matches!(action, Action::CommandSpell { .. });
    let uses_spell = snapshot
        .battle_scenes
        .iter()
        .flat_map(|scene| &scene.turns)
        .any(|turn| turn.preparation_actions.iter().any(is_spell))
        || snapshot.advanced_battle_scenes.iter().any(|scene| {
            if uses_advanced_strategy_flow(scene) {
                scene.control_actions.iter().any(is_spell)
                    || (0..scene.turns.len().max(1)).any(|i| {
                        advanced_turn_actions(scene, i)
                            .is_some_and(|actions| actions.iter().any(is_spell))
                    })
            } else {
                scene
                    .rules
                    .iter()
                    .flat_map(|rule| &rule.actions)
                    .any(|action| matches!(action, AdvancedAction::CommandSpell { .. }))
            }
        });
    if uses_spell {
        return Err("队伍指令包含令咒，请移除令咒指令或更换队伍后重新启动调度".into());
    }
    Ok(())
}

pub(super) struct BattleResult {
    pub completed: u32,
    pub ap_cost: u32,
    pub pods_per_run: u32,
}

/// Entry is a lazy future: it cannot observe or tap a resource dialog until
/// the lineup and the exact commands passed on to the runner have both passed.
pub(super) async fn prepare_scheduled_start<Route>(
    snapshot: ConfigExportEntry,
    task: &ScheduledTaskEntry,
    runs: u32,
    allow_teapot: bool,
    enter: impl std::future::Future<Output = Result<Route, TaskOutcome>>,
) -> Result<(BattleStart, Route), TaskOutcome> {
    let config = build_scheduled_battle_config(&snapshot.project, task, runs, allow_teapot)
        .map_err(battle_failure)?;
    check_scheduled_commands(&snapshot).map_err(battle_failure)?;
    let start = BattleStart::Scheduled {
        config,
        snapshot: Box::new(snapshot),
    };
    Ok((start, enter.await?))
}

pub(super) fn activity_lookup_failure(
    quest_id: u32,
    reason: String,
    rollover: Option<ActivityQuestRollover>,
) -> TaskOutcome {
    // Only the catalog's closed-window result or a confirmed successor can
    // retire the target. A missing catalog row or an OCR failure is not proof.
    let message = if let Some(rollover) = rollover {
        rollover.message
    } else if reason == "此活动关卡已结束，请刷新目录选择当前开放关卡" {
        reason
    } else if reason.starts_with("原「") && reason.contains("」限时时段已结束，当前开放版费用为 ")
    {
        // The catalog's desktop instructions refer to Run Settings. Keep
        // only the confirmed rollover and price for the scheduler dialog.
        reason.split('；').next().unwrap_or(&reason).to_owned()
    } else {
        return TaskOutcome::Failed { reason };
    };
    TaskOutcome::ReselectActivity {
        quest_id,
        reason: format!("{message}。已停用本任务，请在调度台重新选关并启用。"),
    }
}

pub(super) const BATTLE_STOPPED: &str = "已按要求停止当前战斗";

fn battle_failure(reason: String) -> TaskOutcome {
    if reason == BATTLE_STOPPED {
        TaskOutcome::ManualBattleStop
    } else if reason.starts_with(crate::runner::inventory_full::PAUSED) {
        TaskOutcome::InventoryFull { reason }
    } else if is_safety_fatal_error(&reason) {
        TaskOutcome::FatalSafetyPause { reason }
    } else {
        TaskOutcome::Failed { reason }
    }
}

#[derive(Clone, Copy)]
pub(super) enum BattlePlan {
    New(u32),
    RecoverEntry,
}

impl BattlePlan {
    pub(super) fn runs(self) -> u32 {
        match self {
            Self::New(runs) => runs,
            Self::RecoverEntry => 1,
        }
    }
}

async fn execute_battle_runs(
    app: &crate::ProfileApp,
    task: &ScheduledTaskEntry,
    project_id: &str,
    quest_id: u32,
    plan: BattlePlan,
    allow_teapot: bool,
    cancel: Arc<AtomicBool>,
) -> Result<BattleResult, TaskOutcome> {
    let snapshot = read_config_snapshot(app, project_id).map_err(battle_failure)?;
    let (start, (route_token, ap_cost, pods_per_run)) = prepare_scheduled_start(
        snapshot,
        task,
        plan.runs(),
        allow_teapot,
        enter_scheduled_quest(
            app,
            task,
            quest_id,
            cancel.clone(),
            matches!(plan, BattlePlan::RecoverEntry),
        ),
    )
    .await?;

    let completed = wait_for_scheduled_battle(app, start, route_token, cancel)
        .await
        .map_err(|reason| activity_stop(quest_id, reason))?;
    Ok(BattleResult {
        completed,
        ap_cost,
        pods_per_run,
    })
}

struct TaskSettlement {
    outcome: TaskOutcome,
    updated_hud: Option<TerminalHudSnapshot>,
    return_to_terminal: bool,
}

impl TaskSettlement {
    fn new(
        kind: ScheduledTaskKind,
        outcome: TaskOutcome,
        updated_hud: Option<TerminalHudSnapshot>,
    ) -> Self {
        // A failed task can leave the game on any page. The next one starts
        // from the terminal, so try the verified way back before it runs.
        // Chapter workflows resume from their own page and keep their rule.
        let return_to_terminal = match outcome {
            TaskOutcome::Succeeded { .. } => matches!(
                kind,
                ScheduledTaskKind::StormPodClear | ScheduledTaskKind::NaturalApFarm
            ),
            TaskOutcome::Failed { .. } => !matches!(
                kind,
                ScheduledTaskKind::StoryPush | ScheduledTaskKind::ZeroApChapterClear
            ),
            _ => false,
        };
        Self {
            outcome,
            updated_hud,
            return_to_terminal,
        }
    }

    /// A submitted entry owns the current page until its result is checked.
    fn keep_page_for_pending_entry(mut self, pending: &Result<Option<u32>, String>) -> Self {
        if matches!(self.outcome, TaskOutcome::Failed { .. }) && !matches!(pending, Ok(None)) {
            self.return_to_terminal = false;
        }
        self
    }

    fn chapter(workflow: &ChapterClearWorkflow, outcome: TaskOutcome) -> Self {
        let yields_to_scheduler = matches!(
            workflow.stage,
            ChapterClearStage::Completed | ChapterClearStage::WaitingAp
        ) || (workflow.stage == ChapterClearStage::Paused && workflow.paused_by_activity_end);
        Self {
            return_to_terminal: yields_to_scheduler
                && !workflow.completed_from_ledger()
                && !matches!(
                    outcome,
                    TaskOutcome::ManualChapterStop | TaskOutcome::FatalSafetyPause { .. }
                ),
            outcome,
            updated_hud: None,
        }
    }
}

struct TaskRun<'a> {
    store: &'a SchedulerStore,
    generation: u64,
    cancel: &'a AtomicBool,
    task: &'a ScheduledTaskEntry,
}

impl TaskRun<'_> {
    // Save under the scheduler lock. Start navigation after releasing it so
    // stop can run during any wait or OCR pass.
    async fn settle<F: std::future::Future<Output = Result<(), String>>>(
        self,
        result: TaskSettlement,
        selected: impl FnOnce() -> (Option<String>, u64),
        persist: impl Fn(&SchedulerState) -> Result<(), String>,
        navigate: impl FnOnce() -> F,
    ) -> bool {
        let stopped = |ctrl: &super::Control| {
            ctrl.generation != self.generation || self.cancel.load(Ordering::Acquire)
        };
        let task_id = &self.task.id;
        {
            let mut ctrl = self.store.0.lock_or_recover();
            if stopped(&ctrl) {
                return true;
            }
            let state = &mut ctrl.state;
            if self.task.kind == ScheduledTaskKind::StoryPush
                || matches!(&result.outcome, TaskOutcome::ReselectActivity { reason, .. } if reason == cn_activity::RAID_DEPLETED)
            {
                // Story phases or completed raid runs may have consumed AP.
                state.hud = None;
            }
            if let Some(hud) = result.updated_hud {
                state.hud = Some(hud);
            }
            let (serial, revision) = selected();
            state.select_device(serial, revision);
            apply_task_outcome(state, task_id, result.outcome, chrono::Utc::now().timestamp());
            if let Err(error) = persist(state) {
                eprintln!("[scheduler] 保存任务结算失败，跳过返回终端：{error}");
                return !state.phase.active();
            }
            if !state.phase.active() {
                return true;
            }
        }
        if result.return_to_terminal && !self.cancel.load(Ordering::Acquire) {
            if let Err(error) = navigate().await {
                // Never restore a pre-navigation snapshot over a stop or a new run.
                let mut ctrl = self.store.0.lock_or_recover();
                if stopped(&ctrl) || !ctrl.state.phase.active() {
                    return true;
                }
                ctrl.state.push_log(
                    chrono::Utc::now().timestamp(),
                    "warn",
                    Some(task_id),
                    format!("下一次巡检前请核对终端画面。{error}"),
                );
                if let Err(error) = persist(&ctrl.state) {
                    eprintln!("[scheduler] 保存返回终端警告失败：{error}");
                }
            }
        }
        self.cancel.load(Ordering::Acquire)
    }
}

async fn return_between_tasks(
    app: &crate::ProfileApp,
    cancel: &Arc<AtomicBool>,
    bound: (Option<String>, u64),
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) || bound.0.is_none() || super::selected_device(app) != bound {
        return Ok(());
    }
    let result = cn_chapter::return_to_terminal(app.clone(), cancel.clone(), bound.clone()).await;
    // Switching devices may also interrupt acquisition of the menu lease.
    if result.is_err() && super::selected_device(app) != bound {
        return Ok(());
    }
    result
}

#[cfg(test)]
mod settlement_tests;

pub(super) fn activity_stop(quest_id: u32, reason: String) -> TaskOutcome {
    if reason == cn_activity::RAID_DEPLETED {
        TaskOutcome::ReselectActivity { quest_id, reason }
    } else {
        battle_failure(reason)
    }
}

async fn enter_scheduled_quest(
    app: &crate::ProfileApp,
    task: &ScheduledTaskEntry,
    quest_id: u32,
    cancel: Arc<AtomicBool>,
    recover: bool,
) -> Result<(Option<String>, u32, u32), TaskOutcome> {
    let ap_cost = task.config.ap_cost.max(1);
    match task.battle_route() {
        BattleRoute::Activity { storm_pods } => {
            let cache = app.global().state::<QuestGuideCache>();
            let quest = match activity_quest_for(app, &cache, quest_id).await {
                Ok(quest) => quest
                    .with_entry_cost(task.config.ap_cost, storm_pods)
                    .map_err(battle_failure)?,
                Err(reason) => {
                    let rollover = resolve_cn_activity_quest_rollover(app.clone(), cache, quest_id)
                        .await
                        .ok()
                        .flatten();
                    return Err(activity_lookup_failure(quest_id, reason, rollover));
                }
            };
            let quote = cn_activity::enter_scheduled_activity(app.clone(), quest, cancel, recover)
                .await
                .map_err(|reason| {
                    if reason == cn_activity::RAID_DEPLETED {
                        crate::webhook::notify_async(
                            app,
                            "battle_completed",
                            "柱子战已安全停止",
                            reason.clone(),
                        );
                    }
                    activity_stop(quest_id, reason)
                })?;
            let (token, ap, pods) = verified_activity_route(
                cn_bond_workflow::get_pending_bond_route(app.clone()).map_err(battle_failure)?,
                quest_id,
                quote.ap,
                quote.storm_pods,
            )
            .map_err(battle_failure)?;
            Ok((Some(token), ap, pods))
        }
        BattleRoute::Chapter => {
            cn_chapter::return_to_cn_chapter_quest_controlled(
                app.clone(),
                quest_id,
                ap_cost,
                cancel,
            )
            .await
            .map_err(battle_failure)?;
            let token = cn_bond_workflow::get_pending_bond_route(app.clone())
                .map_err(battle_failure)?
                .filter(|r| r.quest_id == quest_id)
                .map(|r| r.token);
            Ok((token, ap_cost, task.pods_per_run()))
        }
    }
}

async fn wait_for_scheduled_battle(
    app: &crate::ProfileApp,
    start: BattleStart,
    route_token: Option<String>,
    cancel: Arc<AtomicBool>,
) -> Result<u32, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("已停止调度，未启动战斗".into());
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    let done: BattleCompletion = Box::new(move |_, run| {
        let _ = tx.send(run);
    });
    let _run_id = start_battle_with_completion(app, start, Some(done), route_token)?;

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

    let finished = rx.await;
    forwarder.abort();
    let finished = finished.map_err(|_| "调度战斗结果未返回，请核对游戏画面".to_string())?;

    let state = finished.state.lock_or_recover().clone();
    let progress = finished.progress.lock_or_recover();
    if progress.raid_depleted {
        return Err(cn_activity::RAID_DEPLETED.into());
    }
    let completed = progress.completed_runs;
    let was_cancelled = finished.cancel.load(Ordering::Relaxed);
    if was_cancelled {
        return Err(BATTLE_STOPPED.into());
    }
    if let RunnerState::Error { message } = &state {
        if message.starts_with(crate::runner::inventory_full::PAUSED) {
            return Err(format!("{message}。已完成 {completed} 场"));
        }
    }
    if state != RunnerState::Finished || completed == 0 {
        return Err(format!(
            "本轮战斗未完整结束（状态：{state:?}，完成 {completed} 场）"
        ));
    }
    Ok(completed)
}

pub(super) fn plan_pod_runs(
    task: &ScheduledTaskEntry,
    ap: u32,
    pods: Option<u32>,
    now: i64,
) -> Result<u32, TaskOutcome> {
    let pod_limit = match task.pods_per_run() {
        0 => None,
        cost => match pods {
            Some(held) if held >= cost => Some(held / cost),
            Some(held) => {
                return Err(TaskOutcome::Deferred {
                    wake_at: next_cn_daily_reset(now),
                    reason: format!("风暴罐余量 {held} 不足 {cost}，等待次日 04:00 刷新"),
                })
            }
            None => {
                return Err(TaskOutcome::Deferred {
                    wake_at: now + HUD_FRESHNESS_SECS + 1,
                    reason: "暂未读到风暴罐，等待下一次终端巡检".into(),
                })
            }
        },
    };
    let ap_cost = task.config.ap_cost.max(1);
    let runs = compute_safe_cycle_runs(ap, ap_cost, 0, pod_limit, task.config.max_runs_per_cycle);
    if runs == 0 {
        return Err(TaskOutcome::Deferred {
            wake_at: now + i64::from(ap_cost.saturating_sub(ap)) * SECONDS_PER_AP,
            reason: format!("自然体 {ap} 不足 {ap_cost} AP，按 5 分钟/点休眠等待回体"),
        });
    }
    Ok(runs)
}

pub(super) fn finish_pod_runs(
    task: &ScheduledTaskEntry,
    hud: &TerminalHudSnapshot,
    ap: u32,
    result: BattleResult,
    now: i64,
) -> (TaskOutcome, TerminalHudSnapshot) {
    let BattleResult {
        completed,
        ap_cost,
        pods_per_run,
    } = result;
    let est_ap = ap.saturating_sub(completed.saturating_mul(ap_cost));
    let est_pods = hud
        .storm_pods
        .map(|pods| pods.saturating_sub(completed.saturating_mul(pods_per_run)));
    let updated_hud = TerminalHudSnapshot {
        captured_at: now,
        ap_current: Some(est_ap),
        storm_pods: est_pods,
        estimated_ap_full_at: hud
            .ap_max
            .map(|cap| now + i64::from(cap.saturating_sub(est_ap)) * SECONDS_PER_AP),
        ..hud.clone()
    };
    let next_at = if pods_per_run > 0
        && est_pods.is_some_and(|pods| pods < task.config.min_storm_pods.max(pods_per_run))
    {
        next_cn_daily_reset(now)
    } else if est_ap < task.config.ap_cost {
        now + i64::from(task.config.ap_cost - est_ap) * SECONDS_PER_AP
    } else {
        now + 60
    };
    let remaining = if pods_per_run == 0 {
        "不消耗风暴罐".to_owned()
    } else {
        format!("预计余 {} 罐", est_pods.unwrap_or_default())
    };
    let outcome = TaskOutcome::Succeeded {
        message: format!("已完成 {completed} 场（{remaining} / 预计余 {est_ap} AP）"),
        next_run_at: Some(next_at),
    };
    (outcome, updated_hud)
}

async fn run_task_once(
    app: &crate::ProfileApp,
    task: &ScheduledTaskEntry,
    snapshot: &SchedulerState,
    recovering: bool,
    cancel: Arc<AtomicBool>,
) -> TaskSettlement {
    let finish = |outcome, hud| TaskSettlement::new(task.kind, outcome, hud);
    let now = chrono::Utc::now().timestamp();
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return finish(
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
                finish(
                    TaskOutcome::Succeeded {
                        message: hud.evidence.clone(),
                        next_run_at: Some(next_at),
                    },
                    Some(hud),
                )
            }
            Ok(hud) => finish(
                TaskOutcome::Failed {
                    reason: hud.evidence.clone(),
                },
                Some(hud),
            ),
            Err(err) => finish(TaskOutcome::Failed { reason: err }, None),
        },

        ScheduledTaskKind::StormPodClear => {
            let Some(project_id) = task.config.project_id.as_deref() else {
                return finish(TaskOutcome::Failed { reason: "未配置出击队伍".into() }, None);
            };
            let Some(quest_id) = task.config.quest_id else {
                return finish(
                    TaskOutcome::Failed {
                        reason: "未配置白纸化或活动目标关卡".into(),
                    },
                    None,
                );
            };
            if recovering {
                let outcome = match execute_battle_runs(
                    app, task, project_id, quest_id, BattlePlan::RecoverEntry,
                    snapshot.policy.allow_teapot, cancel,
                ).await {
                    Ok(_) => TaskOutcome::Succeeded {
                        message: "已核对入场回执并完成原场次，新增场次前重新巡检".into(),
                        next_run_at: None,
                    },
                    Err(outcome) => outcome,
                };
                return finish(outcome, None);
            }
            let Some(hud) = snapshot.hud.as_ref().filter(|h| hud_is_fresh(h, now)) else {
                return finish(
                    TaskOutcome::Deferred {
                        wake_at: now + 10,
                        reason: "等待先读取终端体力与风暴罐".into(),
                    },
                    None,
                );
            };
            let Some((ap_cur, _)) = projected_ap(hud, now) else {
                return finish(
                    TaskOutcome::Deferred {
                        wake_at: hud.captured_at + HUD_FRESHNESS_SECS + 1,
                        reason: "暂未读到自然体力，等待下一次终端巡检".into(),
                    },
                    None,
                );
            };
            let runs = match plan_pod_runs(task, ap_cur, hud.storm_pods, now) {
                Ok(runs) => runs,
                Err(outcome) => return finish(outcome, None),
            };
            match execute_battle_runs(
                app, task, project_id, quest_id, BattlePlan::New(runs), snapshot.policy.allow_teapot, cancel,
            ).await {
                Ok(result) => {
                    let (outcome, updated_hud) = finish_pod_runs(task, hud, ap_cur, result, now);
                    finish(outcome, Some(updated_hud))
                }
                Err(outcome) => finish(outcome, None),
            }
        }

        ScheduledTaskKind::NaturalApFarm => {
            let Some(project_id) = task.config.project_id.as_deref() else {
                return finish(TaskOutcome::Failed { reason: "未配置出击队伍".into() }, None);
            };
            let Some(quest_id) = task.config.quest_id else {
                return finish(TaskOutcome::Failed { reason: "未配置目标关卡".into() }, None);
            };
            let Some(hud) = snapshot.hud.as_ref().filter(|h| hud_is_fresh(h, now)) else {
                return finish(
                    TaskOutcome::Deferred {
                        wake_at: now + 10,
                        reason: "等待先读取终端体力".into(),
                    },
                    None,
                );
            };
            let Some((ap_cur, _)) = projected_ap(hud, now) else {
                return finish(TaskOutcome::Deferred {
                    wake_at: hud.captured_at + HUD_FRESHNESS_SECS + 1,
                    reason: "暂未读到自然体力，等待下一次终端巡检".into(),
                }, None);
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
                return finish(
                    TaskOutcome::Deferred {
                        wake_at,
                        reason: format!("自然体 {ap_cur} 不足 {needed} AP，按 5 分钟/点休眠等待回体"),
                    },
                    None,
                );
            }
            match execute_battle_runs(
                app, task, project_id, quest_id, BattlePlan::New(runs), snapshot.policy.allow_teapot, cancel,
            ).await {
                Ok(BattleResult { completed, .. }) => {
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
                    finish(
                        TaskOutcome::Succeeded {
                            message: format!("已完成 {completed} 场自然体清体（预计余 {est_ap} AP）"),
                            next_run_at: next_at,
                        },
                        Some(updated_hud),
                    )
                }
                Err(outcome) => finish(outcome, None),
            }
        }

        ScheduledTaskKind::StoryPush | ScheduledTaskKind::ZeroApChapterClear => {
            let push = task.kind == ScheduledTaskKind::StoryPush;
            let budget = if push {
                if let Some(pause) = story_safety_pause(app, task, now) {
                    return finish(pause, None);
                }
                let Some(id) = task.config.chapter_id.filter(|id| *id > 0) else {
                    return finish(
                        TaskOutcome::Failed {
                            reason: "未选择主线章节".into(),
                        },
                        None,
                    );
                };
                if let Err(reason) = crate::commands::quest_guide::validate_story_push_chapter(id) {
                    return finish(TaskOutcome::FatalSafetyPause { reason }, None);
                }
                let fresh = if task.config.ap_reserve > 0 || snapshot.story_hud(now).is_none() {
                    // Neither projected regeneration nor another task's estimate funds a reserve.
                    read_live_terminal_hud(app.clone(), Some(cancel.clone()))
                        .await
                        .ok()
                } else {
                    snapshot.story_hud(now).cloned()
                };
                let (serial, revision) = super::selected_device(app);
                let ap = fresh
                    .as_ref()
                    .filter(|hud| {
                        serial == snapshot.serial
                            && revision == snapshot.selection_revision
                            && hud.matches_device(serial.as_deref(), revision)
                            && hud_is_fresh(hud, chrono::Utc::now().timestamp())
                    })
                    .and_then(|hud| hud.ap_current);
                let Some(ap) = ap else {
                    return finish(
                        TaskOutcome::Deferred {
                            wake_at: now + 10,
                            reason: "主线等待同设备终端体力核对".into(),
                        },
                        None,
                    );
                };
                Some((ap, task.config.ap_reserve))
            } else {
                None
            };
            let Some(project_id) = task.config.project_id.as_deref() else {
                return finish(TaskOutcome::Failed { reason: "未配置清理队伍".into() }, None);
            };
            let config = match load_scheduled_battle_config(app, project_id, task, 1, false) {
                Ok(c) => c,
                Err(reason) => return finish(TaskOutcome::Failed { reason }, None),
            };
            let mode = if push { ChapterClearMode::StoryPush } else { match task.config.chapter_clear_mode.as_deref() {
                Some("free") => ChapterClearMode::Free,
                Some("freeQueue") => ChapterClearMode::FreeQueue,
                Some("storyList") => ChapterClearMode::StoryList,
                _ => ChapterClearMode::StoryChapter,
            }};
            let peer_kind = if push { ScheduledTaskKind::ZeroApChapterClear } else { ScheduledTaskKind::StoryPush };
            let dispatch = cn_chapter_clear::ChapterDispatch {
                cancel: cancel.clone(),
                serial: snapshot.serial.clone(),
                revision: snapshot.selection_revision,
                own_id: task.active_workflow_id.clone(),
                peer_id: snapshot
                    .tasks
                    .iter()
                    .find(|t| t.kind == peer_kind)
                    .and_then(|t| t.active_workflow_id.clone()),
            };
            let existing = match cn_chapter_clear::scheduled_view(app, dispatch.own_id.as_deref()) {
                Ok(view) => view
                    .filter(|view| !push || bound_story_push(task, view))
                    .map(|view| view.workflow),
                Err(reason) => return finish(TaskOutcome::Failed { reason }, None),
            };
            if let Some(prev) = existing.as_ref().filter(|wf| {
                task.active_workflow_id.as_ref() == Some(&wf.id)
                    && matches!(
                        wf.stage,
                        ChapterClearStage::Paused | ChapterClearStage::Interrupted
                    )
                    && wf
                        .bond_rotation
                        .as_ref()
                        .is_some_and(|b| b.blocked.is_some())
            }) {
                return finish(
                    map_chapter_clear_pause_outcome(prev, chrono::Utc::now().timestamp()),
                    None,
                );
            }
            if let Some(prev) = existing.as_ref().filter(|_| push) {
                if matches!(
                    prev.stage,
                    ChapterClearStage::Paused | ChapterClearStage::Interrupted
                ) || prev.awaiting_manual_confirmation
                {
                    return finish(map_chapter_clear_pause_outcome(prev, now), None);
                }
            }
            let started = if let Some(prev) = existing.filter(|wf| {
                if push {
                    return wf.stage == ChapterClearStage::WaitingAp
                        && wf.waiting_ap.is_some()
                        && !wf.awaiting_manual_confirmation;
                }
                !wf.allow_natural_ap && can_resume_existing_chapter_workflow(
                    wf,
                    task.active_workflow_id.as_deref(),
                    mode,
                    project_id,
                    task.config.chapter_id,
                    &task.config.chapter_ids,
                    task.config.ignore_ledger,
                )
            }) {
                cn_chapter_clear::resume_cn_chapter_clear_workflow_auto(app.clone(), prev.id,
                    budget.map(|(ap, reserve)| (ap, reserve, task.config.story_universal_auto, task.config.pause_on_special_quests)), &dispatch)
            } else {
                let global = app.global().clone();
                let cache = global.state::<QuestGuideCache>();
                match mode {
                    ChapterClearMode::StoryPush => {
                        cn_chapter_clear::start_story_push(
                            app.clone(),
                            cache,
                            config,
                            task.config.chapter_id.unwrap_or_default(),
                            task.config.start_from_quest_id,
                            Default::default(),
                            task.config.pause_on_special_quests,
                            budget,
                            Some(&dispatch),
                        )
                        .await
                    }
                    ChapterClearMode::Free => {
                        let Some(chapter_id) = task.config.chapter_id else {
                            return finish(TaskOutcome::Failed { reason: "未指定自由关首通章节".into() }, None);
                        };
                        cn_chapter_clear::begin_chapter_clear(
                            app.clone(),
                            cache,
                            config,
                            chapter_id,
                            None,
                            Some(&dispatch),
                        )
                        .await
                    }
                    ChapterClearMode::FreeQueue => {
                        if task.config.chapter_ids.is_empty() {
                            return finish(TaskOutcome::Failed { reason: "未指定多章首通队列".into() }, None);
                        }
                        cn_chapter_clear::begin_chapter_clear_queue(
                            app.clone(),
                            cache,
                            config,
                            task.config.chapter_ids.clone(),
                            Some(task.config.ignore_ledger),
                            None,
                            Some(&dispatch),
                        )
                        .await
                    }
                    ChapterClearMode::StoryChapter => {
                        let Some(chapter_id) = task.config.chapter_id else {
                            return finish(TaskOutcome::Failed { reason: "未指定主线物语章节".into() }, None);
                        };
                        cn_chapter_clear::begin_story_chapter(
                            app.clone(),
                            cache,
                            config,
                            chapter_id,
                            task.config.start_from_quest_id,
                            None,
                            Some(&dispatch),
                        )
                        .await
                    }
                    ChapterClearMode::StoryList => {
                        cn_chapter_clear::begin_story_list(
                            app.clone(),
                            config,
                            task.config.chapter_id,
                            task.config.chapter_label.clone(),
                            None,
                            Some(&dispatch),
                        )
                        .await
                    }
                }
            };
            let workflow = match started {
                Ok(wf) if wf.stage == ChapterClearStage::WaitingAp => {
                    let outcome = map_chapter_clear_pause_outcome(&wf, now);
                    return TaskSettlement::chapter(&wf, outcome);
                }
                Ok(wf) => wf,
                Err(reason) => {
                    // A manual lease may have started after the loop's idle check.
                    let occupied = app
                        .state::<DeviceOperationCoordinator>()
                        .require_idle()
                        .is_err()
                        || app.state::<ChapterClearWorkflowStore>().is_running();
                    let reason = if occupied {
                        cn_chapter_clear::CHAPTER_BUSY.into()
                    } else {
                        reason
                    };
                    return finish(chapter_start_error(reason, now), None);
                }
            };
            let wf_id = workflow.id.clone();
            set_task_active_workflow_id(app, &cancel, &task.id, Some(wf_id.clone()));

            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if cancel.load(Ordering::Acquire) {
                    return finish(
                        TaskOutcome::Deferred {
                            wake_at: now,
                            reason: "调度已停止".into(),
                        },
                        None,
                    );
                }
                let store = app.state::<ChapterClearWorkflowStore>();
                let still_running = store.is_running();
                let current = cn_chapter_clear::scheduled_view(app, Some(&wf_id))
                    .ok()
                    .flatten()
                    .map(|view| view.workflow);
                let Some(cur) = current.filter(|w| w.id == wf_id) else {
                    if cn_chapter_clear::get_cn_chapter_clear_workflow(app.clone())
                        .is_ok_and(|other| other.is_some_and(|wf| wf.id != wf_id))
                    {
                        return finish(chapter_start_error(
                            cn_chapter_clear::CHAPTER_BUSY.into(),
                            chrono::Utc::now().timestamp(),
                        ), None);
                    }
                    if !still_running {
                        set_task_active_workflow_id(app, &cancel, &task.id, None);
                        return finish(
                            TaskOutcome::Failed {
                                reason: "章节清理任务状态丢失".into(),
                            },
                            None,
                        );
                    }
                    continue;
                };
                if still_running {
                    continue;
                }
                if store.stopped_manually(&wf_id, &cancel) {
                    return finish(TaskOutcome::ManualChapterStop, None);
                }
                if cur.awaiting_manual_confirmation {
                    return finish(map_chapter_clear_pause_outcome(&cur, now), None);
                }
                match cur.stage {
                    ChapterClearStage::Completed => {
                        set_task_active_workflow_id(app, &cancel, &task.id, None);
                        let outcome = TaskOutcome::Succeeded {
                            message: cur.message.clone(),
                            next_run_at: Some(next_cn_daily_reset(chrono::Utc::now().timestamp())),
                        };
                        return TaskSettlement::chapter(&cur, outcome);
                    }
                    ChapterClearStage::WaitingAp
                    | ChapterClearStage::Paused
                    | ChapterClearStage::Interrupted => {
                        let outcome = map_chapter_clear_pause_outcome(&cur, chrono::Utc::now().timestamp());
                        return TaskSettlement::chapter(&cur, outcome);
                    }
                    ChapterClearStage::Stopped => {
                        set_task_active_workflow_id(app, &cancel, &task.id, None);
                        if !push && dispatch.peer_id.is_some() {
                            // Keep the original five-minute retry delay without tripping
                            // the global breaker while the waiting P25 regains its slot.
                            return finish(TaskOutcome::Deferred {
                                wake_at: chrono::Utc::now().timestamp() + 300,
                                reason: cur.message,
                            }, None);
                        }
                        return finish(TaskOutcome::Failed { reason: cur.message }, None);
                    }
                    _ => {}
                }
            }
        }

        ScheduledTaskKind::DailyFriendSummon => {
            let result = cn_daily_friend_summon::run_daily_free_friend_summon(app, cancel).await;
            finish(friend_summon_outcome(result, chrono::Utc::now().timestamp()), None)
        }
    }
}

pub(super) fn exit_alert(state: &SchedulerState, cancelled: bool) -> Option<(String, String)> {
    if cancelled
        || !matches!(
            state.phase,
            SchedulerPhase::CircuitBroken | SchedulerPhase::Paused
        )
    {
        return None;
    }
    let url = state.policy.webhook_url.clone()?;
    let reason = if state
        .message
        .contains(crate::runner::inventory_full::PAUSED)
    {
        "仓库已满，未自动强化，请清理后返回终端再恢复排程".to_string()
    } else {
        crate::webhook::error_summary(&state.message).to_string()
    };
    Some((url, format!("自动调度已暂停，{reason}")))
}

pub(super) fn launch_loop(app: crate::ProfileApp, generation: u64, cancel: Arc<AtomicBool>) {
    tauri::async_runtime::spawn(async move {
        loop {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let now = chrono::Utc::now().timestamp();
            let mut snapshot = {
                let store = app.state::<SchedulerStore>();
                let mut state = store.0.lock_or_recover();
                super::sync_device(&app, &mut state.state);
                if state.generation != generation {
                    break;
                }
                state.state.clone()
            };

            if let Some(task) = snapshot.tasks.iter_mut().find(|t| {
                t.kind == ScheduledTaskKind::StoryPush && (t.enabled || t.manual_run_requested)
            }) {
                if let Some(pause) = story_safety_pause(&app, task, now) {
                    let store = app.state::<SchedulerStore>();
                    let mut ctrl = store.0.lock_or_recover();
                    if ctrl.generation != generation {
                        break;
                    }
                    if !ctrl.state.tasks.iter().any(|live| {
                        live.id == task.id && live.active_workflow_id == task.active_workflow_id
                            && (live.enabled || live.manual_run_requested)
                    }) {
                        continue;
                    }
                    apply_task_outcome(&mut ctrl.state, &task.id, pause, now);
                    let _ = persist_and_emit(&app, &ctrl.state);
                    break;
                }
                task.story_next_ap = story_next_cost(&app, task).await;
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let store = app.state::<SchedulerStore>();
                let mut ctrl = store.0.lock_or_recover();
                if ctrl.generation != generation {
                    break;
                }
                if let Some(live) = ctrl.state.tasks.iter_mut().find(|live| live.id == task.id) {
                    if live.config != task.config
                        || live.active_workflow_id != task.active_workflow_id
                    {
                        continue;
                    }
                    live.story_next_ap = task.story_next_ap;
                }
            }
            let pending = cn_activity::pending_scheduled_quest(&app).ok().flatten();
            match pick_next_decision(&snapshot, now, pending) {
                SchedulerDecision::CircuitBroken(_) => break,
                SchedulerDecision::Idle(reason) => {
                    let store = app.state::<SchedulerStore>();
                    let mut ctrl = store.0.lock_or_recover();
                    if ctrl.generation != generation {
                        break;
                    }
                    sync_waiting_task_messages(&mut ctrl.state, now);
                    ctrl.state.set_phase(SchedulerPhase::Paused);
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
                    let sleep_wake_nonce = {
                        let store = app.state::<SchedulerStore>();
                        let mut ctrl = store.0.lock_or_recover();
                        if ctrl.generation != generation {
                            break;
                        }
                        sync_waiting_task_messages(&mut ctrl.state, now);
                        ctrl.state.set_phase(SchedulerPhase::Sleeping);
                        ctrl.state.active_task_id = None;
                        ctrl.state.next_wake_at = Some(wake_at);
                        ctrl.state.message = reason;
                        if let Some(t) = ctrl.state.tasks.iter_mut().find(|t| t.id == task_id) {
                            t.status = TaskStatus::Waiting;
                        }
                        let _ = persist_and_emit(&app, &ctrl.state);
                        ctrl.wake_nonce
                    };
                    while !cancel.load(Ordering::Relaxed) {
                        let current_now = chrono::Utc::now().timestamp();
                        if current_now >= wake_at {
                            break;
                        }
                        // Wake immediately if user requested a manual task jump, saved config, or refreshed HUD.
                        let wake_early = {
                            let store = app.state::<SchedulerStore>();
                            let ctrl = store.0.lock_or_recover();
                            ctrl.generation != generation
                                || ctrl.wake_nonce != sleep_wake_nonce
                                || ctrl.state.tasks.iter().any(|t| t.manual_run_requested)
                        };
                        if wake_early {
                            break;
                        }
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
                SchedulerDecision::RunNow { task_id, manual } => {
                    // A manual chapter can be between leases while handing off a battle.
                    // Yield before marking P10 running or consuming a manual request.
                    let defer_hud = snapshot.tasks.iter().any(|task| {
                        task.id == task_id && task.kind == ScheduledTaskKind::TerminalHudCheck
                    }) && app
                        .state::<ChapterClearWorkflowStore>()
                        .should_defer_terminal_check(&cancel);
                    let ready = if defer_hud {
                        Err("章节清理正在运行".to_string())
                    } else {
                        app.state::<DeviceOperationCoordinator>().require_idle()
                    };
                    if let Err(busy_msg) = ready {
                        {
                            let store = app.state::<SchedulerStore>();
                            let mut ctrl = store.0.lock_or_recover();
                            if ctrl.generation != generation {
                                break;
                            }
                            ctrl.state.set_phase(SchedulerPhase::Sleeping);
                            ctrl.state.message = format!("等待当前设备操作完成：{busy_msg}");
                            let _ = persist_and_emit(&app, &ctrl.state);
                        }
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        continue;
                    }

                    let (task_entry, run_snapshot, recovering) = {
                        let store = app.state::<SchedulerStore>();
                        let mut ctrl = store.0.lock_or_recover();
                        if ctrl.generation != generation {
                            break;
                        }
                        super::sync_device(&app, &mut ctrl.state);
                        if (snapshot.serial.as_ref(), snapshot.selection_revision)
                            != (ctrl.state.serial.as_ref(), ctrl.state.selection_revision)
                        {
                            continue;
                        }
                        let Some(task) = ctrl.state.tasks.iter_mut().find(|t| t.id == task_id)
                        else {
                            continue;
                        };
                        let recovering = recovers_activity(task, pending);
                        if snapshot.tasks.iter().find(|t| t.id == task_id).is_some_and(|prior| {
                            prior.config != task.config || prior.enabled != task.enabled
                        }) {
                            continue;
                        }
                        task.status = TaskStatus::Running;
                        let title = task.title.clone();
                        let cloned = task.clone();
                        ctrl.state.set_phase(SchedulerPhase::Running);
                        ctrl.state.active_task_id = Some(task_id.clone());
                        ctrl.state.next_wake_at = None;
                        if recovering {
                            // Neither stale nor pre-submission balances can fund another run.
                            ctrl.state.hud = None;
                        }
                        ctrl.state.message = if manual {
                            format!("手动优先执行「{title}」")
                        } else {
                            format!("正在执行「{title}」")
                        };
                        let _ = persist_and_emit(&app, &ctrl.state);
                        (cloned, ctrl.state.clone(), recovering)
                    };

                    let settlement =
                        run_task_once(&app, &task_entry, &run_snapshot, recovering, cancel.clone())
                            .await
                            .keep_page_for_pending_entry(&cn_activity::pending_scheduled_quest(&app));
                    let bound = (run_snapshot.serial, run_snapshot.selection_revision);
                    let store = app.state::<SchedulerStore>();
                    let run = TaskRun {
                        store: &store,
                        generation,
                        cancel: &cancel,
                        task: &task_entry,
                    };
                    let should_exit = run
                        .settle(
                            settlement,
                            || super::selected_device(&app),
                            |state| persist_and_emit(&app, state),
                            || return_between_tasks(&app, &cancel, bound),
                        )
                        .await;
                    if should_exit {
                        break;
                    }
                }
            }
        }

        // One exit point also covers a safety pause found before task dispatch.
        let alert = {
            let store = app.state::<SchedulerStore>();
            let mut ctrl = store.0.lock_or_recover();
            if ctrl.generation != generation {
                return;
            }
            ctrl.working = false;
            exit_alert(&ctrl.state, cancel.load(Ordering::Acquire))
        };
        if let Some((url, message)) = alert {
            if let Err(error) =
                crate::webhook::send_webhook(&url, "scheduler_paused", "FGO 自动调度提醒", &message)
                    .await
            {
                eprintln!("[webhook] 自动调度：{error}");
            }
        }
    });
}
