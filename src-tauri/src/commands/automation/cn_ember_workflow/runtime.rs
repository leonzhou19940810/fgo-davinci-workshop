//! Device-backed continuation and battle completion coordination.
use crate::sync_util::MutexExt;
use super::bond::pause_for_bond;
use super::engine::{continue_farming, finished_normally, Continuation, FarmOutcome};
use super::{check, fail, path, EmberStage, EmberWorkflow, EmberWorkflowStore};
use crate::commands::automation::{
    apply_cn_ember_batch_cancellable, cn_bond_workflow, enter_cn_ember_quest,
    prepare_cn_ember_batch_limited, read_cn_ember_after_batch, restore_cn_ember_target,
    start_battle_with_completion, BattleCompletion, BattleStart, EmberBatch, EmberTarget,
};
use crate::runner::{BattleRunHandle, RunnerHandle};
use crate::storage::write_json_atomic;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

impl EmberWorkflow {
    pub(super) fn refill_config(&self) -> Result<crate::runner::RunConfig, String> {
        let mut config = self
            .config
            .clone()
            .ok_or("旧流程缺少补刷配置，请重新开始")?;
        config.max_mission_runs = Some(self.refill_runs);
        config.repeat_mission = true;
        config.ap_recovery_items.clear();
        config.use_teapot = false;
        config.use_storm_pod = false;
        config.activity_quest = None;
        config.storm_pod_restock = None;
        config.bond_rotation = None;
        config.scheduler_zero_spend = self.scheduled;
        Ok(config)
    }
}

pub(super) struct DeviceContinuation {
    pub(super) app: crate::ProfileApp,
    pub(super) id: String,
}
impl DeviceContinuation {
    fn stop(&self) -> Arc<std::sync::atomic::AtomicBool> {
        let store = self.app.state::<EmberWorkflowStore>();
        let control = store.0.lock_or_recover();
        control.cancel.clone()
    }
}
impl Continuation for DeviceContinuation {
    fn snapshot(&self) -> Result<EmberWorkflow, String> {
        check(&self.app, &self.id)
    }
    fn save(&mut self, expected: EmberStage, workflow: EmberWorkflow) -> Result<(), String> {
        let store = self.app.state::<EmberWorkflowStore>();
        let mut control = store.0.lock_or_recover();
        if control.cancel.load(Ordering::Relaxed)
            || control
                .current
                .as_ref()
                .is_none_or(|w| w.id != self.id || w.stage != expected)
        {
            return Err("种火流程已停止或本步骤已处理".into());
        }
        write_json_atomic(&path(&self.app), &Some(&workflow), "种火流程")?;
        control.working = workflow.stage.active();
        control.current = Some(workflow.clone());
        drop(control);
        let _ = self.app.emit("cn-ember-workflow", workflow);
        Ok(())
    }
    async fn restore(&mut self, target: EmberTarget) -> Result<(), String> {
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        self.snapshot()?;
        restore_cn_ember_target(self.app.clone(), target, self.stop())
            .await
            .map(|_| ())
    }
    async fn prepare(&mut self, goal: u32, max_cards: usize) -> Result<Option<EmberBatch>, String> {
        prepare_cn_ember_batch_limited(self.app.clone(), goal, max_cards).await
    }
    async fn readback(&mut self, target: EmberTarget, goal: u32) -> Result<EmberTarget, String> {
        read_cn_ember_after_batch(self.app.clone(), target, goal, None, self.stop())
            .await
            .map(|read| read.target)
    }
    async fn refill(&mut self, workflow: EmberWorkflow) -> Result<FarmOutcome, String> {
        self.snapshot()?;
        let config = workflow.refill_config()?;
        let start = super::continuation_start(config, |id| super::read_config_snapshot(&self.app, id))?;
        let global = self.app.global().clone();
        let cache = tauri::Manager::state::<crate::commands::quest_guide::QuestGuideCache>(&global);
        enter_cn_ember_quest(
            self.app.clone(),
            cache,
            workflow.quest_id,
            workflow.expected_ap,
        )
        .await?;
        self.snapshot()?;
        let route_token = farming_route_token(&self.app, workflow.quest_id)?;
        launch_continuation_battle(self.app.clone(), self.id.clone(), start, route_token)?;
        Ok(FarmOutcome::Scheduled)
    }
    async fn apply(&mut self, batch: EmberBatch) -> Result<String, String> {
        let cancel = self
            .app
            .state::<EmberWorkflowStore>()
            .0
            .lock_or_recover()
            .cancel
            .clone();
        let result = apply_cn_ember_batch_cancellable(self.app.clone(), batch, cancel).await;
        if let Err(error) = &result {
            fail(&self.app, &self.id, error.clone());
        }
        result
    }
    fn failed(&mut self, error: &str) {
        fail(&self.app, &self.id, error.into());
    }
    fn apply_finished(&mut self) {
        let store = self.app.state::<EmberWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        if state
            .current
            .as_ref()
            .is_some_and(|w| w.id == self.id && w.stage == EmberStage::Stopped)
        {
            state.working = false;
        }
    }
}

pub(super) fn farming_route_token(
    app: &crate::ProfileApp,
    quest_id: u32,
) -> Result<Option<String>, String> {
    let route = cn_bond_workflow::get_pending_bond_route(app.clone())?
        .filter(|route| route.quest_id == quest_id)
        .ok_or("刚定位的种火关卡已变化，请重新开始")?;
    Ok(Some(route.token))
}
fn launch_continuation_battle(
    app: crate::ProfileApp,
    id: String,
    start: BattleStart,
    route_token: Option<String>,
) -> Result<(), String> {
    let completion_id = id.clone();
    let done: BattleCompletion = Box::new(move |app, run| {
        tauri::async_runtime::spawn(async move {
            if let Err(error) = after_battle(app.clone(), completion_id.clone(), run).await {
                fail(&app, &completion_id, error);
            }
        });
    });
    let run_id =
        start_battle_with_completion(&app, start, Some(done), route_token)?;
    let run = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();
    if run.team_verification.lock_or_recover().run_id() != run_id {
        return Err("运行中的战斗已变化".into());
    }
    let store = app.state::<EmberWorkflowStore>();
    let mut control = store.0.lock_or_recover();
    if control.cancel.load(Ordering::Relaxed) {
        run.cancel.store(true, Ordering::Relaxed);
    }
    control.battle = Some(run);
    Ok(())
}
pub(super) async fn after_battle(
    app: crate::ProfileApp,
    id: String,
    run: Arc<BattleRunHandle>,
) -> Result<(), String> {
    let workflow = check(&app, &id)?;
    let run_id = run.team_verification.lock_or_recover().run_id().to_owned();
    if !run.cancel.load(Ordering::Relaxed) && !run.stop_after_current.load(Ordering::Relaxed) {
        if let Some((ticket, completed)) = cn_bond_workflow::pending_for_run(&app, &run_id)? {
            let next = pause_for_bond(workflow.clone(), ticket, completed)?;
            DeviceContinuation { app, id }.save(EmberStage::Farming, next)?;
            return Ok(());
        }
    }
    let completed = workflow
        .completed_runs
        .saturating_add(run.progress.lock_or_recover().completed_runs);
    if !finished_normally(
        &run.state.lock_or_recover(),
        completed,
        workflow.runs,
        run.cancel.load(Ordering::Relaxed),
        run.stop_after_current.load(Ordering::Relaxed),
    ) {
        return Err("补刷已停止或未完成指定场数，后续强化已停止".into());
    }
    continue_farming(&mut DeviceContinuation { app, id }, completed).await
}
