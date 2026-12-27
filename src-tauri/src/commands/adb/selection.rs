//! ADB device selection, revisions and persistence.

use crate::sync_util::MutexExt;
use super::*;

pub(super) fn manual_adb_endpoint(host: &str, port: &str) -> Result<String, String> {
    let port = port
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|&port| port != 0)
        .ok_or("请输入 1-65535 之间的端口号")?;
    let host = host.trim();
    let address = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    let invalid_host = "请输入设备的 IP 地址或主机名，端口号请单独填写";
    if address.is_empty()
        || address.contains(['[', ']', '/', '\\', '@', '?', '#'])
        || address.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(invalid_host.into());
    }
    if address.contains(':') {
        let ip = address.split_once('%').map_or(address, |(ip, _)| ip);
        ip.parse::<Ipv6Addr>().map_err(|_| invalid_host)?;
        return Ok(format!("[{address}]:{port}"));
    }
    if host != address {
        return Err(invalid_host.into());
    }
    Ok(format!("{host}:{port}"))
}

pub(super) fn check_adb_connect_response(
    serial: &str,
    exit_success: bool,
    stdout: &str,
    stderr: &str,
) -> Result<(), String> {
    let response = stdout.trim();
    // ADB can print a connection error to stdout and still exit successfully.
    if exit_success
        && ["connected to ", "already connected to "]
            .iter()
            .any(|prefix| response.starts_with(prefix))
    {
        return Ok(());
    }

    let (message, diagnostics) = if exit_success {
        (
            format!("无法确认 ADB 已连接 {serial}，可重新扫描设备或重试"),
            [response, stderr.trim()],
        )
    } else {
        (
            format!("adb connect {serial} 失败"),
            [stderr.trim(), response],
        )
    };
    match diagnostics.into_iter().find(|detail| !detail.is_empty()) {
        Some(detail) => Err(format!("{message}: {detail}")),
        None => Err(message),
    }
}

pub(super) fn persist_auto_selected_serial(
    app: &crate::ProfileApp,
    state: &crate::ProfileState<Mutex<AdbDeviceSettings>>,
    serial: Option<&str>,
    debug_state: Option<&DebugSidecar>,
    expected_revision: u64,
) -> Result<(), String> {
    let Some(serial) = serial else {
        return Ok(());
    };
    // A device that drops out for a moment must not hand the feeding to another.
    let changed = app
        .state::<crate::commands::automation::ServantFeedStore>()
        .while_idle(|| {
            update_selected_serial(state, serial, Some(expected_revision), |next| {
                save_adb_device_settings(app, next)
            })
        })
        .unwrap_or(Ok(false))?;
    if changed {
        let _ = app.emit("packet-capture-context-changed", ());
        crate::commands::emulator::clear_other_override(app);
        if let Some(debug_state) = debug_state {
            stop_debug_stream(debug_state);
        }
    }
    Ok(())
}

pub(super) fn update_selected_serial(
    state: &Mutex<AdbDeviceSettings>,
    serial: &str,
    expected_revision: Option<u64>,
    persist: impl FnOnce(&AdbDeviceSettings) -> Result<(), String>,
) -> Result<bool, String> {
    let mut settings = state.lock_or_recover();
    if settings.selection_closing {
        return match expected_revision {
            Some(_) => Ok(false),
            None => Err("当前账号窗口正在关闭".into()),
        };
    }
    if expected_revision.is_some_and(|revision| settings.selection_revision != revision) {
        return Ok(false);
    }
    let changed = settings.selected_adb_serial.as_deref() != Some(serial);
    if !changed && expected_revision.is_some() {
        return Ok(false);
    }
    let mut next = settings.clone();
    next.selected_adb_serial = Some(serial.into());
    next.selection_revision = next.selection_revision.wrapping_add(1);
    // Both manual and automatic changes hold the same lock through persistence.
    // A failed write leaves the previous selection and revision intact.
    if changed {
        persist(&next)?;
    }
    *settings = next;
    Ok(changed)
}

pub(super) fn stop_debug_stream(debug_state: &DebugSidecar) {
    {
        let mut guard = debug_state.0.lock_or_recover();
        if let Some(client) = guard.as_mut() {
            if client.stream_size().is_some() {
                if let Err(err) = client.stop_stream() {
                    eprintln!("[adb] stop debug stream after device selection failed: {err}");
                }
            }
        }
    }
    debug_state.schedule_idle_hibernation();
}
