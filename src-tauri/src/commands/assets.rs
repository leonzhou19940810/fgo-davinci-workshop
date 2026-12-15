//! Asset bundle status, import, download, and self-check commands.
//! Base packs replace managed asset trees; patches merge without deleting unrelated files.

use crate::sync_util::MutexExt;
use std::collections::BTreeSet;
use super::*;

pub(crate) const ASSETS_MANIFEST_JSON: &str = include_str!("../../resources/assets-manifest.json");
pub(crate) const ASSET_DOWNLOAD_PROGRESS_EVENT: &str = "asset-download-progress";
// To add a new asset directory: append its name here. install_asset_directories and
// cleanup_replaced_asset_trees will handle it automatically.
pub(crate) const ASSET_DIRS: &[&str] = &[
    "servants",
    "ces",
    "icons",
    "skills",
    "mystic-codes",
    "events",
    "catalogs",
];

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetsAppManifest {
    pub(crate) assets_version: u32,
    pub(crate) latest_url: String,
    #[serde(default)]
    pub(crate) mirror_latest_urls: Vec<String>,
    #[serde(default)]
    pub(crate) manual_import: ManualAssetImportManifest,
}

impl AssetsAppManifest {
    pub(crate) fn candidate_latest_urls(&self) -> Vec<String> {
        let mut urls: Vec<String> = self
            .mirror_latest_urls
            .iter()
            .map(|u| u.trim())
            .filter(|u| !u.is_empty())
            .map(ToString::to_string)
            .collect();
        let primary = self.latest_url.trim();
        if !primary.is_empty() && !urls.iter().any(|u| u == primary) {
            urls.push(primary.to_string());
        }
        urls
    }
}

#[derive(serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ManualAssetImportManifest {
    #[serde(default)]
    pub(crate) bases: Vec<ManualAssetBaseRelease>,
    #[serde(default)]
    pub(crate) patches: Vec<AssetsPatchRelease>,
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ManualAssetBaseRelease {
    pub(crate) version: u32,
    pub(crate) sha256: String,
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetsLatestManifest {
    pub(crate) latest: u32,
    pub(crate) latest_base: u32,
    pub(crate) manifest: String,
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetsRemoteManifest {
    pub(crate) latest: u32,
    pub(crate) latest_base: u32,
    pub(crate) base: AssetsBaseRelease,
    #[serde(default)]
    pub(crate) patches: Vec<AssetsPatchRelease>,
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetsBaseRelease {
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) packs: Vec<AssetsPackRelease>,
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetsPackRelease {
    pub(crate) name: String,
    pub(crate) file: String,
    pub(crate) sha256: String,
    pub(crate) size: u64,
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetsPatchRelease {
    pub(crate) from: u32,
    pub(crate) to: u32,
    pub(crate) file: String,
    pub(crate) sha256: String,
    pub(crate) size: u64,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetVersionRecord {
    pub(crate) version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AssetInstallPlan {
    None,
    Base {
        target_version: u32,
        packs: Vec<AssetsPackRelease>,
        patches: Vec<AssetsPatchRelease>,
    },
    ForceBase {
        target_version: u32,
        packs: Vec<AssetsPackRelease>,
        patches: Vec<AssetsPatchRelease>,
    },
    Patches {
        target_version: u32,
        patches: Vec<AssetsPatchRelease>,
    },
}

impl AssetInstallPlan {
    pub(crate) fn plan_type(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Base { .. } => "base",
            Self::ForceBase { .. } => "force-base",
            Self::Patches { .. } => "patch",
        }
    }

    pub(crate) fn target_version(&self) -> Option<u32> {
        match self {
            Self::None => None,
            Self::Base { target_version, .. }
            | Self::ForceBase { target_version, .. }
            | Self::Patches { target_version, .. } => Some(*target_version),
        }
    }

    #[cfg(test)]
    pub(crate) fn download_size(&self) -> u64 {
        match self {
            Self::None => 0,
            Self::Base { packs, patches, .. } | Self::ForceBase { packs, patches, .. } => {
                packs.iter().map(|item| item.size).sum::<u64>()
                    + patches.iter().map(|item| item.size).sum::<u64>()
            }
            Self::Patches { patches, .. } => patches.iter().map(|item| item.size).sum(),
        }
    }
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetDownloadProgress {
    pub(crate) kind: String,
    pub(crate) phase: String,
    pub(crate) downloaded_bytes: u64,
    pub(crate) total_bytes: Option<u64>,
    pub(crate) bytes_per_second: Option<f64>,
    pub(crate) eta_seconds: Option<u64>,
}

#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetDownloadInstallResult {
    pub(crate) installed: bool,
    pub(crate) installed_version: Option<u32>,
    pub(crate) plan: String,
    pub(crate) servant_files: u64,
    pub(crate) craft_essence_files: u64,
    pub(crate) install_dir: String,
}

const IMAGE_DIRS: [&str; 4] = ["servants", "ces", "mystic-codes", "icons"];

fn image_directories(assets: &Path) -> [PathBuf; 4] {
    IMAGE_DIRS.map(|dir| assets.join(dir))
}

/// Only paths which were actually granted are authoritative for revocation.
#[derive(Default)]
pub(crate) struct ExternalImageGrants(Mutex<BTreeSet<PathBuf>>);

fn external_images(root: &Path) -> Result<BTreeSet<PathBuf>, String> {
    let assets = root.join("assets");
    if !crate::platform::plain_directory(&assets) {
        return Ok(BTreeSet::new());
    }
    image_directories(&assets)
        .into_iter()
        .filter(|dir| crate::platform::plain_directory(dir))
        .map(|dir| dir.canonicalize().map_err(|e| format!("无法确定图片目录 {}：{e}", dir.display())))
        .collect()
}

// Tauri also canonicalizes a deny pattern, which would follow a replacement
// symlink. Deny the containing managed subtree in that case. Never deny
// unrelated user directories outside the old resource root.
fn revoke_historical(
    dir: &Path,
    forbid: &mut impl FnMut(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let managed = dir
        .parent()
        .and_then(Path::parent)
        .ok_or("图片授权路径无效")?;
    let mut prefix = PathBuf::new();
    for part in dir.components() {
        prefix.push(part);
        if !matches!(part, std::path::Component::Normal(_)) {
            continue;
        }
        match prefix.symlink_metadata() {
            Ok(meta) if crate::platform::is_redirect(&meta) => {
                let safe = prefix
                    .parent()
                    .filter(|p| p.starts_with(managed))
                    .ok_or("旧资源根目录已被重定向，请重启工房以撤销图片授权")?;
                return forbid(safe);
            }
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => break,
            Err(e) => return Err(format!("无法核对旧图片授权路径：{e}")),
        }
    }
    forbid(dir)
}

fn reconcile_image_grants(
    history: &mut BTreeSet<PathBuf>,
    desired: &BTreeSet<PathBuf>,
    mut allow: impl FnMut(&Path) -> Result<bool, String>,
    mut forbid: impl FnMut(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let mut errors = Vec::new();
    history.retain(|dir| {
        if desired.contains(dir) {
            return true;
        }
        match revoke_historical(dir, &mut forbid) {
            Ok(()) => false,
            Err(e) => {
                errors.push(format!("无法撤销 {} 的图片授权：{e}", dir.display()));
                true // Keep this entry for retry, including after a partial failure.
            }
        }
    });
    for dir in desired {
        if history.contains(dir) {
            continue;
        }
        match allow(dir) {
            Ok(true) => {
                history.insert(dir.clone());
            }
            Ok(false) => {}
            Err(e) => errors.push(format!("无法授权图片目录 {}：{e}", dir.display())),
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("。"))
    }
}

pub(crate) fn refresh_asset_protocol_scope(app: &tauri::AppHandle) -> Result<(), String> {
    let grants = app.state::<ExternalImageGrants>();
    let mut history = grants.0.lock_or_recover();
    let scope = app.asset_protocol_scope();
    let root = effective_resource_root(app);
    let default = app_data_dir(app);
    let external = super::resource_storage::require_owned(&root, &default).and_then(|()| {
        if root == default {
            Ok(BTreeSet::new())
        } else {
            external_images(&root)
        }
    });
    let allow = |dir: &Path| {
        // Tauri forbids override allows until a new application session.
        if scope.is_forbidden(dir) {
            return Ok(false);
        }
        scope
            .allow_directory(dir, true)
            .map_err(|e| e.to_string())?;
        Ok(true)
    };
    // If validation failed we must still revoke prior external authorizations.
    reconcile_image_grants(
        &mut history,
        external.as_ref().unwrap_or(&BTreeSet::new()),
        allow,
        |dir| scope.forbid_directory(dir, true).map_err(|e| e.to_string()),
    )?;
    external?;
    let mut locations = Vec::new();
    if root == default {
        locations.push(default.join("assets"));
    }
    if let Ok(resources) = app.path().resource_dir() {
        locations.push(resources.join("assets"));
    }
    #[cfg(debug_assertions)]
    locations.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets"));
    for base in locations {
        if !crate::platform::plain_directory(&base) {
            continue;
        }
        for dir in image_directories(&base) {
            if crate::platform::plain_directory(&dir) {
                allow(&dir)?;
            }
        }
    }
    Ok(())
}

pub(super) fn image_scope_revoked(app: &tauri::AppHandle, root: &Path) -> bool {
    let scope = app.asset_protocol_scope();
    image_directories(&root.join("assets"))
        .iter()
        .any(|dir| scope.is_forbidden(dir))
}

#[test]
fn asset_protocol_includes_icons_but_never_exposes_the_resource_root() {
    let assets = Path::new("external").join("assets");
    assert_eq!(
        image_directories(&assets),
        ["servants", "ces", "mystic-codes", "icons"].map(|name| assets.join(name))
    );
}

#[cfg(test)]
mod grant_tests {
    use super::*;

    #[test]
    fn historical_grants_revoked_even_when_icons_directory_was_replaced() {
        for redirect in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let base = tmp.path().canonicalize().unwrap();
            let a = base.join("a");
            let b = base.join("b");
            let icons = a.join("assets/icons");
            let replacement = b.join("assets/icons");
            fs::create_dir_all(&icons).unwrap();
            fs::create_dir_all(&replacement).unwrap();
            let mut history = BTreeSet::new();
            let mut allowed = BTreeSet::new();
            let mut denied = BTreeSet::new();
            let mut refresh = |root: &Path| reconcile_image_grants(
                &mut history, &external_images(root).unwrap(),
                |dir| { allowed.insert(dir.to_owned()); Ok(true) },
                |dir| { denied.insert(dir.to_owned()); Ok(()) },
            ).unwrap();
            refresh(&a);
            fs::remove_dir(&icons).unwrap();
            if redirect {
                #[cfg(unix)]
                std::os::unix::fs::symlink(&replacement, &icons).unwrap();
                #[cfg(not(unix))]
                fs::write(&icons, "replacement").unwrap();
            } else {
                fs::write(&icons, "replacement").unwrap();
            }
            refresh(&b);
            fs::remove_file(&icons).unwrap();
            fs::create_dir(&icons).unwrap();
            let accessible = |path: &Path| allowed.contains(path) && !denied.iter().any(|dir| path.starts_with(dir));
            assert!(allowed.contains(&icons));
            assert!(!accessible(&icons));
            assert!(accessible(&replacement));
            assert_eq!(history, BTreeSet::from([replacement]));
        }
    }

    #[test]
    fn revoke_errors_are_reported_and_retained_for_retry() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap().join("assets/icons");
        let mut history = BTreeSet::from([dir.clone()]);
        let result = reconcile_image_grants(
            &mut history,
            &BTreeSet::new(),
            |_| panic!(),
            |_| Err("denied".into()),
        );
        assert!(result.unwrap_err().contains("denied"));
        assert!(history.contains(&dir));
        reconcile_image_grants(&mut history, &BTreeSet::new(), |_| panic!(), |_| Ok(())).unwrap();
        assert!(history.is_empty());
    }
}

pub(crate) fn parse_assets_app_manifest(contents: &str) -> Result<AssetsAppManifest, String> {
    serde_json::from_str(contents).map_err(|e| format!("解析素材包配置失败: {e}"))
}

pub(crate) fn assets_app_manifest(app: &tauri::AppHandle) -> Result<AssetsAppManifest, String> {
    let contents = app
        .path()
        .resource_dir()
        .ok()
        .map(|base| base.join("resources").join("assets-manifest.json"))
        .and_then(|path| fs::read_to_string(path).ok())
        .unwrap_or_else(|| ASSETS_MANIFEST_JSON.to_string());
    parse_assets_app_manifest(&contents)
}

pub(crate) fn asset_version_path(assets_root: &Path) -> PathBuf {
    assets_root.join("assets-version.json")
}

pub(crate) fn read_asset_version(assets_root: &Path) -> Option<AssetVersionRecord> {
    fs::read_to_string(asset_version_path(assets_root))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}

pub(crate) fn write_asset_version(assets_root: &Path, version: u32) -> Result<(), String> {
    fs::create_dir_all(assets_root).map_err(|e| format!("创建素材目录失败: {e}"))?;
    let record = AssetVersionRecord { version };
    crate::storage::write_json_atomic(&asset_version_path(assets_root), &record, "素材包版本记录")
}

pub(crate) fn local_asset_version(
    assets_root: &Path,
    imported_servants: bool,
    imported_craft_essences: bool,
) -> Option<u32> {
    read_asset_version(assets_root)
        .map(|record| record.version)
        .or_else(|| (imported_servants || imported_craft_essences).then_some(1))
}

pub(crate) fn parse_assets_latest_manifest(contents: &str) -> Result<AssetsLatestManifest, String> {
    serde_json::from_str(contents).map_err(|e| format!("解析远端素材 latest.json 失败: {e}"))
}

pub(crate) fn parse_assets_remote_manifest(contents: &str) -> Result<AssetsRemoteManifest, String> {
    serde_json::from_str(contents).map_err(|e| format!("解析远端素材 manifest 失败: {e}"))
}

pub(crate) fn url_dir(url: &str) -> String {
    url.rsplit_once('/')
        .map(|(base, _)| format!("{base}/"))
        .unwrap_or_default()
}

pub(crate) fn join_remote_url(base: &str, path: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") {
        path.to_string()
    } else {
        format!("{}{}", base.trim_end_matches('/'), format!("/{path}"))
    }
}

pub(crate) fn fetch_assets_remote_manifest_cancelable(
    latest_url: &str,
    cancel: &AtomicBool,
) -> Result<(AssetsLatestManifest, AssetsRemoteManifest, String, String), String> {
    let latest_contents = crate::commands::download_util::fetch_text_cancelable(
        "远端素材包配置",
        latest_url,
        Duration::from_secs(10),
        cancel,
    )?;
    let latest = parse_assets_latest_manifest(&latest_contents)?;
    let latest_base_url = url_dir(latest_url);
    let manifest_url = join_remote_url(&latest_base_url, &latest.manifest);
    let manifest_contents = crate::commands::download_util::fetch_text_cancelable(
        "远端素材包配置",
        &manifest_url,
        Duration::from_secs(10),
        cancel,
    )?;
    let manifest = parse_assets_remote_manifest(&manifest_contents)?;
    Ok((latest, manifest, latest_base_url, manifest_url))
}

/// Try each candidate `latest.json` URL in order (domestic mirrors first, then
/// upstream R2 fallback), checking `cancel` before every request and mirror switch.
pub(crate) fn fetch_assets_remote_manifest_with_mirrors_cancelable(
    candidate_latest_urls: &[String],
    cancel: &AtomicBool,
) -> Result<(AssetsLatestManifest, AssetsRemoteManifest, Vec<String>, String), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消下载".to_string());
    }
    if candidate_latest_urls.is_empty() {
        return Err("缺少素材包远端配置地址".to_string());
    }
    let mut last_error = None;
    for (idx, latest_url) in candidate_latest_urls.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消下载".to_string());
        }
        match fetch_assets_remote_manifest_cancelable(latest_url, cancel) {
            Ok((latest, remote, winning_base, manifest_url)) => {
                let mut base_urls = vec![winning_base];
                for (other_idx, other_url) in candidate_latest_urls.iter().enumerate() {
                    if other_idx == idx {
                        continue;
                    }
                    let base = url_dir(other_url);
                    if !base.is_empty() && !base_urls.iter().any(|b| b == &base) {
                        base_urls.push(base);
                    }
                }
                return Ok((latest, remote, base_urls, manifest_url));
            }
            Err(err) => {
                if cancel.load(Ordering::Relaxed) || err == "已取消下载" {
                    return Err("已取消下载".to_string());
                }
                last_error = Some(err);
            }
        }
    }
    Err(last_error.unwrap_or_else(|| "读取远端素材包配置失败".to_string()))
}

pub(crate) fn asset_update_plan(
    current_version: Option<u32>,
    assets_complete: bool,
    app_assets_version: u32,
    remote: &AssetsRemoteManifest,
    force_base: bool,
) -> AssetInstallPlan {
    let target_version = app_assets_version.min(remote.latest);
    if force_base {
        let patches =
            asset_patch_chain(remote.base.version, target_version, remote).unwrap_or_default();
        return AssetInstallPlan::ForceBase {
            target_version,
            packs: remote.base.packs.clone(),
            patches,
        };
    }

    let current_version = assets_complete.then_some(current_version).flatten();

    if current_version.is_some_and(|version| version >= target_version) {
        return AssetInstallPlan::None;
    }

    let Some(version) = current_version else {
        let Some(patches) = asset_patch_chain(remote.base.version, target_version, remote) else {
            return AssetInstallPlan::Base {
                target_version: remote.base.version.min(target_version),
                packs: remote.base.packs.clone(),
                patches: Vec::new(),
            };
        };
        return AssetInstallPlan::Base {
            target_version,
            packs: remote.base.packs.clone(),
            patches,
        };
    };

    let Some(patches) = asset_patch_chain(version, target_version, remote) else {
        let Some(base_patches) = asset_patch_chain(remote.base.version, target_version, remote)
        else {
            return AssetInstallPlan::Base {
                target_version: remote.base.version.min(target_version),
                packs: remote.base.packs.clone(),
                patches: Vec::new(),
            };
        };
        return AssetInstallPlan::Base {
            target_version,
            packs: remote.base.packs.clone(),
            patches: base_patches,
        };
    };

    if patches.is_empty() {
        AssetInstallPlan::None
    } else {
        AssetInstallPlan::Patches {
            target_version,
            patches,
        }
    }
}

pub(crate) fn asset_patch_chain(
    mut version: u32,
    target_version: u32,
    remote: &AssetsRemoteManifest,
) -> Option<Vec<AssetsPatchRelease>> {
    let mut patches = Vec::new();
    while version < target_version {
        let patch = remote.patches.iter().find(|patch| {
            patch.from == version && patch.to <= target_version && patch.to > version
        })?;
        patches.push(patch.clone());
        version = patch.to;
    }
    Some(patches)
}

mod import;
pub(crate) use import::*;

mod patches;

mod import_validation;

mod status;
pub(crate) use status::*;

mod download;
pub(crate) use download::*;
