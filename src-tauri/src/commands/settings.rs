//! Persisted application settings and related IPC commands.
//!
//! Settings in this module are backend-owned state: commands update the shared
//! Tauri state and persist the matching JSON file in the current profile. Server
//! switches also invalidate idle sidecars so future CV calls load the selected
//! server resources.

use crate::sync_util::MutexExt;
use crate::commands::debug;
use crate::device_operation::DeviceOperationCoordinator;
use crate::paths::{AppUiSettings, StartupMigrationStatus};
use crate::runner::bond_level_up_screenshot_dir;
use crate::storage::write_json_atomic;
use crate::Server;
use std::fs;
use std::sync::Mutex;
use tauri_plugin_opener::OpenerExt;

mod recognition;
use recognition::{
    apply_stop_on_bond_level_up, apply_stop_on_bond_max_level,
    normalize_ap_recovery_confirm_wait_ms, normalize_support_ce_full_gate_threshold,
    normalize_support_ce_threshold, normalize_support_icon_threshold,
    normalize_unknown_screen_timeout_count,
};
// Keep the existing settings facade, including its validation limits.
#[allow(unused_imports)]
pub(crate) use recognition::{
    normalize_recognition_threshold, NoblePhantasmDetectionMode, RecognitionSettings, ThresholdKey,
    AP_RECOVERY_CONFIRM_WAIT_MS_DEFAULT, AP_RECOVERY_CONFIRM_WAIT_MS_MAX,
    AP_RECOVERY_CONFIRM_WAIT_MS_MIN, SUPPORT_CE_FULL_GATE_THRESHOLD_DEFAULT,
    SUPPORT_CE_FULL_GATE_THRESHOLD_MAX, SUPPORT_CE_FULL_GATE_THRESHOLD_MIN,
    SUPPORT_CE_THRESHOLD_DEFAULT, SUPPORT_CE_THRESHOLD_MAX, SUPPORT_CE_THRESHOLD_MIN,
    SUPPORT_ICON_THRESHOLD_DEFAULT, SUPPORT_ICON_THRESHOLD_MAX, SUPPORT_ICON_THRESHOLD_MIN,
    UNKNOWN_SCREEN_TIMEOUT_COUNT_DEFAULT, UNKNOWN_SCREEN_TIMEOUT_COUNT_MAX,
    UNKNOWN_SCREEN_TIMEOUT_COUNT_MIN, UNKNOWN_SCREEN_TIMEOUT_COUNT_UNLIMITED,
};

mod persistence;
#[cfg(test)]
use persistence::adb_device_settings_from_value;
pub(crate) use persistence::{
    load_adb_device_settings, load_recognition_settings, load_server_setting_from_root,
    save_adb_device_settings,
};
use persistence::{
    load_last_update_check_date, server_settings_path, update_check_settings_path,
    update_persisted_state, update_recognition_settings,
};

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AdbDeviceSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) selected_adb_serial: Option<String>,
    // Runtime generation invalidates in-flight queries, including A -> B -> A.
    #[serde(skip)]
    pub(crate) selection_revision: u64,
    #[serde(skip)]
    pub(crate) selection_closing: bool,
}

impl AdbDeviceSettings {
    pub(crate) fn set_selection_closing(&mut self, closing: bool) {
        self.selection_closing = closing;
        if closing {
            self.selection_revision = self.selection_revision.wrapping_add(1);
        }
    }
}

#[tauri::command]
pub(crate) fn get_use_bluestack(_state: crate::ProfileState<Mutex<AdbDeviceSettings>>) -> bool {
    false
}

#[tauri::command]
pub(crate) fn set_use_bluestack(
    _app: crate::ProfileApp,
    _state: crate::ProfileState<Mutex<AdbDeviceSettings>>,
    _value: bool,
) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub(crate) fn get_show_workshop_companion(
    state: crate::ProfileState<Mutex<AppUiSettings>>,
) -> Result<bool, String> {
    Ok(state.lock_or_recover().show_workshop_companion)
}

#[tauri::command]
pub(crate) fn set_show_workshop_companion(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<AppUiSettings>>,
    value: bool,
) -> Result<bool, String> {
    let saved = crate::commands::projects::update_app_ui_settings(&app, state.inner(), |settings| {
        settings.show_workshop_companion = value;
    })?;
    Ok(saved.show_workshop_companion)
}

#[tauri::command]
pub(crate) fn get_home_onboarding_dismissed(
    state: crate::ProfileState<Mutex<AppUiSettings>>,
) -> Result<bool, String> {
    Ok(state.lock_or_recover().home_onboarding_dismissed)
}

#[tauri::command]
pub(crate) fn set_home_onboarding_dismissed(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<AppUiSettings>>,
    value: bool,
) -> Result<bool, String> {
    let saved = crate::commands::projects::update_app_ui_settings(&app, state.inner(), |settings| {
        settings.home_onboarding_dismissed = value;
    })?;
    Ok(saved.home_onboarding_dismissed)
}

#[tauri::command]
pub(crate) fn get_server(state: crate::ProfileState<Mutex<Server>>) -> Server {
    *state.lock_or_recover()
}

#[tauri::command]
pub(crate) fn get_recognition_settings(
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
) -> RecognitionSettings {
    *state.lock_or_recover()
}

#[tauri::command]
pub(crate) fn set_noble_phantasm_detection_mode(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: NoblePhantasmDetectionMode,
) -> Result<RecognitionSettings, String> {
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.noble_phantasm_detection_mode = value;
    })
}

#[tauri::command]
pub(crate) fn set_support_ce_threshold(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: f64,
) -> Result<RecognitionSettings, String> {
    let value = normalize_support_ce_threshold(value)?;
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.support_ce_threshold = value;
    })
}

#[tauri::command]
pub(crate) fn set_support_ce_full_gate_threshold(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: f64,
) -> Result<RecognitionSettings, String> {
    let value = normalize_support_ce_full_gate_threshold(value)?;
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.support_ce_full_gate_threshold = value;
    })
}

#[tauri::command]
pub(crate) fn set_support_mlb_icon_threshold(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: f64,
) -> Result<RecognitionSettings, String> {
    let value = normalize_support_icon_threshold(value, "满破图标阈值")?;
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.support_mlb_icon_threshold = value;
    })
}

#[tauri::command]
pub(crate) fn set_support_bond_icon_threshold(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: f64,
) -> Result<RecognitionSettings, String> {
    let value = normalize_support_icon_threshold(value, "牵绊图标阈值")?;
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.support_bond_icon_threshold = value;
    })
}

#[tauri::command]
pub(crate) fn set_stop_on_bond_level_up(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: bool,
) -> Result<RecognitionSettings, String> {
    update_recognition_settings(&app, state.inner(), |settings| {
        apply_stop_on_bond_level_up(settings, value);
    })
}

#[tauri::command]
pub(crate) fn set_stop_on_bond_max_level(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: bool,
) -> Result<RecognitionSettings, String> {
    update_recognition_settings(&app, state.inner(), |settings| {
        apply_stop_on_bond_max_level(settings, value);
    })
}

#[tauri::command]
pub(crate) fn set_auto_capture_bond_level_up(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: bool,
) -> Result<RecognitionSettings, String> {
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.auto_capture_bond_level_up = value;
    })
}

#[tauri::command]
pub(crate) fn open_bond_level_up_screenshot_folder(app: crate::ProfileApp) -> Result<(), String> {
    let dir = bond_level_up_screenshot_dir(&app);
    fs::create_dir_all(&dir).map_err(|err| format!("创建牵绊升级截图目录失败: {err}"))?;
    app.opener()
        .open_path(dir.to_string_lossy().into_owned(), None::<String>)
        .map_err(|err| format!("打开牵绊升级截图目录失败: {err}"))
}

#[tauri::command]
pub(crate) fn set_verify_skill_activation(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: bool,
) -> Result<RecognitionSettings, String> {
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.verify_skill_activation = value;
    })
}

#[tauri::command]
pub(crate) fn set_enable_extra_class_filter(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: bool,
) -> Result<RecognitionSettings, String> {
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.enable_extra_class_filter = value;
    })
}

#[tauri::command]
pub(crate) fn set_support_full_list_ocr_fallback(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: bool,
) -> Result<RecognitionSettings, String> {
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.support_full_list_ocr_fallback = value;
    })
}

#[tauri::command]
pub(crate) fn set_auto_friend_request(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: bool,
) -> Result<RecognitionSettings, String> {
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.auto_friend_request = value;
    })
}

#[tauri::command]
pub(crate) fn set_ap_recovery_confirm_wait_ms(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: u32,
) -> Result<RecognitionSettings, String> {
    let value = normalize_ap_recovery_confirm_wait_ms(value)?;
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.ap_recovery_confirm_wait_ms = value;
    })
}

#[tauri::command]
pub(crate) fn set_unknown_screen_timeout_count(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: u32,
) -> Result<RecognitionSettings, String> {
    let value = normalize_unknown_screen_timeout_count(value, "识别超时次数")?;
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.unknown_screen_timeout_count = value;
    })
}

#[tauri::command]
pub(crate) async fn run_startup_migration(
    app: crate::ProfileApp,
    status: tauri::State<'_, StartupMigrationStatus>,
) -> Result<StartupMigrationStatus, String> {
    if let Err(err) = crate::battle_statistics::initialize(&app) {
        eprintln!("[battle-statistics] {err}");
    }
    Ok(status.inner().clone())
}

mod debug_settings;
mod update_notes;
pub(crate) use debug_settings::*;
mod touch_control;
pub(crate) use touch_control::*;

#[cfg(test)]
mod tests;

#[tauri::command]
pub(crate) fn set_server(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<Server>>,
    coordinator: crate::ProfileState<DeviceOperationCoordinator>,
    debug_state: crate::ProfileState<debug::DebugSidecar>,
    value: Server,
) -> Result<(), String> {
    // Refuse to flip mid-run: the runner cached templates / OCR model /
    // localized servant metadata for the *previous* server when it spawned;
    // changing the global setting now would silently desync those caches.
    coordinator
        .require_idle()
        .map_err(|_| "自动化正在运行中，请先停止后再切换服务器".to_string())?;

    let path = server_settings_path(&app);
    let json = serde_json::json!({ "server": value.to_string() });
    write_json_atomic(&path, &json, "服务器设置")?;
    *state.lock_or_recover() = value;
    let _ = app.emit("packet-capture-context-changed", ());
    crate::profiles::windows::profile_changed(&app);

    // Tear down any idle sidecar so the next debug or automation call
    // respawns it with the new server's templates / OCR model.
    {
        let mut guard = debug_state.0.lock_or_recover();
        guard.take();
    }

    Ok(())
}

#[tauri::command]
pub(crate) async fn check_application_update(
    webview: tauri::Webview,
) -> Result<Option<ApplicationUpdateMetadata>, String> {
    use tauri::Manager;

    if !crate::profiles::windows::is_account_window(webview.label()) {
        return Err("请从账号窗口检查应用更新".into());
    }
    if !crate::platform::updater_endpoints_enabled(webview.config()) {
        return Err(
            "当前构建未配置自动更新源，请前往 GitHub Releases 手动升级。"
                .into(),
        );
    }
    let update = crate::platform::application_updater(&webview)
        .map_err(|error| error.to_string())?
        .check()
        .await
        .map_err(|error| error.to_string())?;
    Ok(update.map(|update| ApplicationUpdateMetadata {
        current_version: update.current_version.clone(),
        version: update.version.clone(),
        body: update_notes::format_update_notes(
            &update.current_version,
            &update.version,
            update.body.as_deref(),
            &update.raw_json["releaseHistory"],
        ),
        raw_json: update.raw_json.clone(),
        rid: webview.resources_table().add(update),
    }))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApplicationUpdateMetadata {
    rid: tauri::ResourceId,
    current_version: String,
    version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
    raw_json: serde_json::Value,
}

#[tauri::command]
pub(crate) fn should_check_updates_today(
    app: crate::ProfileApp,
    today: String,
) -> Result<bool, String> {
    if !crate::platform::updater_endpoints_enabled(app.config()) {
        return Ok(false);
    }
    Ok(load_last_update_check_date(&app)?.as_deref() != Some(today.as_str()))
}

#[tauri::command]
pub(crate) fn mark_update_checked_today(
    app: crate::ProfileApp,
    date: String,
) -> Result<(), String> {
    let path = update_check_settings_path(&app);
    write_json_atomic(&path, &date, "更新检查设置")
}
