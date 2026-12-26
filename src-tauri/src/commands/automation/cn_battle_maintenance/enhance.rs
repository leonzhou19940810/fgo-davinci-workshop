//! CN inventory relief is a separate transaction after releasing the Battle
//! lease. Only a desktop run with a verified return route may request it.
use super::*;
use crate::models::{EmberTarget, InventoryEnhanceSettings};
use std::sync::atomic::AtomicBool;
use tauri::async_runtime::block_on;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PendingBatch {
    index: usize,
    batch: EmberBatch,
    held: u64,
}

fn authorization(task: &MaintenanceTask) -> Result<&InventoryEnhanceSettings, String> {
    let c = &task.config;
    if !c.inventory_enhance
        || c.scheduler_zero_spend
        || c.chapter_clear
        || c.story_clear
        || c.rank_up_quest.is_some()
        || c.interlude.is_some()
        || c.project_id != task.project.id
    {
        return Err("本次任务未授权满仓自动强化，已暂停".into());
    }
    if task
        .route
        .as_ref()
        .is_none_or(|route| route.ember || !route.belongs_to_device(&task.serial))
    {
        return Err("未绑定可返回的刷本关卡，已暂停，未消耗种火或 QP".into());
    }
    if task.pending_digest_batch.is_some()
        || task.summary.needs_verification
        || task.purchase.is_some()
        || task.rotation_record.is_some()
        || task.pending_auto_dreamfire_workflow_id.is_some()
        || task.active_bond_workflow_id.is_some()
    {
        return Err("上一次操作仍待核对，未开始新的强化".into());
    }
    if task.summary.remaining_runs == Some(0) {
        return Err("原定场数已完成，无需强化".into());
    }
    let policy = task
        .project
        .inventory_enhance
        .as_ref()
        .ok_or("未设置满仓自动强化")?;
    policy.validate_for(&task.serial)?;
    Ok(policy)
}

fn stage(task: &mut MaintenanceTask) -> Result<(), String> {
    let limit = authorization(task)?.max_triggers;
    // The live run id is internal and serde(skip) on RunConfig. Verify it
    // here; a journal reread uses the durable task id + the bound run handle.
    if task.config.maintenance_id.as_ref() != Some(&task.summary.id)
        || task.summary.phase != MaintenancePhase::Running
    {
        return Err("刷本状态已变化，未触发满仓强化".into());
    }
    if task
        .last_enhance_at
        .is_some_and(|n| n >= task.summary.completed_runs)
    {
        return Err("刚强化过，未完成新战斗就再次满仓，请手动检查仓库".into());
    }
    if task.summary.enhance_triggers >= limit {
        return Err(format!(
            "已达到本任务满仓强化上限（{limit} 次），请手动清理"
        ));
    }
    task.restock_requested = false;
    task.last_enhance_at = Some(task.summary.completed_runs);
    task.summary.enhance_triggers += 1;
    task.summary.phase = MaintenancePhase::EnhancePending;
    task.summary.message = "从者背包已满，准备按目标顺序使用种火".into();
    Ok(())
}

pub(crate) fn request_inventory_enhance(
    app: &crate::ProfileApp,
    config: &RunConfig,
    completed: u32,
    usage: &crate::runner::BattleRunApRecoveryUsage,
) -> Result<(), String> {
    if !config.inventory_enhance
        || config.scheduler_zero_spend
        || *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn
    {
        return Err("当前任务未授权满仓自动强化".into());
    }
    locked(app, |s| {
        if Some(&s.summary.id) != config.maintenance_id.as_ref()
            || s.serial != selected_serial(app)?
            || !s.config.inventory_enhance
            || s.config.scheduler_zero_spend
            || s.config.project_id != config.project_id
            || s.summary.phase != MaintenancePhase::Running
        {
            return Err("刷本任务、授权或设备已变化，未开始强化".into());
        }
        s.record_progress(config, completed, usage);
        stage_and_save(app, s)
    })
}

pub(super) fn stage_and_save(
    app: &crate::ProfileApp,
    s: &mut MaintenanceTask,
) -> Result<(), String> {
    let result = stage(s);
    if let Err(message) = &result {
        s.summary.phase = MaintenancePhase::Paused;
        s.summary.message = message.clone();
    }
    save(app, s)?;
    result
}

trait Game {
    fn check(&self, task: &MaintenanceTask) -> Result<(), String>;
    fn restore(&mut self, target: &EmberTarget) -> Result<(), String>;
    fn prepare(
        &mut self,
        target: &EmberTarget,
        preserve: bool,
    ) -> Result<Option<EmberBatch>, String>;
    fn balance(&mut self, batch: &EmberBatch, reserve: u64) -> Result<u64, String>;
    fn persist(&mut self, task: &MaintenanceTask) -> Result<(), String>;
    fn submit(&mut self, intent: &PendingBatch) -> Result<(), String>;
    fn readback(&mut self, previous: &EmberTarget) -> Result<EmberTarget, String>;
    fn renew(
        &mut self,
        index: usize,
        previous: &EmberTarget,
        next: &EmberTarget,
    ) -> Result<(), String>;
}

fn drive(task: &mut MaintenanceTask, game: &mut impl Game) -> Result<(), String> {
    let policy = authorization(task)?.clone();
    if task.summary.phase != MaintenancePhase::EnhancePending
        || task.summary.enhance_triggers == 0
        || task.summary.enhance_triggers > policy.max_triggers
        || task.last_enhance_at != Some(task.summary.completed_runs)
    {
        return Err("没有本轮的满仓强化请求，不会重复提交".into());
    }
    let mut selected = None;
    for batch_no in 0..policy.max_batches {
        game.check(task)?;
        let (index, target) = authorization(task)?
            .targets
            .iter()
            .enumerate()
            .find(|(_, t)| t.current < t.cap)
            .map(|(i, t)| (i, t.clone()))
            .ok_or("所有目标均已到达当前等级上限，请更新满仓强化队列")?;
        if selected != Some(index) {
            game.restore(&target)?;
            selected = Some(index);
        }
        game.check(task)?;
        let Some(batch) = game.prepare(&target, policy.preserve_five_star)? else {
            if batch_no == 0 {
                return Err(if policy.preserve_five_star {
                    "没有可用的四星种火，已保留五星种火"
                } else {
                    "没有可用的四星或五星种火，请手动清理从者背包"
                }
                .into());
            }
            break;
        };
        if !target.matches_batch(&batch)
            || batch.goal != target.cap
            || !(1..=20).contains(&batch.stars.len())
            || batch.experience == 0
            || !batch
                .stars
                .iter()
                .all(|&n| n == 4 || (!policy.preserve_five_star && n == 5))
            || batch.stars.iter().any(|&n| n != batch.stars[0])
        {
            return Err("从者、素材星级或数量与授权不符，未提交强化".into());
        }
        let held = game.balance(&batch, policy.min_qp_reserve)?;
        check_balance(held, batch.qp, policy.min_qp_reserve)?;
        game.check(task)?;
        let intent = PendingBatch { index, batch, held };
        task.summary.phase = MaintenancePhase::Paused;
        task.summary.message = format!("{} 的强化结果待核对，不会自动重复提交", target.servant);
        task.summary.needs_verification = true;
        task.pending_digest_batch = Some(intent.clone());
        game.persist(task)?;
        game.check(task)?;
        game.submit(&intent)?;
        game.check(task)?;
        let next = cn_ember_workflow::verified_readback(&target, game.readback(&target)?)?;
        game.check(task)?;
        let mut updated = task.clone();
        let local = updated
            .project
            .inventory_enhance
            .as_mut()
            .ok_or("满仓强化配置已丢失")?;
        local.targets[index] = next.clone();
        local.validate_for(&updated.serial)?;
        updated.pending_digest_batch = None;
        let summary = &mut updated.summary;
        summary.needs_verification = false;
        summary.enhanced_batches = summary.enhanced_batches.saturating_add(1);
        summary.enhanced_cards = summary
            .enhanced_cards
            .saturating_add(intent.batch.stars.len() as u64);
        summary.enhanced_qp = summary.enhanced_qp.saturating_add(intent.batch.qp);
        summary.phase = MaintenancePhase::EnhancePending;
        summary.message = format!(
            "已强化 {} 至 Lv.{}，本轮已核对 {} 批",
            next.servant,
            next.current,
            batch_no + 1
        );
        game.renew(index, &target, &next)?;
        game.persist(&updated)?;
        *task = updated;
    }
    game.check(task)?;
    if authorization(task)?
        .targets
        .iter()
        .all(|t| t.current >= t.cap)
    {
        return Err("队列中的从者均已到达当前等级上限，请更新强化目标".into());
    }
    task.summary.phase = MaintenancePhase::Returning;
    task.summary.message = "满仓强化已核对，准备返回原关卡".into();
    game.persist(task)
}

struct Native<'a> {
    app: &'a crate::ProfileApp,
    run: &'a Arc<BattleRunHandle>,
    stop: Arc<AtomicBool>,
    serial: String,
    project_id: String,
}
impl Game for Native<'_> {
    fn check(&self, task: &MaintenanceTask) -> Result<(), String> {
        runtime::check_run(self.app, self.run)?;
        if self.stop.load(Ordering::Acquire)
            || selected_serial(self.app)? != self.serial
            || self.run.team_verification.lock_or_recover().run_id() != task.run_id
            || *self.app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn
        {
            return Err("任务已停止或运行设备已变化，已停止强化".into());
        }
        let saved = read_projects(self.app)?
            .into_iter()
            .find(|p| p.id == self.project_id)
            .ok_or("强化队伍已删除，已停止强化")?;
        if saved.inventory_enhance != task.project.inventory_enhance {
            return Err("满仓强化设置已变化，请核对当前从者和素材".into());
        }
        Ok(())
    }
    fn restore(&mut self, target: &EmberTarget) -> Result<(), String> {
        let level = block_on(restore_cn_ember_target(
            self.app.clone(),
            target.clone(),
            self.stop.clone(),
        ))?;
        if level.current != target.current
            || level.cap != target.cap
            || level.remaining != Some(target.remaining)
        {
            return Err("强化目标等级或经验已变化，请重新记录".into());
        }
        Ok(())
    }
    fn prepare(&mut self, t: &EmberTarget, preserve: bool) -> Result<Option<EmberBatch>, String> {
        block_on(prepare_inventory_batch(
            self.app.clone(),
            t.cap,
            InventorySelection {
                serial: self.serial.clone(),
                preserve_five_star: preserve,
                cancelled: self.stop.clone(),
            },
        ))
    }
    fn balance(&mut self, batch: &EmberBatch, reserve: u64) -> Result<u64, String> {
        block_on(verify_inventory_balance(
            self.app.clone(),
            batch.clone(),
            self.serial.clone(),
            reserve,
            self.stop.clone(),
        ))
    }
    fn persist(&mut self, task: &MaintenanceTask) -> Result<(), String> {
        save(self.app, task)?;
        emit_automation_status(
            self.app,
            &self.run.state,
            "BattleMaintenance",
            &task.summary.message,
        );
        Ok(())
    }
    fn submit(&mut self, intent: &PendingBatch) -> Result<(), String> {
        block_on(apply_verified_batch(
            self.app.clone(),
            intent.batch.clone(),
            self.stop.clone(),
            Some((self.serial.clone(), intent.held)),
        ))?;
        Ok(())
    }
    fn readback(&mut self, t: &EmberTarget) -> Result<EmberTarget, String> {
        block_on(read_cn_ember_after_batch(
            self.app.clone(),
            t.clone(),
            t.cap,
            self.stop.clone(),
        ))
    }
    fn renew(&mut self, index: usize, old: &EmberTarget, next: &EmberTarget) -> Result<(), String> {
        crate::commands::projects::renew_inventory_target(
            self.app,
            &self.project_id,
            index,
            old,
            next,
        )
    }
}

pub(super) fn execute(
    app: &crate::ProfileApp,
    run: &Arc<BattleRunHandle>,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    locked(app, |task| {
        let mut game = Native {
            app,
            run,
            stop,
            serial: task.serial.clone(),
            project_id: task.project.id.clone(),
        };
        drive(task, &mut game)
    })
}

/// A human can close an unresolved intent after inspecting the game. Never
/// relaunch the run, replay the batch or guess its outcome on acknowledgement.
#[tauri::command]
pub(crate) fn acknowledge_cn_inventory_batch(
    app: crate::ProfileApp,
    id: String,
) -> Result<(), String> {
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let run = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();
    let _guard = claim_activity(&run)?;
    if !current_run(&app, &run) {
        return Err("运行状态已变化，请刷新后核对".into());
    }
    locked(&app, |s| {
        if s.summary.id != id
            || s.pending_digest_batch.is_none()
            || !s.summary.needs_verification
            || s.summary.phase != MaintenancePhase::Paused
        {
            return Err("未找到待核对的强化回执".into());
        }
        s.summary.phase = MaintenancePhase::Cancelled;
        s.summary.message = "已手动核对强化结果并结束任务，重新开始前请检查目标等级".into();
        s.pending_digest_batch = None;
        s.summary.needs_verification = false;
        save(&app, s)
    })
}

#[cfg(test)]
mod tests;
