//! Durable continuation for a battle stopped at a CN bond cap.
use super::*;
use crate::screen::BondLevelUpReadResult;
use crate::sync_util::MutexExt;
#[path = "cn_bond_game.rs"]
mod game;
mod runtime;
#[cfg(test)]
mod tests;
mod transaction;
use crate::models::AutoDreamfireSettings;
use crate::storage::{open_lock_file, read_json_or_default, write_json_atomic};
use runtime::execute;
pub(crate) use runtime::execute_auto_dreamfire;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;
pub(crate) use transaction::auto_eligible;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BondRoute {
    /// A quotation is not evidence that AP/pods have been spent or support reached.
    #[serde(default)]
    pub awaiting_entry: bool,
    #[serde(default)]
    pub token: String,
    pub quest_id: u32,
    pub ap: u32,
    pub title: String,
    pub ember: bool,
    #[serde(default)]
    pub activity: Option<ActivityReturn>,
    /// The tap on this quest just opened the refill dialog. True only for the
    /// battle that takes this token, never for a stored or reused route.
    #[serde(default)]
    pub refill_dialog: bool,
    serial: String,
    entered_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActivityReturn {
    pub storm_pods: u32,
    pub kind: String,
}

impl BondRoute {
    pub(super) fn belongs_to_device(&self, serial: &str) -> bool {
        !serial.is_empty() && self.serial == serial
    }

    pub(super) fn zero_pod_raid_preview(&self) -> bool {
        self.awaiting_entry
            && self
                .activity
                .as_ref()
                .is_some_and(|a| a.kind == "raid" && a.storm_pods == 0)
    }

    pub(crate) fn is_raid(&self) -> bool {
        !self.awaiting_entry && self.activity.as_ref().is_some_and(|a| a.kind == "raid")
    }
}

pub(crate) fn remember_activity_route(
    app: &crate::ProfileApp,
    quest: &crate::commands::quest_guide::ActivityQuest,
    refill_dialog: bool,
) -> Result<(), String> {
    remember_activity_location(app, quest, false, refill_dialog)
}

pub(crate) fn remember_activity_preview(
    app: &crate::ProfileApp,
    quest: &crate::commands::quest_guide::ActivityQuest,
) -> Result<(), String> {
    remember_activity_location(app, quest, true, false)
}

fn remember_activity_location(
    app: &crate::ProfileApp,
    quest: &crate::commands::quest_guide::ActivityQuest,
    awaiting_entry: bool,
    refill_dialog: bool,
) -> Result<(), String> {
    let serial = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone()
        .ok_or("未选择ADB设备")?;
    write_json_atomic(
        &root(app).join("last-quest.json"),
        &Some(BondRoute {
            awaiting_entry,
            token: uuid::Uuid::new_v4().to_string(),
            quest_id: quest.quest_id,
            ap: quest.ap,
            title: quest.title.clone(),
            ember: false,
            activity: Some(ActivityReturn {
                storm_pods: quest.storm_pods,
                kind: quest.kind.clone(),
            }),
            refill_dialog,
            serial,
            entered_at: now(),
        }),
        "活动关卡返回位置",
    )
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn root(app: &crate::ProfileApp) -> PathBuf {
    crate::paths::profile_data_dir(app).join("workflows")
}

pub(crate) fn remember_route(
    app: &crate::ProfileApp,
    quest_id: u32,
    ap: u32,
    title: &str,
    ember: bool,
) -> Result<(), String> {
    let serial = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone()
        .ok_or("未选择 ADB 设备")?;
    write_json_atomic(
        &root(app).join("last-quest.json"),
        &Some(BondRoute {
            awaiting_entry: false,
            token: uuid::Uuid::new_v4().to_string(),
            quest_id,
            ap,
            title: title.into(),
            ember,
            activity: None,
            refill_dialog: false,
            serial,
            entered_at: now(),
        }),
        "关卡返回位置",
    )
}

#[tauri::command]
pub(crate) fn get_pending_bond_route(app: crate::ProfileApp) -> Result<Option<BondRoute>, String> {
    let route: Option<BondRoute> =
        read_json_or_default(&root(&app).join("last-quest.json"), "关卡返回位置")?;
    let serial = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone();
    Ok(route.filter(|r| !r.token.is_empty() && Some(&r.serial) == serial.as_ref()))
}
fn bind_route(
    route: Option<BondRoute>,
    serial: Option<&str>,
    token: Option<&str>,
) -> Result<Option<BondRoute>, String> {
    let Some(token) = token else {
        return Ok(None);
    };
    route
        .filter(|r| !token.is_empty() && r.token == token && Some(r.serial.as_str()) == serial)
        .map(Some)
        .ok_or_else(|| "关卡绑定已变化，请重新核对本次关卡后开始".into())
}
pub(crate) fn take_route(
    app: &crate::ProfileApp,
    token: Option<&str>,
) -> Result<Option<BondRoute>, String> {
    route_for_use(app, token, None)
}

pub(super) fn route_for_use(
    app: &crate::ProfileApp,
    token: Option<&str>,
    starting: Option<&RunConfig>,
) -> Result<Option<BondRoute>, String> {
    let path = root(app).join("last-quest.json");
    let serial = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone();
    read_bound_route(&path, serial.as_deref(), token, starting)
}

fn read_bound_route(
    path: &Path,
    serial: Option<&str>,
    token: Option<&str>,
    starting: Option<&RunConfig>,
) -> Result<Option<BondRoute>, String> {
    let lock = open_lock_file(&path.with_extension("lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let route = bind_route(read_json_or_default(path, "关卡返回位置")?, serial, token)?;
    if let Some(config) = starting {
        cn_battle_maintenance::preview_entry(config, route.as_ref())?;
        // This quotation is replaced only by the verified arrival receipt.
        // Catalog, device and team preflight errors must leave it retryable.
        if route.as_ref().is_some_and(BondRoute::zero_pod_raid_preview) {
            return Ok(route);
        }
    }
    write_json_atomic(path, &Option::<BondRoute>::None, "关卡返回位置")?;
    Ok(route)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum BondPhase {
    AwaitingPreview,
    AwaitingApproval,
    Submitted,
    Opened,
    Resuming,
    Finished,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BondQuote {
    pub servant: String,
    pub level: u32,
    pub previous_cap: u32,
    pub next_cap: u32,
    pub lanterns: u32,
    pub owned_lanterns: u32,
    pub qp: u64,
    pub owned_qp: u64,
    pub portrait: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum BondTicketOrigin {
    #[default]
    LegacyUnknown,
    Ordinary,
    ChapterClear,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BondWorkflow {
    /// Computed from the live journal lock, never trusted after a restart.
    #[serde(skip_deserializing)]
    pub executing: bool,
    /// Computed on read when an unprovable pre-v0.38.5 ticket matches a paused
    /// or interrupted legacy chapter workflow; never persisted on disk.
    #[serde(skip_deserializing, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_chapter_suspect: bool,
    /// Set only by a successful return from the battle adapter, never on load.
    #[serde(skip)]
    resume_started: bool,
    pub id: String,
    #[serde(default)]
    pub origin: BondTicketOrigin,
    #[serde(default)]
    pub run_id: String,
    #[serde(default)]
    pub ember_workflow_id: Option<String>,
    #[serde(default)]
    pub maintenance_id: Option<String>,
    #[serde(default)]
    pub auto_policy: Option<AutoDreamfireSettings>,
    #[serde(default)]
    pub servant_id: Option<u32>,
    #[serde(default)]
    pub prior_used_for_servant: u32,
    #[serde(default)]
    pub prior_used_in_task: u32,
    /// Set in the same write as Submitted. A manual approval after a failed
    /// preflight must not be reported as an automatic spend.
    #[serde(default)]
    pub auto_submitted: bool,
    pub phase: BondPhase,
    pub servant: String,
    pub level: u32,
    pub completed_runs: u32,
    pub remaining_runs: Option<u32>,
    pub quote: Option<BondQuote>,
    pub message: String,
    pub route: Option<BondRoute>,
    // Backend journal provenance survives serde even though RunConfig skips it.
    #[serde(default)]
    scheduled: bool,
    #[serde(with = "journal_config")]
    config: RunConfig,
}

// RunConfig deliberately ignores chapterClear on IPC. Only the private
// journal may restore this provenance, including on subsequent rewrites.
mod journal_config {
    use super::*;

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Stored<T> {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        chapter_clear: bool,
        #[serde(flatten)]
        config: T,
    }

    pub(super) fn serialize<S: serde::Serializer>(
        config: &RunConfig,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        Stored {
            chapter_clear: config.chapter_clear,
            config,
        }
        .serialize(s)
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<RunConfig, D::Error> {
        let mut stored = Stored::<RunConfig>::deserialize(d)?;
        stored.config.chapter_clear = stored.chapter_clear;
        Ok(stored.config)
    }
}

/// Managed Tauri state retaining legacy markerless chapter-suspect ticket IDs
/// per journal path until explicitly resolved or replaced, avoiding mutable statics.
#[derive(Default)]
pub(crate) struct LegacyBondTicketSuspects(Mutex<std::collections::HashSet<(PathBuf, String)>>);

impl LegacyBondTicketSuspects {
    fn contains(&self, file: &Path, id: &str) -> bool {
        self.0
            .lock_or_recover()
            .contains(&(file.to_path_buf(), id.to_owned()))
    }

    fn insert(&self, file: &Path, id: &str) {
        self.0
            .lock_or_recover()
            .insert((file.to_path_buf(), id.to_owned()));
    }

    fn remove(&self, file: &Path, id: &str) {
        self.0
            .lock_or_recover()
            .remove(&(file.to_path_buf(), id.to_owned()));
    }

    fn sync_saved(&self, file: &Path, state: &BondWorkflow) {
        self.0.lock_or_recover().retain(|(p, id)| {
            p != file
                || (id == &state.id
                    && state.origin == BondTicketOrigin::LegacyUnknown
                    && matches!(
                        state.phase,
                        BondPhase::AwaitingPreview | BondPhase::AwaitingApproval
                    ))
        });
    }
}

fn reconcile_chapter_ticket(
    file: &Path,
    ticket: &mut BondWorkflow,
    suspects: &LegacyBondTicketSuspects,
) -> Result<bool, String> {
    ticket.legacy_chapter_suspect = false;
    if matches!(ticket.phase, BondPhase::Finished | BondPhase::Cancelled)
        || ticket.origin != BondTicketOrigin::LegacyUnknown
    {
        suspects.remove(file, &ticket.id);
    }
    if ticket.executing
        || !matches!(
            ticket.phase,
            BondPhase::AwaitingPreview | BondPhase::AwaitingApproval
        )
    {
        return Ok(false);
    }
    if ticket.config.chapter_clear || ticket.origin == BondTicketOrigin::ChapterClear {
        ticket.origin = BondTicketOrigin::ChapterClear;
        ticket.config.chapter_clear = true;
        ticket.phase = BondPhase::Cancelled;
        ticket.message = "0 AP 首通清理不使用梦火续刷，已自动关闭".into();
        save_with_suspects(file, ticket, suspects)?;
        return Ok(true);
    }
    if ticket.origin == BondTicketOrigin::Ordinary {
        return Ok(false);
    }
    if suspects.contains(file, &ticket.id) {
        ticket.legacy_chapter_suspect = true;
        return Ok(false);
    }
    // Pre-v0.38.5 journals lacked explicit origin provenance. Never auto-cancel
    // an unprovable ticket on disk (it could belong to an ordinary 1-run battle);
    // only suppress auto-preview and surface a manual-close hint.
    let suspect = ticket.route.as_ref().is_some_and(|route| {
        !route.ember
            && route.activity.is_none()
            && !route.token.is_empty()
            && ticket.maintenance_id.is_none()
            && ticket.ember_workflow_id.is_none()
            && ticket.auto_policy.is_none()
            && !ticket.config.repeat_mission
            && ticket.config.verify_skill_activation
            && ticket.config.stop_on_bond_max_level
            && ticket.config.ap_recovery_items.is_empty()
            && !ticket.config.use_teapot
            && !ticket.config.use_storm_pod
            && ticket.config.storm_pod_restock.is_none()
            && ticket.config.bond_rotation.is_none()
            && ticket.config.auto_dreamfire.is_none()
            && ticket.config.max_mission_runs == Some(1)
            && ticket.completed_runs == 1
            && ticket.remaining_runs == Some(0)
            && file.parent().and_then(Path::parent).is_some_and(|root| {
                super::cn_chapter_clear::matches_pending_bond_route(
                    root,
                    &ticket.config.project_id,
                    &route.serial,
                    route.quest_id,
                    route.ap,
                    &route.title,
                )
            })
    });
    if suspect {
        suspects.insert(file, &ticket.id);
        ticket.legacy_chapter_suspect = true;
    }
    Ok(false)
}

fn preserve_recovery_budget(
    config: &mut RunConfig,
    usage: &crate::runner::BattleRunApRecoveryUsage,
) {
    let limits = &mut config.ap_recovery_limits;
    limits.rainbow = limits.rainbow.map(|n| n.saturating_sub(usage.rainbow));
    limits.gold = limits.gold.map(|n| n.saturating_sub(usage.gold));
    limits.silver = limits.silver.map(|n| n.saturating_sub(usage.silver));
    limits.bronze = limits.bronze.map(|n| n.saturating_sub(usage.bronze));
    limits.copper = limits.copper.map(|n| n.saturating_sub(usage.copper));
}

const JOURNAL: &str = "bond.json";

fn path(app: &crate::ProfileApp) -> PathBuf {
    root(app).join(JOURNAL)
}
/// The saved ticket as it is, without settling or closing it.
pub(super) fn read_dock_history(profile: &Path) -> Result<Option<BondWorkflow>, String> {
    read_json_or_default(&profile.join("workflows").join(JOURNAL), "梦火续刷")
}
fn save(path: &Path, state: &BondWorkflow) -> Result<(), String> {
    if state.resume_started {
        super::cn_battle_maintenance::record_dreamfire_resume(path, state)?;
    }
    let mut disk = state.clone();
    disk.legacy_chapter_suspect = false;
    write_json_atomic(path, &Some(&disk), "梦火续刷")
}

fn save_with_suspects(
    path: &Path,
    state: &BondWorkflow,
    suspects: &LegacyBondTicketSuspects,
) -> Result<(), String> {
    save(path, state)?;
    suspects.sync_saved(path, state);
    Ok(())
}

pub(crate) fn capture_bond_stop(
    app: &crate::ProfileApp,
    config: &RunConfig,
    completed: u32,
    read: &BondLevelUpReadResult,
    route: Option<BondRoute>,
    usage: &crate::runner::BattleRunApRecoveryUsage,
) -> Result<(), String> {
    capture_stop(app, config, completed, read, route, usage, None)
}

pub(crate) fn capture_auto_bond_stop(
    app: &crate::ProfileApp,
    config: &RunConfig,
    completed: u32,
    read: &BondLevelUpReadResult,
    route: Option<BondRoute>,
    usage: &crate::runner::BattleRunApRecoveryUsage,
    servant_id: u32,
) -> Result<(), String> {
    capture_stop(app, config, completed, read, route, usage, Some(servant_id))
}

fn ensure_capture_allowed(config: &RunConfig) -> Result<(), String> {
    if config.chapter_clear {
        return Err("0 AP 首通清理不使用梦火续刷".into());
    }
    Ok(())
}

fn capture_stop(
    app: &crate::ProfileApp,
    config: &RunConfig,
    completed: u32,
    read: &BondLevelUpReadResult,
    route: Option<BondRoute>,
    usage: &crate::runner::BattleRunApRecoveryUsage,
    servant_id: Option<u32>,
) -> Result<(), String> {
    ensure_capture_allowed(config)?;
    let level = read.bond_level_after.ok_or("未能核对牵绊等级")?;
    if !(10..15).contains(&level) {
        return Ok(());
    }
    let servant = read
        .servant_name_matched
        .as_ref()
        .filter(|n| !n.is_empty())
        .ok_or("未能核对满绊从者名称")?;
    let run_id = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .team_verification
        .lock_or_recover()
        .run_id()
        .to_owned();
    let mut resumed_config = config.clone();
    preserve_recovery_budget(&mut resumed_config, usage);
    let mut state = BondWorkflow {
        executing: false,
        legacy_chapter_suspect: false,
        resume_started: false,
        origin: BondTicketOrigin::Ordinary,
        auto_policy: None,
        servant_id,
        prior_used_for_servant: 0,
        prior_used_in_task: 0,
        auto_submitted: false,
        id: uuid::Uuid::new_v4().to_string(),
        ember_workflow_id: super::cn_ember_workflow::active_ember_workflow_for_run(app, &run_id)?,
        maintenance_id: config.maintenance_id.clone(),
        run_id,
        phase: BondPhase::AwaitingPreview,
        servant: servant.clone(),
        level,
        completed_runs: completed,
        remaining_runs: config
            .max_mission_runs
            .map(|max| max.saturating_sub(completed)),
        quote: None,
        message: "已保存满绊从者和原任务，等待核对梦火预览".into(),
        route,
        scheduled: config.scheduler_zero_spend,
        config: resumed_config,
    };
    let file = path(app);
    let suspects = app.global().state::<LegacyBondTicketSuspects>();
    store_capture(
        &file,
        |old| reconcile_resume(app, old, true).map(|_| ()),
        || {
            if let Some(id) = servant_id {
                return super::cn_battle_maintenance::bind_dreamfire(app, &mut state, id, |s| {
                    save_with_suspects(&file, s, suspects.inner())
                });
            }
            save_with_suspects(&file, &state, suspects.inner())
        },
    )
}

// Reconcile and replace under one lock. An opened manual receipt still owns
// the return route until its explicit cancellation or successful handoff.
fn store_capture(
    file: &Path,
    reconcile: impl FnOnce(&mut BondWorkflow) -> Result<(), String>,
    store: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let lock = open_lock_file(&file.with_extension("lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut previous: Option<BondWorkflow> = read_json_or_default(file, "梦火续刷")?;
    if let Some(old) = &mut previous {
        reconcile(old)?;
    }
    if previous.is_some_and(|p| {
        matches!(p.phase, BondPhase::Submitted | BondPhase::Opened | BondPhase::Resuming)
            || (p.auto_policy.is_some()
                && !matches!(p.phase, BondPhase::Finished | BondPhase::Cancelled))
    }) {
        return Err("上次梦火操作结果待核对，请先处理已保存的任务".into());
    }
    store()
}

/// Called only while holding the journal lock. An interrupted return has
/// already passed the Opened write and must never re-enter the spend path.
fn reconcile_resume(
    app: &crate::ProfileApp,
    state: &mut BondWorkflow,
    capturing_result: bool,
) -> Result<bool, String> {
    let suspects = app.global().state::<LegacyBondTicketSuspects>();
    if reconcile_chapter_ticket(&path(app), state, suspects.inner())? {
        return Ok(true);
    }
    if state.config.chapter_clear || state.phase != BondPhase::Resuming {
        return Ok(false);
    }
    let run = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();
    reconcile_return(&path(app), state, &run, capturing_result, suspects.inner())
}

fn reconcile_return(
    file: &Path,
    state: &mut BondWorkflow,
    run: &BattleRunHandle,
    capturing_result: bool,
    suspects: &LegacyBondTicketSuspects,
) -> Result<bool, String> {
    // A newly created idle runner has no battle history. Only the durable
    // receipt for the last bound segment can prove a launch after restart.
    let current = (!matches!(*run.state.lock_or_recover(), RunnerState::Idle))
        .then(|| run.team_verification.lock_or_recover().run_id().to_owned());
    if (!capturing_result || current.is_some())
        && super::cn_battle_maintenance::dreamfire_resumed(file, state, current.as_deref())?
    {
        state.phase = BondPhase::Finished;
        state.message = "已启动新一段战斗，已保留梦火开放记录".into();
        save_with_suspects(file, state, suspects)?;
        return Ok(true);
    }
    state.message = "梦火已开放，返回关卡时中断，请核对当前画面后继续".into();
    Ok(false)
}

#[tauri::command]
pub(crate) fn get_cn_bond_workflow(app: crate::ProfileApp) -> Result<Option<BondWorkflow>, String> {
    let file = path(&app);
    if !file.exists() {
        return Ok(None);
    }
    let lock = open_lock_file(&file.with_extension("lock")).map_err(|e| e.to_string())?;
    let executing = match lock.try_lock() {
        Ok(()) => false,
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(e) => return Err(e.to_string()),
    };
    let mut state: Option<BondWorkflow> = read_json_or_default(&file, "梦火续刷")?;
    if let Some(ticket) = &mut state {
        ticket.executing = executing;
        if !executing {
            reconcile_resume(&app, ticket, false)?;
        }
    }
    Ok(state)
}

#[tauri::command]
pub(crate) fn cancel_cn_bond_workflow(app: crate::ProfileApp, id: String) -> Result<(), String> {
    let file = path(&app);
    let lock = open_lock_file(&file.with_extension("lock")).map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|_| "梦火操作正在进行，请先停止设备操作".to_string())?;
    let mut state: BondWorkflow = read_json_or_default::<Option<BondWorkflow>>(&file, "梦火续刷")?
        .filter(|s| s.id == id)
        .ok_or("梦火任务已变化")?;
    if reconcile_resume(&app, &mut state, false)?
        || matches!(state.phase, BondPhase::Finished | BondPhase::Cancelled)
    {
        return Ok(());
    }
    transaction::close(&mut state, |s| {
        super::cn_battle_maintenance::cancel_dreamfire(&app, s)
    })?;
    save_with_suspects(
        &file,
        &state,
        app.global().state::<LegacyBondTicketSuspects>().inner(),
    )?;
    super::cn_ember_workflow::cancel_ember_after_bond(&app, &state.id)
}

#[tauri::command]
pub(crate) async fn prepare_cn_bond_workflow(
    app: crate::ProfileApp,
    id: String,
) -> Result<BondWorkflow, String> {
    execute(app, id, 0).await
}
#[tauri::command]
pub(crate) async fn apply_cn_bond_workflow(
    app: crate::ProfileApp,
    id: String,
    verify: bool,
) -> Result<BondWorkflow, String> {
    execute(app, id, if verify { 4 } else { 1 }).await
}
#[tauri::command]
pub(crate) async fn resume_cn_bond_workflow(
    app: crate::ProfileApp,
    id: String,
    manual_returned: Option<bool>,
) -> Result<BondWorkflow, String> {
    execute(
        app,
        id,
        if manual_returned.unwrap_or(false) {
            3
        } else {
            2
        },
    )
    .await
}

pub(crate) fn pending_for_run(
    app: &crate::ProfileApp,
    run_id: &str,
) -> Result<Option<(String, u32)>, String> {
    Ok(
        read_json_or_default::<Option<BondWorkflow>>(&path(app), "梦火续刷")?
            .filter(|s| {
                s.run_id == run_id && !matches!(s.phase, BondPhase::Finished | BondPhase::Cancelled)
            })
            .map(|s| (s.id, s.completed_runs)),
    )
}
