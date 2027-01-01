//! App data and resource path resolution.
//! All persisted user data must be rooted under Tauri's app_data_dir.

use crate::platform::copy_symlink;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::Manager;

pub(crate) fn app_data_dir(app: &tauri::AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_data_dir()
        .expect("failed to resolve app data dir");
    fs::create_dir_all(&dir).ok();
    dir
}

pub(crate) fn profile_data_dir(app: &crate::ProfileApp) -> PathBuf {
    app.data_root().to_path_buf()
}

fn dir_has_data(path: &Path, ignored_entries: &[&str]) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    for entry in entries.flatten() {
        if ignored_entries.iter().any(|name| entry.file_name() == *name) {
            continue;
        }
        let entry_path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&entry_path) else {
            continue;
        };
        if metadata.is_file() || metadata.file_type().is_symlink() {
            return true;
        }
        if metadata.is_dir() && dir_has_data(&entry_path, &[]) {
            return true;
        }
    }
    false
}

const MIGRATION_MARKER_FILE: &str = "identifier-migration.json";
const MIGRATION_STAGING_DIR: &str = ".identifier-migration-staging";
const MIGRATION_IN_PROGRESS_FILE: &str = ".identifier-migration-in-progress.json";

const PRODUCTION_DAVINCI_IDENTIFIER: &str = "com.leonzhou.davinci";
const LEGACY_XIAOTONGX_IDENTIFIER: &str = "com.xiaotongx.mash";

pub(crate) fn legacy_app_data_candidates(current: &Path) -> Vec<PathBuf> {
    let Some(parent) = current.parent() else {
        return Vec::new();
    };
    let Some(current_name) = current.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    // Strictly scope legacy migration to production bundle identifiers so isolated QA
    // configs (e.g. `com.xiaotongx.mash.chaldea-qa`) never inherit production accounts
    // or packet-capture secrets.
    let legacy_names: &[&str] = match current_name {
        PRODUCTION_DAVINCI_IDENTIFIER => &[LEGACY_XIAOTONGX_IDENTIFIER, "com.mash.app", "mash"],
        LEGACY_XIAOTONGX_IDENTIFIER => &["com.mash.app", "mash"],
        _ => &[],
    };
    legacy_names
        .iter()
        .map(|name| parent.join(name))
        .filter(|path| path != current)
        .collect()
}

fn copy_dir_contents_with_ignores(
    src: &Path,
    dst: &Path,
    ignored_top_level: &[&str],
) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("create destination dir failed: {e}"))?;
    for entry in fs::read_dir(src).map_err(|e| format!("read source dir failed: {e}"))? {
        let entry = entry.map_err(|e| format!("read source entry failed: {e}"))?;
        let name = entry.file_name();
        if ignored_top_level.iter().any(|ignored| name == *ignored) {
            continue;
        }
        let entry_src = entry.path();
        let entry_dst = dst.join(&name);
        let metadata = fs::symlink_metadata(&entry_src)
            .map_err(|e| format!("read source metadata failed: {e}"))?;
        if metadata.file_type().is_symlink() {
            copy_symlink(&entry_src, &entry_dst)?;
        } else if metadata.is_dir() {
            copy_dir_contents_with_ignores(&entry_src, &entry_dst, &[])?;
        } else if metadata.is_file() {
            if let Some(parent) = entry_dst.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("create destination dir failed: {e}"))?;
            }
            fs::copy(&entry_src, &entry_dst).map_err(|e| format!("copy file failed: {e}"))?;
            fs::set_permissions(&entry_dst, metadata.permissions())
                .map_err(|e| format!("set file permissions failed: {e}"))?;
        }
    }
    Ok(())
}

fn commit_staged_dir(staging: &Path, dst: &Path, ignored_top_level: &[&str]) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("create destination dir failed: {e}"))?;
    for entry in fs::read_dir(staging).map_err(|e| format!("read staging dir failed: {e}"))? {
        let entry = entry.map_err(|e| format!("read staging entry failed: {e}"))?;
        let name = entry.file_name();
        if ignored_top_level.iter().any(|ignored| name == *ignored) {
            continue;
        }
        let entry_src = entry.path();
        let entry_dst = dst.join(&name);
        let src_meta = fs::symlink_metadata(&entry_src)
            .map_err(|e| format!("read staging metadata failed: {e}"))?;
        match fs::symlink_metadata(&entry_dst) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                fs::rename(&entry_src, &entry_dst)
                    .map_err(|e| format!("commit migrated entry failed: {e}"))?;
            }
            Ok(dst_meta) if src_meta.is_dir() && dst_meta.is_dir() => {
                commit_staged_dir(&entry_src, &entry_dst, &[])?;
                fs::remove_dir(&entry_src)
                    .map_err(|e| format!("remove merged staging dir failed: {e}"))?;
            }
            Ok(dst_meta) if !src_meta.is_dir() && !dst_meta.is_dir() => {
                fs::remove_file(&entry_dst)
                    .map_err(|e| format!("replace partial migrated file failed: {e}"))?;
                fs::rename(&entry_src, &entry_dst)
                    .map_err(|e| format!("commit migrated file failed: {e}"))?;
            }
            Ok(_) => {
                return Err(format!(
                    "migration destination entry type conflict at {}",
                    entry_dst.display()
                ));
            }
            Err(err) => {
                return Err(format!("inspect migration destination failed: {err}"));
            }
        }
    }
    Ok(())
}

fn read_in_progress_marker(marker_path: &Path) -> Option<(PathBuf, PathBuf)> {
    let raw = fs::read_to_string(marker_path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let from = value
        .get("from")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)?;
    let to = value
        .get("to")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)?;
    Some((from, to))
}

pub(crate) fn migrate_legacy_app_data_dir(
    current: &Path,
    candidates: &[PathBuf],
) -> Result<Option<PathBuf>, String> {
    fs::create_dir_all(current).map_err(|e| format!("create app data dir failed: {e}"))?;
    let ignored_scaffolding = [
        crate::profiles::STARTUP_LOCK_FILE,
        crate::profiles::instance::APPLICATION_INSTANCE_DIR,
        MIGRATION_STAGING_DIR,
        MIGRATION_IN_PROGRESS_FILE,
    ];
    let in_progress_path = current.join(MIGRATION_IN_PROGRESS_FILE);
    let staging_dir = current.join(MIGRATION_STAGING_DIR);
    let resuming_in_progress = in_progress_path.is_file();

    if !resuming_in_progress && dir_has_data(current, &ignored_scaffolding) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Ok(None);
    }

    let source = if resuming_in_progress {
        let Some((recorded_from, recorded_to)) = read_in_progress_marker(&in_progress_path) else {
            return Err("发现损坏的未完成数据迁移标记，已停止以防混入其他账号数据；请检查旧版数据目录后重试".into());
        };
        if recorded_to != current || !candidates.iter().any(|candidate| candidate == &recorded_from) {
            return Err(format!(
                "未完成的数据迁移标记与当前配置不匹配（源目录：{}），已拒绝切换其他旧目录以防数据混杂",
                recorded_from.display()
            ));
        }
        if !recorded_from.is_dir() || !dir_has_data(&recorded_from, &[]) {
            return Err(format!(
                "未完成的数据迁移原目录不可用（{}），请恢复原目录后重新启动，切勿混入其他旧版目录",
                recorded_from.display()
            ));
        }
        recorded_from
    } else {
        let Some(candidate) = candidates
            .iter()
            .find(|path| path.is_dir() && dir_has_data(path, &[]))
        else {
            let _ = fs::remove_dir_all(&staging_dir);
            return Ok(None);
        };
        candidate.clone()
    };

    if staging_dir.exists() {
        fs::remove_dir_all(&staging_dir)
            .map_err(|e| format!("clean stale migration staging dir failed: {e}"))?;
    }
    if let Err(err) = copy_dir_contents_with_ignores(&source, &staging_dir, &ignored_scaffolding) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    let marker_payload = serde_json::json!({
        "from": source.to_string_lossy(),
        "to": current.to_string_lossy(),
    });
    crate::storage::write_json_atomic(&in_progress_path, &marker_payload, "迁移进度标记")?;

    commit_staged_dir(&staging_dir, current, &ignored_scaffolding)?;
    let _ = fs::remove_dir_all(&staging_dir);
    crate::storage::write_json_atomic(
        &current.join(MIGRATION_MARKER_FILE),
        &marker_payload,
        "迁移完成标记",
    )?;
    fs::remove_file(&in_progress_path)
        .map_err(|e| format!("remove migration in-progress marker failed: {e}"))?;
    Ok(Some(source))
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StartupMigrationStatus {
    pub(crate) migrated: bool,
    pub(crate) from: Option<String>,
    pub(crate) to: String,
}

pub(crate) fn migrate_legacy_app_data(current: &Path) -> Result<StartupMigrationStatus, String> {
    let source = migrate_legacy_app_data_dir(current, &legacy_app_data_candidates(current))?;
    if let Some(source) = &source {
        eprintln!(
            "[app-data-migration] migrated legacy app data from {} to {}",
            source.display(),
            current.display()
        );
    }
    Ok(StartupMigrationStatus {
        migrated: source.is_some(),
        from: source.map(|path| path.to_string_lossy().into_owned()),
        to: current.to_string_lossy().into_owned(),
    })
}

pub(crate) fn effective_resource_root(app: &tauri::AppHandle) -> PathBuf {
    app.state::<std::sync::Arc<crate::commands::resource_storage::ResourceRoot>>()
        .current()
}

pub(crate) fn app_assets_dir(app: &tauri::AppHandle) -> PathBuf {
    effective_resource_root(app).join("assets")
}

pub(crate) fn projects_file_path(app: &crate::ProfileApp) -> PathBuf {
    profile_data_dir(app).join("projects.json")
}

pub(crate) fn project_catalog_path(app: &crate::ProfileApp) -> PathBuf {
    profile_data_dir(app).join("project_catalog.json")
}

pub(crate) fn app_ui_settings_path(app: &crate::ProfileApp) -> PathBuf {
    profile_data_dir(app).join("app_ui_settings.json")
}

pub(crate) fn battle_statistics_path(app: &crate::ProfileApp) -> PathBuf {
    profile_data_dir(app).join("battle_statistics.sqlite3")
}

fn default_true() -> bool {
    true
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppUiSettings {
    #[serde(default)]
    pub(crate) active_project_id: Option<String>,
    #[serde(default)]
    pub(crate) theme: Option<String>,
    #[serde(default)]
    pub(crate) color_theme: AppColorTheme,
    #[serde(default = "default_true")]
    pub(crate) show_workshop_companion: bool,
    /// Notification and sound on this computer when a run stops or finishes.
    #[serde(default = "default_true")]
    pub(crate) notify_on_stop: bool,
    #[serde(default)]
    pub(crate) home_onboarding_dismissed: bool,
    #[serde(default)]
    pub(crate) welcome_guide_dismissed: bool,
    #[serde(default)]
    pub(crate) battle_start_panel: BattleStartPanel,
    #[serde(default)]
    pub(crate) skill_editor_layout: SkillEditorLayout,
    #[serde(default)]
    pub(crate) servant_picker: ServantPickerSettings,
    /// Global portrait selections keyed by `variantKey`. When present, the
    /// chosen portrait id overrides the default first portrait for
    /// every team that includes that variant.
    #[serde(default)]
    pub(crate) servant_portrait_selections: std::collections::HashMap<String, u32>,
    #[serde(default)]
    pub(crate) mystic_code_gender: MysticCodeGender,
    #[serde(default)]
    pub(crate) home_master_figure_id: Option<u32>,
}

impl Default for AppUiSettings {
    fn default() -> Self {
        Self {
            active_project_id: None,
            theme: None,
            color_theme: AppColorTheme::default(),
            show_workshop_companion: default_true(),
            notify_on_stop: default_true(),
            home_onboarding_dismissed: false,
            welcome_guide_dismissed: false,
            battle_start_panel: BattleStartPanel::default(),
            skill_editor_layout: SkillEditorLayout::default(),
            servant_picker: ServantPickerSettings::default(),
            servant_portrait_selections: Default::default(),
            mystic_code_gender: MysticCodeGender::default(),
            home_master_figure_id: None,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum AppColorTheme {
    #[default]
    Blue,
    Violet,
    Gold,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MysticCodeGender {
    #[default]
    Female,
    Male,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum BattleStartPanel {
    #[default]
    OperationLog,
    RunStatus,
    None,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SkillEditorLayout {
    #[default]
    Guided,
    Simple,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServantPickerSettings {
    #[serde(default)]
    pub(crate) layout: ServantPickerLayout,
    #[serde(default)]
    pub(crate) grid_size: ServantPickerGridSize,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ServantPickerLayout {
    #[default]
    List,
    Grid,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ServantPickerGridSize {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(serde::Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ServantPickerAction {
    ToggleLayout,
    CycleGridSize,
}

impl ServantPickerSettings {
    pub(crate) fn apply(&mut self, action: ServantPickerAction) {
        match action {
            ServantPickerAction::ToggleLayout => {
                self.layout = match self.layout {
                    ServantPickerLayout::List => ServantPickerLayout::Grid,
                    ServantPickerLayout::Grid => ServantPickerLayout::List,
                };
            }
            ServantPickerAction::CycleGridSize => {
                self.grid_size = match self.grid_size {
                    ServantPickerGridSize::Small => ServantPickerGridSize::Medium,
                    ServantPickerGridSize::Medium => ServantPickerGridSize::Large,
                    ServantPickerGridSize::Large => ServantPickerGridSize::Small,
                };
            }
        }
    }
}

pub(crate) fn project_battle_scenes_path(app: &crate::ProfileApp, project_id: &str) -> PathBuf {
    let dir = profile_data_dir(app).join("projects").join(project_id);
    fs::create_dir_all(&dir).ok();
    dir.join("battle_scenes.json")
}

pub(crate) fn project_advanced_battle_scenes_path(
    app: &crate::ProfileApp,
    project_id: &str,
) -> PathBuf {
    let dir = profile_data_dir(app).join("projects").join(project_id);
    fs::create_dir_all(&dir).ok();
    dir.join("advanced_battle_scenes.json")
}

pub(crate) fn project_battle_scenes_path_in_root(root: &Path, project_id: &str) -> PathBuf {
    root.join("projects")
        .join(project_id)
        .join("battle_scenes.json")
}

pub(crate) fn project_advanced_battle_scenes_path_in_root(
    root: &Path,
    project_id: &str,
) -> PathBuf {
    root.join("projects")
        .join(project_id)
        .join("advanced_battle_scenes.json")
}
