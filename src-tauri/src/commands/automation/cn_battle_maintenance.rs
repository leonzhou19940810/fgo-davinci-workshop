//! Per-task CN replenishment and formation expectations. Purchase intent is
//! persisted before the game's confirmation tap; an uncertain tap is verified,
//! never replayed. Only explicitly enabled tasks enter this coordinator.
use super::cn_bond_rotation as rotation;
use super::cn_bond_workflow::{self, BondPhase, BondRoute, BondWorkflow};
use super::cn_storm_pod_shop::{PurchaseQuote, ShopQuote, SubmitFailure};
use super::*;
use crate::models::Project;
use crate::storage::{open_lock_file, read_json_or_default, write_json_atomic};
use crate::sync_util::MutexExt;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod purchase;
mod runtime;
#[cfg(test)]
mod tests;

pub(crate) use runtime::complete_run;
use runtime::{
    claim_activity, current_run, resumable_phase, resume_paused_or_return, resume_task,
    retry_available, retry_on_current_party, MaintenanceActivityGuard,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MaintenancePhase {
    Running,
    RestockPending,
    Submitted,
    Returning,
    Paused,
    Finished,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BattleMaintenanceSummary {
    pub id: String,
    pub phase: MaintenancePhase,
    pub message: String,
    pub completed_runs: u32,
    pub remaining_runs: Option<u32>,
    pub purchased: u32,
    pub mana_prisms_spent: u64,
    pub purchase_limit: u32,
    pub mana_prism_limit: u64,
    pub rotations: u32,
    #[serde(default)]
    pub rotation_advice: BTreeMap<String, String>,
    #[serde(default)]
    pub dreamfires_used: u32,
    #[serde(default)]
    pub dreamfire_limit: u32,
    pub needs_verification: bool,
    #[serde(default)]
    pub can_retry: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MaintenanceTask {
    summary: BattleMaintenanceSummary,
    serial: String,
    run_id: String,
    segment_base: u32,
    config: RunConfig,
    project: Project,
    route: Option<BondRoute>,
    per_run_pods: u32,
    #[serde(default)]
    restock_requested: bool,
    purchase: Option<PurchaseQuote>,
    #[serde(default)]
    rotation_record: Option<serde_json::Value>,
    // Original servant by slot, until a verified formation replaces them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pending_successors: BTreeMap<String, u32>,
    #[serde(default)]
    dreamfire_usage_by_servant: BTreeMap<u32, u32>,
    #[serde(default)]
    pending_auto_dreamfire_workflow_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_bond_workflow_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resumed_run_id: Option<String>,
}

const JOURNAL: &str = "battle-maintenance.json";

fn path(app: &crate::ProfileApp) -> PathBuf {
    crate::paths::profile_data_dir(app)
        .join("workflows")
        .join(JOURNAL)
}
fn read(app: &crate::ProfileApp) -> Result<Option<MaintenanceTask>, String> {
    read_json_or_default(&path(app), "刷本补给与轮换")
}
fn save(app: &crate::ProfileApp, state: &MaintenanceTask) -> Result<(), String> {
    write_json_atomic(&path(app), &Some(state), "刷本补给与轮换")
}
fn locked<T>(
    app: &crate::ProfileApp,
    f: impl FnOnce(&mut MaintenanceTask) -> Result<T, String>,
) -> Result<T, String> {
    locked_at(&path(app), f)
}
fn locked_at<T>(
    file: &Path,
    f: impl FnOnce(&mut MaintenanceTask) -> Result<T, String>,
) -> Result<T, String> {
    let lock = open_lock_file(&file.with_extension("lock")).map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|_| "刷本补给正在执行，请稍后重试".to_string())?;
    let mut state = read_json_or_default::<Option<MaintenanceTask>>(file, "刷本补给与轮换")?
        .ok_or("没有待续接的刷本任务")?;
    f(&mut state)
}
fn selected_serial(app: &crate::ProfileApp) -> Result<String, String> {
    app.state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone()
        .ok_or("未选择 ADB 设备".into())
}
pub(crate) fn enabled(config: &RunConfig) -> bool {
    config.storm_pod_restock.as_ref().is_some_and(|s| s.enabled)
        || config.bond_rotation.as_ref().is_some_and(|s| s.enabled)
        || config.auto_dreamfire.as_ref().is_some_and(|s| s.enabled)
}

/// Apply an existing task's in-memory formation overlay after a replenishment
/// detour. Original saved parties and battle command documents are untouched.
pub(crate) fn prepare_run(
    app: &crate::ProfileApp,
    config: &mut RunConfig,
    project: &mut Project,
    route: Option<BondRoute>,
) -> Result<(), String> {
    if config.chapter_clear
        || config.story_clear
        || config.rank_up_quest.is_some()
        || config.interlude.is_some()
    {
        config.auto_dreamfire = None;
    }
    if let Some(policy) = config.auto_dreamfire.as_mut().filter(|p| p.enabled) {
        policy.validate_limits()?;
        if config.maintenance_id.is_none() {
            // Bind only the originally selected owned members. A later
            // rotation must never make a stale checkbox eligible.
            policy.whitelist_servant_ids.retain(|id| {
                *id > 1
                    && project
                        .slots
                        .iter()
                        .any(|slot| slot.kind == "servant" && slot.servant_id == Some(*id))
            });
        }
    }
    let policy = config.auto_dreamfire.as_ref().filter(|s| s.enabled);
    if !enabled(config) {
        config.maintenance_id = None;
        return Ok(());
    }
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("自动补购、羁绊轮换和自动梦火使用国服页面".into());
    }
    let serial = selected_serial(app)?;
    let awaiting_entry = preview_entry(config, route.as_ref())?;
    if let Some(id) = config.maintenance_id.clone() {
        return locked(app, |state| {
            if state.summary.id != id
                || state.serial != serial
                || state.config.project_id != config.project_id
            {
                return Err("续刷任务、队伍或设备已变化".into());
            }
            if state.pending_auto_dreamfire_workflow_id.is_some() {
                return Err("请先在梦火卡片核对上次结果".into());
            }
            check_continuation(app, state)?;
            if state.summary.needs_verification && state.rotation_record.is_none() {
                return Err("上次购买或换人结果仍待核对".into());
            }
            *project = state.project.clone();
            config.auto_dreamfire = state.config.auto_dreamfire.clone();
            apply_formation(config, project);
            state.restock_requested = awaiting_entry;
            state.segment_base = state.summary.completed_runs;
            state.config = config.clone();
            if route.is_some() {
                state.route = route;
            }
            save(app, state)
        });
    }
    let file = path(app);
    let lock = open_lock_file(&file.with_extension("lock")).map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|_| "刷本补给正在执行".to_string())?;
    if read(app)?.is_some_and(|s| {
        s.summary.needs_verification
            || s.pending_auto_dreamfire_workflow_id.is_some()
            || matches!(
                s.summary.phase,
                MaintenancePhase::RestockPending
                    | MaintenancePhase::Submitted
                    | MaintenancePhase::Returning
                    | MaintenancePhase::Paused
            )
    }) {
        return Err("上次刷本补给尚待处理，请先核对或取消原任务".into());
    }
    let id = uuid::Uuid::new_v4().to_string();
    config.maintenance_id = Some(id.clone());
    let budget = config.storm_pod_restock.as_ref().filter(|s| s.enabled);
    let state = MaintenanceTask {
        summary: BattleMaintenanceSummary {
            id,
            phase: if awaiting_entry {
                MaintenancePhase::RestockPending
            } else {
                MaintenancePhase::Running
            },
            message: if awaiting_entry {
                "准备核对入场库存并进入已绑定关卡"
            } else {
                "已启用本次任务的补给与轮换设置"
            }
            .into(),
            completed_runs: 0,
            remaining_runs: remaining_missions(config, 0),
            purchased: 0,
            mana_prisms_spent: 0,
            purchase_limit: budget.map_or(0, |s| s.max_purchases),
            mana_prism_limit: budget.map_or(0, |s| u64::from(s.max_mana_prisms)),
            rotations: 0,
            rotation_advice: Default::default(),
            dreamfires_used: 0,
            dreamfire_limit: policy.map_or(0, |s| s.max_per_task),
            needs_verification: false,
            can_retry: false,
        },
        serial,
        run_id: String::new(),
        segment_base: 0,
        config: config.clone(),
        project: project.clone(),
        per_run_pods: required_pods(config, route.as_ref()),
        restock_requested: awaiting_entry,
        route,
        purchase: None,
        rotation_record: None,
        pending_successors: BTreeMap::new(),
        dreamfire_usage_by_servant: BTreeMap::new(),
        pending_auto_dreamfire_workflow_id: None,
        active_bond_workflow_id: None,
        resumed_run_id: None,
    };
    save(app, &state)
}

/// A checked preview may be entered only through the user's enabled replenishment task.
pub(crate) fn preview_entry(config: &RunConfig, route: Option<&BondRoute>) -> Result<bool, String> {
    if !route.is_some_and(|r| r.awaiting_entry) {
        return Ok(false);
    }
    if !config.storm_pod_restock.as_ref().is_some_and(|s| s.enabled) {
        return Err("此关卡仍为入场预览，请先进入助战页，或启用风暴罐自动补购后开始".into());
    }
    Ok(true)
}
fn discard_unentered_activity(task: &mut MaintenanceTask, pending_ingress: bool) -> bool {
    if pending_ingress
        || task.route.is_some()
        || task.purchase.is_some()
        || task.summary.needs_verification
        || task.summary.completed_runs != 0
        || task.summary.purchased != 0
        || task.summary.mana_prisms_spent != 0
        || task.summary.rotations != 0
        || task.summary.dreamfires_used != 0
        || task.pending_auto_dreamfire_workflow_id.is_some()
        || task.config.activity_quest.is_none()
    {
        return false;
    }
    task.summary.phase = MaintenancePhase::Cancelled;
    task.summary.message = "选关尚未入场，未消耗资源；可修改目标后重新开始".into();
    true
}

/// An unsuccessful, resource-free initial navigation must not strand an empty
/// maintenance journal. Unknown ingress receipts remain untouched for recovery.
pub(crate) fn discard_unentered_activity_start(app: &crate::ProfileApp, config: &RunConfig) {
    let Some(id) = config
        .maintenance_id
        .as_deref()
        .filter(|_| config.activity_quest.is_some())
    else {
        return;
    };
    let pending = super::cn_activity::has_pending_ingress(app).unwrap_or(true)
        || match super::cn_bond_workflow::get_pending_bond_route(app.clone()) {
            Ok(Some(route)) => !route.awaiting_entry,
            Ok(None) => false,
            Err(_) => true,
        };
    let _ = locked(app, |s| {
        if s.summary.id == id && discard_unentered_activity(s, pending) {
            save(app, s)?;
        }
        Ok(())
    });
}

/// The selected-quest startup resolves live costs while holding its Battle
/// lease. Attach that exact route to the already-created task, preserving the
/// cumulative purchase/AP counters; first-entry shortage uses the normal handoff.
pub(crate) fn bind_initial_route(
    app: &crate::ProfileApp,
    config: &RunConfig,
    route: BondRoute,
) -> Result<(), String> {
    let Some(id) = config.maintenance_id.as_deref() else {
        return Ok(());
    };
    locked(app, |s| {
        if s.summary.id != id {
            return Err("补给任务已变化".into());
        }
        s.restock_requested = route.awaiting_entry;
        s.summary.phase = if route.awaiting_entry {
            MaintenancePhase::RestockPending
        } else {
            MaintenancePhase::Running
        };
        s.summary.message = if route.awaiting_entry {
            "已核对目标关卡，准备补充入场所需风暴罐"
        } else {
            "已到达目标关卡助战，继续战斗"
        }
        .into();
        s.per_run_pods = required_pods(config, Some(&route));
        s.route = Some(route);
        s.config = config.clone();
        save(app, s)
    })
}

pub(crate) fn stored_route(app: &crate::ProfileApp, id: &str) -> Result<Option<BondRoute>, String> {
    let task = read(app)?
        .filter(|s| s.summary.id == id)
        .ok_or("续刷任务已变化")?;
    if task.serial != selected_serial(app)? {
        return Err("设备与原刷本任务不一致".into());
    }
    Ok(task.route)
}

// Recheck at both ends of startup: route entry and team resolution may have
// taken place since the last check in the dreamfire adapter.
fn check_continuation(app: &crate::ProfileApp, state: &MaintenanceTask) -> Result<(), String> {
    let run = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();
    if state.summary.phase == MaintenancePhase::Cancelled
        || (run.maintenance_active.load(Ordering::Acquire)
            && run.team_verification.lock_or_recover().run_id() == state.run_id
            && (run.cancel.load(Ordering::Acquire)
                || run.stop_after_current.load(Ordering::Acquire)))
    {
        return Err("任务已停止，未自动续刷".into());
    }
    Ok(())
}

pub(crate) fn bind_run(
    app: &crate::ProfileApp,
    config: &RunConfig,
    run_id: &str,
) -> Result<(), String> {
    let Some(id) = config.maintenance_id.as_deref() else {
        return Ok(());
    };
    locked(app, |s| {
        if s.summary.id != id {
            return Err("补给任务已变化".into());
        }
        check_continuation(app, s)?;
        if !s.run_id.is_empty() {
            s.summary.phase = if s.restock_requested {
                MaintenancePhase::RestockPending
            } else {
                MaintenancePhase::Running
            };
            s.summary.message = "继续原任务".into();
        }
        s.run_id = run_id.into();
        save(app, s)
    })
}
pub(crate) fn runtime_project(app: &crate::ProfileApp, id: &str) -> Result<Project, String> {
    read(app)?
        .filter(|s| s.summary.id == id)
        .map(|s| s.project)
        .ok_or("补给任务已变化".into())
}
pub(crate) fn rotation_record(
    app: &crate::ProfileApp,
    id: &str,
) -> Result<Option<serde_json::Value>, String> {
    Ok(read(app)?
        .filter(|s| s.summary.id == id)
        .ok_or("轮换任务已变化")?
        .rotation_record)
}
pub(crate) fn persist_rotation(
    app: &crate::ProfileApp,
    id: &str,
    record: serde_json::Value,
) -> Result<(), String> {
    locked(app, |s| {
        if s.summary.id != id {
            return Err("轮换任务已变化".into());
        }
        if let Some(plan) = record.get("plan") {
            if let Some(slot) = plan["slotId"].as_str() {
                if let Some(advice) = plan["equipmentAdvice"].as_str() {
                    s.summary.rotation_advice.insert(slot.into(), advice.into());
                } else {
                    s.summary.rotation_advice.remove(slot);
                }
            }
        }
        s.rotation_record = Some(record);
        s.summary.needs_verification = true;
        save(app, s)
    })
}
pub(crate) fn commit_rotation(
    app: &crate::ProfileApp,
    id: &str,
    project: Project,
    rotations: u32,
) -> Result<(), String> {
    locked(app, |s| {
        if s.summary.id != id {
            return Err("轮换任务已变化".into());
        }
        s.accept_formation(project);
        s.summary.rotations = s.summary.rotations.saturating_add(rotations);
        s.rotation_record = None;
        s.summary.needs_verification = false;
        save(app, s)
    })
}

pub(crate) fn apply_formation(config: &mut RunConfig, project: &Project) {
    let generated = RunConfig::from_project(project);
    config.servant_selections = generated.servant_selections;
    config.grand_servants = generated.grand_servants;
}

pub(crate) fn required_pods(config: &RunConfig, route: Option<&BondRoute>) -> u32 {
    route
        .and_then(|r| r.activity.as_ref())
        .map_or(u32::from(config.use_storm_pod), |r| {
            r.storm_pods.max(u32::from(config.use_storm_pod))
        })
}

pub(crate) fn checkpoint_pods(config: &RunConfig, route: Option<&BondRoute>, repeat: bool) -> u32 {
    if repeat {
        required_pods(config, route)
    } else {
        u32::from(config.use_storm_pod)
    }
}

pub(crate) fn remaining_missions(config: &RunConfig, completed: u32) -> Option<u32> {
    config
        .max_mission_runs
        .or_else(|| (!config.repeat_mission).then_some(1))
        .map(|n| n.saturating_sub(completed))
}

fn subtract_recovery(config: &mut RunConfig, usage: &crate::runner::BattleRunApRecoveryUsage) {
    let limits = &mut config.ap_recovery_limits;
    limits.rainbow = limits.rainbow.map(|n| n.saturating_sub(usage.rainbow));
    limits.gold = limits.gold.map(|n| n.saturating_sub(usage.gold));
    limits.silver = limits.silver.map(|n| n.saturating_sub(usage.silver));
    limits.bronze = limits.bronze.map(|n| n.saturating_sub(usage.bronze));
    limits.copper = limits.copper.map(|n| n.saturating_sub(usage.copper));
}

impl MaintenanceTask {
    fn record_progress(
        &mut self,
        config: &RunConfig,
        completed: u32,
        usage: &crate::runner::BattleRunApRecoveryUsage,
    ) {
        self.summary.completed_runs = self.segment_base.saturating_add(completed);
        self.summary.remaining_runs = remaining_missions(config, completed);
        self.config = config.clone();
        self.config.max_mission_runs = self.summary.remaining_runs;
        subtract_recovery(&mut self.config, usage);
    }
}

pub(crate) fn checkpoint(
    app: &crate::ProfileApp,
    config: &RunConfig,
    completed: u32,
    usage: &crate::runner::BattleRunApRecoveryUsage,
) -> Result<(), String> {
    let Some(id) = config.maintenance_id.as_deref() else {
        return Ok(());
    };
    locked(app, |s| {
        if s.summary.id != id {
            return Err("刷本任务已变化".into());
        }
        s.record_progress(config, completed, usage);
        save(app, s)
    })
}

pub(crate) fn request_restock(
    app: &crate::ProfileApp,
    config: &RunConfig,
    completed: u32,
    usage: &crate::runner::BattleRunApRecoveryUsage,
) -> Result<(), String> {
    request_gap(app, config, completed, usage, true)
}

pub(crate) fn request_rotation(
    app: &crate::ProfileApp,
    config: &RunConfig,
    completed: u32,
    usage: &crate::runner::BattleRunApRecoveryUsage,
) -> Result<(), String> {
    request_gap(app, config, completed, usage, false)
}

fn request_gap(
    app: &crate::ProfileApp,
    config: &RunConfig,
    completed: u32,
    usage: &crate::runner::BattleRunApRecoveryUsage,
    restock: bool,
) -> Result<(), String> {
    let id = config
        .maintenance_id
        .as_deref()
        .ok_or("未启用本次补给任务")?;
    locked(app, |s| {
        if s.summary.id != id {
            return Err("刷本补给任务已变化".into());
        }
        if s.route.is_none() {
            return Err("原任务未绑定关卡，无法自动返回同关；请从关卡资料绑定后重新开始".into());
        }
        let remaining = remaining_missions(config, completed);
        if remaining == Some(0) {
            return Err("原定刷本场数已完成".into());
        }
        s.record_progress(config, completed, usage);
        s.summary.phase = MaintenancePhase::RestockPending;
        s.restock_requested = restock;
        s.summary.message = if restock {
            "风暴罐不足，准备按本次预算补购"
        } else {
            "结算后返回同关编队确认，核对满绊候补"
        }
        .into();
        save(app, s)
    })
}

#[tauri::command]
pub(crate) fn get_cn_battle_maintenance(
    app: crate::ProfileApp,
) -> Result<Option<BattleMaintenanceSummary>, String> {
    Ok(read(&app)?.map(|s| {
        let can_retry = retry_available(&app, &s);
        BattleMaintenanceSummary {
            can_retry,
            ..s.summary
        }
    }))
}
#[tauri::command]
pub(crate) fn retry_cn_battle_maintenance(
    app: crate::ProfileApp,
    id: String,
) -> Result<(), String> {
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let previous = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();
    let _claim = claim_activity(&previous)?;
    if !current_run(&app, &previous) {
        return Err("当前运行已变化，请重新读取任务".into());
    }
    let current_id = previous
        .team_verification
        .lock_or_recover()
        .run_id()
        .to_owned();
    let task = locked(&app, |state| {
        if state.summary.id != id {
            return Err("刷本任务已变化".into());
        }
        if !resumable_phase(state, &current_id) {
            return Err("当前任务没有可继续的步骤".into());
        }
        if state.serial != selected_serial(&app)? {
            return Err("设备与原刷本任务不一致".into());
        }
        if state.summary.phase == MaintenancePhase::Paused
            && !state.pending_successors.is_empty()
            && !state.summary.needs_verification
            && state.purchase.is_none()
        {
            state.refresh_successor_list(&read_projects(&app)?);
            save(&app, state)?;
        }
        Ok(state.clone())
    })?;
    if retry_on_current_party(&task) {
        let mut config = task.config;
        config.maintenance_id = Some(id.clone());
        config.max_mission_runs = task.summary.remaining_runs;
        if task.route.is_none() {
            return start_battle_with_completion(&app, BattleStart::Desktop(config), None, None)
                .map(|_| ());
        }
        let run_id = uuid::Uuid::new_v4();
        let run = locked(&app, |state| {
            if state.summary.id != id || !resumable_phase(state, &current_id) {
                return Err("当前任务没有可重试的步骤".into());
            }
            let run = Arc::new(BattleRunHandle::new(
                run_id,
                RunnerState::Starting,
                state.summary.remaining_runs,
            ));
            state.run_id = run_id.to_string();
            state.summary.message = "正在核对当前游戏画面".into();
            run.maintenance_active.store(true, Ordering::Release);
            save(&app, state)?;
            Ok(run)
        })?;
        app.state::<Mutex<RunnerHandle>>()
            .lock_or_recover()
            .replace_current(run.clone(), false);
        std::thread::spawn(move || {
            let panic_app = app.clone();
            let panic_state = run.state.clone();
            crate::sync_util::run_isolated_worker(
                "cn-battle-maintenance-return",
                move || {
                    let _activity = MaintenanceActivityGuard(run.clone());
                    resume_paused_or_return(app, run, config);
                },
                move |msg| {
                    fail_automation_start(
                        &panic_app,
                        &panic_state,
                        format!("续刷返关线程发生内部异常，已安全停止：{msg}"),
                    );
                },
            );
        });
        return Ok(());
    }
    let run_id = uuid::Uuid::new_v4();
    let run = locked(&app, |state| {
        if state.summary.id != id || !resumable_phase(state, &current_id) {
            return Err("当前任务没有可重试的补给步骤".into());
        }

        if state.serial != selected_serial(&app)? {
            return Err("设备与原刷本任务不一致".into());
        }
        let run = Arc::new(BattleRunHandle::new(
            run_id,
            RunnerState::Starting,
            state.summary.remaining_runs,
        ));
        state.run_id = run_id.to_string();
        state.summary.message = runtime::resume_status_message(state).into();
        run.maintenance_active.store(true, Ordering::Release);
        save(&app, state)?;
        Ok(run)
    })?;
    app.state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .replace_current(run.clone(), false);
    std::thread::spawn(move || {
        let panic_app = app.clone();
        let panic_state = run.state.clone();
        crate::sync_util::run_isolated_worker(
            "cn-battle-maintenance-resume",
            move || {
                let _activity = MaintenanceActivityGuard(run.clone());
                resume_task(app, run, None);
            },
            move |msg| {
                fail_automation_start(
                    &panic_app,
                    &panic_state,
                    format!("自动补给续刷线程发生内部异常，已安全停止：{msg}"),
                );
            },
        );
    });
    Ok(())
}
#[tauri::command]
pub(crate) fn cancel_cn_battle_maintenance(
    app: crate::ProfileApp,
    id: String,
) -> Result<(), String> {
    let run = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();
    let task = read(&app)?
        .filter(|s| s.summary.id == id)
        .ok_or("刷本任务已变化")?;
    if matches!(
        task.summary.phase,
        MaintenancePhase::Finished | MaintenancePhase::Cancelled
    ) {
        return Ok(());
    }
    if task.run_id == run.team_verification.lock_or_recover().run_id() {
        run.cancel.store(true, Ordering::Release);
    }
    // When a transaction holds the journal lock, its watcher stops inputs and
    // leaves the last persisted receipt for a later read-only verification.
    match locked(&app, |s| {
        if s.summary.id != id {
            return Err("刷本任务已变化".into());
        }
        s.summary.phase = if s.purchase.is_some() {
            MaintenancePhase::Submitted
        } else if s.rotation_record.is_some() || s.pending_auto_dreamfire_workflow_id.is_some() {
            MaintenancePhase::Paused
        } else {
            MaintenancePhase::Cancelled
        };
        s.summary.message = if s.summary.needs_verification {
            "已停止；上次操作结果仍待核对，未清除回执"
        } else {
            "已取消本次补给与轮换"
        }
        .into();
        save(&app, s)
    }) {
        Ok(()) => Ok(()),
        Err(error) if error.contains("正在执行") => Ok(()),
        Err(error) => Err(error),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BondHandling {
    Dreamfire(u32),
    Rotate,
    RecheckTeam,
    Ordinary,
}

impl MaintenanceTask {
    fn dreamfire_counts(&self, id: u32) -> (u32, u32) {
        (
            self.dreamfire_usage_by_servant
                .get(&id)
                .copied()
                .unwrap_or(0),
            self.summary.dreamfires_used,
        )
    }

    fn matches_ticket(&self, ticket: &BondWorkflow) -> bool {
        ticket.maintenance_id.as_ref() == Some(&self.summary.id)
            && self.run_id == ticket.run_id
            && self.pending_auto_dreamfire_workflow_id.as_ref() == Some(&ticket.id)
    }

    fn opened_accounted(&self, ticket: &BondWorkflow) -> bool {
        if ticket.auto_policy.is_none() {
            return true;
        }
        let Some(id) = ticket.servant_id else {
            return false;
        };
        let (individual, total) = self.dreamfire_counts(id);
        let increment = u32::from(ticket.auto_submitted);
        self.pending_auto_dreamfire_workflow_id.as_ref() != Some(&ticket.id)
            && individual >= ticket.prior_used_for_servant.saturating_add(increment)
            && total >= ticket.prior_used_in_task.saturating_add(increment)
    }

    fn resumed_after(&self, ticket: &BondWorkflow, current: Option<&str>) -> bool {
        ticket.maintenance_id.as_ref() == Some(&self.summary.id)
            && self.active_bond_workflow_id.as_ref() == Some(&ticket.id)
            && self.resumed_run_id.as_ref() == Some(&self.run_id)
            && !self.run_id.is_empty()
            && self.run_id != ticket.run_id
            && current.is_none_or(|id| id == self.run_id)
            && self.opened_accounted(ticket)
    }

    fn record_opened(&mut self, ticket: &BondWorkflow) -> Result<bool, String> {
        let id = ticket.servant_id.ok_or("梦火从者编号缺失")?;
        if !matches!(ticket.phase, BondPhase::Opened | BondPhase::Resuming)
            || ticket.maintenance_id.as_ref() != Some(&self.summary.id)
            || (ticket.phase == BondPhase::Opened && self.run_id != ticket.run_id)
        {
            return Err("梦火开放回执与原刷本任务不一致".into());
        }
        let before = (ticket.prior_used_for_servant, ticket.prior_used_in_task);
        let increment = u32::from(ticket.auto_submitted);
        let after = (
            before.0.saturating_add(increment),
            before.1.saturating_add(increment),
        );
        // Resuming can outlive bind_run without a successful launch receipt.
        // Only acknowledge the exact existing counts across a segment change.
        // Any new charge still requires matches_ticket, including the run ID.
        if self.pending_auto_dreamfire_workflow_id.is_none() && self.dreamfire_counts(id) == after {
            return Ok(false);
        }
        if !self.matches_ticket(ticket) || self.dreamfire_counts(id) != before {
            return Err("自动梦火回执或累计用量已变化，请核对任务".into());
        }
        let q = ticket.quote.as_ref().ok_or("缺少梦火开放费用回执")?;
        if ticket.auto_submitted {
            self.dreamfire_usage_by_servant.insert(id, after.0);
            self.summary.dreamfires_used = after.1;
            self.summary.message = format!(
                "已自动为{}（编号 {}）开放 {} → {} 绊，消耗 {} 个梦火、{} QP。本从者累计 {} 次，任务累计 {}/{} 次",
                ticket.servant, id, q.previous_cap, q.next_cap, q.lanterns, q.qp, after.0, after.1, self.summary.dreamfire_limit);
        } else {
            self.summary.message = format!("已核对{}手动使用梦火的结果", ticket.servant);
        }
        self.pending_auto_dreamfire_workflow_id = None;
        self.summary.needs_verification = false;
        self.summary.phase = if self.summary.remaining_runs == Some(0) {
            MaintenancePhase::Finished
        } else {
            MaintenancePhase::Paused
        };
        Ok(true)
    }
}

pub(crate) fn bond_handling(
    app: &crate::ProfileApp,
    task_id: &str,
    name: &str,
    level: u32,
    may_repeat: bool,
) -> Result<BondHandling, String> {
    locked(app, |task| {
        if task.summary.id != task_id {
            return Err("羁绊任务已变化".into());
        }
        let result = task.observed_bond(name, level, may_repeat, |project| {
            rotation::protected_slots(app, project)
        });
        // Persist even on a failed preflight. Retrying must not lose the seat.
        if level == 15 && may_repeat && !task.pending_successors.is_empty() {
            save(app, task)?;
        }
        result
    })
}

impl MaintenanceTask {
    fn refresh_successor_list(&mut self, projects: &[Project]) {
        // An explicit retry may pick up an edited list, never a new whitelist,
        // budget or formation in place of the original task's authorization.
        let saved = projects
            .iter()
            .find(|p| p.id == self.project.id)
            .and_then(|p| p.auto_dreamfire.as_ref());
        if let (Some(policy), Some(saved)) = (&mut self.config.auto_dreamfire, saved) {
            policy.replacements.clone_from(&saved.replacements);
        }
    }

    fn accept_formation(&mut self, project: Project) {
        self.pending_successors.retain(|slot, id| {
            !project.slots.iter().any(|s| {
                s.id == *slot && s.kind == "servant" && s.servant_id.is_some_and(|new| new != *id)
            })
        });
        self.project = project;
    }

    fn recheck_successors(
        &mut self,
        protected_slots: impl FnOnce(&Project) -> Result<BTreeSet<String>, String>,
    ) -> Result<(), String> {
        if self.pending_successors.is_empty() {
            return Ok(());
        }
        let result = (|| {
            let protected = protected_slots(&self.project)?;
            for (slot, &id) in &self.pending_successors {
                let index = self
                    .project
                    .slots
                    .iter()
                    .position(|s| s.id == *slot && s.kind == "servant" && s.servant_id == Some(id))
                    .ok_or("无法核对 15 绊从者的位置")?;
                let policy = self
                    .config
                    .auto_dreamfire
                    .as_ref()
                    .filter(|p| p.enabled && p.whitelist_servant_ids.contains(&id))
                    .ok_or("无法核对 15 绊从者的接替设置")?;
                rotation::successor_candidates(&self.project, index, policy, &protected)?;
            }
            Ok::<_, String>(())
        })();
        if let Err(error) = &result {
            self.summary.phase = MaintenancePhase::Paused;
            self.summary.message = error.clone();
        }
        result
    }

    fn observed_bond(
        &mut self,
        name: &str,
        level: u32,
        may_repeat: bool,
        protected_slots: impl FnOnce(&Project) -> Result<BTreeSet<String>, String>,
    ) -> Result<BondHandling, String> {
        let auto = self.config.auto_dreamfire.as_ref().filter(|p| {
            p.enabled && !p.whitelist_servant_ids.is_empty() && (10..=15).contains(&level)
        });
        if let Some(policy) = auto {
            let owned: Vec<_> = self
                .project
                .slots
                .iter()
                .filter(|s| s.kind == "servant")
                .filter_map(|s| s.servant_id)
                .collect();
            let id = crate::commands::catalog::resolve_cn_servant_identity_name(name, &owned)?;
            if level == 15 && id > 1 && policy.whitelist_servant_ids.contains(&id) {
                // This overlay is already a completed fight. Do not start a paid
                // return if the bound party cannot possibly hand off this seat.
                if may_repeat {
                    let slot = self
                        .project
                        .slots
                        .iter()
                        .find(|s| s.kind == "servant" && s.servant_id == Some(id))
                        .ok_or("无法核对 15 绊从者的位置")?;
                    self.pending_successors.insert(slot.id.clone(), id);
                    self.recheck_successors(protected_slots)?;
                }
                return Ok(BondHandling::Rotate);
            }
            let (individual, total) = self.dreamfire_counts(id);
            if (10..15).contains(&level)
                && cn_bond_workflow::auto_eligible(policy, id, individual, total).is_ok()
            {
                return Ok(BondHandling::Dreamfire(id));
            }
        }
        if let Some(settings) = self
            .config
            .bond_rotation
            .as_ref()
            .filter(|s| rotation::observation_due(s, level))
        {
            if rotation::eligible_slot_for_observation(
                &self.project,
                settings,
                &protected_slots(&self.project)?,
                name,
                level,
            ) {
                return Ok(BondHandling::Rotate);
            }
        }
        Ok(BondHandling::Ordinary)
    }
}

pub(super) fn bind_dreamfire(
    app: &crate::ProfileApp,
    ticket: &mut BondWorkflow,
    id: u32,
    persist: impl FnOnce(&BondWorkflow) -> Result<(), String>,
) -> Result<(), String> {
    locked(app, |s| {
        if ticket.maintenance_id.as_ref() != Some(&s.summary.id)
            || s.run_id != ticket.run_id
            || s.serial != selected_serial(app)?
            || s.summary.phase != MaintenancePhase::Running
            || s.pending_auto_dreamfire_workflow_id.is_some()
        {
            return Err("自动梦火任务、设备或待核对记录发生变化".into());
        }
        let policy = s.config.auto_dreamfire.as_ref().ok_or("未启用自动梦火")?;
        let (individual, total) = s.dreamfire_counts(id);
        cn_bond_workflow::auto_eligible(policy, id, individual, total)?;
        ticket.prior_used_for_servant = individual;
        ticket.prior_used_in_task = total;
        ticket.auto_policy = Some(policy.clone());
        ticket.message = "已保存自动梦火预授权，等待战斗结束后核对实机预览".into();
        persist(ticket)?;
        s.pending_auto_dreamfire_workflow_id = Some(ticket.id.clone());
        s.summary.completed_runs = s.segment_base.saturating_add(ticket.completed_runs);
        s.summary.remaining_runs = ticket
            .remaining_runs
            .or_else(|| (!s.config.repeat_mission).then_some(0));
        s.summary.message = ticket.message.clone();
        s.summary.needs_verification = true;
        save(app, s)
    })
}

/// Called under the bond journal lock only after the battle start returned
/// successfully. bind_run has already persisted the new segment's ID.
pub(super) fn record_dreamfire_resume(
    bond_file: &Path,
    ticket: &BondWorkflow,
) -> Result<(), String> {
    let Some(id) = &ticket.maintenance_id else {
        return Ok(());
    };
    let file = bond_file.with_file_name(JOURNAL);
    locked_at(&file, |task| {
        if &task.summary.id != id
            || task.run_id.is_empty()
            || task.run_id == ticket.run_id
            || !task.opened_accounted(ticket)
        {
            return Err("梦火续刷战斗或用量回执已变化".into());
        }
        task.active_bond_workflow_id = Some(ticket.id.clone());
        task.resumed_run_id = Some(task.run_id.clone());
        write_json_atomic(&file, &Some(task), "刷本补给与轮换")
    })
}

pub(super) fn dreamfire_resumed(
    bond_file: &Path,
    ticket: &BondWorkflow,
    current: Option<&str>,
) -> Result<bool, String> {
    if ticket.maintenance_id.is_none() {
        return Ok(false);
    }
    let task: Option<MaintenanceTask> =
        read_json_or_default(&bond_file.with_file_name(JOURNAL), "刷本补给与轮换")?;
    Ok(task.is_some_and(|task| task.resumed_after(ticket, current)))
}

fn active_dreamfire_run(run: &BattleRunHandle, run_id: &str) -> bool {
    run.team_verification.lock_or_recover().run_id() == run_id
        && run.maintenance_active.load(Ordering::Acquire)
        && !run.cancel.load(Ordering::Acquire)
        && !run.stop_after_current.load(Ordering::Acquire)
}

pub(super) fn check_auto_resume(
    app: &crate::ProfileApp,
    ticket: &BondWorkflow,
) -> Result<(), String> {
    let task = read(app)?.ok_or("原刷本任务已变化")?;
    let run = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();
    if ticket.maintenance_id.as_ref() != Some(&task.summary.id)
        || task.run_id != ticket.run_id
        || !task.opened_accounted(ticket)
        || task.summary.phase != MaintenancePhase::Paused
        || !active_dreamfire_run(&run, &ticket.run_id)
    {
        return Err("任务已停止，未自动续刷".into());
    }
    Ok(())
}

pub(super) fn check_dreamfire(
    app: &crate::ProfileApp,
    ticket: &BondWorkflow,
    automatic: bool,
) -> Result<(), String> {
    let s = read(app)?
        .filter(|s| s.matches_ticket(ticket))
        .ok_or("原自动梦火任务或回执已变化")?;
    let id = ticket.servant_id.ok_or("缺少梦火从者编号")?;
    if s.serial != selected_serial(app)?
        || s.config.auto_dreamfire != ticket.auto_policy
        || s.dreamfire_counts(id) != (ticket.prior_used_for_servant, ticket.prior_used_in_task)
    {
        return Err("自动梦火设备、授权或已用次数发生变化".into());
    }
    if automatic {
        let run = app
            .state::<Mutex<RunnerHandle>>()
            .lock_or_recover()
            .current
            .clone();
        if s.summary.phase != MaintenancePhase::Running
            || !active_dreamfire_run(&run, &ticket.run_id)
        {
            return Err("本段战斗已停止，不再自动使用梦火".into());
        }
    }
    Ok(())
}

pub(super) fn finish_dreamfire(
    app: &crate::ProfileApp,
    ticket: &BondWorkflow,
) -> Result<(), String> {
    locked(app, |s| {
        if s.serial != selected_serial(app)? {
            return Err("梦火续刷设备已变化".into());
        }
        if s.record_opened(ticket)? {
            save(app, s)?;
            crate::recognition_diagnostics::logs::record(app, "AutoDreamfire", &s.summary.message);
        }
        Ok(())
    })
}

pub(super) fn cancel_dreamfire(
    app: &crate::ProfileApp,
    ticket: &BondWorkflow,
) -> Result<(), String> {
    cancel_dreamfire_at(&path(app), ticket)
}

pub(super) fn cancel_dreamfire_at(file: &Path, ticket: &BondWorkflow) -> Result<(), String> {
    // Resuming is written after accounting. Closing an orphaned prompt does
    // not require recreating a missing task or modifying a different one.
    if ticket.phase == BondPhase::Resuming && !file.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    locked_at(file, |s| {
        if s.matches_ticket(ticket)
            || (matches!(ticket.phase, BondPhase::Opened | BondPhase::Resuming)
                && ticket.maintenance_id.as_ref() == Some(&s.summary.id)
                && s.run_id == ticket.run_id)
        {
            if matches!(ticket.phase, BondPhase::Opened | BondPhase::Resuming) {
                s.record_opened(ticket)?;
            }
            s.pending_auto_dreamfire_workflow_id = None;
            s.summary.needs_verification = false;
            s.summary.phase = MaintenancePhase::Cancelled;
            s.summary.message = "已取消自动梦火续刷，保留已核对用量".into();
            write_json_atomic(file, &Some(s), "刷本补给与轮换")?;
        }
        Ok(())
    })
}
