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
use std::io::{self, Write};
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
        storm_pods: v
            .get("stormPods")
            .and_then(|pods| serde_json::from_value(pods.clone()).ok())
            .unwrap_or_default(),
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
        skip_team_verification: settings.skip_team_verification,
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

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateCheckPreferences {
    pub(super) auto_check_on_startup: bool,
    pub(super) dismissed_version: Option<String>,
    pub(super) last_checked_at_ms: Option<i64>,
}

impl Default for UpdateCheckPreferences {
    fn default() -> Self {
        Self {
            auto_check_on_startup: true,
            dismissed_version: None,
            last_checked_at_ms: None,
        }
    }
}

// Only an explicit preference change may replace a damaged file. A recovered
// boolean is still authoritative even when an unrelated field is unreadable.
#[derive(Default)]
struct LoadedPreferences {
    preferences: UpdateCheckPreferences,
    damaged: bool,
    raw_bytes: Option<Vec<u8>>,
}

impl LoadedPreferences {
    fn decode(bytes: Vec<u8>) -> Self {
        let value = serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default();
        if let Some(date) = value.as_str() {
            if date.len() == 10 && chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok() {
                return Self::default();
            }
        }
        if value.is_object() {
            if let Ok(preferences) = serde::Deserialize::deserialize(&value) {
                return Self {
                    preferences,
                    ..Self::default()
                };
            }
        }
        Self {
            preferences: UpdateCheckPreferences {
                auto_check_on_startup: value["autoCheckOnStartup"].as_bool().unwrap_or(false),
                dismissed_version: value["dismissedVersion"].as_str().map(str::to_owned),
                last_checked_at_ms: value["lastCheckedAtMs"].as_i64(),
            },
            damaged: true,
            raw_bytes: Some(bytes),
        }
    }
}

pub(super) fn backup_damaged_preferences(
    path: &Path,
    bytes: &[u8],
    timestamp: i64,
) -> io::Result<()> {
    let stem = format!("update_check_settings.corrupt-{timestamp}");
    let mut suffix = 0;
    loop {
        let name = if suffix == 0 {
            format!("{stem}.json")
        } else {
            format!("{stem}-{suffix}.json")
        };
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path.with_file_name(name))
        {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                suffix += 1;
                continue;
            }
            Err(err) => return Err(err),
        };
        file.write_all(bytes)?;
        return file.sync_all();
    }
}

// All account windows share one file and one process-local installed version.
// Neither lock is held during network requests.
pub(crate) struct UpdatePreferencesStore {
    path: PathBuf,
    writer: Mutex<()>,
    installed_pending_restart: Mutex<Option<semver::Version>>,
}

impl UpdatePreferencesStore {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            path: root.join("update_check_settings.json"),
            writer: Mutex::new(()),
            installed_pending_restart: Mutex::new(None),
        }
    }

    fn read(&self) -> Result<LoadedPreferences, String> {
        match std::fs::read(&self.path) {
            Ok(bytes) => Ok(LoadedPreferences::decode(bytes)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
            Err(err) => Err(format!("读取更新检查设置失败：{err}")),
        }
    }

    pub(super) fn load(&self) -> Result<UpdateCheckPreferences, String> {
        self.read().map(|loaded| loaded.preferences)
    }

    pub(super) fn allows_check(&self, manual: Option<bool>) -> bool {
        manual.unwrap_or(true) || self.load().is_ok_and(|prefs| prefs.auto_check_on_startup)
    }

    pub(super) fn update(
        &self,
        change: impl FnOnce(&mut UpdateCheckPreferences),
    ) -> Result<UpdateCheckPreferences, String> {
        self.update_with_backup(change, |path, bytes| {
            let timestamp = std::time::UNIX_EPOCH
                .elapsed()
                .unwrap_or_default()
                .as_millis();
            backup_damaged_preferences(path, bytes, timestamp as i64)
        })
    }

    pub(super) fn update_with_backup(
        &self,
        change: impl FnOnce(&mut UpdateCheckPreferences),
        backup: impl FnOnce(&Path, &[u8]) -> io::Result<()>,
    ) -> Result<UpdateCheckPreferences, String> {
        let _guard = self.writer.lock_or_recover();
        let loaded = self.read()?;
        if loaded.damaged {
            let bytes = loaded
                .raw_bytes
                .as_deref()
                .ok_or("无法读取损坏的更新检查设置原件")?;
            backup(&self.path, bytes)
                .map_err(|err| format!("备份损坏的更新检查设置失败，已保留原件：{err}"))?;
        }
        let mut preferences = loaded.preferences;
        change(&mut preferences);
        write_json_atomic(&self.path, &preferences, "更新检查设置")?;
        Ok(preferences)
    }

    // Commit the completion check and timestamp under the same lock as a
    // concurrent opt-out. A failed timestamp write never invalidates a result.
    pub(super) fn complete_check(&self, manual: Option<bool>, timestamp_ms: i64) -> bool {
        let _guard = self.writer.lock_or_recover();
        let loaded = match self.read() {
            Ok(loaded) => loaded,
            Err(err) => {
                tracing::warn!("无法读取更新检查设置：{err}");
                return manual.unwrap_or(true);
            }
        };
        if manual == Some(false) && !loaded.preferences.auto_check_on_startup {
            return false;
        }
        if let Err(err) = self.record_last_update_check(loaded, timestamp_ms) {
            tracing::warn!("记录更新检查时间失败：{err}");
        }
        true
    }

    fn record_last_update_check(
        &self,
        mut loaded: LoadedPreferences,
        timestamp_ms: i64,
    ) -> Result<(), String> {
        if loaded.damaged {
            return Ok(());
        }
        loaded.preferences.last_checked_at_ms = Some(timestamp_ms);
        write_json_atomic(&self.path, &loaded.preferences, "更新检查设置")
    }

    pub(crate) fn mark_installed(&self, version: &str) -> Result<String, String> {
        let version =
            semver::Version::parse(version).map_err(|err| format!("已安装版本格式错误：{err}"))?;
        let mut pending = self.installed_pending_restart.lock_or_recover();
        if let Some(installed) = pending.as_ref() {
            if !version.cmp_precedence(installed).is_gt() {
                return Ok(installed.to_string());
            }
        }
        let saved = version.to_string();
        *pending = Some(version);
        Ok(saved)
    }

    pub(super) fn effective_current(&self, process: &semver::Version) -> semver::Version {
        self.installed_pending_restart
            .lock_or_recover()
            .as_ref()
            .filter(|version| version.cmp_precedence(process).is_gt())
            .unwrap_or(process)
            .clone()
    }

    pub(crate) fn is_version_superseded(
        &self,
        candidate: &str,
        process: &semver::Version,
    ) -> Result<bool, String> {
        let version =
            semver::Version::parse(candidate).map_err(|err| format!("更新版本格式错误：{err}"))?;
        Ok(!super::github_release::is_newer(
            &version,
            &self.effective_current(process),
        ))
    }
}
