//! Profile settings I/O and atomic publish-after-save updates.

use crate::sync_util::MutexExt;
use super::recognition::{
    normalize_ap_recovery_confirm_wait_ms, normalize_support_ce_full_gate_threshold,
    normalize_support_ce_threshold, normalize_support_icon_threshold,
    normalize_unknown_screen_timeout_count,
};
use super::{AdbDeviceSettings, RecognitionSettings};
use crate::adb::BLUESTACKS_SERIAL;
use crate::paths::profile_data_dir;
use crate::storage::{read_json_or_default, write_json_atomic};
use crate::Server;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;

/// Serialize a read-modify-write sequence under one lock and publish the new
/// in-memory value only after durable persistence succeeds.
pub(super) fn update_persisted_state<T: Copy>(
    state: &Mutex<T>,
    update: impl FnOnce(&mut T),
    persist: impl FnOnce(&T) -> Result<(), String>,
) -> Result<T, String> {
    let mut guard = state.lock_or_recover();
    let mut next = *guard;
    update(&mut next);
    persist(&next)?;
    *guard = next;
    Ok(next)
}

pub(super) fn update_recognition_settings(
    app: &crate::ProfileApp,
    state: &Mutex<RecognitionSettings>,
    update: impl FnOnce(&mut RecognitionSettings),
) -> Result<RecognitionSettings, String> {
    update_persisted_state(state, update, |settings| {
        save_recognition_settings(app, settings)
    })
}

pub(super) fn normalize_adb_serial(value: Option<String>) -> Option<String> {
    value
        .map(|serial| serial.trim().to_string())
        .filter(|serial| !serial.is_empty())
}

pub(super) fn adb_device_settings_from_value(v: &serde_json::Value) -> AdbDeviceSettings {
    let selected_adb_serial = normalize_adb_serial(
        v.get("selectedAdbSerial")
            .and_then(|value| value.as_str())
            .map(str::to_string),
    )
    .or_else(|| {
        if v.get("useBluestack").and_then(|value| value.as_bool()) == Some(true) {
            Some(BLUESTACKS_SERIAL.to_string())
        } else {
            None
        }
    });
    AdbDeviceSettings {
        selected_adb_serial,
        ..Default::default()
    }
}

pub(super) fn adb_settings_path(app: &crate::ProfileApp) -> PathBuf {
    profile_data_dir(app).join("adb_settings.json")
}

pub(crate) fn load_adb_device_settings(root: &Path) -> Result<AdbDeviceSettings, String> {
    let path = root.join("adb_settings.json");
    let value: serde_json::Value = read_json_or_default(&path, "ADB 设置")?;
    Ok(adb_device_settings_from_value(&value))
}

pub(crate) fn save_adb_device_settings(
    app: &crate::ProfileApp,
    settings: &AdbDeviceSettings,
) -> Result<(), String> {
    let path = adb_settings_path(app);
    write_json_atomic(&path, settings, "ADB 设置")
}

pub(super) fn server_settings_path(app: &crate::ProfileApp) -> PathBuf {
    profile_data_dir(app).join("server_settings.json")
}

pub(super) fn update_check_settings_path(app: &crate::ProfileApp) -> PathBuf {
    crate::paths::app_data_dir(app).join("update_check_settings.json")
}

pub(super) fn recognition_settings_path(app: &crate::ProfileApp) -> PathBuf {
    profile_data_dir(app).join("recognition_settings.json")
}

pub(crate) fn load_server_setting_from_root(
    root: &Path,
    fallback: Server,
) -> Result<Server, String> {
    let path = root.join("server_settings.json");
    let value: serde_json::Value = read_json_or_default(&path, "服务器设置")?;
    if value.is_null() {
        return Ok(fallback);
    }
    let server = value
        .get("server")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("服务器设置缺少 server 字段（{}）", path.display()))?;
    Server::from_str(server)
}

pub(crate) fn load_recognition_settings(root: &Path) -> Result<RecognitionSettings, String> {
    let path = root.join("recognition_settings.json");
    let settings: RecognitionSettings = read_json_or_default(&path, "识别设置")?;
    Ok(RecognitionSettings {
        noble_phantasm_detection_mode: settings.noble_phantasm_detection_mode,
        support_ce_threshold: normalize_support_ce_threshold(settings.support_ce_threshold)?,
        support_ce_full_gate_threshold: normalize_support_ce_full_gate_threshold(
            settings.support_ce_full_gate_threshold,
        )?,
        support_mlb_icon_threshold: normalize_support_icon_threshold(
            settings.support_mlb_icon_threshold,
            "满破图标阈值",
        )?,
        support_bond_icon_threshold: normalize_support_icon_threshold(
            settings.support_bond_icon_threshold,
            "牵绊图标阈值",
        )?,
        stop_on_bond_level_up: settings.stop_on_bond_level_up && !settings.stop_on_bond_max_level,
        stop_on_bond_max_level: settings.stop_on_bond_max_level,
        auto_capture_bond_level_up: settings.auto_capture_bond_level_up,
        verify_skill_activation: settings.verify_skill_activation,
        enable_extra_class_filter: settings.enable_extra_class_filter,
        support_full_list_ocr_fallback: settings.support_full_list_ocr_fallback,
        unknown_screen_timeout_count: normalize_unknown_screen_timeout_count(
            settings.unknown_screen_timeout_count,
            "识别超时次数",
        )?,
        ap_recovery_confirm_wait_ms: normalize_ap_recovery_confirm_wait_ms(
            settings.ap_recovery_confirm_wait_ms,
        )?,
        auto_friend_request: settings.auto_friend_request,
    })
}

pub(super) fn save_recognition_settings(
    app: &crate::ProfileApp,
    settings: &RecognitionSettings,
) -> Result<(), String> {
    let path = recognition_settings_path(app);
    write_json_atomic(&path, settings, "识别设置")
}

pub(super) fn load_last_update_check_date(
    app: &crate::ProfileApp,
) -> Result<Option<String>, String> {
    let path = update_check_settings_path(app);
    if !path.exists() {
        return Ok(None);
    }
    read_json_or_default(&path, "更新检查设置").map(Some)
}
