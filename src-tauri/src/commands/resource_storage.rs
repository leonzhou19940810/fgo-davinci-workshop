//! The resource location is shared. Profiles, credentials, locks and settings stay in app data.
use super::{assets::refresh_asset_protocol_scope, catalog, debug::DebugSidecar, runtime::sha256_file};
use crate::device_operation::{DeviceOperation, DeviceOperationCoordinator};
use crate::paths::{app_data_dir, effective_resource_root};
use crate::platform::{is_redirect, plain_directory};
use crate::profiles::shared_resources::{publish_change, ProfileWork, Resource, ResourceChange};
use crate::storage::{read_json_or_default, write_json_atomic};
use crate::sync_util::MutexExt;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::Manager;

const SETTINGS: &str = "storage_settings.json";
const OWNERSHIP: &str = ".davinci-resource-root.json";
const DEDICATED: &str = "davinci-resources";
const OWNER: &str = "com.leonzhou.davinci";

fn marked(root: &Path) -> bool {
    let marker = root.join(OWNERSHIP);
    plain_directory(root)
        && marker
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && !is_redirect(&m) && m.len() < 1024)
        && fs::read(&marker)
            .ok()
            .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
            .is_some_and(|value| value == serde_json::json!({"owner": OWNER, "version": 1}))
}

fn custom_destination(folder: &Path) -> PathBuf {
    if marked(folder) {
        folder.to_owned()
    } else {
        folder.join(DEDICATED)
    }
}

fn claim_empty_root(root: &Path) -> Result<(), String> {
    if marked(root) {
        return Ok(());
    }
    if root.try_exists().map_err(io_error)?
        && (!plain_directory(root) || fs::read_dir(root).map_err(io_error)?.next().is_some())
    {
        return Err("该资源目录已有其他文件且缺少达·芬奇工房归属标记，请选择其他文件夹".into());
    }
    writable(root)?;
    crate::storage::create_json_atomic(
        &root.join(OWNERSHIP),
        &serde_json::json!({"owner": OWNER, "version": 1}),
        "资源归属标记",
    )?;
    if !marked(root) {
        return Err("无法确认资源目录归属，已停止操作".into());
    }
    Ok(())
}

pub(crate) fn require_owned(root: &Path, default: &Path) -> Result<(), String> {
    if root != default && !marked(root) {
        return Err("资源目录缺少达·芬奇工房归属标记，请重新选择存储位置".into());
    }
    for name in TREES {
        let path = root.join(name);
        if path
            .symlink_metadata()
            .is_ok_and(|m| !m.is_dir() || is_redirect(&m))
        {
            return Err(format!("资源目录 {name} 不是普通文件夹，已停止操作"));
        }
    }
    Ok(())
}

// Never let an unpack, cleanup or merge traverse a link into a user's project.
// PyInstaller bundles can contain relative links, confined to their own tree.
fn validate_tree(tree: &Path, path: &Path, runtime: bool) -> Result<(), String> {
    for entry in fs::read_dir(path).map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        let item = entry.path();
        let meta = item.symlink_metadata().map_err(io_error)?;
        let ty = meta.file_type();
        if is_redirect(&meta) {
            if !runtime
                || !ty.is_symlink()
                || fs::read_link(&item).map_err(io_error)?.is_absolute()
                || !item.canonicalize().map_err(io_error)?.starts_with(tree)
            {
                return Err(format!("资源目录含不安全的链接：{}", item.display()));
            }
        } else if ty.is_dir() {
            validate_tree(tree, &item, runtime)?;
        } else if !ty.is_file() {
            return Err(format!("资源目录含特殊文件：{}", item.display()));
        }
    }
    Ok(())
}

fn check_tree(root: &Path, name: &str) -> Result<(), String> {
    let tree = root.join(name);
    if tree.try_exists().map_err(io_error)? {
        let tree = tree.canonicalize().map_err(io_error)?;
        validate_tree(&tree, &tree, name == "runtime")?;
    }
    Ok(())
}

pub(crate) fn writable_tree(app: &tauri::AppHandle, name: &str) -> Result<PathBuf, String> {
    let root = effective_resource_root(app);
    let default = app_data_dir(app);
    require_owned(&root, &default)?;
    if root != default {
        check_tree(&root, name)?;
    }
    Ok(root.join(name))
}

const TREES: [&str; 2] = ["assets", "runtime"];

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct StorageSettings {
    resource_root_dir: Option<PathBuf>,
}

struct Location {
    root: PathBuf,
    generation: u64,
    warning: Option<String>,
}
pub(crate) struct ResourceRoot(Mutex<Location>);

impl ResourceRoot {
    pub(crate) fn load(default: &Path) -> Self {
        let settings =
            read_json_or_default::<StorageSettings>(&default.join(SETTINGS), "资源存储设置");
        let (root, warning) = match settings {
            Ok(settings) => match settings.resource_root_dir {
                Some(dir) if dir.is_absolute() && require_owned(&dir, default).is_ok() => {
                    (dir, None)
                }
                None => (default.to_owned(), None),
                Some(_) => (
                    default.to_owned(),
                    Some("资源位置不可用或缺少归属标记，暂时使用默认位置".into()),
                ),
            },
            Err(error) => (
                default.to_owned(),
                Some(format!("{error}，暂时使用默认位置")),
            ),
        };
        Self(Mutex::new(Location {
            root,
            warning,
            generation: 0,
        }))
    }

    pub(crate) fn current(&self) -> PathBuf {
        self.snapshot().0
    }

    pub(crate) fn snapshot(&self) -> (PathBuf, u64) {
        let current = self.0.lock_or_recover();
        (current.root.clone(), current.generation)
    }

    pub(crate) fn invalidate(&self) {
        let mut current = self.0.lock_or_recover();
        current.generation = current.generation.wrapping_add(1);
    }
}

impl Location {
    fn switch_to(&mut self, target: PathBuf) {
        self.root = target;
        self.generation = self.generation.wrapping_add(1);
        self.warning = None;
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResourceStorageInfo {
    effective_root: PathBuf,
    default_root: PathBuf,
    is_custom: bool,
    install_dir: Option<PathBuf>,
    assets_bytes: u64,
    runtime_bytes: u64,
    warning: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum StorageMode {
    Default,
    InstallDir,
    Custom,
}

fn writable(dir: &Path) -> Result<(), String> {
    if !dir.is_absolute() {
        return Err("请选择完整的资源文件夹路径".into());
    }
    let probe = || -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        let mut file = tempfile::Builder::new()
            .prefix(".davinci-write-")
            .tempfile_in(dir)?;
        file.write_all(b"test")?;
        file.as_file().sync_all()?;
        file.close()
    };
    probe().map_err(|e| format!("无法写入或清理资源目录（{}）：{e}", dir.display()))
}

fn install_dir() -> Option<PathBuf> {
    crate::platform::portable_resource_dir().filter(|path| writable(path).is_ok())
}

fn disk_usage(path: &Path) -> std::io::Result<u64> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(0),
        result => result?,
    };
    if !meta.is_dir() || is_redirect(&meta) {
        return Ok(meta.len());
    }
    fs::read_dir(path)?.try_fold(0_u64, |sum, entry| {
        Ok(sum.saturating_add(disk_usage(&entry?.path())?))
    })
}

fn info(app: &tauri::AppHandle, mut warning: Option<String>) -> ResourceStorageInfo {
    let effective_root = effective_resource_root(app);
    warning = warning.or_else(|| {
        app.state::<Arc<ResourceRoot>>()
            .0
            .lock_or_recover()
            .warning
            .clone()
    });
    if super::assets::image_scope_revoked(app, &effective_root) {
        warning = Some(format!(
            "{}本次启动期间已撤销过该目录的图片授权，请重启工房以重新加载图片。",
            warning.unwrap_or_default()
        ));
    }
    let default_root = app_data_dir(app);
    let mut usage = |name| {
        disk_usage(&effective_root.join(name)).unwrap_or_else(|e| {
            warning.get_or_insert_with(|| format!("部分资源占用无法统计：{e}"));
            0
        })
    };
    ResourceStorageInfo {
        assets_bytes: usage("assets"),
        runtime_bytes: usage("runtime"),
        is_custom: effective_root != default_root,
        effective_root,
        default_root,
        install_dir: install_dir(),
        warning,
    }
}

#[tauri::command]
pub(crate) async fn get_resource_storage_info(
    app: tauri::AppHandle,
) -> Result<ResourceStorageInfo, String> {
    tauri::async_runtime::spawn_blocking(move || info(&app, None))
        .await
        .map_err(|e| e.to_string())
}

fn io_error(e: std::io::Error) -> String {
    format!("迁移资源失败：{e}")
}

// Do not follow links while walking runtime bundles (macOS dylibs include symlinks).
fn copy_verified(source: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir(dest).map_err(io_error)?;
    for entry in fs::read_dir(source).map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        let src = entry.path();
        let dst = dest.join(entry.file_name());
        let meta = src.symlink_metadata().map_err(io_error)?;
        let kind = meta.file_type();
        if is_redirect(&meta) && !kind.is_symlink() {
            return Err(format!("无法迁移重定向的资源目录：{}", src.display()));
        }
        if kind.is_dir() {
            copy_verified(&src, &dst)?;
        } else if kind.is_symlink() {
            crate::platform::copy_symlink(&src, &dst)?;
            if fs::read_link(&src).map_err(io_error)? != fs::read_link(&dst).map_err(io_error)? {
                return Err(format!("资源链接校验失败：{}", src.display()));
            }
        } else if kind.is_file() {
            let size = crate::storage::copy_file_atomic(&src, &dst).map_err(io_error)?;
            if size != src.metadata().map_err(io_error)?.len()
                || size != dst.metadata().map_err(io_error)?.len()
                || sha256_file(&src)? != sha256_file(&dst)?
            {
                return Err(format!("资源文件校验失败：{}", src.display()));
            }
        } else {
            return Err(format!("无法迁移特殊文件：{}", src.display()));
        }
    }
    Ok(())
}

struct Transfer {
    source: PathBuf,
    dest: PathBuf,
    renamed: bool,
}

fn migrate_resources(
    default: &Path,
    old: &Path,
    target: &Path,
    migrate_existing: bool,
    rename: impl Fn(&Path, &Path) -> std::io::Result<()>,
    commit: impl FnOnce() -> Result<(), String>,
) -> Result<Option<String>, String> {
    if old.starts_with(target) || target.starts_with(old) {
        return Err("新旧资源位置不能相同或互相包含，请选择其他文件夹".into());
    }
    if migrate_existing {
        require_owned(old, default)?;
        if old != default {
            for name in TREES {
                check_tree(old, name)?;
            }
        }
    }
    if target != default {
        claim_empty_root(target)?;
    }
    require_owned(target, default)?;
    writable(target)?;
    let from = match old.canonicalize() {
        Ok(path) => path,
        Err(_) if !migrate_existing => old.to_owned(),
        Err(e) => return Err(io_error(e)),
    };
    let to = target.canonicalize().map_err(io_error)?;
    if from.starts_with(&to) || to.starts_with(&from) {
        return Err("新旧资源位置不能相同或互相包含，请选择其他文件夹".into());
    }
    let mut moved: Vec<Transfer> = Vec::new();
    let result = (|| {
        for name in TREES {
            let source = from.join(name);
            let dest = to.join(name);
            if dest
                .symlink_metadata()
                .is_ok_and(|m| !m.is_dir() || is_redirect(&m))
            {
                return Err(format!("目标 {name} 不是普通目录，请选择其他位置"));
            }
            if !migrate_existing || !source.try_exists().map_err(io_error)? {
                continue;
            }
            if !plain_directory(&source) {
                return Err(format!("原 {name} 不是普通目录，已停止迁移"));
            }
            if dest.try_exists().map_err(io_error)? {
                return Err(format!(
                    "目标已有 {name} 文件夹，为避免覆盖，请选择空文件夹或关闭迁移"
                ));
            }
            let renamed = match rename(&source, &dest) {
                Ok(()) => true,
                Err(e) if e.kind() == ErrorKind::CrossesDevices => {
                    // The temporary directory owns partial copies until validation succeeds.
                    let staging = tempfile::Builder::new()
                        .prefix(".davinci-move-")
                        .tempdir_in(&to)
                        .map_err(io_error)?;
                    let copy = staging.path().join(name);
                    copy_verified(&source, &copy)?;
                    fs::rename(&copy, &dest).map_err(io_error)?;
                    false
                }
                Err(e) => return Err(io_error(e)),
            };
            moved.push(Transfer {
                source,
                dest,
                renamed,
            });
        }
        commit()
    })();
    if let Err(error) = result {
        let mut errors = vec![error];
        for transfer in moved.iter().rev() {
            let undo = if transfer.renamed {
                fs::rename(&transfer.dest, &transfer.source)
            } else {
                fs::remove_dir_all(&transfer.dest)
            };
            if let Err(e) = undo {
                errors.push(format!(
                    "未能回滚 {}，请保留该目录：{e}",
                    transfer.dest.display()
                ));
            }
        }
        return Err(errors.join("。"));
    }
    // Only a committed destination may replace the originals. At this point a
    // cleanup error is a warning, never an excuse to remove the verified copy.
    let mut leftovers = Vec::new();
    for transfer in moved.iter().filter(|t| !t.renamed) {
        if let Err(e) = fs::remove_dir_all(&transfer.source) {
            leftovers.push(format!("{}（{e}）", transfer.source.display()));
        }
    }
    Ok((!leftovers.is_empty())
        .then(|| format!("迁移完成，旧目录未完全清理：{}", leftovers.join("、"))))
}

#[tauri::command]
pub(crate) async fn set_resource_storage_root(
    app: crate::ProfileApp,
    mode: StorageMode,
    migrate_existing: bool,
) -> Result<Option<ResourceStorageInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let default = app_data_dir(&app);
        let target = match mode {
            StorageMode::Default => default.clone(),
            StorageMode::InstallDir => install_dir().ok_or("当前安装目录不可写，请自选文件夹")?,
            StorageMode::Custom => {
                let Some(folder) = app
                    .file_dialog()
                    .set_title("选择资源存储位置")
                    .blocking_pick_folder()
                else {
                    return Ok(None);
                };
                custom_destination(&folder.into_path().map_err(|e| e.to_string())?)
            }
        };
        let _assets = ProfileWork::reserve(&app, Resource::Assets)?;
        let _runtime = ProfileWork::reserve(&app, Resource::Runtime)?;
        let profiles = app
            .global()
            .state::<crate::profiles::windows::ProfileWindows>()
            .all(&app);
        let _leases = profiles
            .iter()
            .map(|profile| {
                profile
                    .state::<DeviceOperationCoordinator>()
                    .reserve(DeviceOperation::MoveResources)
            })
            .collect::<Result<Vec<_>, _>>()?;
        for profile in &profiles {
            super::adb::ensure_workflows_idle(profile)?;
        }
        for profile in &profiles {
            drop(profile.state::<DebugSidecar>().0.lock_or_recover().take());
        }
        let settings = StorageSettings {
            resource_root_dir: (target != default).then(|| target.clone()),
        };
        let state = app.global().state::<Arc<ResourceRoot>>();
        let mut current = state.0.lock_or_recover();
        let manifest = super::runtime::runtime_manifest(&app)?;
        let platform = super::runtime::runtime_platform_key();
        let trust = if migrate_existing {
            require_owned(&current.root, &default)?;
            super::runtime::migration_trust(&manifest, &current.root, &default, &platform)?
        } else {
            None
        };
        let mut warning = migrate_resources(
            &default,
            &current.root,
            &target,
            migrate_existing,
            |a, b| fs::rename(a, b),
            || {
                if let Some(trust) = trust {
                    trust.verify_at(&target, &manifest, &platform)?;
                    trust.save(&default)?;
                }
                write_json_atomic(&default.join(SETTINGS), &settings, "资源存储设置")
            },
        )?;
        current.switch_to(target);
        drop(current);
        drop(catalog::reset_picker_cache_on_drop());
        if let Err(error) = refresh_asset_protocol_scope(&app) {
            // The committed location is authoritative. The resource-change listener
            // retries scope refresh in all windows even if this refresh failed.
            warning = Some(format!(
                "{}存储位置已切换，图片目录授权刷新失败，请重启工房：{error}",
                warning.unwrap_or_default()
            ));
        }
        publish_change(&app, ResourceChange::Assets);
        publish_change(&app, ResourceChange::Runtime);
        Ok(Some(info(&app, warning)))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_migration_never_adopts_or_removes_a_users_assets_or_runtime() {
        let tmp = tempfile::tempdir().unwrap();
        let default = tmp.path().join("default");
        seed(&default);
        let project = tmp.path().join("project");
        for file in ["assets/icons/design.png", "runtime/bin"] {
            let path = project.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
        let target = custom_destination(&project);
        assert_eq!(target, project.join("davinci-resources"));
        assert!(
            migrate_resources(&default, &default, &project, false, move_tree, || panic!(
                "foreign"
            ))
            .is_err()
        );
        migrate_resources(&default, &default, &target, false, move_tree, || Ok(())).unwrap();
        assert!(marked(&target));
        assert_eq!(custom_destination(&target), target);
        assert!(!project.join(OWNERSHIP).exists());
        fs::remove_file(target.join(OWNERSHIP)).unwrap();
        assert!(require_owned(&target, &default).is_err());
        assert!(
            migrate_resources(&default, &target, &default, true, move_tree, || panic!(
                "unowned"
            ))
            .is_err()
        );
        for file in ["assets/icons/design.png", "runtime/bin"] {
            assert_eq!(fs::read(project.join(file)).unwrap(), file.as_bytes());
        }
    }

    #[test]
    fn unmarked_dedicated_folder_and_non_directory_trees_are_not_adopted() {
        let tmp = tempfile::tempdir().unwrap();
        let root = custom_destination(tmp.path());
        let foreign = root.join("assets/icons");
        fs::create_dir_all(&foreign).unwrap();
        fs::write(foreign.join("mine"), b"original").unwrap();
        assert!(claim_empty_root(&root).is_err());
        assert!(!root.join(OWNERSHIP).exists());
        let owned = tmp.path().join("other");
        claim_empty_root(&owned).unwrap();
        fs::create_dir(owned.join("assets")).unwrap();
        // A regular file in place of a managed directory also fails closed.
        fs::write(owned.join("runtime"), b"private").unwrap();
        assert!(require_owned(&owned, tmp.path()).is_err());
        assert_eq!(fs::read(foreign.join("mine")).unwrap(), b"original");
    }

    #[test]
    fn root_and_catalog_generation_change_in_one_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let root = ResourceRoot::load(tmp.path());
        let before = root.snapshot();
        let other = tmp.path().join("next");
        root.0.lock_or_recover().switch_to(other.clone());
        assert_eq!(root.snapshot(), (other.clone(), before.1 + 1));
        root.invalidate();
        assert_eq!(root.snapshot(), (other, before.1 + 2));
    }

    #[test]
    fn malformed_storage_settings_do_not_lock_out_first_launch_or_overwrite_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(SETTINGS);
        fs::write(&file, b"bad json").unwrap();
        let state = ResourceRoot::load(tmp.path());
        assert_eq!(state.current(), tmp.path());
        assert!(state.0.lock_or_recover().warning.is_some());
        assert_eq!(fs::read(file).unwrap(), b"bad json");
    }

    fn seed(old: &Path) {
        for file in [
            "assets/servants/a.png",
            "assets/.downloads/part.zip",
            "runtime/mash-cv/bin",
            "profiles/user/team.json",
            "settings.json",
        ] {
            let path = old.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
    }

    fn move_tree(a: &Path, b: &Path) -> std::io::Result<()> {
        fs::rename(a, b)
    }

    fn cross_volume(_: &Path, _: &Path) -> std::io::Result<()> {
        Err(ErrorKind::CrossesDevices.into())
    }

    #[test]
    fn migrates_only_large_resource_trees_and_persists_after_verification() {
        for rename in [move_tree, cross_volume] {
            let tmp = tempfile::tempdir().unwrap();
            let old = tmp.path().join("default");
            let target = tmp.path().join("target");
            seed(&old);
            assert_eq!(ResourceRoot::load(&old).current(), old);
            let size = disk_usage(&old.join("assets")).unwrap();
            migrate_resources(&old, &old, &target, true, rename, || {
                assert_eq!(disk_usage(&target.join("assets")).unwrap(), size);
                assert_eq!(
                    fs::read(target.join("runtime/mash-cv/bin")).unwrap(),
                    b"runtime/mash-cv/bin"
                );
                write_json_atomic(
                    &old.join(SETTINGS),
                    &StorageSettings {
                        resource_root_dir: Some(target.clone()),
                    },
                    "测试",
                )
            })
            .unwrap();
            assert_eq!(ResourceRoot::load(&old).current(), target);
            assert!(old.join("profiles/user/team.json").is_file());
            assert!(old.join("settings.json").is_file());
            assert!(!old.join("assets").exists() && !old.join("runtime").exists());
            assert!(target.join("assets/.downloads/part.zip").is_file());
            migrate_resources(&old, &target, &old, true, rename, || {
                write_json_atomic(&old.join(SETTINGS), &StorageSettings::default(), "测试")
            })
            .unwrap();
            assert_eq!(ResourceRoot::load(&old).current(), old);
        }
    }

    #[test]
    fn rollback_preserves_both_sources_on_late_commit_error_or_second_tree_conflict() {
        for rename in [move_tree, cross_volume] {
            for conflict in [false, true] {
                let tmp = tempfile::tempdir().unwrap();
                let old = tmp.path().join("default");
                let target = tmp.path().join("target");
                seed(&old);
                claim_empty_root(&target).unwrap();
                if conflict {
                    fs::create_dir_all(target.join("runtime")).unwrap();
                    fs::write(target.join("runtime/foreign"), b"owned").unwrap();
                }
                assert!(migrate_resources(&old, &old, &target, true, rename, || {
                    assert!(!conflict);
                    if target.join("assets").is_dir() {
                        assert!(target.join("runtime").is_dir());
                    }
                    Err("设置不可写".into())
                })
                .is_err());
                assert_eq!(
                    fs::read(old.join("assets/servants/a.png")).unwrap(),
                    b"assets/servants/a.png"
                );
                assert!(old.join("runtime/mash-cv/bin").is_file());
                assert!(!target.join("assets").exists());
                assert_eq!(target.join("runtime/foreign").is_file(), conflict);
                assert_eq!(
                    fs::read_dir(target).unwrap().count(),
                    1 + usize::from(conflict)
                );
            }
        }
    }

    #[test]
    fn rejects_overlap_and_failed_probe_before_transferring_any_files() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("old");
        seed(&old);
        let blocked = tmp.path().join("file");
        fs::write(&blocked, b"file").unwrap();
        for dest in [tmp.path().to_owned(), old.clone(), old.join("sub"), blocked] {
            assert!(
                migrate_resources(&old, &old, &dest, true, move_tree, || panic!("commit")).is_err()
            );
            assert!(old.join("assets/servants/a.png").is_file());
        }
        assert!(writable(Path::new("relative")).is_err());
        let target = tmp.path().join("other");
        migrate_resources(&old, &old, &target, false, move_tree, || Ok(())).unwrap();
        assert!(old.join("runtime/mash-cv/bin").is_file());
        assert!(marked(&target));
    }
}
