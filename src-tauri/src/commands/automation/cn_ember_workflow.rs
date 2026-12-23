//! Profile-owned ember farming continuation, persisted before each consequential step.
use crate::sync_util::MutexExt;
use super::*;
use crate::storage::{read_json_or_default, write_json_atomic};
use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicBool;

mod bond;
#[cfg(test)]
mod combined_simulation;
mod engine;
mod runtime;
#[cfg(test)]
mod simulation;
#[cfg(test)]
mod tests;

pub(crate) use bond::{
    active_ember_workflow_for_run, cancel_ember_after_bond, ensure_ember_bond_active,
    finish_ember_after_bond, start_battle_after_bond,
};
use engine::apply_batch;
pub(super) use engine::verified_readback;
use runtime::{after_battle, farming_route_token, DeviceContinuation};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmberBudget {
    max_cards: usize,
    max_qp: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum EmberStage {
    Preparing,
    Farming,
    Returning,
    PreparingBatch,
    AwaitingApproval,
    AwaitingBond,
    Applying,
    ReadingResult,
    AwaitingResources,
    Completed,
    Stopped,
    Failed,
    Interrupted,
}
impl EmberStage {
    fn active(self) -> bool {
        matches!(
            self,
            Self::Preparing
                | Self::Farming
                | Self::Returning
                | Self::PreparingBatch
                | Self::Applying
                | Self::ReadingResult
        )
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmberWorkflow {
    id: String,
    stage: EmberStage,
    target: EmberTarget,
    goal: u32,
    quest_id: u32,
    expected_ap: u32,
    runs: u32,
    completed_runs: u32,
    budget: Option<EmberBudget>,
    batch: Option<EmberBatch>,
    message: String,
    serial: Option<String>,
    #[serde(default)]
    bond_ticket: Option<String>,
    #[serde(default)]
    spent_cards: usize,
    #[serde(default)]
    spent_qp: u64,
    #[serde(default)]
    batches: u32,
    #[serde(default)]
    batches_since_farm: u32,
    #[serde(default)]
    refill_runs: u32,
    #[serde(default)]
    scheduled: bool,
    #[serde(default)]
    config: Option<RunConfig>,
}

// Recheck the exact snapshot handed to the runner. A team can be edited
// while the dreamfire adapter is navigating back to the support page.
pub(super) fn continuation_start(
    mut config: RunConfig,
    read_snapshot: impl FnOnce(&str) -> Result<crate::commands::projects::ConfigExportEntry, String>,
) -> Result<BattleStart, String> {
    if !config.scheduler_zero_spend {
        return Ok(BattleStart::Desktop(config));
    }
    let snapshot = read_snapshot(&config.project_id)?;
    crate::scheduler::check_scheduled_commands(&snapshot)?;
    if snapshot.project.advanced_mode {
        validate_grand_lineup(&mut config)?;
    }
    Ok(BattleStart::Scheduled {
        config,
        snapshot: Box::new(snapshot),
    })
}

#[derive(Default)]
struct Control {
    loaded: bool,
    current: Option<EmberWorkflow>,
    cancel: Arc<AtomicBool>,
    battle: Option<Arc<BattleRunHandle>>,
    working: bool,
}
#[derive(Default)]
pub(crate) struct EmberWorkflowStore(Mutex<Control>);
impl EmberWorkflowStore {
    pub(crate) fn is_running(&self) -> bool {
        let state = self.0.lock_or_recover();
        state.working || state.current.as_ref().is_some_and(|w| w.stage.active())
    }
}

fn load(app: &crate::ProfileApp, control: &mut Control) -> Result<(), String> {
    if !control.loaded {
        control.current = read_json_or_default(&path(app), "种火流程")?;
        if let Some(workflow) = &mut control.current {
            if interrupt_on_reload(workflow) {
                write_json_atomic(&path(app), &control.current, "种火流程")?;
            }
        }
        control.loaded = true;
    }
    Ok(())
}
fn interrupt_on_reload(workflow: &mut EmberWorkflow) -> bool {
    if !workflow.stage.active()
        && !matches!(
            workflow.stage,
            EmberStage::AwaitingApproval | EmberStage::AwaitingBond
        )
    {
        return false;
    }
    workflow.stage = EmberStage::Interrupted;
    workflow.batch = None;
    workflow.message = "上次流程已中断，请核对游戏中的库存与结果后重新开始".into();
    true
}
fn profile_path(root: &std::path::Path) -> std::path::PathBuf {
    root.join("ember-workflow.json")
}
fn path(app: &crate::ProfileApp) -> std::path::PathBuf {
    profile_path(&crate::paths::profile_data_dir(app))
}
fn update(
    app: &crate::ProfileApp,
    id: &str,
    edit: impl FnOnce(&mut EmberWorkflow),
) -> Result<EmberWorkflow, String> {
    let store = app.state::<EmberWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    let mut next = state
        .current
        .clone()
        .filter(|w| w.id == id)
        .ok_or("种火流程已变化")?;
    edit(&mut next);
    write_json_atomic(&path(app), &Some(&next), "种火流程")?;
    state.current = Some(next.clone());
    drop(state);
    let _ = app.emit("cn-ember-workflow", &next);
    Ok(next)
}
fn check(app: &crate::ProfileApp, id: &str) -> Result<EmberWorkflow, String> {
    let store = app.state::<EmberWorkflowStore>();
    let state = store.0.lock_or_recover();
    let workflow = state
        .current
        .as_ref()
        .filter(|w| w.id == id)
        .ok_or("种火流程已变化")?;
    if state.cancel.load(Ordering::Relaxed) {
        return Err("种火流程已停止".into());
    }
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn
        || app
            .state::<Mutex<AdbDeviceSettings>>()
            .lock_or_recover()
            .selected_adb_serial
            != workflow.serial
    {
        return Err("游戏区服或设备已变化，请重新开始种火流程".into());
    }
    Ok(workflow.clone())
}
fn fail(app: &crate::ProfileApp, id: &str, error: String) {
    let updated = update(app, id, |w| {
        if w.stage.active() {
            w.stage = EmberStage::Failed;
            w.message = error;
        } else if w.stage == EmberStage::Stopped {
            w.message = error;
        }
    });
    if updated.is_ok() {
        let store = app.state::<EmberWorkflowStore>();
        let mut control = store.0.lock_or_recover();
        if control.current.as_ref().is_some_and(|w| w.id == id) {
            control.working = false;
        }
    }
}
fn has_pending_work(working: bool, current: Option<&EmberWorkflow>) -> bool {
    working
        || current.is_some_and(|w| {
            w.stage.active()
                || matches!(
                    w.stage,
                    EmberStage::AwaitingApproval | EmberStage::AwaitingBond
                )
        })
}
#[tauri::command]
pub(crate) fn get_cn_ember_workflow(
    app: crate::ProfileApp,
) -> Result<Option<EmberWorkflow>, String> {
    let store = app.state::<EmberWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    load(&app, &mut state)?;
    Ok(state.current.clone())
}

#[tauri::command]
pub(crate) async fn start_cn_ember_workflow(
    app: crate::ProfileApp,
    cache: tauri::State<'_, crate::commands::quest_guide::QuestGuideCache>,
    mut config: RunConfig,
    quest_id: u32,
    expected_ap: u32,
    runs: u32,
    target: EmberTarget,
    goal: u32,
    budget: Option<EmberBudget>,
) -> Result<EmberWorkflow, String> {
    if runs == 0 {
        return Err("请填写补刷场数".into());
    }
    if goal <= target.current {
        return Err("目标等级应高于当前等级".into());
    }
    let project = read_projects(&app)?
        .into_iter()
        .find(|p| p.id == config.project_id)
        .ok_or("未找到补刷队伍")?;
    if project.advanced_mode {
        return Err("请为种火补刷选择普通队伍".into());
    }
    let serial = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone();
    if serial.as_deref() != Some(target.serial.as_str()) {
        return Err("请连接捕获强化对象时的同一设备".into());
    }
    let workflow = EmberWorkflow {
        id: uuid::Uuid::new_v4().to_string(),
        stage: EmberStage::Preparing,
        target,
        goal,
        quest_id,
        expected_ap,
        runs,
        completed_runs: 0,
        budget,
        batch: None,
        message: "正在定位种火本".into(),
        serial,
        bond_ticket: None,
        spent_cards: 0,
        spent_qp: 0,
        batches: 0,
        batches_since_farm: 0,
        refill_runs: runs,
        scheduled: config.scheduler_zero_spend,
        config: Some(config.clone()),
    };
    {
        let store = app.state::<EmberWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        if has_pending_work(state.working, state.current.as_ref()) {
            return Err("已有种火流程，请先处理或停止".into());
        }
        write_json_atomic(&path(&app), &Some(&workflow), "种火流程")?;
        state.current = Some(workflow.clone());
        state.cancel = Arc::new(AtomicBool::new(false));
        state.battle = None;
        state.working = true;
    }
    let id = workflow.id.clone();
    let result: Result<(), String> = async {
        check(&app, &id)?;
        enter_cn_ember_quest(app.clone(), cache, quest_id, expected_ap).await?;
        let route_token = farming_route_token(&app, quest_id)?;
        check(&app, &id)?;
        config.max_mission_runs = Some(runs);
        config.repeat_mission = true;
        config.ap_recovery_items.clear();
        config.use_teapot = false;
        config.use_storm_pod = false;
        config.activity_quest = None;
        config.storm_pod_restock = None;
        config.bond_rotation = None;
        update(&app, &id, |w| {
            w.stage = EmberStage::Farming;
            w.message = "补刷完成后将返回原从者".into();
        })?;
        let completion_id = id.clone();
        let done: BattleCompletion = Box::new(move |app, run| {
            tauri::async_runtime::spawn(async move {
                if let Err(error) = after_battle(app.clone(), completion_id.clone(), run).await {
                    fail(&app, &completion_id, error);
                }
            });
        });
        let run_id = start_battle_with_completion(
            &app,
            BattleStart::Desktop(config),
            Some(done),
            route_token,
        )?;
        let run = app
            .state::<Mutex<RunnerHandle>>()
            .lock_or_recover()
            .current
            .clone();
        if run.team_verification.lock_or_recover().run_id() != run_id {
            return Err("运行中的战斗已变化，种火流程已停止".into());
        }
        let store = app.state::<EmberWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        if state.cancel.load(Ordering::Relaxed) {
            run.cancel.store(true, Ordering::Relaxed);
        }
        state.battle = Some(run);
        Ok(())
    }
    .await;
    if let Err(error) = result {
        fail(&app, &id, error.clone());
        return Err(error);
    }
    check(&app, &id)
}

#[tauri::command]
pub(crate) async fn approve_cn_ember_workflow(
    app: crate::ProfileApp,
    id: String,
) -> Result<EmberWorkflow, String> {
    let result = apply_batch(&mut DeviceContinuation {
        app: app.clone(),
        id: id.clone(),
    })
    .await;
    result
}
#[tauri::command]
pub(crate) fn stop_cn_ember_workflow(
    app: crate::ProfileApp,
    id: String,
) -> Result<EmberWorkflow, String> {
    {
        let store = app.state::<EmberWorkflowStore>();
        let state = store.0.lock_or_recover();
        if state.current.as_ref().is_none_or(|w| w.id != id) {
            return Err("种火流程已变化".into());
        }
        state.cancel.store(true, Ordering::Relaxed);
        if let Some(run) = &state.battle {
            run.cancel.store(true, Ordering::Relaxed);
        }
    }
    let stopped = update(&app, &id, |w| {
        w.stage = EmberStage::Stopped;
        w.message = "已停止后续流程，请核对当前游戏画面".into();
    })?;
    if let Some(ticket) = &stopped.bond_ticket {
        // The linked dream-lantern receipt can already be submitting. Its own
        // guard determines whether cancellation is still possible; the stopped
        // workflow identity always prevents it from restarting this battle.
        let _ = cn_bond_workflow::cancel_cn_bond_workflow(app, ticket.clone());
    }
    Ok(stopped)
}
pub(super) fn stop_for_profile(app: &crate::ProfileApp) {
    let id = app
        .state::<EmberWorkflowStore>()
        .0
        .lock_or_recover()
        .current
        .as_ref()
        .filter(|w| {
            w.stage.active()
                || matches!(
                    w.stage,
                    EmberStage::AwaitingApproval | EmberStage::AwaitingBond
                )
        })
        .map(|w| w.id.clone());
    if let Some(id) = id {
        let _ = stop_cn_ember_workflow(app.clone(), id);
    }
}
