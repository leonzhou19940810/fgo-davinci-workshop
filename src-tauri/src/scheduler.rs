//! Per-Profile FGO-Alas task scheduler store and Tauri IPC commands.

use crate::sync_util::MutexExt;
use crate::commands::quest_guide::{activity_quest_for, ActivityQuest, QuestGuideCache};
use crate::commands::settings::AdbDeviceSettings;
use crate::server::Server;
use crate::storage::{read_json_or_default, write_json_atomic};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(test)]
pub(crate) fn apply_chapter_pause(
    state: &mut SchedulerState,
    task: &str,
    workflow: &crate::commands::automation::ChapterClearWorkflow,
    now: i64,
) {
    engine::apply_task_outcome(
        state,
        task,
        runtime::map_chapter_clear_pause_outcome(workflow, now),
        now,
    );
}

mod engine;
pub(crate) mod model;
mod runtime;
#[cfg(test)]
mod tests;

pub(crate) use model::{
    PolicyPatch, SchedulerDockSummary, SchedulerPhase, SchedulerState, TaskPatch, TaskStatus,
    TerminalHudSnapshot,
};
pub(crate) use runtime::{check_scheduled_commands, read_live_terminal_hud};

#[derive(Default)]
struct Control {
    loaded: bool,
    state: SchedulerState,
    cancel: Arc<AtomicBool>,
    working: bool,
    generation: u64,
    wake_nonce: u64,
}

#[derive(Default)]
pub(crate) struct SchedulerStore(Mutex<Control>);

fn state_path(app: &crate::ProfileApp) -> PathBuf {
    crate::paths::profile_data_dir(app).join("scheduler.json")
}

fn selected_device(app: &crate::ProfileApp) -> (Option<String>, u64) {
    let settings = app.state::<Mutex<AdbDeviceSettings>>();
    let settings = settings.lock_or_recover();
    (
        settings.selected_adb_serial.clone(),
        settings.selection_revision,
    )
}

fn sync_device(app: &crate::ProfileApp, state: &mut SchedulerState) {
    let (serial, revision) = selected_device(app);
    state.select_device(serial, revision);
}

pub(crate) fn device_changed(app: &crate::ProfileApp) {
    let store = app.state::<SchedulerStore>();
    let mut ctrl = store.0.lock_or_recover();
    if ctrl.loaded {
        sync_device(app, &mut ctrl.state);
        ctrl.wake_nonce = ctrl.wake_nonce.wrapping_add(1);
        if let Err(error) = persist_and_emit(app, &ctrl.state) {
            eprintln!("[scheduler] 设备切换后保存巡检状态失败：{error}");
        }
    }
}

pub(crate) fn reset_chapter_journals(
    state: &mut SchedulerState,
    discard: impl FnOnce() -> Result<(), String>,
    persist: impl FnOnce(&SchedulerState) -> Result<(), String>,
) -> Result<(), String> {
    discard()?;
    for task in &mut state.tasks {
        if matches!(
            task.kind,
            model::ScheduledTaskKind::StoryPush | model::ScheduledTaskKind::ZeroApChapterClear
        ) {
            task.active_workflow_id = None;
            task.story_next_ap = None;
        }
    }
    persist(state)
}

pub(crate) fn reset_chapter_tasks(
    app: &crate::ProfileApp,
    discard: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    // Keep the scheduler -> chapter lock order shared with stop and dispatch.
    let store = app.state::<SchedulerStore>();
    let mut ctrl = store.0.lock_or_recover();
    ensure_loaded(app, &mut ctrl)?;
    reset_chapter_journals(&mut ctrl.state, discard, |state| persist_and_emit(app, state))
}

fn read_scheduler_state(path: &std::path::Path) -> Result<SchedulerState, String> {
    Ok(read_json_or_default::<Option<SchedulerState>>(path, "自动调度状态")?.unwrap_or_default())
}

fn ensure_loaded(app: &crate::ProfileApp, ctrl: &mut Control) -> Result<(), String> {
    if !ctrl.loaded {
        let mut loaded = read_scheduler_state(&state_path(app))?;
        loaded.normalize();
        // A selection revision is local to a running profile.
        loaded.hud = None;
        if engine::mark_interrupted_on_load(&mut loaded) {
            write_json_atomic(&state_path(app), &loaded, "自动调度状态")?;
        }
        ctrl.state = loaded;
        ctrl.loaded = true;
    }
    sync_device(app, &mut ctrl.state);
    Ok(())
}

pub(super) fn persist_and_emit(
    app: &crate::ProfileApp,
    state: &SchedulerState,
) -> Result<(), String> {
    write_json_atomic(&state_path(app), state, "自动调度状态")?;
    let _ = app.emit("cn-scheduler-updated", state);
    Ok(())
}

pub(crate) fn dock_summary(app: &crate::ProfileApp) -> Result<Option<SchedulerDockSummary>, String> {
    let store = app.state::<SchedulerStore>();
    let mut ctrl = store.0.lock_or_recover();
    ensure_loaded(app, &mut ctrl)?;
    Ok(ctrl.state.dock_summary())
}

pub(crate) fn stop_for_profile(app: &crate::ProfileApp) {
    let store = app.state::<SchedulerStore>();
    let mut ctrl = store.0.lock_or_recover();
    if ensure_loaded(app, &mut ctrl).is_err() {
        return;
    }
    ctrl.cancel.store(true, Ordering::Release);
    crate::commands::automation::cn_chapter_clear::stop_scheduled_chapter(app, &ctrl.cancel);
    ctrl.generation += 1;
    ctrl.working = false;
    if ctrl.state.phase.active() {
        ctrl.state.set_phase(SchedulerPhase::Stopped);
        ctrl.state.active_task_id = None;
        ctrl.state.next_wake_at = None;
        ctrl.state.message = "已停止自动调度".into();
        for t in &mut ctrl.state.tasks {
            if t.status == TaskStatus::Running {
                t.status = TaskStatus::Idle;
            }
            t.manual_run_requested = false;
        }
        let _ = persist_and_emit(app, &ctrl.state);
    }
}

#[tauri::command]
pub(crate) fn get_cn_scheduler_snapshot(
    app: crate::ProfileApp,
    defaults_only: Option<bool>,
) -> Result<SchedulerState, String> {
    // A manual push uses the same template, independent of the saved P25 settings.
    if defaults_only == Some(true) {
        return Ok(SchedulerState::default());
    }
    let store = app.state::<SchedulerStore>();
    let mut ctrl = store.0.lock_or_recover();
    ensure_loaded(&app, &mut ctrl)?;
    Ok(ctrl.state.clone())
}

#[tauri::command]
pub(crate) fn start_cn_scheduler(app: crate::ProfileApp) -> Result<SchedulerState, String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("FGO 自动调度器目前仅支持国服".into());
    }
    let (snapshot, generation, cancel) = {
        let store = app.state::<SchedulerStore>();
        let mut ctrl = store.0.lock_or_recover();
        ensure_loaded(&app, &mut ctrl)?;
        if ctrl.working && ctrl.state.phase.active() {
            return Ok(ctrl.state.clone());
        }
        ctrl.state.set_phase(SchedulerPhase::Running);
        ctrl.state.hold_until = None;
        ctrl.state.consecutive_global_failures = 0;
        ctrl.state.message = "调度器已启动，正在评估队列与终端体力".into();
        ctrl.state.push_log(
            chrono::Utc::now().timestamp(),
            "info",
            None,
            "启动自动调度器（零误耗保护已启用：0 苹果 · 0 圣晶石 · 0 令咒）",
        );
        persist_and_emit(&app, &ctrl.state)?;
        ctrl.cancel = Arc::new(AtomicBool::new(false));
        ctrl.working = true;
        ctrl.generation += 1;
        (ctrl.state.clone(), ctrl.generation, ctrl.cancel.clone())
    };
    runtime::launch_loop(app, generation, cancel);
    Ok(snapshot)
}

#[tauri::command]
pub(crate) fn stop_cn_scheduler(app: crate::ProfileApp) -> Result<SchedulerState, String> {
    let store = app.state::<SchedulerStore>();
    let mut ctrl = store.0.lock_or_recover();
    ensure_loaded(&app, &mut ctrl)?;
    ctrl.cancel.store(true, Ordering::Release);
    crate::commands::automation::cn_chapter_clear::stop_scheduled_chapter(&app, &ctrl.cancel);
    ctrl.generation += 1;
    ctrl.working = false;
    ctrl.state.set_phase(SchedulerPhase::Stopped);
    ctrl.state.active_task_id = None;
    ctrl.state.next_wake_at = None;
    ctrl.state.message = "已手动停止自动调度".into();
    for task in &mut ctrl.state.tasks {
        if task.status == TaskStatus::Running {
            task.status = TaskStatus::Idle;
        }
        task.manual_run_requested = false;
    }
    ctrl.state
        .push_log(chrono::Utc::now().timestamp(), "info", None, "已停止自动调度");
    persist_and_emit(&app, &ctrl.state)?;
    Ok(ctrl.state.clone())
}

fn pod_target_draft(
    mut config: model::TaskConfig,
    target: Option<ActivityQuest>,
) -> model::TaskConfig {
    let defaults = model::TaskConfig::default();
    let follows_ap_cost = config.min_ap_to_start == config.ap_cost || config.min_ap_to_start == 0;
    let follows_pod_cost = config.min_storm_pods
        <= config
            .activity_storm_pods
            .unwrap_or(defaults.min_storm_pods);
    config.quest_id = target.as_ref().map(|q| q.quest_id);
    config.ap_cost = target.as_ref().map_or(defaults.ap_cost, |q| q.ap);
    config.activity_storm_pods = target.as_ref().map(|q| q.storm_pods);
    config.quest_label = target.map(|q| q.title);
    if follows_ap_cost {
        config.min_ap_to_start = config.ap_cost;
    }
    // A custom stock threshold remains dormant during a free promotion.
    if follows_pod_cost {
        config.min_storm_pods = config
            .activity_storm_pods
            .unwrap_or(defaults.min_storm_pods);
    }
    config
}

#[tauri::command]
pub(crate) async fn draft_cn_scheduler_pod_target(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    config: model::TaskConfig,
    activity_quest_id: Option<u32>,
) -> Result<model::TaskConfig, String> {
    let target = match activity_quest_id {
        Some(id) => Some(activity_quest_for(&app, &cache, id).await?),
        None => None,
    };
    Ok(pod_target_draft(config, target))
}

#[tauri::command]
pub(crate) fn update_cn_scheduler_task(
    app: crate::ProfileApp,
    patch: TaskPatch,
) -> Result<SchedulerState, String> {
    let store = app.state::<SchedulerStore>();
    let mut ctrl = store.0.lock_or_recover();
    ensure_loaded(&app, &mut ctrl)?;
    let task = ctrl
        .state
        .tasks
        .iter_mut()
        .find(|t| t.id == patch.task_id)
        .ok_or("未找到对应的调度任务")?;
    if let Some(enabled) = patch.enabled {
        task.enabled = enabled;
        if enabled && task.status == TaskStatus::DisabledByBreaker {
            task.status = TaskStatus::Idle;
            task.consecutive_failures = 0;
        }
    }
    if let Some(priority) = patch.priority {
        task.priority = priority.clamp(1, 999);
    }
    if patch.reset_breaker.unwrap_or(false) {
        task.consecutive_failures = 0;
        if task.status == TaskStatus::DisabledByBreaker {
            task.status = TaskStatus::Idle;
        }
        task.next_run_at = None;
    }
    if let Some(mut config) = patch.config {
        config.normalize_farm_inputs(task.kind);
        task.config = config;
        task.next_run_at = None;
        if task.last_message.starts_with("请先配置") {
            let configured = match task.kind {
                model::ScheduledTaskKind::StormPodClear
                | model::ScheduledTaskKind::NaturalApFarm => {
                    task.config.project_id.as_deref().is_some_and(|s| !s.is_empty())
                        && task.config.quest_id.is_some()
                }
                model::ScheduledTaskKind::StoryPush => {
                    task.config
                        .project_id
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty())
                        && task.config.chapter_id.is_some_and(|id| {
                            id > 0
                                && crate::commands::quest_guide::validate_story_push_chapter(id)
                                    .is_ok()
                        })
                }
                model::ScheduledTaskKind::ZeroApChapterClear => {
                    task.config.project_id.as_deref().is_some_and(|s| !s.is_empty())
                        && (task.config.chapter_id.is_some()
                            || !task.config.chapter_ids.is_empty()
                            || task.config.chapter_clear_mode.as_deref() == Some("storyList"))
                }
                _ => true,
            };
            if configured {
                task.last_message = "配置已保存，等待调度评估".into();
            }
        }
    }
    ctrl.wake_nonce = ctrl.wake_nonce.wrapping_add(1);
    ctrl.state.normalize();
    persist_and_emit(&app, &ctrl.state)?;
    Ok(ctrl.state.clone())
}

fn read_webhook_url(app: &crate::ProfileApp) -> Result<Option<String>, String> {
    let store = app.state::<SchedulerStore>();
    let ctrl = store.0.lock_or_recover();
    let url = if ctrl.loaded {
        ctrl.state.policy.webhook_url.clone()
    } else {
        read_scheduler_state(&state_path(app))?.policy.webhook_url
    };
    Ok(url.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()))
}

#[tauri::command]
pub(crate) async fn get_webhook_url(app: crate::ProfileApp) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || read_webhook_url(&app))
        .await
        .map_err(|_| "读取通知设置失败".to_string())?
}

#[tauri::command]
pub(crate) async fn set_webhook_url(
    app: crate::ProfileApp,
    webhook_url: String,
) -> Result<Option<String>, String> {
    let patch = PolicyPatch {
        webhook_url: Some(webhook_url),
        ..Default::default()
    };
    Ok(update_cn_scheduler_policy(app, patch)
        .await?
        .policy
        .webhook_url)
}

#[tauri::command]
pub(crate) async fn test_webhook_notification(
    app: crate::ProfileApp,
    webhook_url: Option<String>,
) -> Result<String, String> {
    let url = match webhook_url.filter(|url| !url.trim().is_empty()) {
        Some(url) => url,
        None => get_webhook_url(app).await?.ok_or("请先填写 Webhook 地址")?,
    };
    crate::webhook::send_webhook(
        &url,
        "test",
        "达·芬奇工房",
        "Webhook 通知测试成功，后续运行异常暂停或完成将自动推送至此。",
    )
    .await?;
    Ok("测试消息已发送".into())
}

fn save_policy(
    state: &mut SchedulerState,
    patch: PolicyPatch,
    persist: impl FnOnce(&SchedulerState) -> Result<(), String>,
) -> Result<(), String> {
    let mut next = state.policy.clone();
    if let Some(url) = patch.webhook_url {
        next.webhook_url = if url.trim().is_empty() {
            None
        } else {
            Some(crate::webhook::validate_webhook_url(&url)?)
        };
    }
    if let Some(allow_teapot) = patch.allow_teapot {
        next.allow_teapot = allow_teapot;
    }
    if let Some(limit) = patch.max_consecutive_task_failures {
        next.max_consecutive_task_failures = limit;
    }
    if let Some(limit) = patch.max_consecutive_global_failures {
        next.max_consecutive_global_failures = limit;
    }
    next.enforce_safety();
    let previous = std::mem::replace(&mut state.policy, next);
    if let Err(error) = persist(state) {
        state.policy = previous;
        return Err(error);
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn update_cn_scheduler_policy(
    app: crate::ProfileApp,
    patch: PolicyPatch,
) -> Result<SchedulerState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<SchedulerStore>();
        let mut ctrl = store.0.lock_or_recover();
        ensure_loaded(&app, &mut ctrl)?;
        save_policy(&mut ctrl.state, patch, |state| {
            persist_and_emit(&app, state)
        })?;
        let _ = app.emit("cn-scheduler-state", &ctrl.state);
        Ok(ctrl.state.clone())
    })
    .await
    .map_err(|_| "保存自动调度策略失败".to_string())?
}

#[tauri::command]
pub(crate) fn run_cn_scheduler_task_now(
    app: crate::ProfileApp,
    task_id: String,
) -> Result<SchedulerState, String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("FGO 自动调度器目前仅支持国服".into());
    }
    let (need_launch, generation, cancel, snapshot) = {
        let store = app.state::<SchedulerStore>();
        let mut ctrl = store.0.lock_or_recover();
        ensure_loaded(&app, &mut ctrl)?;
        let task = ctrl
            .state
            .tasks
            .iter_mut()
            .find(|t| t.id == task_id)
            .ok_or("未找到对应的调度任务")?;
        if task.status == TaskStatus::DisabledByBreaker {
            task.status = TaskStatus::Idle;
            task.consecutive_failures = 0;
        }
        task.manual_run_requested = true;
        task.next_run_at = None;
        let title = task.title.clone();
        ctrl.state.consecutive_global_failures = 0;
        let mut launch_now = false;
        if !ctrl.working || !ctrl.state.phase.active() {
            ctrl.state.set_phase(SchedulerPhase::Running);
            ctrl.cancel = Arc::new(AtomicBool::new(false));
            ctrl.working = true;
            ctrl.generation += 1;
            launch_now = true;
        }
        ctrl.state.message = format!("已将「{title}」插队到队首立即执行");
        ctrl.state.push_log(
            chrono::Utc::now().timestamp(),
            "info",
            Some(&task_id),
            format!("手动优先触发「{title}」"),
        );
        persist_and_emit(&app, &ctrl.state)?;
        (
            launch_now,
            ctrl.generation,
            ctrl.cancel.clone(),
            ctrl.state.clone(),
        )
    };
    if need_launch {
        runtime::launch_loop(app, generation, cancel);
    }
    Ok(snapshot)
}

#[tauri::command]
pub(crate) async fn probe_cn_terminal_hud(
    app: crate::ProfileApp,
) -> Result<TerminalHudSnapshot, String> {
    let hud = runtime::read_live_terminal_hud(app.clone(), None).await?;
    let store = app.state::<SchedulerStore>();
    let mut ctrl = store.0.lock_or_recover();
    ensure_loaded(&app, &mut ctrl)?;
    if !hud.matches_device(ctrl.state.serial.as_deref(), ctrl.state.selection_revision) {
        return Err("设备已切换，请重新读取终端体力".into());
    }
    ctrl.state.hud = Some(hud.clone());
    ctrl.wake_nonce = ctrl.wake_nonce.wrapping_add(1);
    if let Some(task) = ctrl
        .state
        .tasks
        .iter_mut()
        .find(|t| t.id == "terminal_hud_check")
    {
        task.last_run_at = Some(hud.captured_at);
        task.last_message = hud.evidence.clone();
    }
    ctrl.state.push_log(
        hud.captured_at,
        "info",
        Some("terminal_hud_check"),
        format!("手动只读刷新：{}", hud.evidence),
    );
    persist_and_emit(&app, &ctrl.state)?;
    Ok(hud)
}
