//! Bind dream-lantern pauses to the original ember workflow and remaining runs.
use crate::sync_util::MutexExt;
use super::engine::{continue_farming, Continuation};
use super::runtime::{after_battle, DeviceContinuation};
use super::{
    check, fail, get_cn_ember_workflow, load, stop_cn_ember_workflow, EmberStage, EmberWorkflow,
    EmberWorkflowStore,
};
use crate::commands::automation::{start_battle_with_completion, BattleCompletion};
use crate::runner::{RunConfig, RunnerHandle};
use std::sync::atomic::Ordering;
use std::sync::Mutex;

pub(super) fn pause_for_bond(
    mut workflow: EmberWorkflow,
    ticket: String,
    leg_completed: u32,
) -> Result<EmberWorkflow, String> {
    if workflow.stage != EmberStage::Farming || leg_completed == 0 {
        return Err("种火流程已变化".into());
    }
    workflow.completed_runs = workflow
        .completed_runs
        .checked_add(leg_completed)
        .filter(|n| *n <= workflow.runs)
        .ok_or("补刷场数与梦火记录不一致")?;
    workflow.stage = EmberStage::AwaitingBond;
    workflow.bond_ticket = Some(ticket);
    workflow.message = "补刷遇到满绊，梦火处理后将继续剩余场数并返回强化".into();
    Ok(workflow)
}

pub(super) fn resume_after_bond(
    mut workflow: EmberWorkflow,
    ticket: &str,
    remaining: Option<u32>,
) -> Result<EmberWorkflow, String> {
    if workflow.stage != EmberStage::AwaitingBond || workflow.bond_ticket.as_deref() != Some(ticket)
    {
        return Err("种火流程已停止或已恢复，请核对当前任务".into());
    }
    let count = workflow
        .runs
        .checked_sub(workflow.completed_runs)
        .ok_or("补刷场数不一致")?;
    if remaining != Some(count) || count == 0 {
        return Err("梦火续刷场数与种火计划不一致".into());
    }
    workflow.stage = EmberStage::Farming;
    workflow.message = format!("梦火处理完成，继续补刷剩余 {count} 场");
    Ok(workflow)
}

pub(crate) fn cancel_ember_after_bond(
    app: &crate::ProfileApp,
    ticket_id: &str,
) -> Result<(), String> {
    if let Some(workflow) = get_cn_ember_workflow(app.clone())?.filter(|w| {
        w.bond_ticket.as_deref() == Some(ticket_id) && w.stage == EmberStage::AwaitingBond
    }) {
        stop_cn_ember_workflow(app.clone(), workflow.id)?;
    }
    Ok(())
}

pub(crate) fn active_ember_workflow_for_run(
    app: &crate::ProfileApp,
    run_id: &str,
) -> Result<Option<String>, String> {
    let store = app.state::<EmberWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    load(app, &mut state)?;
    let matches_run = state
        .battle
        .as_ref()
        .is_some_and(|run| run.team_verification.lock_or_recover().run_id() == run_id);
    Ok(state
        .current
        .as_ref()
        .filter(|w| {
            w.stage == EmberStage::Farming && matches_run && !state.cancel.load(Ordering::Relaxed)
        })
        .map(|w| w.id.clone()))
}

pub(super) fn linked_workflow(
    previous: Option<EmberWorkflow>,
    ticket_id: &str,
    expected_id: Option<&str>,
) -> Result<Option<EmberWorkflow>, String> {
    let Some(id) = expected_id else {
        return Ok(None);
    };
    previous
        .filter(|w| w.id == id && w.bond_ticket.as_deref() == Some(ticket_id))
        .map(Some)
        .ok_or_else(|| "原种火流程已变化，请勿恢复旧梦火任务".into())
}

pub(crate) fn ensure_ember_bond_active(
    app: &crate::ProfileApp,
    ticket_id: &str,
    workflow_id: &str,
) -> Result<(), String> {
    let previous = check(app, workflow_id)?;
    let workflow =
        linked_workflow(Some(previous), ticket_id, Some(workflow_id))?.ok_or("原种火流程已变化")?;
    if workflow.stage != EmberStage::AwaitingBond {
        return Err("原种火流程已停止或已恢复，请核对当前任务".into());
    }
    Ok(())
}

pub(crate) fn start_battle_after_bond(
    app: crate::ProfileApp,
    mut config: RunConfig,
    ticket_id: String,
    _prior_completed: u32,
    expected_ember_id: Option<String>,
    route_token: Option<String>,
) -> Result<(), String> {
    let previous = get_cn_ember_workflow(app.clone())?;
    let Some(mut workflow) = linked_workflow(previous, &ticket_id, expected_ember_id.as_deref())?
    else {
        let start = super::continuation_start(config, |id| super::read_config_snapshot(&app, id))?;
        return start_battle_with_completion(&app, start, None, route_token).map(|_| ());
    };
    check(&app, &workflow.id)?;
    workflow = resume_after_bond(workflow, &ticket_id, config.max_mission_runs)?;
    let id = workflow.id.clone();
    config.scheduler_zero_spend |= workflow.scheduled;
    workflow.scheduled = config.scheduler_zero_spend;
    config.ap_recovery_items.clear();
    config.use_teapot = false;
    config.use_storm_pod = false;
    config.activity_quest = None;
    config.storm_pod_restock = None;
    config.bond_rotation = None;
    let start = super::continuation_start(config, |id| super::read_config_snapshot(&app, id))?;
    DeviceContinuation {
        app: app.clone(),
        id: id.clone(),
    }
    .save(EmberStage::AwaitingBond, workflow)?;
    let completion_id = id.clone();
    let done: BattleCompletion = Box::new(move |app, run| {
        tauri::async_runtime::spawn(async move {
            if let Err(error) = after_battle(app.clone(), completion_id.clone(), run).await {
                fail(&app, &completion_id, error);
            }
        });
    });
    let run_id = match start_battle_with_completion(
        &app,
        start,
        Some(done),
        route_token,
    ) {
        Ok(id) => id,
        Err(error) => {
            fail(&app, &id, error.clone());
            return Err(error);
        }
    };
    let run = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();
    if run.team_verification.lock_or_recover().run_id() != run_id {
        return Err("续刷战斗已变化".into());
    }
    let store = app.state::<EmberWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    if state.cancel.load(Ordering::Relaxed) {
        run.cancel.store(true, Ordering::Relaxed);
    }
    state.battle = Some(run);
    Ok(())
}

pub(crate) fn finish_ember_after_bond(
    app: crate::ProfileApp,
    ticket_id: String,
    expected_ember_id: Option<String>,
) -> Result<(), String> {
    let Some(mut workflow) = linked_workflow(
        get_cn_ember_workflow(app.clone())?,
        &ticket_id,
        expected_ember_id.as_deref(),
    )?
    else {
        return Ok(());
    };
    check(&app, &workflow.id)?;
    if workflow.stage != EmberStage::AwaitingBond || workflow.completed_runs != workflow.runs {
        return Err("种火流程尚有未完成场数或已停止".into());
    }
    let id = workflow.id.clone();
    let completed = workflow.completed_runs;
    workflow.stage = EmberStage::Farming;
    DeviceContinuation {
        app: app.clone(),
        id: id.clone(),
    }
    .save(EmberStage::AwaitingBond, workflow)?;
    tauri::async_runtime::spawn(async move {
        if let Err(error) = continue_farming(
            &mut DeviceContinuation {
                app: app.clone(),
                id: id.clone(),
            },
            completed,
        )
        .await
        {
            fail(&app, &id, error);
        }
    });
    Ok(())
}
