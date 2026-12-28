//! Automation IPC commands and startup plumbing.
//!
//! Battle and enhancement automation share the same startup shape: connect ADB,
//! start or reuse the CV sidecar, validate stream resolution, normalize touch
//! coordinates, and then hand control to the appropriate runner. This module
//! keeps that orchestration out of the Tauri builder module while preserving the
//! existing command names and event payloads.

use crate::sync_util::MutexExt;
use crate::adb;
use crate::battle_statistics::BattleRunRecorder;
use crate::commands::catalog::load_enhancement_target;
use crate::commands::debug;
use crate::commands::projects::{
    load_advanced_battle_scenes, load_battle_scenes, read_config_snapshot, read_projects,
};
use crate::commands::rank_up_quest::{apply_rank_up_quest_workflow, RankUpQuestCaptureState};
use crate::commands::runtime::{
    resolve_ce_assets_dir, resolve_mystic_code_assets_dir, resolve_scrcpy_jar,
    resolve_servant_assets_dir,
};
use crate::commands::settings::{AdbDeviceSettings, DebugSettings, RecognitionSettings};
use crate::craft_essence_enhancement_runner::{
    lifecycle_transition as ce_lifecycle_transition, server_supported as ce_server_supported,
    CraftEssenceEnhancementAutomationEvent, CraftEssenceEnhancementMode,
    CraftEssenceEnhancementRunner, CraftEssenceEnhancementRunnerHandle,
    CraftEssenceEnhancementRunnerState, LifecycleEvent as CeLifecycleEvent,
    EVENT_NAME as CE_EVENT_NAME,
};
use crate::device_operation::{AutomationKind, DeviceOperation, DeviceOperationCoordinator};
use crate::enhancement_runner::{
    enhancement_lifecycle_transition, server_supported as enhancement_server_supported,
    EnhancementAutomationEvent, EnhancementConfig, EnhancementLifecycleEvent, EnhancementRunner,
    EnhancementRunnerHandle, EnhancementRunnerState,
};
use crate::friend_point_summon_runner::{
    lifecycle_transition as friend_point_summon_lifecycle_transition,
    server_supported as friend_point_summon_server_supported, FriendPointSummonAutomationEvent,
    FriendPointSummonRunner, FriendPointSummonRunnerHandle, FriendPointSummonRunnerState,
    LifecycleEvent as FriendPointSummonLifecycleEvent,
    EVENT_NAME as FRIEND_POINT_SUMMON_EVENT_NAME,
};
use crate::models::ProjectRecognitionSettings;
use crate::operation_log::{self, DebugSource};
use crate::runner::{
    build_team_check_targets, grand_strategy, runner_lifecycle_transition, AutomationEvent,
    BattleRunHandle, LogLevel, RankUpQuestStartRequest, RunConfig, Runner, RunnerHandle,
    RunnerLifecycleEvent, RunnerState, TeamVerificationDecision, TeamVerificationReport,
};
use crate::screen;
use crate::server::Server;
use crate::{resolve_cv_config_paths, resolve_template_dirs};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

struct BattleRunFinishGuard {
    recorder: Option<BattleRunRecorder>,
    state: Arc<Mutex<RunnerState>>,
}

impl Drop for BattleRunFinishGuard {
    fn drop(&mut self) {
        let Some(recorder) = &self.recorder else {
            return;
        };
        recorder.finish(&self.state.lock_or_recover());
    }
}

pub(crate) fn spawn_configured_sidecar(
    app: &crate::ProfileApp,
    server: Server,
) -> Result<screen::SidecarClient, String> {
    let template_dirs = resolve_template_dirs(app, server);
    let cv_configs = resolve_cv_config_paths(app, server);
    screen::SidecarClient::spawn(app, &template_dirs, &cv_configs, server)
}

pub(crate) fn take_or_spawn_sidecar(
    app: &crate::ProfileApp,
    shared_sidecar: &debug::DebugSidecar,
    server: Server,
) -> Result<screen::SidecarClient, String> {
    if let Some(client) = shared_sidecar.0.lock_or_recover().take() {
        if client.is_healthy() && client.server() == server {
            client.touch_activity();
            eprintln!("[mash-cv] reusing cached sidecar");
            return Ok(client);
        }
        eprintln!(
            "[mash-cv] discarding cached sidecar (healthy={}, server={})",
            client.is_healthy(),
            client.server()
        );
    }
    spawn_configured_sidecar(app, server)
}

fn input_size_for_taps(adb_size: Option<(u32, u32)>, stream_size: (u32, u32)) -> (u32, u32) {
    let Some((adb_w, adb_h)) = adb_size else {
        return stream_size;
    };
    let (stream_w, stream_h) = stream_size;
    let adb_landscape = adb_w >= adb_h;
    let stream_landscape = stream_w >= stream_h;
    if adb_landscape == stream_landscape {
        (adb_w, adb_h)
    } else {
        (adb_h, adb_w)
    }
}

fn stream_mapping_debug_message(
    scope: &str,
    input_size: (u32, u32),
    stream_size: (u32, u32),
) -> Option<String> {
    (input_size != stream_size).then(|| {
        format!(
            "[{scope}] using adb input size {}x{} with stream frame {}x{}",
            input_size.0, input_size.1, stream_size.0, stream_size.1
        )
    })
}

fn emit_stream_mapping_debug(
    app: &crate::ProfileApp,
    scope: &str,
    input_size: (u32, u32),
    stream_size: (u32, u32),
) {
    let Some(message) = stream_mapping_debug_message(scope, input_size, stream_size) else {
        return;
    };
    eprintln!("{message}");
    operation_log::emit_debug(app, DebugSource::App, message);
}

fn mystic_code_item_templates(assets_dir: &Path, id: u32) -> Vec<PathBuf> {
    let code_dir = assets_dir.join(id.to_string());
    ["item-female.png", "item-male.png"]
        .into_iter()
        .map(|name| code_dir.join(name))
        .filter(|path| path.is_file())
        .collect()
}

const ADB_RESET_USER_MESSAGE: &str =
    "ADB 设备离线，请点击状态栏的游戏连接按钮，并选择「重置 ADB」后重试。";

fn scrcpy_stream_start_user_message(error: &str) -> Option<&'static str> {
    if error.contains("device offline") || error.contains("failed to get feature set") {
        Some(ADB_RESET_USER_MESSAGE)
    } else {
        None
    }
}

fn emit_automation_status(
    app: &crate::ProfileApp,
    state: &Arc<Mutex<RunnerState>>,
    screen: &str,
    message: &str,
) {
    emit_automation_status_with_level(app, state, screen, message, LogLevel::Info);
}

fn emit_automation_status_with_level(
    app: &crate::ProfileApp,
    state: &Arc<Mutex<RunnerState>>,
    screen: &str,
    message: &str,
    level: LogLevel,
) {
    let (state_str, status) = {
        let s = state.lock_or_recover();
        (format!("{:?}", *s), s.status())
    };
    crate::recognition_diagnostics::logs::record(app, screen, message);
    let _ = app.emit(
        "automation-status",
        AutomationEvent {
            state: state_str,
            status,
            current_screen: screen.into(),
            message: message.into(),
            level,
            attack: None,
            action: None,
        },
    );
}

fn apply_runner_lifecycle_event(state: &Arc<Mutex<RunnerState>>, event: RunnerLifecycleEvent) -> bool {
    let mut guard = state.lock_or_recover();
    let transition = runner_lifecycle_transition(guard.clone(), event);
    if transition.accepted {
        *guard = transition.next;
    }
    transition.accepted
}

fn fail_automation_start(
    app: &crate::ProfileApp,
    state: &Arc<Mutex<RunnerState>>,
    message: String,
) {
    apply_runner_lifecycle_event(
        state,
        RunnerLifecycleEvent::Failed {
            message: message.clone(),
        },
    );
    emit_automation_status(app, state, "", &format!("启动失败: {message}"));
}

fn stop_automation_start(app: &crate::ProfileApp, state: &Arc<Mutex<RunnerState>>) {
    apply_runner_lifecycle_event(state, RunnerLifecycleEvent::StopRequested);
    emit_automation_status(app, state, "", "自动化已停止");
}

pub(crate) fn effective_recognition_settings(
    global: RecognitionSettings,
    project: Option<ProjectRecognitionSettings>,
) -> RecognitionSettings {
    let project_verify_skill_activation =
        project.and_then(|settings| settings.verify_skill_activation);
    let project_skip_team_verification =
        project.and_then(|settings| settings.skip_team_verification);
    let project_enable_extra_class_filter =
        project.and_then(|settings| settings.enable_extra_class_filter);
    RecognitionSettings {
        noble_phantasm_detection_mode: global.noble_phantasm_detection_mode,
        support_ce_threshold: project
            .and_then(|settings| settings.support_ce_threshold)
            .unwrap_or(global.support_ce_threshold),
        support_ce_full_gate_threshold: project
            .and_then(|settings| settings.support_ce_full_gate_threshold)
            .unwrap_or(global.support_ce_full_gate_threshold),
        support_mlb_icon_threshold: project
            .and_then(|settings| settings.support_mlb_icon_threshold)
            .unwrap_or(global.support_mlb_icon_threshold),
        support_bond_icon_threshold: project
            .and_then(|settings| settings.support_bond_icon_threshold)
            .unwrap_or(global.support_bond_icon_threshold),
        stop_on_bond_level_up: global.stop_on_bond_level_up && !global.stop_on_bond_max_level,
        stop_on_bond_max_level: global.stop_on_bond_max_level,
        auto_capture_bond_level_up: global.auto_capture_bond_level_up,
        verify_skill_activation: project_verify_skill_activation
            .unwrap_or(global.verify_skill_activation),
        skip_team_verification: project_skip_team_verification
            .unwrap_or(global.skip_team_verification),
        enable_extra_class_filter: project_enable_extra_class_filter
            .unwrap_or(global.enable_extra_class_filter),
        support_full_list_ocr_fallback: global.support_full_list_ocr_fallback,
        unknown_screen_timeout_count: global.unknown_screen_timeout_count,
        ap_recovery_confirm_wait_ms: global.ap_recovery_confirm_wait_ms,
        auto_friend_request: global.auto_friend_request,
    }
}

/// What a start page sends: the team, and what the player agreed to for this run.
/// Everything else comes from the saved team.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RunRequest {
    project_id: String,
    #[serde(default)]
    quartz_confirmed: bool,
    /// Farm the route found just before, this many times.
    #[serde(default)]
    farm_runs: Option<u32>,
}

impl RunRequest {
    fn project(&self, app: &crate::ProfileApp) -> Result<crate::models::Project, String> {
        saved_project(app, &self.project_id)
    }

    /// The battle page, or farming from the quest guide.
    fn battle(&self, project: &crate::models::Project, server: Server) -> RunConfig {
        if let Some(runs) = self.farm_runs {
            return RunConfig::for_farm(project, runs);
        }
        let mut config = RunConfig::for_player(project, self.quartz_confirmed);
        config.inventory_enhance = server == Server::Cn
            && project
                .inventory_enhance
                .as_ref()
                .is_some_and(|settings| settings.enabled);
        config
    }

    /// Rank-up quests and interludes run once per quest, whatever the team repeats.
    fn quest_list(&self, project: &crate::models::Project) -> RunConfig {
        let mut config = RunConfig::for_player(project, self.quartz_confirmed);
        config.repeat_mission = false;
        config.max_mission_runs = None;
        config
    }
}

pub(crate) fn saved_project(
    app: &crate::ProfileApp,
    project_id: &str,
) -> Result<crate::models::Project, String> {
    read_projects(app)?
        .into_iter()
        .find(|project| project.id == project_id)
        .ok_or_else(|| "队伍已不存在，请重新选择队伍".into())
}

#[tauri::command]
pub(crate) fn start_automation(
    app: crate::ProfileApp,
    request: RunRequest,
    route_token: Option<String>,
) -> Result<(), String> {
    let server = *app.state::<Mutex<Server>>().lock_or_recover();
    let config = request.battle(&request.project(&app)?, server);
    start_battle_with_completion(&app, BattleStart::Desktop(config), None, route_token).map(|_| ())
}

#[tauri::command]
pub(crate) fn start_rank_up_quest_automation(
    app: crate::ProfileApp,
    request: RunRequest,
    workflow: RankUpQuestStartRequest,
    capture_state: crate::ProfileState<RankUpQuestCaptureState>,
) -> Result<(), String> {
    let mut config = request.quest_list(&request.project(&app)?);
    let server = *app.state::<Mutex<Server>>().lock_or_recover();
    apply_rank_up_quest_workflow(&mut config, workflow, &capture_state, server)?;
    start_battle(&app, BattleStart::Desktop(config)).map(|_| ())
}

#[tauri::command]
pub(crate) fn start_interlude_automation(
    app: crate::ProfileApp,
    request: RunRequest,
    workflow: RankUpQuestStartRequest,
    capture_state: crate::ProfileState<super::interlude::InterludeCaptureState>,
) -> Result<(), String> {
    let mut config = request.quest_list(&request.project(&app)?);
    let server = *app.state::<Mutex<Server>>().lock_or_recover();
    super::interlude::apply_interlude_workflow(&mut config, workflow, &capture_state, server)?;
    start_battle(&app, BattleStart::Desktop(config)).map(|_| ())
}

pub(crate) enum BattleStart {
    Desktop(RunConfig),
    ChapterClear {
        config: RunConfig,
        project: Box<crate::models::Project>,
        owner: Option<cn_chapter_clear::ChapterRotationOwner>,
    },
    Scheduled {
        config: RunConfig,
        snapshot: Box<crate::commands::projects::ConfigExportEntry>,
    },
    Mcp { project_id: String },
}

pub(crate) fn validate_grand_lineup(config: &mut RunConfig) -> Result<(), String> {
    let strategy = grand_strategy(config.grand_class);
    strategy.normalize_servants(&mut config.grand_servants);
    strategy.validate_servants(&config.grand_servants)
}

pub(crate) type BattleCompletion = Box<dyn FnOnce(crate::ProfileApp, Arc<BattleRunHandle>) + Send>;

pub(crate) fn start_battle(app: &crate::ProfileApp, start: BattleStart) -> Result<String, String> {
    start_battle_with_completion(app, start, None, None)
}

mod battle;
pub(crate) use battle::{check_scheduled_commands, start_battle_with_completion};

#[tauri::command]
pub(crate) fn get_team_verification(
    handle_state: crate::ProfileState<Mutex<RunnerHandle>>,
) -> Result<Option<TeamVerificationReport>, String> {
    let handle = handle_state.lock_or_recover();
    let run = &handle.current;
    let report = run.team_verification.lock_or_recover().report.clone();
    Ok(report)
}

#[tauri::command]
pub(crate) fn resolve_team_verification(
    run_id: String,
    check_id: u64,
    decision: TeamVerificationDecision,
    handle_state: crate::ProfileState<Mutex<RunnerHandle>>,
) -> Result<(), String> {
    let handle = handle_state.lock_or_recover();
    let run = &handle.current;
    if run.cancel.load(Ordering::Relaxed) || *run.state.lock_or_recover() != RunnerState::Paused {
        return Err("当前没有待处理的编队检查".into());
    }
    let result = run
        .team_verification
        .lock_or_recover()
        .resolve(&run_id, check_id, decision);
    result
}

#[tauri::command]
pub(crate) fn stop_automation(
    handle_state: crate::ProfileState<Mutex<RunnerHandle>>,
) -> Result<(), String> {
    signal_battle_stop(&handle_state);
    Ok(())
}

fn signal_battle_stop(battle: &Mutex<RunnerHandle>) {
    let handle = battle.lock_or_recover();
    handle.current.cancel.store(true, Ordering::Release);
}

pub(crate) fn signal_profile_stop(
    chapters: &ChapterClearWorkflowStore,
    battle: &Mutex<RunnerHandle>,
) {
    chapters.cancel_bound_story_battle();
    signal_battle_stop(battle);
}

pub(crate) fn stop_all_for_profile(app: &crate::ProfileApp) {
    // A runner may have been published after the initial close request.
    signal_profile_stop(&app.state(), &app.state());
    crate::scheduler::stop_for_profile(app);
    cn_chapter_clear::stop_for_profile(app);
    cn_ember_workflow::stop_for_profile(app);
    cn_servant_feed::stop_for_profile(app);
    let _ = stop_enhancement_automation(app.command_state());
    let _ = stop_craft_essence_enhancement_automation(app.command_state());
    let _ = stop_friend_point_summon_automation(app.command_state());
    let _ = stop_lottery_draw(app.clone(), app.command_state());
}

#[tauri::command]
pub(crate) fn stop_automation_after_current(
    handle_state: crate::ProfileState<Mutex<RunnerHandle>>,
) -> Result<(), String> {
    let handle = handle_state.lock_or_recover();
    let run = &handle.current;
    run.stop_after_current.store(true, Ordering::Release);
    Ok(())
}

#[tauri::command]
pub(crate) fn get_automation_status(
    handle_state: crate::ProfileState<Mutex<RunnerHandle>>,
) -> Result<RunnerState, String> {
    let handle = handle_state.lock_or_recover();
    let run = &handle.current;
    let state = run.state.lock_or_recover().clone();
    Ok(state)
}

mod cn_active_workflows;
pub(crate) use cn_active_workflows::*;
pub(crate) mod cn_battle_maintenance;
pub(crate) use cn_battle_maintenance::*;
pub(crate) mod cn_bond_rotation;
pub(crate) mod cn_chapter_clear;
pub(crate) mod cn_storm_pod_shop;
pub(crate) mod cn_terminal_hud;
pub(crate) use cn_chapter_clear::*;
pub(crate) mod cn_chapter;
pub(crate) use cn_chapter::*;
pub(crate) mod cn_ember_workflow;
mod cn_feed;
pub(crate) mod cn_servant_feed;
pub(crate) use cn_servant_feed::*;
pub(crate) use cn_ember_workflow::*;
pub(crate) mod cn_activity;
mod cn_activity_start;
pub(crate) use cn_activity::*;
pub(crate) mod cn_bond_workflow;
pub(crate) use cn_bond_workflow::*;
mod cn_daily;
pub(crate) use cn_daily::*;
pub(crate) mod cn_enhancement_entry;
pub(crate) mod cn_nav;
mod ember_plan;
pub(crate) use cn_enhancement_entry::*;
pub(crate) use ember_plan::*;
mod craft_essence;
mod enhancement;
mod friend_point;
mod lottery_draw;
mod startup;
pub(crate) use craft_essence::*;
pub(crate) use enhancement::*;
pub(crate) use friend_point::*;
pub(crate) use lottery_draw::*;
use startup::{prepare_automation_session, AutomationSession, StartupFeedback};

#[cfg(test)]
mod tests;
