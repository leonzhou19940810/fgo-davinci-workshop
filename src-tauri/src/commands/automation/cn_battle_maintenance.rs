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

mod enhance;
mod purchase;
pub(crate) use enhance::*;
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
    EnhancePending,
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
    #[serde(default)]
    pub enhanced_batches: u32,
    #[serde(default)]
    pub enhanced_cards: u64,
    #[serde(default)]
    pub enhanced_qp: u64,
    #[serde(default)]
    pub enhance_triggers: u32,
    #[serde(default)]
    pub pending_enhancement: bool,
    pub needs_verification: bool,
    #[serde(default)]
    pub can_retry: bool,
}

/// The game refused a start because the chosen support no longer exists. It
/// has gone back to the terminal, after the daily reset with a login bonus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SupportGone {
    completed_runs: u32,
    times: u32,
}

const SUPPORT_GONE_LIMIT: u32 = 3;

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
    last_enhance_at: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    support_gone: Option<SupportGone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_digest_batch: Option<enhance::PendingBatch>,
    #[serde(default)]
    rotation_record: Option<serde_json::Value>,
    // Original servant by slot, until a verified formation replaces them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pending_successors: BTreeMap<String, u32>,
    /// Servants this task has swapped out for a full bond.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    retired_servants: BTreeSet<u32>,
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

fn journal_path(profile: &Path) -> PathBuf {
    profile.join("workflows").join(JOURNAL)
}
fn path(app: &crate::ProfileApp) -> PathBuf {
    journal_path(&crate::paths::profile_data_dir(app))
}
/// Only the summary, so a journal with an older task body still shows its card.
pub(super) fn read_dock_history(
    profile: &Path,
) -> Result<Option<BattleMaintenanceSummary>, String> {
    #[derive(Deserialize)]
    struct Journal {
        summary: BattleMaintenanceSummary,
    }
    Ok(
        read_json_or_default::<Option<Journal>>(&journal_path(profile), "刷本补给与轮换")?
            .map(|saved| saved.summary),
    )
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
    config.inventory_enhance
        || config.storm_pod_restock.as_ref().is_some_and(|s| s.enabled)
        || config.bond_rotation.as_ref().is_some_and(|s| s.enabled)
        || config.auto_dreamfire.as_ref().is_some_and(|s| s.enabled)
}

/// Apply an existing task's in-memory formation overlay after a replenishment
/// detour. Original saved parties and battle command documents are untouched.
pub(super) fn prepare_run(
    app: &crate::ProfileApp,
    config: &mut RunConfig,
    project: &mut Project,
    route: Option<BondRoute>,
    manual_retry: Option<&ManualRetry<'_>>,
) -> Result<Option<Arc<BattleRunHandle>>, String> {
    if config.chapter_clear
        || config.story_clear
        || config.rank_up_quest.is_some()
        || config.interlude.is_some()
    {
        config.auto_dreamfire = None;
        config.inventory_enhance = false;
    }
    if config.scheduler_zero_spend || route.as_ref().is_some_and(|r| r.ember) {
        config.inventory_enhance = false;
    }
    if let Some(policy) = config.auto_dreamfire.as_mut().filter(|p| p.enabled) {
        policy.validate_limits()?;
        if config.maintenance_id.is_none() {
            // Bind only the originally selected owned members. A later
            // rotation must never make a stale checkbox eligible.
            policy.whitelist_servant_ids.retain(|id| {
                project
                    .slots
                    .iter()
                    .any(|slot| slot.kind == "servant" && slot.servant_id == Some(*id))
            });
        }
    }
    let policy = config.auto_dreamfire.as_ref().filter(|s| s.enabled);
    if !enabled(config) {
        config.maintenance_id = None;
        return Ok(None);
    }
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("自动补购、羁绊轮换和自动梦火使用国服页面".into());
    }
    let serial = selected_serial(app)?;
    if config.inventory_enhance && config.maintenance_id.is_none() {
        project
            .inventory_enhance
            .as_ref()
            .ok_or("满仓自动强化未配置")?
            .validate_for(&serial)?;
    }
    let awaiting_entry = preview_entry(config, route.as_ref())?;
    if let Some(id) = config.maintenance_id.clone() {
        return locked(app, |state| {
            if state.summary.id != id
                || state.serial != serial
                || state.config.project_id != config.project_id
            {
                return Err("续刷任务、队伍或设备已变化".into());
            }
            if state.pending_digest_batch.is_some() {
                return Err("上次满仓强化结果待核对，不会重复提交".into());
            }
            if state.pending_auto_dreamfire_workflow_id.is_some() {
                return Err("请先在梦火卡片核对上次结果".into());
            }
            let current = app
                .state::<Mutex<RunnerHandle>>()
                .lock_or_recover()
                .current
                .clone();
            let previous = check_continuation(current, state, manual_retry)?;
            if state.summary.needs_verification && state.rotation_record.is_none() {
                return Err("上次购买或换人结果仍待核对".into());
            }
            *project = state.project.clone();
            config.auto_dreamfire = state.config.auto_dreamfire.clone();
            config.inventory_enhance &= state.config.inventory_enhance;
            apply_formation(config, project);
            state.restock_requested = awaiting_entry;
            state.segment_base = state.summary.completed_runs;
            state.config = config.clone();
            if route.is_some() {
                state.route = route;
            }
            save(app, state)?;
            Ok(previous)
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
                    | MaintenancePhase::EnhancePending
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
            remaining_runs: config.remaining_missions(0),
            purchased: 0,
            mana_prisms_spent: 0,
            purchase_limit: budget.map_or(0, |s| s.max_purchases),
            mana_prism_limit: budget.map_or(0, |s| u64::from(s.max_mana_prisms)),
            rotations: 0,
            rotation_advice: Default::default(),
            dreamfires_used: 0,
            dreamfire_limit: policy.map_or(0, |s| s.max_per_task),
            enhanced_batches: 0,
            enhanced_cards: 0,
            enhanced_qp: 0,
            enhance_triggers: 0,
            pending_enhancement: false,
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
        last_enhance_at: None,
        support_gone: None,
        pending_digest_batch: None,
        rotation_record: None,
        pending_successors: BTreeMap::new(),
        retired_servants: BTreeSet::new(),
        dreamfire_usage_by_servant: BTreeMap::new(),
        pending_auto_dreamfire_workflow_id: None,
        active_bond_workflow_id: None,
        resumed_run_id: None,
    };
    save(app, &state)?;
    Ok(None)
}

/// Only a pod preview needs a replenishment handoff. A zero-pod raid quote
/// is routed through the selected-activity ingress before starting the runner.
pub(crate) fn preview_entry(config: &RunConfig, route: Option<&BondRoute>) -> Result<bool, String> {
    if !route.is_some_and(|r| r.awaiting_entry && !r.zero_pod_raid_preview()) {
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
        || task.summary.enhance_triggers != 0
        || task.pending_digest_batch.is_some()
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
    inventory_full: bool,
) -> Result<(), String> {
    let Some(id) = config.maintenance_id.as_deref() else {
        if inventory_full {
            return Err("没有获授权的满仓强化任务".into());
        }
        return Ok(());
    };
    locked(app, |s| {
        if s.summary.id != id {
            return Err("补给任务已变化".into());
        }
        if inventory_full {
            if !route.awaiting_entry
                || !route.belongs_to_device(&s.serial)
                || s.serial != selected_serial(app)?
                || !s.config.inventory_enhance
                || s.config.scheduler_zero_spend
                || s.summary.phase != MaintenancePhase::Running
                || s.config.project_id != config.project_id
            {
                return Err("入场状态或授权已变化，未开始满仓强化".into());
            }
            s.per_run_pods = required_pods(config, Some(&route));
            s.route = Some(route);
            s.config = config.clone();
            return enhance::stage_and_save(app, s);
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
            "已绑定目标关卡，继续战斗流程"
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

/// A manual retry owns the current process's claim, but the saved segment
/// may belong to an earlier process. Keep both identities until installation.
pub(super) struct ManualRetry<'a> {
    claim: &'a MaintenanceActivityGuard,
    saved_run_id: &'a str,
}

impl ManualRetry<'_> {
    fn check(&self, current: &Arc<BattleRunHandle>, task: &MaintenanceTask) -> Result<(), String> {
        if !Arc::ptr_eq(current, &self.claim.0) || task.run_id != self.saved_run_id {
            return Err("续刷任务已变化".into());
        }
        Ok(())
    }
}

fn check_continuation(
    run: Arc<BattleRunHandle>,
    state: &MaintenanceTask,
    manual_retry: Option<&ManualRetry<'_>>,
) -> Result<Option<Arc<BattleRunHandle>>, String> {
    if state.summary.phase == MaintenancePhase::Cancelled {
        return Err("任务已停止，未自动续刷".into());
    }
    if let Some(retry) = manual_retry {
        retry.check(&run, state)?;
        return Ok(None);
    }
    // Only a live continuation inherits the prior worker's stop requests.
    if state.run_id.is_empty() || !run.maintenance_active.load(Ordering::Acquire) {
        return Ok(None);
    }
    if run.team_verification.lock_or_recover().run_id() != state.run_id {
        return Err("续刷任务已变化".into());
    }
    if run.cancel.load(Ordering::Acquire) || run.stop_after_current.load(Ordering::Acquire) {
        return Err("任务已停止，未自动续刷".into());
    }
    Ok(Some(run))
}

pub(super) fn bind_run(
    app: &crate::ProfileApp,
    id: &str,
    previous: Option<Arc<BattleRunHandle>>,
    manual_retry: Option<&ManualRetry<'_>>,
    run: Arc<BattleRunHandle>,
    started_by_mcp: bool,
) -> Result<battle::RunInstallation, String> {
    locked(app, |s| {
        if s.summary.id != id {
            return Err("补给任务已变化".into());
        }
        if s.summary.phase == MaintenancePhase::Cancelled {
            return Err("任务已停止，未自动续刷".into());
        }
        if previous
            .as_ref()
            .is_some_and(|prior| prior.team_verification.lock_or_recover().run_id() != s.run_id)
        {
            return Err("续刷任务已变化".into());
        }
        if !s.run_id.is_empty() {
            s.summary.phase = if s.restock_requested {
                MaintenancePhase::RestockPending
            } else {
                MaintenancePhase::Running
            };
            s.summary.message = "继续原任务".into();
        }
        let run_id = run.team_verification.lock_or_recover().run_id().to_owned();
        // Commit the binding only when the same continuation can be installed.
        let handle = app.state::<Mutex<RunnerHandle>>();
        let mut handle = handle.lock_or_recover();
        if let Some(retry) = manual_retry {
            retry.check(&handle.current, s)?;
        }
        s.run_id = run_id;
        battle::install_run(&mut handle, previous, run, started_by_mcp, || save(app, s))
    })
}
pub(crate) fn runtime_project(app: &crate::ProfileApp, id: &str) -> Result<Project, String> {
    read(app)?
        .filter(|s| s.summary.id == id)
        .map(|s| s.project)
        .ok_or("补给任务已变化".into())
}
pub(crate) fn rotation_check(
    app: &crate::ProfileApp,
    id: &str,
) -> Result<rotation::game::RotationCheck, String> {
    read(app)?
        .filter(|s| s.summary.id == id)
        .ok_or("轮换任务已变化")?
        .rotation_check()
}
pub(crate) fn persist_rotation(
    app: &crate::ProfileApp,
    id: &str,
    record: &rotation::RotationRecord,
) -> Result<(), String> {
    locked(app, |s| {
        if s.summary.id != id {
            return Err("轮换任务已变化".into());
        }
        s.stage_rotation(
            record,
            || read_projects(app),
            |project| rotation::protected_slots(app, project),
            |project, settings| {
                let mut choices = crate::commands::projects::autofill::rotation_choices(
                    app,
                    project,
                    record.plan.slot_index as usize,
                    settings,
                )?;
                Ok(std::iter::from_fn(|| choices.next())
                    .any(|(id, _)| id == record.plan.new_servant_id))
            },
            |state| save(app, state),
        )
    })
}

impl MaintenanceTask {
    fn rotation_check(&self) -> Result<rotation::game::RotationCheck, String> {
        Ok(rotation::game::RotationCheck {
            record: self.saved_rotation()?,
            scope: rotation::game::RotationScope::All,
            excluded: Default::default(),
            retired: self.retired_servants.clone(),
        })
    }

    fn saved_rotation(&self) -> Result<Option<rotation::RotationRecord>, String> {
        self.rotation_record
            .as_ref()
            .map(rotation::RotationRecord::deserialize)
            .transpose()
            .map_err(|e| format!("轮换回执无法读取：{e}"))
    }

    fn stage_rotation(
        &mut self,
        record: &rotation::RotationRecord,
        projects: impl FnOnce() -> Result<Vec<Project>, String>,
        protected_slots: impl FnOnce(&Project) -> Result<BTreeSet<String>, String>,
        autofill_candidate: impl FnOnce(
            &Project,
            &crate::models::BondRotationSettings,
        ) -> Result<bool, String>,
        persist: impl FnOnce(&Self) -> Result<(), String>,
    ) -> Result<(), String> {
        use rotation::RotationPhase;
        let plan = &record.plan;
        if record.phase == RotationPhase::Selecting {
            // execute_rotation reaches this edge only after proving Original.
            // Match the durable intent under the same lock as the Selecting write.
            if !self.saved_rotation()?.is_some_and(|planned| {
                planned.phase == RotationPhase::Planned
                    && planned.plan == *plan
                    && planned.before_signatures == record.before_signatures
            }) {
                return Err("待执行的轮换回执已变化，请重新核对".into());
            }
            let projects = projects()?;
            let saved = self.refresh_successor_list(&projects)?;
            let protected = protected_slots(&self.project)?;
            if let Err(error) = rotation::validate_planned_replacement(
                &self.project,
                plan,
                &self.config,
                saved,
                &protected,
                |settings| autofill_candidate(&self.project, settings),
            ) {
                self.rotation_record = None;
                self.summary.needs_verification = self.purchase.is_some();
                self.summary.rotation_advice.remove(&plan.slot_id);
                // A first TeamConfirm probe can discover a capped servant
                // without a preceding settlement. Keep that seat due on retry.
                if plan.target_bond_level == Some(15) {
                    self.pending_successors
                        .insert(plan.slot_id.clone(), plan.old_servant_id);
                }
                self.summary.phase = MaintenancePhase::Paused;
                self.summary.message = format!("原换人计划已取消，未选择候补：{error}");
                persist(self)?;
                return Err(self.summary.message.clone());
            }
        }
        if let Some(advice) = &plan.equipment_advice {
            self.summary
                .rotation_advice
                .insert(plan.slot_id.clone(), advice.clone());
        } else {
            self.summary.rotation_advice.remove(&plan.slot_id);
        }
        self.rotation_record = Some(serde_json::to_value(record).map_err(|e| e.to_string())?);
        self.summary.needs_verification = true;
        persist(self)
    }

    fn settle_rotation(
        &mut self,
        project: Project,
        rotations: u32,
        projects: impl FnOnce() -> Result<Vec<Project>, String>,
        protected_slots: impl FnOnce(&Project) -> Result<BTreeSet<String>, String>,
        persist: impl FnOnce(&Self) -> Result<(), String>,
    ) -> Result<(), String> {
        // One swapped out at a lower target can still come in for another seat.
        if let Some(record) = self.saved_rotation()?.filter(|_| rotations > 0) {
            if record.plan.source_bond.at_cap()? {
                self.retired_servants.insert(record.plan.old_servant_id);
            }
        }
        self.accept_formation(project);
        self.summary.rotations = self.summary.rotations.saturating_add(rotations);
        if self.rotation_record.take().is_none() {
            return persist(self);
        }
        self.summary.needs_verification = self.purchase.is_some();
        if self.config.auto_dreamfire.is_some() {
            self.refresh_successor_list(&projects()?)?;
        }
        let validation = self.recheck_successors(protected_slots);
        persist(self)?;
        validation
    }
}

pub(crate) fn commit_rotation(
    app: &crate::ProfileApp,
    id: &str,
    project: Project,
    rotations: u32,
) -> Result<Option<crate::models::AutoDreamfireSettings>, String> {
    let mut swap = None;
    let result = locked(app, |s| {
        if s.summary.id != id {
            return Err("轮换任务已变化".into());
        }
        if rotations > 0 {
            swap = Some((s.project.clone(), project.clone()));
        }
        s.settle_rotation(
            project,
            rotations,
            || read_projects(app),
            |project| rotation::protected_slots(app, project),
            |state| save(app, state),
        )?;
        Ok(s.config.auto_dreamfire.clone())
    });
    // The game already holds the new party, even when a later check failed.
    if let Some((before, after)) = swap {
        if let Err(error) = crate::commands::projects::follow_rotation(app, &before, &after) {
            // This task goes on with its own copy. Only the next one is affected.
            eprintln!("[rotation] 换人结果未写回保存的编队：{error}");
        }
    }
    result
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
            if r.kind == "raid" {
                r.storm_pods
            } else {
                r.storm_pods.max(u32::from(config.use_storm_pod))
            }
        })
}

pub(crate) fn checkpoint_pods(config: &RunConfig, route: Option<&BondRoute>, repeat: bool) -> u32 {
    if route.is_some_and(BondRoute::is_raid) && !repeat {
        return 0;
    }
    if repeat {
        required_pods(config, route)
    } else {
        u32::from(config.use_storm_pod)
    }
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
    /// A support may expire again, but not one after another without a battle.
    fn count_support_gone(&mut self) -> Result<(), String> {
        let completed_runs = self.summary.completed_runs;
        let times = self
            .support_gone
            .filter(|gone| gone.completed_runs == completed_runs)
            .map_or(1, |gone| gone.times + 1);
        if times > SUPPORT_GONE_LIMIT {
            return Err(format!(
                "连续 {SUPPORT_GONE_LIMIT} 次选到失效助战，请刷新助战列表后重试"
            ));
        }
        self.support_gone = Some(SupportGone {
            completed_runs,
            times,
        });
        Ok(())
    }

    /// Loading the terminal after a refused start is a new login.
    fn returns_from_refused_start(&self) -> bool {
        self.support_gone
            .is_some_and(|gone| gone.completed_runs == self.summary.completed_runs)
    }

    fn record_progress(
        &mut self,
        config: &RunConfig,
        completed: u32,
        usage: &crate::runner::BattleRunApRecoveryUsage,
    ) {
        self.summary.completed_runs = self.segment_base.saturating_add(completed);
        self.summary.remaining_runs = config.remaining_missions(completed);
        // A final checkpoint can follow a failed rotation. The journal may
        // already contain a newer successor list than this runner snapshot.
        let policy = self.config.auto_dreamfire.take();
        self.config = config.clone();
        self.config.auto_dreamfire = policy;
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
    request_gap(app, config, completed, usage, Gap::Restock)
}

/// A replacement was submitted but its result has not been confirmed.
pub(crate) fn replacement_unproven(app: &crate::ProfileApp, id: &str) -> Result<bool, String> {
    Ok(read(app)?.is_none_or(|s| s.summary.id != id || s.summary.needs_verification))
}

pub(crate) fn request_rotation(
    app: &crate::ProfileApp,
    config: &RunConfig,
    completed: u32,
    usage: &crate::runner::BattleRunApRecoveryUsage,
) -> Result<(), String> {
    request_gap(app, config, completed, usage, Gap::Rotation)
}

/// The start was refused, so nothing was spent. Enter the same quest again.
pub(crate) fn request_reentry(
    app: &crate::ProfileApp,
    config: &RunConfig,
    completed: u32,
    usage: &crate::runner::BattleRunApRecoveryUsage,
) -> Result<(), String> {
    request_gap(app, config, completed, usage, Gap::SupportGone)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Gap {
    Restock,
    Rotation,
    SupportGone,
}

fn request_gap(
    app: &crate::ProfileApp,
    config: &RunConfig,
    completed: u32,
    usage: &crate::runner::BattleRunApRecoveryUsage,
    gap: Gap,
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
        let remaining = config.remaining_missions(completed);
        if remaining == Some(0) {
            return Err("原定刷本场数已完成".into());
        }
        s.record_progress(config, completed, usage);
        if gap == Gap::SupportGone {
            s.count_support_gone()?;
        }
        s.summary.phase = MaintenancePhase::RestockPending;
        s.restock_requested = gap == Gap::Restock;
        s.summary.message = match gap {
            Gap::Restock => "风暴罐不足，准备按本次预算补购",
            Gap::Rotation => "结算后返回同关编队确认，核对满绊候补",
            Gap::SupportGone => "助战已失效，正在重新进入原关卡",
        }
        .into();
        save(app, s)
    })
}

#[tauri::command]
pub(crate) fn get_cn_battle_maintenance(
    app: crate::ProfileApp,
) -> Result<Option<BattleMaintenanceSummary>, String> {
    Ok(read(&app)?.map(|mut s| {
        let active = app
            .state::<Mutex<RunnerHandle>>()
            .lock_or_recover()
            .current
            .maintenance_active
            .load(Ordering::Acquire);
        let can_retry = retry_available(&app, &s);
        if !active && s.summary.phase == MaintenancePhase::EnhancePending {
            s.summary.phase = MaintenancePhase::Paused;
            s.summary.message =
                "满仓强化流程中断，未重新投喂，请检查当前强化页后结束本次任务".into();
        }
        s.summary.pending_enhancement =
            !active && s.pending_digest_batch.is_some() && s.summary.needs_verification;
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
    let claim = claim_activity(&previous)?;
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
        state.prepare_successors_for_retry(
            || read_projects(&app),
            |project| rotation::protected_slots(&app, project),
            |state| save(&app, state),
        )?;
        Ok(state.clone())
    })?;
    if retry_on_current_party(&task) {
        let mut config = task.config;
        config.maintenance_id = Some(id.clone());
        config.max_mission_runs = task.summary.remaining_runs;
        if task.route.is_none() {
            return battle::start_battle_transaction(
                &app,
                BattleStart::Desktop(config),
                None,
                None,
                None,
                Some(ManualRetry {
                    claim: &claim,
                    saved_run_id: &task.run_id,
                }),
            )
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
    // Read the binding and signal its owner under the installation lock.
    let handle = app.state::<Mutex<RunnerHandle>>();
    let handle = handle.lock_or_recover();
    let run = &handle.current;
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
    drop(handle);
    // When a transaction holds the journal lock, its watcher stops inputs and
    // leaves the last persisted receipt for a later read-only verification.
    match locked(&app, |s| {
        if s.summary.id != id {
            return Err("刷本任务已变化".into());
        }
        s.summary.phase = if s.purchase.is_some() {
            MaintenancePhase::Submitted
        } else if s.pending_digest_batch.is_some()
            || s.rotation_record.is_some()
            || s.pending_auto_dreamfire_workflow_id.is_some()
        {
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
    /// A listed servant reached 15 and the seat is on record for a successor.
    Successor,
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
    fn prepare_successors_for_retry(
        &mut self,
        projects: impl FnOnce() -> Result<Vec<Project>, String>,
        protected_slots: impl FnOnce(&Project) -> Result<BTreeSet<String>, String>,
        persist: impl FnOnce(&Self) -> Result<(), String>,
    ) -> Result<(), String> {
        // Outstanding purchase and formation receipts must be reconciled first.
        if self.pending_successors.is_empty()
            || self.purchase.is_some()
            || self.rotation_record.is_some()
            || self.summary.needs_verification
        {
            return Ok(());
        }
        if !retry_on_current_party(self) {
            // prepare_return refreshes after settling any shop receipt.
            return Ok(());
        }
        self.refresh_successor_list(&projects()?)?;
        let validation = self.recheck_successors(protected_slots);
        persist(self)?;
        validation
    }

    fn refresh_successor_list<'a>(
        &mut self,
        projects: &'a [Project],
    ) -> Result<&'a Project, String> {
        // Only the successor list is editable. Removing the saved policy also
        // revokes its list, without changing task budgets, whitelist or party.
        let saved = projects
            .iter()
            .find(|p| p.id == self.project.id)
            .ok_or("未找到原编队项目，无法核对候补")?;
        if let Some(policy) = &mut self.config.auto_dreamfire {
            policy.replacements = saved
                .auto_dreamfire
                .as_ref()
                .map(|p| p.replacements.clone())
                .unwrap_or_default();
        }
        Ok(saved)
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
            let named = crate::commands::catalog::cn_servants_named(name, &owned)?;
            let listed: Vec<_> = named
                .iter()
                .copied()
                .filter(|id| policy.whitelist_servant_ids.contains(id))
                .collect();
            // The reward page prints a name and no class. With two of that name in
            // the party nothing proves whose bond rose, so no lantern is spent.
            let id = match (named.as_slice(), listed.as_slice()) {
                ([id], _) => Some(*id),
                (_, []) => None,
                _ => {
                    return Err(format!(
                        "队伍里有两位「{name}」，升级页只写了名字，分不清是谁满绊，未自动使用梦火"
                    ))
                }
            };
            // Mash may use lanterns, but at 15 she keeps her seat.
            if let Some(id) = id.filter(|&id| level == 15 && id > 1 && listed.contains(&id)) {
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
                return Ok(BondHandling::Successor);
            }
            if let Some(id) = id.filter(|_| (10..15).contains(&level)) {
                let (individual, total) = self.dreamfire_counts(id);
                if cn_bond_workflow::auto_eligible(policy, id, individual, total).is_ok() {
                    return Ok(BondHandling::Dreamfire(id));
                }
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
