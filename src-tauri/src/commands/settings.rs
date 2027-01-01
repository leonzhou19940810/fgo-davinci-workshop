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
use tauri::{Emitter, Manager};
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
pub(crate) mod storm_pods;
#[cfg(test)]
use persistence::adb_device_settings_from_value;
pub(crate) use persistence::{
    load_adb_device_settings, load_recognition_settings, load_server_setting_from_root,
    save_adb_device_settings, UpdateCheckPreferences, UpdatePreferencesStore,
};
use persistence::{
    server_settings_path, update_persisted_state, update_recognition_settings,
};

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AdbDeviceSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) selected_adb_serial: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) storm_pods: std::collections::BTreeMap<String, storm_pods::PodEvidence>,
    #[serde(skip)]
    pub(crate) server_probe_revision: Option<u64>,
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
pub(crate) fn get_use_bluestack(_state: crate::ProfileState<Mutex<AdbDeviceSettings>>) -> Result<bool, String> {
    Ok(false)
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
pub(crate) fn get_notify_on_stop(
    state: crate::ProfileState<Mutex<AppUiSettings>>,
) -> Result<bool, String> {
    Ok(state.lock_or_recover().notify_on_stop)
}

/// Switching it on sends one, so the user hears it and the system can ask for permission.
#[tauri::command]
pub(crate) fn set_notify_on_stop(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<AppUiSettings>>,
    value: bool,
) -> Result<bool, String> {
    let saved = crate::commands::projects::update_app_ui_settings(&app, state.inner(), |settings| {
        settings.notify_on_stop = value;
    })?;
    if saved.notify_on_stop {
        crate::webhook::notify_desktop(&app, "提醒已开启", "停下或刷完时会这样提醒你");
    }
    Ok(saved.notify_on_stop)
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
pub(crate) fn get_welcome_guide_dismissed(
    state: crate::ProfileState<Mutex<AppUiSettings>>,
) -> Result<bool, String> {
    Ok(state.lock_or_recover().welcome_guide_dismissed)
}

#[tauri::command]
pub(crate) fn set_welcome_guide_dismissed(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<AppUiSettings>>,
    value: bool,
) -> Result<bool, String> {
    let saved = crate::commands::projects::update_app_ui_settings(&app, state.inner(), |settings| {
        settings.welcome_guide_dismissed = value;
    })?;
    Ok(saved.welcome_guide_dismissed)
}

#[tauri::command]
pub(crate) fn get_server(state: crate::ProfileState<Mutex<Server>>) -> Result<Server, String> {
    Ok(*state.lock_or_recover())
}

#[tauri::command]
pub(crate) fn get_recognition_settings(
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
) -> Result<RecognitionSettings, String> {
    Ok(*state.lock_or_recover())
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
pub(crate) fn set_skip_team_verification(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<RecognitionSettings>>,
    value: bool,
) -> Result<RecognitionSettings, String> {
    update_recognition_settings(&app, state.inner(), |settings| {
        settings.skip_team_verification = value;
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
mod github_release;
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

    {
        let mut server = state.lock_or_recover();
        save_server_choice(&server_settings_path(&app), value, true)?;
        *server = value;
    }
    server_changed(&app, &debug_state, value);
    Ok(())
}

fn save_server_choice(
    path: &std::path::Path,
    server: Server,
    explicit: bool,
) -> Result<(), String> {
    let json = serde_json::json!({"server": server, "serverExplicitlyChosen": explicit});
    write_json_atomic(path, &json, "服务器设置")
}

fn server_changed(app: &crate::ProfileApp, debug_state: &debug::DebugSidecar, value: Server) {
    debug_state.0.lock_or_recover().take();
    let _ = app.emit("packet-capture-context-changed", ());
    let _ = app.emit("server-changed", value);
    crate::profiles::windows::profile_changed(app);
}

fn explicit_server(path: &std::path::Path) -> bool {
    // Older versions wrote this file only when the user chose a server.
    match fs::read(path) {
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()
            .and_then(|v| v.get("serverExplicitlyChosen")?.as_bool())
            .unwrap_or(true),
    }
}

pub(super) fn can_detect_server(app: &crate::ProfileApp) -> bool {
    // Additional profiles always choose their server during creation.
    app.data_root() == crate::paths::app_data_dir(app.global())
        && !explicit_server(&server_settings_path(app))
}

pub(super) fn apply_detected_server(
    app: &crate::ProfileApp,
    serial: &str,
    revision: u64,
    detected: Option<Server>,
) -> Result<(), String> {
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let value = {
        let adb = app.state::<Mutex<AdbDeviceSettings>>();
        let mut device = adb.lock_or_recover();
        if device.selection_closing
            || device.selection_revision != revision
            || device.selected_adb_serial.as_deref() != Some(serial)
        {
            return Ok(());
        }
        let state = app.state::<Mutex<Server>>();
        let mut server = state.lock_or_recover();
        // A manual selection can occur while pm is running. Recheck under
        // the same lock as set_server, before writing either file or state.
        let Some(value) = detected.filter(|_| can_detect_server(app)) else {
            device.server_probe_revision = Some(revision);
            return Ok(());
        };
        save_server_choice(&server_settings_path(app), value, false)?;
        device.server_probe_revision = Some(revision);
        if *server == value {
            return Ok(());
        }
        *server = value;
        value
    };
    server_changed(app, &app.state::<debug::DebugSidecar>(), value);
    Ok(())
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub(crate) enum ApplicationUpdateCheckResult<T = ApplicationUpdateMetadata> {
    Update(T),
    UpToDate,
    Cancelled,
}
use ApplicationUpdateCheckResult::{Cancelled, UpToDate, Update};

struct UpdateVersions {
    process: semver::Version,
    baseline: semver::Version,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApplicationUpdateMetadata {
    rid: Option<tauri::ResourceId>,
    can_install: bool,
    source: String,
    release_url: String,
    current_version: String,
    version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
    raw_json: serde_json::Value,
}

impl ApplicationUpdateMetadata {
    fn new(
        process: &semver::Version,
        release: github_release::Release,
        raw_json: serde_json::Value,
        rid: Option<tauri::ResourceId>,
    ) -> Self {
        Self {
            rid,
            can_install: rid.is_some(),
            source: if rid.is_some() { "updater" } else { "github" }.into(),
            release_url: release.release_url,
            current_version: process.to_string(),
            version: release.version.to_string(),
            body: release.body,
            raw_json,
        }
    }
}

async fn signed_release_details(
    process: &semver::Version,
    version: &semver::Version,
    notes: Option<&str>,
    history: &serde_json::Value,
    fetch: impl std::future::Future<Output = Result<Option<github_release::Release>, String>>,
) -> github_release::Release {
    let format = |notes| {
        update_notes::format_update_notes(
            &process.to_string(),
            &version.to_string(),
            notes,
            history,
        )
    };
    let mut release = github_release::Release {
        version: version.clone(),
        release_url: github_release::canonical_url(version),
        body: format(notes),
    };
    if github_release::is_placeholder(release.body.as_deref()) {
        if let Ok(Some(details)) = fetch.await {
            if details.version == *version {
                release.release_url = details.release_url;
                if let Some(body) = details.body.as_deref() {
                    release.body = format(Some(body));
                }
            }
        }
    }
    release
}

async fn check_signed_update(
    webview: &tauri::Webview,
    versions: &UpdateVersions,
    allowed: &impl Fn() -> bool,
) -> Result<ApplicationUpdateCheckResult, String> {
    let updater = crate::platform::application_updater(webview).map_err(|err| err.to_string())?;
    let response = tokio::time::timeout(std::time::Duration::from_secs(6), updater.check()).await;
    if !allowed() {
        return Ok(Cancelled);
    }
    let Some(update) = response
        .map_err(|_| "签名源请求超时".to_string())?
        .map_err(|err| err.to_string())?
    else {
        return Ok(UpToDate);
    };
    let version = semver::Version::parse(&update.version).map_err(|err| err.to_string())?;
    if !github_release::is_newer(&version, &versions.baseline) {
        return Ok(UpToDate);
    }
    if !github_release::is_fork_download(update.download_url.as_str()) {
        return Err("签名源下载地址不属于达·芬奇工房仓库".into());
    }

    let release = signed_release_details(
        &versions.process,
        &version,
        update.body.as_deref(),
        &update.raw_json["releaseHistory"],
        github_release::for_version(&versions.process, &version),
    )
    .await;
    Ok(Update(ApplicationUpdateMetadata::new(
        &versions.process,
        release,
        update.raw_json.clone(),
        Some(webview.resources_table().add(update)),
    )))
}

enum SignedFeed {
    Disabled,
    Current,
    Failed(String),
}

fn github_fallback(
    process: &semver::Version,
    signed: SignedFeed,
    github: Result<ApplicationUpdateCheckResult<github_release::Release>, String>,
) -> Result<ApplicationUpdateCheckResult, String> {
    match github {
        Ok(Update(release)) => Ok(Update(ApplicationUpdateMetadata::new(
            process,
            release,
            serde_json::json!({}),
            None,
        ))),
        Ok(UpToDate) => Ok(UpToDate),
        Ok(Cancelled) => Ok(Cancelled),
        Err(err) => match signed {
            SignedFeed::Current => Ok(UpToDate),
            SignedFeed::Disabled => Err(format!("GitHub 和只读镜像检查失败：{err}")),
            SignedFeed::Failed(reason) => Err(format!(
                "签名更新源检查失败：{reason}。GitHub 和只读镜像检查失败：{err}"
            )),
        },
    }
}

async fn discover_update(
    webview: &tauri::Webview,
    versions: &UpdateVersions,
    allowed: impl Fn() -> bool,
) -> Result<ApplicationUpdateCheckResult, String> {
    let config = webview.config();
    let enabled = crate::platform::updater_endpoints_enabled(config)
        && config.plugins.0["updater"]["endpoints"]
            .as_array()
            .is_some_and(|endpoints| {
                endpoints
                    .iter()
                    .all(|url| url.as_str().is_some_and(github_release::is_fork_download))
            });
    let feed = if enabled {
        match check_signed_update(webview, versions, &allowed).await {
            Ok(UpToDate) => SignedFeed::Current,
            Ok(result) => return Ok(result),
            Err(reason) => SignedFeed::Failed(reason),
        }
    } else {
        SignedFeed::Disabled
    };
    github_fallback(
        &versions.process,
        feed,
        github_release::latest(versions, allowed).await,
    )
}

async fn check_update_with<
    F: std::future::Future<Output = Result<ApplicationUpdateCheckResult, String>>,
>(
    store: &UpdatePreferencesStore,
    manual: Option<bool>,
    process: &semver::Version,
    discover: impl FnOnce(UpdateVersions) -> F,
    close: impl FnOnce(tauri::ResourceId),
) -> Result<ApplicationUpdateCheckResult, String> {
    if !store.allows_check(manual) {
        return Ok(Cancelled);
    }
    let result = discover(UpdateVersions {
        process: process.clone(),
        baseline: store.effective_current(process),
    })
    .await;
    // A different account may disable automatic checks or finish an install
    // while a request is pending. Retire native resources before returning.
    let result = match result {
        Ok(Cancelled) => return Ok(Cancelled),
        Err(_) if !store.allows_check(manual) => return Ok(Cancelled),
        other => other?,
    };
    let timestamp = std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_millis();
    if !store.complete_check(manual, timestamp as i64) {
        if let Update(ApplicationUpdateMetadata { rid: Some(rid), .. }) = result {
            close(rid);
        }
        return Ok(Cancelled);
    }
    Ok(match result {
        Update(update) if store.is_version_superseded(&update.version, process)? => {
            if let Some(rid) = update.rid {
                close(rid);
            }
            UpToDate
        }
        completed => completed,
    })
}

#[tauri::command]
pub(crate) async fn check_application_update(
    webview: tauri::Webview,
    store: tauri::State<'_, UpdatePreferencesStore>,
    manual: Option<bool>,
) -> Result<ApplicationUpdateCheckResult, String> {
    if !crate::profiles::windows::is_account_window(webview.label()) {
        return Err("请从账号窗口检查应用更新".into());
    }
    let store = store.inner();
    let webview = &webview;
    check_update_with(
        store,
        manual,
        &webview.app_handle().package_info().version,
        |versions| async move {
            discover_update(webview, &versions, || store.allows_check(manual)).await
        },
        |rid| {
            let _ = webview.resources_table().close(rid);
        },
    )
    .await
}

#[tauri::command]
pub(crate) fn is_application_update_superseded(
    app: tauri::AppHandle,
    store: tauri::State<'_, UpdatePreferencesStore>,
    version: String,
) -> Result<bool, String> {
    store.is_version_superseded(&version, &app.package_info().version)
}

#[tauri::command]
pub(crate) fn mark_application_update_installed(
    app: tauri::AppHandle,
    store: tauri::State<'_, UpdatePreferencesStore>,
    version: String,
) -> Result<(), String> {
    let version = store.mark_installed(&version)?;
    app.emit("application-update-installed", &version)
        .map_err(|err| format!("广播已安装版本失败：{err}"))
}

#[tauri::command]
pub(crate) fn get_update_check_preferences(
    store: tauri::State<'_, UpdatePreferencesStore>,
) -> Result<UpdateCheckPreferences, String> {
    store.load()
}

fn save_update_preferences(
    app: &tauri::AppHandle,
    store: &UpdatePreferencesStore,
    change: impl FnOnce(&mut UpdateCheckPreferences),
) -> Result<UpdateCheckPreferences, String> {
    let saved = store.update(change)?;
    if let Err(err) = app.emit("update-check-preferences-changed", &saved) {
        tracing::warn!("同步更新检查偏好失败：{err}");
    }
    Ok(saved)
}

#[tauri::command]
pub(crate) fn set_auto_check_updates(
    app: tauri::AppHandle,
    store: tauri::State<'_, UpdatePreferencesStore>,
    value: bool,
) -> Result<UpdateCheckPreferences, String> {
    save_update_preferences(&app, &store, |prefs| prefs.auto_check_on_startup = value)
}

#[tauri::command]
pub(crate) fn dismiss_update_reminder(
    app: tauri::AppHandle,
    store: tauri::State<'_, UpdatePreferencesStore>,
    version: Option<String>,
) -> Result<UpdateCheckPreferences, String> {
    save_update_preferences(&app, &store, |prefs| prefs.dismissed_version = version)
}
