//! Per-task CN replenishment and formation expectations. Purchase intent is
//! persisted before the game's confirmation tap; an uncertain tap is verified,
//! never replayed. Only explicitly enabled tasks enter this coordinator.
use crate::sync_util::MutexExt;
use super::cn_bond_workflow::BondRoute;
use super::cn_storm_pod_shop::{PurchaseQuote, ShopQuote, SubmitFailure};
use super::*;
use crate::models::Project;
use crate::storage::{open_lock_file, read_json_or_default, write_json_atomic};
use serde::{Deserialize, Serialize};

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
}

fn path(app: &crate::ProfileApp) -> PathBuf {
    crate::paths::profile_data_dir(app).join("workflows/battle-maintenance.json")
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
    let file = path(app);
    let lock = open_lock_file(&file.with_extension("lock")).map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|_| "刷本补给正在执行，请稍后重试".to_string())?;
    let mut state = read(app)?.ok_or("没有待续接的刷本任务")?;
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
}

/// Apply an existing task's in-memory formation overlay after a replenishment
/// detour. Original saved parties and battle command documents are untouched.
pub(crate) fn prepare_run(
    app: &crate::ProfileApp,
    config: &mut RunConfig,
    project: &mut Project,
    route: Option<BondRoute>,
) -> Result<(), String> {
    if !enabled(config) {
        config.maintenance_id = None;
        return Ok(());
    }
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("自动补购和羁绊轮换使用国服页面".into());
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
            if state.summary.needs_verification && state.rotation_record.is_none() {
                return Err("上次购买或换人结果仍待核对".into());
            }
            *project = state.project.clone();
            apply_formation(config, project);
            state.summary.phase = if awaiting_entry {
                MaintenancePhase::RestockPending
            } else {
                MaintenancePhase::Running
            };
            state.restock_requested = awaiting_entry;
            state.summary.message = "继续原任务".into();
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
        s.project = project;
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

fn remaining_missions(config: &RunConfig, completed: u32) -> Option<u32> {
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
        s.summary.completed_runs = s.segment_base.saturating_add(completed);
        s.summary.remaining_runs = remaining_missions(config, completed);
        s.config = config.clone();
        s.config.max_mission_runs = s.summary.remaining_runs;
        subtract_recovery(&mut s.config, usage);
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
        s.summary.completed_runs = s.segment_base.saturating_add(completed);
        s.summary.remaining_runs = remaining;
        s.config = config.clone();
        s.config.max_mission_runs = remaining;
        subtract_recovery(&mut s.config, usage);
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
    let task = read(&app)?
        .filter(|s| s.summary.id == id)
        .ok_or("刷本任务已变化")?;
    let current_id = previous
        .team_verification
        .lock_or_recover()
        .run_id()
        .to_owned();
    if !resumable_phase(&task, &current_id) {
        return Err("当前任务没有可继续的步骤".into());
    }
    if retry_on_current_party(&task) {
        if task.serial != selected_serial(&app)? {
            return Err("设备与原刷本任务不一致".into());
        }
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
    if read(&app)?.as_ref().is_none_or(|s| s.summary.id != id) {
        return Err("刷本任务已变化".into());
    }
    let run = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();
    let task = read(&app)?.ok_or("刷本任务已变化")?;
    if matches!(
        task.summary.phase,
        MaintenancePhase::Finished | MaintenancePhase::Cancelled
    ) {
        return Ok(());
    }
    if task.run_id == run.team_verification.lock_or_recover().run_id() {
        run.cancel.store(true, Ordering::Relaxed);
    }
    // When a transaction holds the journal lock, its watcher stops inputs and
    // leaves the last persisted receipt for a later read-only verification.
    match locked(&app, |s| {
        if s.summary.id != id {
            return Err("刷本任务已变化".into());
        }
        s.summary.phase = if s.purchase.is_some() {
            MaintenancePhase::Submitted
        } else if s.rotation_record.is_some() {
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
