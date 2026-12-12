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
    pub(crate) preview_path: String,
    pub(crate) selected: bool,
    pub(crate) selected_mumu: bool,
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

#[tauri::command]
pub(crate) async fn check_adb(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<AdbDeviceSettings>>,
    debug_state: crate::ProfileState<DebugSidecar>,
) -> Result<Option<AdbStatus>, String> {
    let Ok(work) = app.state::<ProfileWork>().reserve_io() else {
        // A paused poll cannot say whether the device is still connected.
        return Ok(None);
    };
    // Keep ownership during the subprocess even if the IPC future is dropped,
    // and during the subsequent selection write if the caller is still alive.
    let work = Arc::new(work);
    let worker_work = work.clone();
    let adb_path = adb::resolve_adb_path(&app);
    let snapshot = state.lock_or_recover().clone();
    let mut deadline = None;
    let status = poll_adb_status(snapshot.selected_adb_serial, move |args| {
        let _work = &worker_work;
        // The entire devices/connect/devices sequence shares one five-second budget.
        let deadline = *deadline.get_or_insert_with(|| Instant::now() + Duration::from_secs(5));
        let remaining = deadline.checked_duration_since(Instant::now())?;
        let output =
            crate::platform::output_with_timeout(adb::adb_command(&adb_path).args(args), remaining)
                .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    })
    .await?;
    if let Some(serial) = status.device_name.as_deref() {
        let _ = persist_auto_selected_serial(
            &app,
            &state,
            Some(serial),
            Some(&debug_state),
            snapshot.selection_revision,
        );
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
    let worker_work = work.clone();
    let adb_path = adb::resolve_adb_path(app);
    let mut deadline = None;
    let status = poll_adb_status(None, move |args| {
        let _work = &worker_work;
        let deadline = *deadline.get_or_insert_with(|| Instant::now() + Duration::from_secs(5));
        let remaining = deadline.checked_duration_since(Instant::now())?;
        let output =
            crate::platform::output_with_timeout(adb::adb_command(&adb_path).args(args), remaining)
                .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    })
    .await
    .ok()?;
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

// All ADB subprocess waits run on the blocking pool, including a reconnect
// when the preferred TCP device is missing. Online preferred devices need one query.
async fn poll_adb_status(
    selected_serial: Option<String>,
    mut run_adb: impl FnMut(&[&str]) -> Option<String> + Send + 'static,
) -> Result<AdbStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let select = |stdout: &str| {
            let devices = adb::Adb::ready_devices_from_output(stdout);
            adb::Adb::select_ready_serial(&devices, selected_serial.as_deref())
                .ok()
                .flatten()
        };
        let device_name = run_adb(&["devices", "-l"]).and_then(|stdout| {
            let online = select(&stdout);
            let preferred_tcp_missing = selected_serial.as_deref().is_some_and(|serial| {
                adb::Adb::is_tcp_serial(serial) && online.as_deref() != Some(serial)
            });
            if online.is_some() && !preferred_tcp_missing {
                return online;
            }
            let target = selected_serial.as_deref().unwrap_or(adb::BLUESTACKS_SERIAL);
            if !adb::Adb::is_tcp_serial(target) {
                return None;
            }
            run_adb(&["connect", target]);
            run_adb(&["devices", "-l"]).and_then(|stdout| select(&stdout))
        });
        AdbStatus {
            connected: device_name.is_some(),
            device_name,
        }
    })
    .await
    .map_err(|e| format!("ADB 状态检查任务失败: {e}"))
}

#[tauri::command]
pub(crate) fn get_selected_adb_device(
    state: crate::ProfileState<Mutex<AdbDeviceSettings>>,
) -> Option<String> {
    state.lock_or_recover().selected_adb_serial.clone()
}

#[tauri::command]
pub(crate) fn select_adb_device(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<AdbDeviceSettings>>,
    debug_state: crate::ProfileState<DebugSidecar>,
    serial: String,
) -> Result<AdbStatus, String> {
    let serial = serial.trim().to_string();
    if serial.is_empty() {
        return Err("设备 serial 不能为空".into());
    }
    let _work = app.state::<ProfileWork>().reserve_io()?;
    let adb_path = adb::resolve_adb_path(&app);
    adb::Adb::connect_serial(&adb_path, &serial);
    let output = adb::adb_command(&adb_path)
        .args(["devices", "-l"])
        .output()
        .map_err(|e| format!("failed to run adb: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let devices = adb::Adb::ready_devices_from_output(&stdout);
    if !devices.iter().any(|device| device.serial == serial) {
        return Err(format!("ADB 设备不在线: {serial}"));
    }
    let changed = update_selected_serial(&state, &serial, None, |next| {
        save_adb_device_settings(&app, next)
    })?;
    if changed {
        let _ = app.emit("packet-capture-context-changed", ());
        stop_debug_stream(&debug_state);
        crate::commands::emulator::clear_other_override(&app);
    }
    Ok(AdbStatus {
        connected: true,
        device_name: Some(serial),
    })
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
        let (devices, selected) = scan_online_adb_devices(selected_serial.as_deref(), |args| {
            let output = adb::adb_command(&adb_path)
                .args(args)
                .output()
                .map_err(|error| format!("无法扫描 ADB 设备：{error}"))?;
            if !output.status.success() {
                return Err(format!(
                    "无法扫描 ADB 设备：{}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        })?;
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
            let Some(preview_path) =
                capture_device_preview(&app_for_task, &adb_path, &device.serial)
            else {
                continue;
            };
            previews.push(AdbDevicePreview {
                selected: selected.as_deref() == Some(device.serial.as_str()),
                selected_mumu: matching_mumu_serials.contains(&device.serial),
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
    Ok(previews)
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
