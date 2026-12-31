//! ADB-facing IPC commands.
//!
//! This module owns direct ADB status checks, selected-device recovery,
//! and raw screenshot export. It stays separate from the lower-level adb module,
//! which contains the reusable device connection and input primitives.

use crate::sync_util::MutexExt;
use crate::adb;
use crate::commands::debug::DebugSidecar;
use crate::commands::emulator;
use crate::commands::settings::{save_adb_device_settings, AdbDeviceSettings};
use crate::device_operation::{DeviceOperation, DeviceOperationCoordinator, DeviceOperationLease};
use crate::paths::profile_data_dir;
use crate::platform;
use crate::profiles::shared_resources::ProfileWork;
use std::collections::HashSet;
use std::fs;
use std::net::Ipv6Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::Manager;

pub(crate) mod resolution;

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AdbStatus {
    pub(crate) connected: bool,
    pub(crate) device_name: Option<String>,
    issue: Option<&'static str>,
    available_count: usize,
    selected_serial: Option<String>,
    hint: Option<String>,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AdbResetResult {
    serial: String,
    ok: bool,
    message: String,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AdbDevicePreview {
    pub(crate) serial: String,
    pub(crate) description: String,
    #[serde(default)]
    pub(crate) black_screen: bool,
    pub(crate) preview_path: String,
    pub(crate) selected: bool,
    pub(crate) selected_mumu: bool,
    emulator_kind: &'static str,
    emulator_label: Option<String>,
}

fn with_png_extension(path: PathBuf) -> PathBuf {
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        path
    } else {
        path.with_extension("png")
    }
}

#[tauri::command]
pub(crate) async fn save_adb_screenshot(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<AdbDeviceSettings>>,
) -> Result<Option<String>, String> {
    let screenshot_path = {
        let _work = app.state::<ProfileWork>().reserve_io()?;
        let snapshot = state.lock_or_recover().clone();
        let mut adb_dev = adb::Adb::new(&app, snapshot.selected_adb_serial);
        adb_dev.connect_for_game()?;
        persist_auto_selected_serial(
            &app,
            &state,
            adb_dev.serial(),
            None,
            snapshot.selection_revision,
        )?;
        adb_dev.screenshot_to_file()?
    };

    let target = app
        .file_dialog()
        .add_filter("PNG", &["png"])
        .set_title("保存原始截图")
        .set_file_name("mash-screenshot.png")
        .blocking_save_file();

    let Some(target) = target else {
        let _ = fs::remove_file(&screenshot_path);
        return Ok(None);
    };
    let target = with_png_extension(target.into_path().map_err(|e| e.to_string())?);
    if let Err(err) = fs::copy(&screenshot_path, &target) {
        let _ = fs::remove_file(&screenshot_path);
        return Err(format!("failed to save screenshot: {err}"));
    }
    let _ = fs::remove_file(&screenshot_path);

    Ok(Some(target.to_string_lossy().into_owned()))
}

fn installed_server(output: &str) -> Option<crate::Server> {
    let mut matches =
        output
            .lines()
            .filter_map(|line| match line.trim().strip_prefix("package:")? {
                "com.bilibili.fatego" | "com.bilibili.fgo.mi" | "com.bilibili.fgo.uc" => {
                    Some(crate::Server::Cn)
                }
                "com.aniplex.fategrandorder" => Some(crate::Server::Jp),
                "com.xiaomeng.fategrandorder" => Some(crate::Server::Tw),
                _ => None,
            });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

async fn detect_connected_server(app: &crate::ProfileApp, serial: &str) {
    let revision = {
        let state = app.state::<Mutex<AdbDeviceSettings>>();
        let current = state.lock_or_recover();
        if current.selected_adb_serial.as_deref() != Some(serial)
            || current.selection_closing
            || current.server_probe_revision == Some(current.selection_revision)
        {
            return;
        }
        current.selection_revision
    };
    if !super::settings::can_detect_server(app) {
        let state = app.state::<Mutex<AdbDeviceSettings>>();
        let mut current = state.lock_or_recover();
        if current.selection_revision == revision {
            current.server_probe_revision = Some(revision);
        }
        return;
    }
    if app
        .state::<DeviceOperationCoordinator>()
        .require_idle()
        .is_err()
    {
        return;
    }
    let path = adb::resolve_adb_path(app);
    let target = serial.to_string();
    let Ok(Ok(output)) = tauri::async_runtime::spawn_blocking(move || {
        platform::output_with_timeout(
            adb::adb_command(&path).args(["-s", &target, "shell", "pm", "list", "packages"]),
            Duration::from_secs(3),
        )
    })
    .await
    else {
        return;
    };
    if output.status.success() {
        let server = installed_server(&String::from_utf8_lossy(&output.stdout));
        let _ = super::settings::apply_detected_server(app, serial, revision, server);
    }
}

#[tauri::command]
pub(crate) async fn check_adb(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<AdbDeviceSettings>>,
    debug_state: crate::ProfileState<DebugSidecar>,
) -> Result<Option<AdbStatus>, String> {
    let Ok(work) = app.state::<ProfileWork>().reserve_poll() else {
        // A paused poll cannot say whether the device is still connected.
        return Ok(None);
    };
    // Keep ownership during the subprocess even if the IPC future is dropped,
    // and during the subsequent selection write if the caller is still alive.
    let work = Arc::new(work);
    let snapshot = state.lock_or_recover().clone();
    let status = poll_profile(&app, snapshot.selected_adb_serial, work.clone()).await?;
    if let Some(serial) = status.device_name.as_deref() {
        let _ = persist_auto_selected_serial(
            &app,
            &state,
            Some(serial),
            Some(&debug_state),
            snapshot.selection_revision,
        );
        detect_connected_server(&app, serial).await;
    } else {
        let mut current = state.lock_or_recover();
        if current.selection_revision == snapshot.selection_revision {
            current.server_probe_revision = None;
        }
    }

    Ok(Some(status))
}

/// Resolve the active connected ADB device serial without leaving workflows or
/// per-device ledgers unbound (`None`) when `check_adb` polling has not yet
/// persisted an auto-selected device.
pub(crate) async fn resolve_effective_adb_serial(app: &crate::ProfileApp) -> Option<String> {
    let state = app.command_state::<Mutex<AdbDeviceSettings>>();
    let snapshot = state.lock_or_recover().clone();
    if snapshot
        .selected_adb_serial
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        return snapshot.selected_adb_serial;
    }
    let Ok(work) = app.state::<ProfileWork>().reserve_io() else {
        return None;
    };
    let work = Arc::new(work);
    let status = poll_profile(app, None, work.clone()).await.ok()?;
    if let Some(serial) = status.device_name.as_deref() {
        let _ = persist_auto_selected_serial(
            app,
            &state,
            Some(serial),
            None,
            snapshot.selection_revision,
        );
    }
    status.device_name
}

fn status_for_devices(
    devices: &[adb::AdbDevice],
    selected: Option<String>,
    running_ld: bool,
) -> AdbStatus {
    let device_name = adb::Adb::select_ready_serial(devices, selected.as_deref())
        .ok()
        .flatten();
    let count = devices.len();
    let (issue, hint) = match (device_name.is_some(), selected.as_deref(), count) {
        (false, _, 0) if running_ld => (
            Some("ldplayer_adb_disabled"),
            Some("请在雷电「设置 → 其他设置 → ADB 调试 → 开启本地连接」中开启调试，然后重启雷电或点击「重启 ADB 服务」。".to_string()),
        ),
        (false, Some(serial), 1..) => (
            Some("selected_offline"),
            Some(format!("原设备 {serial} 已离线，请选择要使用的设备。")),
        ),
        (false, None, 2..) => (
            Some("multiple_devices"),
            Some(format!("检测到 {count} 台设备，请选择要使用的设备。")),
        ),
        _ => (None, None),
    };
    AdbStatus {
        connected: device_name.is_some(),
        selected_serial: selected.or_else(|| device_name.clone()),
        device_name,
        issue,
        available_count: count,
        hint,
    }
}

async fn poll_profile(
    app: &crate::ProfileApp,
    selected: Option<String>,
    work: Arc<impl Send + Sync + 'static>,
) -> Result<AdbStatus, String> {
    let path = adb::resolve_adb_path(app);
    let root = emulator::selected_mumu_installation(app);
    let mut budget = Duration::from_secs(5);
    poll_with_probe(selected, Some((path.clone(), root)), move |args| {
        let _work = &work;
        // The separately bounded emulator discovery must not consume the
        // devices -l budget needed to verify the result of adb connect.
        let timeout = if args.first() == Some(&"connect") {
            budget.min(Duration::from_millis(1100))
        } else {
            budget
        };
        if timeout.is_zero() {
            return None;
        }
        let now = Instant::now();
        let output = platform::output_with_timeout(adb::adb_command(&path).args(args), timeout);
        budget = budget.saturating_sub(now.elapsed());
        let output = output.ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    })
    .await
}

async fn poll_with_probe(
    selected: Option<String>,
    probe: Option<(PathBuf, Option<PathBuf>)>,
    mut run: impl FnMut(&[&str]) -> Option<String> + Send + 'static,
) -> Result<AdbStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(stdout) = run(&["devices", "-l"]) else {
            return status_for_devices(&[], selected, false);
        };
        let mut devices = adb::Adb::ready_devices_from_output(&stdout);
        let missing = !devices.iter().any(|d| Some(&d.serial) == selected.as_ref());
        let mut running_ld = false;
        if missing {
            let target = selected.as_deref().unwrap_or(adb::BLUESTACKS_SERIAL);
            let reconnect =
                adb::Adb::is_tcp_serial(target) && (selected.is_some() || devices.is_empty());
            if reconnect {
                run(&["connect", target]);
            }
            let mut probed = false;
            if let Some((path, root)) = &probe {
                let emulators = adb::Emulators::probe(path, root.as_deref());
                running_ld = !emulators.ld.is_empty();
                probed = running_ld || !emulators.mumu.is_empty();
            }
            if reconnect || probed {
                if let Some(output) = run(&["devices", "-l"]) {
                    devices = adb::Adb::ready_devices_from_output(&output);
                } else if probed {
                    // A failed second scan cannot establish either a unique device or disabled ADB.
                    return status_for_devices(&[], selected, false);
                }
            }
        }
        if let Some((path, _)) = probe {
            devices = adb::deduplicate_devices(&path, devices, selected.as_deref());
        }
        status_for_devices(&devices, selected, running_ld)
    })
    .await
    .map_err(|e| format!("ADB 状态检查任务失败: {e}"))
}

#[tauri::command]
pub(crate) fn get_selected_adb_device(
    state: crate::ProfileState<Mutex<AdbDeviceSettings>>,
) -> Result<Option<String>, String> {
    Ok(state.lock_or_recover().selected_adb_serial.clone())
}

const FEEDING_KEEPS_DEVICE: &str = "正在强化从者，请先停止再切换设备";

#[tauri::command]
pub(crate) async fn select_adb_device(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<AdbDeviceSettings>>,
    debug_state: crate::ProfileState<DebugSidecar>,
    serial: String,
) -> Result<AdbStatus, String> {
    let serial = serial.trim().to_string();
    if serial.is_empty() {
        return Err("设备 serial 不能为空".into());
    }
    // Feeding reads its result after each batch. It must stay on one device.
    if app
        .state::<crate::commands::automation::ServantFeedStore>()
        .is_running()
    {
        return Err(FEEDING_KEEPS_DEVICE.into());
    }
    let _work = app.state::<ProfileWork>().reserve_io()?;
    let adb_path = adb::resolve_adb_path(&app);
    adb::Adb::connect_serial(&adb_path, &serial);
    let output = platform::output_with_timeout(
        adb::adb_command(&adb_path).args(["devices", "-l"]),
        Duration::from_secs(3),
    )
    .map_err(|e| format!("无法在时限内读取 ADB 设备列表：{e}"))?;
    if !output.status.success() {
        return Err("读取 ADB 设备列表失败，请刷新后重试".into());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let devices = adb::Adb::ready_devices_from_output(&stdout);
    if !devices.iter().any(|device| device.serial == serial) {
        return Err(format!("ADB 设备不在线: {serial}"));
    }
    let chapters = app.state::<crate::commands::automation::ChapterClearWorkflowStore>();
    let changed = chapters.select_device(&app, || {
        // Checked again here. Feeding may have started during the ADB query.
        app.state::<crate::commands::automation::ServantFeedStore>()
            .while_idle(|| {
                update_selected_serial(&state, &serial, None, |next| {
                    save_adb_device_settings(&app, next)
                })
            })
            .unwrap_or_else(|| Err(FEEDING_KEEPS_DEVICE.into()))
    })?;
    crate::scheduler::device_changed(&app);
    if changed {
        let _ = app.emit("packet-capture-context-changed", ());
        stop_debug_stream(&debug_state);
        crate::commands::emulator::clear_other_override(&app);
    }
    detect_connected_server(&app, &serial).await;
    Ok(status_for_devices(&devices, Some(serial), false))
}

#[tauri::command]
pub(crate) async fn connect_adb_device(
    app: crate::ProfileApp,
    host: String,
    port: String,
) -> Result<String, String> {
    let serial = manual_adb_endpoint(&host, &port)?;
    let work = app.state::<ProfileWork>().reserve_io()?;
    let adb_path = adb::resolve_adb_path(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let _work = work;
        let output = platform::output_with_timeout(
            adb::adb_command(&adb_path).args(["connect", serial.as_str()]),
            Duration::from_secs(10),
        )
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::TimedOut => {
                format!("等待 ADB 连接 {serial} 超时，可重新扫描设备或重试")
            }
            _ => format!("无法运行 adb connect: {error}"),
        })?;
        check_adb_connect_response(
            &serial,
            output.status.success(),
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        )?;
        Ok(serial)
    })
    .await
    .map_err(|e| format!("ADB 连接任务失败: {e}"))?
}

fn scan_online_adb_devices(
    selected_serial: Option<&str>,
    run_adb: impl FnOnce(&[&str]) -> Result<String, String>,
) -> Result<(Vec<adb::AdbDevice>, Option<String>), String> {
    let devices = adb::Adb::ready_devices_from_output(&run_adb(&["devices", "-l"])?);
    let selected = adb::Adb::select_ready_serial(&devices, selected_serial)
        .ok()
        .flatten();
    Ok((devices, selected))
}

#[tauri::command]
pub(crate) async fn refresh_adb_devices_with_previews(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<AdbDeviceSettings>>,
    debug_state: crate::ProfileState<DebugSidecar>,
) -> Result<Vec<AdbDevicePreview>, String> {
    let work = app.state::<ProfileWork>().reserve_io()?;
    let app_for_task = app.clone();
    let snapshot = state.lock_or_recover().clone();
    let selected_serial = snapshot.selected_adb_serial;
    let selected_mumu_root = emulator::selected_mumu_installation(&app);
    let previews = tauri::async_runtime::spawn_blocking(move || {
        let adb_path = adb::resolve_adb_path(&app_for_task);
        let emulators = adb::Emulators::probe(&adb_path, selected_mumu_root.as_deref());
        let (devices, _) = scan_online_adb_devices(selected_serial.as_deref(), |args| {
            let output = platform::output_with_timeout(
                adb::adb_command(&adb_path).args(args),
                Duration::from_secs(5),
            )
            .map_err(|error| format!("无法扫描 ADB 设备：{error}"))?;
            if !output.status.success() {
                return Err(format!(
                    "无法扫描 ADB 设备：{}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        })?;
        let devices = adb::deduplicate_devices(&adb_path, devices, selected_serial.as_deref());
        let selected = adb::Adb::select_ready_serial(&devices, selected_serial.as_deref())
            .ok()
            .flatten();
        clear_device_previews(&app_for_task);
        let matching_mumu_serials: HashSet<String> = selected_mumu_root
            .as_deref()
            .map(|root| {
                let serials: Vec<_> = devices.iter().map(|device| device.serial.clone()).collect();
                platform::matching_mumu_adb_serials(&adb_path, root, &serials)
            })
            .unwrap_or_else(|| Ok(Vec::new()))
            .unwrap_or_else(|error| {
                eprintln!("[adb] MuMu device label unavailable: {error}");
                Vec::new()
            })
            .into_iter()
            .collect();
        let mut previews = Vec::new();
        for device in devices {
            let (preview_path, black_screen) =
                capture_device_preview(&app_for_task, &adb_path, &device.serial)
                    .unwrap_or_default();
            let selected_mumu = matching_mumu_serials.contains(&device.serial);
            let (emulator_kind, emulator_label) = emulators.label(&device, selected_mumu);
            previews.push(AdbDevicePreview {
                black_screen,
                selected: selected.as_deref() == Some(device.serial.as_str()),
                selected_mumu,
                emulator_kind,
                emulator_label,
                serial: device.serial,
                description: device.description,
                preview_path: preview_path.to_string_lossy().into_owned(),
            });
        }
        Ok::<_, String>((previews, selected, work))
    })
    .await
    .map_err(|e| format!("ADB 设备扫描任务失败: {e}"))??;

    let (mut previews, selected, _work) = previews;
    persist_auto_selected_serial(
        &app,
        &state,
        selected.as_deref(),
        Some(&debug_state),
        snapshot.selection_revision,
    )?;
    let selected = state.lock_or_recover().selected_adb_serial.clone();
    for preview in &mut previews {
        preview.selected = selected.as_deref() == Some(preview.serial.as_str());
    }
    if let Some(preview) = previews.iter().find(|preview| preview.selected) {
        detect_connected_server(&app, &preview.serial).await;
    }
    Ok(previews)
}

fn clear_selection(
    state: &Mutex<AdbDeviceSettings>,
    persist: impl FnOnce(&AdbDeviceSettings) -> Result<(), String>,
) -> Result<(), String> {
    let mut guard = state.lock_or_recover();
    if guard.selection_closing {
        return Err("当前账号窗口正在关闭".into());
    }
    let mut next = guard.clone();
    next.selected_adb_serial = None;
    next.selection_revision = next.selection_revision.wrapping_add(1);
    persist(&next)?;
    *guard = next;
    Ok(())
}

fn reset_profile_selection(app: &crate::ProfileApp) -> Result<(), String> {
    let state = app.command_state::<Mutex<AdbDeviceSettings>>();
    clear_selection(&state, |next| {
        emulator::reset_selection(app)?;
        save_adb_device_settings(app, next)
    })?;
    crate::scheduler::device_changed(app);
    stop_debug_stream(&app.state::<DebugSidecar>());
    let _ = app.emit("packet-capture-context-changed", ());
    let _ = app.emit("adb-selection-cleared", ());
    Ok(())
}

pub(super) fn ensure_workflows_idle(app: &crate::ProfileApp) -> Result<(), String> {
    if app
        .state::<crate::commands::automation::ChapterClearWorkflowStore>()
        .is_running()
        || app
            .state::<crate::commands::automation::EmberWorkflowStore>()
            .is_running()
        || app
            .state::<crate::commands::automation::ServantFeedStore>()
            .is_running()
    {
        return Err("章节或养成任务运行中，请先停止任务后重试".into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn clear_selected_adb_device(app: crate::ProfileApp) -> Result<(), String> {
    let _work = app.state::<ProfileWork>().reserve_io()?;
    let _lease = app
        .state::<DeviceOperationCoordinator>()
        .reserve(DeviceOperation::ResetAdbConnection)?;
    ensure_workflows_idle(&app)?;
    reset_profile_selection(&app)
}

#[tauri::command]
pub(crate) async fn reset_device_and_temporary_tasks(app: crate::ProfileApp) -> Result<(), String> {
    let _work = app.state::<ProfileWork>().reserve_io()?;
    let _lease = app
        .state::<DeviceOperationCoordinator>()
        .reserve(DeviceOperation::ResetAdbConnection)?;
    ensure_workflows_idle(&app)?;
    crate::commands::automation::discard_chapter_task(&app, None)?;
    crate::commands::automation::discard_pending_ingress(&app)?;
    reset_profile_selection(&app)
}

fn restart_server(
    mut exec: impl FnMut(&str) -> Result<(), String>,
    probe: impl FnOnce(),
) -> Result<(), String> {
    // An older daemon can close the socket before replying to kill-server.
    if let Err(error) = exec("kill-server") {
        tracing::debug!("adb kill-server: {error}");
    }
    exec("start-server")?;
    probe();
    Ok(())
}

#[tauri::command]
pub(crate) async fn restart_adb_server(app: crate::ProfileApp) -> Result<(), String> {
    let work = app.state::<ProfileWork>().reserve_io()?;
    let lease = app
        .state::<DeviceOperationCoordinator>()
        .reserve_adb_restart()?;
    ensure_workflows_idle(&app)?;
    let path = adb::resolve_adb_path(&app);
    let root = emulator::selected_mumu_installation(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let (_work, _lease) = (work, lease);
        stop_debug_stream(&app.state::<DebugSidecar>());
        restart_server(
            |verb| {
                let output = platform::output_with_timeout(
                    adb::adb_command(&path).arg(verb),
                    Duration::from_secs(5),
                )
                .map_err(|e| format!("adb {verb} 执行失败：{e}"))?;
                if !output.status.success() {
                    return Err(format!(
                        "adb {verb} 失败：{}",
                        String::from_utf8_lossy(&output.stderr)
                    ));
                }
                Ok(())
            },
            || {
                adb::Emulators::probe(&path, root.as_deref());
            },
        )
    })
    .await
    .map_err(|e| format!("重启 ADB 服务失败：{e}"))?
}

fn reserve_selected_adb_reset(
    state: &Mutex<AdbDeviceSettings>,
    coordinator: &DeviceOperationCoordinator,
) -> Result<(String, DeviceOperationLease), String> {
    let serial = state
        .lock_or_recover()
        .selected_adb_serial
        .clone()
        .ok_or("请先在状态栏选择或连接 ADB 设备")?;
    let lease = coordinator.reserve(DeviceOperation::ResetAdbConnection)?;
    lease.bind_device(&serial)?;
    Ok((serial, lease))
}

#[tauri::command]
pub(crate) async fn reset_adb_connection(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<AdbDeviceSettings>>,
    coordinator: crate::ProfileState<DeviceOperationCoordinator>,
) -> Result<AdbResetResult, String> {
    let work = app.state::<ProfileWork>().reserve_io()?;
    let (serial, lease) = reserve_selected_adb_reset(&state, &coordinator)?;
    let adb_path = adb::resolve_adb_path(&app);

    tauri::async_runtime::spawn_blocking(move || {
        let _work = work;
        let _lease = lease;
        let report = |message: String| {
            eprintln!("[adb-reset] {message}");
            let _ = app.emit("adb-reset-status", message);
        };
        report(format!("正在重置 ADB 连接：{serial}"));
        let result = recover_adb_device(&serial, |args, timeout| {
            let command = format!("adb {}", args.join(" "));
            let output =
                platform::output_with_timeout(adb::adb_command(&adb_path).args(args), timeout)
                    .map_err(|error| {
                        if error.kind() == std::io::ErrorKind::TimedOut {
                            format!("{command} 超时")
                        } else {
                            format!("{command} 无法执行：{error}")
                        }
                    })
                    .and_then(|output| {
                        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                        let stderr = String::from_utf8_lossy(&output.stderr);
                        if args.first() == Some(&"connect") {
                            check_adb_connect_response(
                                &serial,
                                output.status.success(),
                                &stdout,
                                &stderr,
                            )?;
                        } else if !output.status.success() {
                            let detail = [&*stderr, &stdout]
                                .into_iter()
                                .map(str::trim)
                                .find(|detail| !detail.is_empty());
                            return Err(match detail {
                                Some(detail) => format!("{command} 失败：{detail}"),
                                None => format!("{command} 失败（{}）", output.status),
                            });
                        }
                        Ok(stdout)
                    });
            match &output {
                Ok(stdout) if stdout.is_empty() => report(format!("成功：{command}")),
                Ok(stdout) => report(format!("成功：{command} · {stdout}")),
                Err(error) => report(error.clone()),
            }
            output
        });

        let ok = result.is_ok();
        let message = match result {
            Ok(()) => format!("ADB 连接已恢复：{serial}"),
            Err(error) => format!("ADB 连接未恢复：{serial}。{error}"),
        };
        Ok(AdbResetResult {
            serial,
            ok,
            message,
        })
    })
    .await
    .map_err(|error| format!("ADB 重置任务失败：{error}"))?
}

fn recover_adb_device(
    serial: &str,
    mut run_adb: impl FnMut(&[&str], Duration) -> Result<String, String>,
) -> Result<(), String> {
    let reconnect = if adb::Adb::is_tcp_serial(serial) {
        // An offline endpoint might have nothing left to disconnect.
        let _ = run_adb(&["disconnect", serial], Duration::from_secs(3));
        run_adb(&["connect", serial], Duration::from_secs(5))
    } else {
        run_adb(&["-s", serial, "reconnect"], Duration::from_secs(5))
    };

    let verification = run_adb(&["-s", serial, "wait-for-device"], Duration::from_secs(5))
        .and_then(|_| {
            let actual_serial = run_adb(&["-s", serial, "get-serialno"], Duration::from_secs(2))?;
            if actual_serial != serial {
                return Err(format!("ADB 返回的设备序列号与目标不符：{actual_serial}"));
            }
            let reply = run_adb(
                &["-s", serial, "shell", "echo", "ok"],
                Duration::from_secs(3),
            )?;
            if reply == "ok" {
                Ok(())
            } else {
                Err(format!("设备探测返回异常：{reply}"))
            }
        });
    let Err(verification_error) = verification else {
        return Ok(());
    };

    let device_status = run_adb(&["devices", "-l"], Duration::from_secs(2))
        .ok()
        .and_then(|stdout| {
            adb::Adb::parse_devices(&stdout)
                .into_iter()
                .find(|device| device.serial == serial)
                .map(|device| device.status)
        });
    let hint = match device_status.as_deref() {
        Some("unauthorized") => "请在设备上允许 ADB 调试后重试",
        Some("offline") => "设备仍处于离线状态，请检查连接后重试",
        _ => "请检查设备连接后重试，或重新选择设备",
    };
    let error = reconnect.err().unwrap_or(verification_error);
    Err(format!("{error}。{hint}"))
}

#[cfg(test)]
mod tests;

mod selection;
use selection::*;
mod preview;
use preview::*;
