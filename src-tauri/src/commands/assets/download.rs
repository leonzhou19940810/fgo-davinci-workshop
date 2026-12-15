//! Remote asset download, verification, and installation commands.

use super::*;
use crate::profiles::shared_resources::{publish_change, ProfileWork, Resource, ResourceChange};

pub(crate) fn asset_downloads_dir(assets_root: &Path) -> PathBuf {
    assets_root.join(".downloads")
}

pub(crate) fn emit_asset_download_progress(
    app: &crate::ProfileApp,
    kind: &str,
    phase: &str,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    bytes_per_second: Option<f64>,
    eta_seconds: Option<u64>,
) {
    app.emit(
        ASSET_DOWNLOAD_PROGRESS_EVENT,
        AssetDownloadProgress {
            kind: kind.to_string(),
            phase: phase.to_string(),
            downloaded_bytes,
            total_bytes,
            bytes_per_second,
            eta_seconds,
        },
    )
    .ok();
}

pub(crate) fn download_asset_artifact_candidates(
    app: &crate::ProfileApp,
    kind: &str,
    urls: &[String],
    destination: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    crate::commands::download_util::download_archive_from_candidates(
        "素材包",
        urls,
        destination,
        cancel,
        |sample| {
            emit_asset_download_progress(
                app,
                kind,
                sample.phase,
                sample.downloaded_bytes,
                sample.total_bytes,
                sample.bytes_per_second,
                sample.eta_seconds,
            );
        },
    )
}

fn extract_and_merge_asset_zip(
    zip_path: &Path,
    assets_root: &Path,
    temp_prefix: &str,
) -> Result<FileCopyStats, String> {
    let temp = tempfile::Builder::new()
        .prefix(temp_prefix)
        .tempdir_in(
            assets_root
                .parent()
                .ok_or_else(|| "无法定位素材根目录".to_string())?,
        )
        .map_err(|e| format!("创建临时目录失败: {e}"))?;
    let extracted_root = temp.path().join("unzipped");
    fs::create_dir_all(&extracted_root).map_err(|e| format!("创建临时目录失败: {e}"))?;
    extract_zip_archive(zip_path, &extracted_root)?;
    let import_root = locate_import_root(&extracted_root);
    let (_has_servants, _has_ces, servant_stats, ce_stats) =
        install_asset_directories(&import_root, assets_root, false)?;
    let mut stats = FileCopyStats::default();
    stats += servant_stats;
    stats += ce_stats;
    Ok(stats)
}

pub(crate) fn install_asset_zip_merge(
    zip_path: &Path,
    assets_root: &Path,
) -> Result<FileCopyStats, String> {
    extract_and_merge_asset_zip(zip_path, assets_root, "asset-update-")
}

pub(crate) fn merge_asset_zip_into_root(
    zip_path: &Path,
    assets_root: &Path,
) -> Result<FileCopyStats, String> {
    extract_and_merge_asset_zip(zip_path, assets_root, "asset-base-")
}

pub(crate) fn install_asset_zip_base_replace(
    zip_paths: &[PathBuf],
    assets_root: &Path,
) -> Result<FileCopyStats, String> {
    let temp = tempfile::Builder::new()
        .prefix("asset-base-combined-")
        .tempdir_in(
            assets_root
                .parent()
                .ok_or_else(|| "无法定位素材根目录".to_string())?,
        )
        .map_err(|e| format!("创建临时目录失败: {e}"))?;
    let combined_root = temp.path().join("assets");
    fs::create_dir_all(&combined_root).map_err(|e| format!("创建临时目录失败: {e}"))?;

    for zip_path in zip_paths {
        merge_asset_zip_into_root(zip_path, &combined_root)?;
    }

    let (_has_servants, _has_ces, servant_stats, ce_stats) =
        install_asset_directories(&combined_root, assets_root, true)?;
    let mut stats = FileCopyStats::default();
    stats += servant_stats;
    stats += ce_stats;
    Ok(stats)
}

pub(crate) fn verify_asset_artifact(
    zip_path: &Path,
    expected_sha256: &str,
    expected_size: u64,
) -> Result<(), String> {
    let actual_size = fs::metadata(zip_path)
        .map_err(|e| format!("读取素材包文件信息失败: {e}"))?
        .len();
    if actual_size != expected_size {
        return Err(format!(
            "素材包大小不匹配，期望 {expected_size} bytes，实际 {actual_size} bytes"
        ));
    }
    let actual = sha256_file(zip_path)?;
    if actual.eq_ignore_ascii_case(expected_sha256) {
        Ok(())
    } else {
        Err(format!(
            "素材包 sha256 不匹配，期望 {expected_sha256}，实际 {actual}"
        ))
    }
}

// Use the same confined filename for cache lookup, invalidation and cleanup.
fn archive_filename(file: &str) -> Result<&str, String> {
    file.rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty() && *name != "." && *name != ".." && !name.contains(':'))
        .ok_or_else(|| "素材包文件名无效".into())
}

fn download_verified_asset_zip(
    app: &crate::ProfileApp,
    kind: &str,
    base_urls: &[String],
    file: &str,
    sha256: &str,
    size: u64,
    downloads_dir: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let filename = archive_filename(file)?;
    let zip_path = downloads_dir.join(filename);
    let reused = obtain_verified_asset_zip(&zip_path, sha256, size, cancel, || {
        download_from_mirrors(app, kind, base_urls, file, sha256, size, &zip_path, cancel)
    })?;
    if reused {
        emit_asset_download_progress(app, kind, "downloaded", size, Some(size), None, Some(0));
    }
    Ok(zip_path)
}

fn obtain_verified_asset_zip(
    zip_path: &Path,
    sha256: &str,
    size: u64,
    cancel: &AtomicBool,
    download: impl FnOnce() -> Result<(), String>,
) -> Result<bool, String> {
    ensure_download_not_cancelled(cancel)?;
    if zip_path.is_file() {
        if verify_asset_artifact(zip_path, sha256, size).is_ok() {
            ensure_download_not_cancelled(cancel)?;
            return Ok(true);
        }
        crate::commands::download_util::remove_installed_archive(zip_path);
    }
    download()?;
    Ok(false)
}

fn download_from_mirrors(
    app: &crate::ProfileApp,
    kind: &str,
    base_urls: &[String],
    file: &str,
    sha256: &str,
    size: u64,
    zip_path: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let candidate_urls: Vec<String> = base_urls
        .iter()
        .map(|base| join_remote_url(base, file))
        .collect();
    if candidate_urls.is_empty() {
        return Err("缺少素材包下载地址".to_string());
    }
    let mut last_error = None;
    for (idx, url) in candidate_urls.iter().enumerate() {
        ensure_download_not_cancelled(cancel)?;
        let single = [url.clone()];
        if let Err(err) = download_asset_artifact_candidates(app, kind, &single, zip_path, cancel) {
            if cancel.load(Ordering::Relaxed) || err == "已取消下载" {
                return Err(err);
            }
            last_error = Some(err);
            if idx + 1 < candidate_urls.len() {
                crate::commands::download_util::remove_installed_archive(zip_path);
            }
            continue;
        }
        match verify_asset_artifact(zip_path, sha256, size) {
            Ok(()) => {
                ensure_download_not_cancelled(cancel)?;
                return Ok(());
            }
            Err(err) => {
                crate::commands::download_util::remove_installed_archive(zip_path);
                last_error = Some(err);
            }
        }
    }
    Err(last_error.unwrap_or_else(|| "下载素材包失败".to_string()))
}

fn apply_asset_patches(
    app: &crate::ProfileApp,
    patches: &[AssetsPatchRelease],
    base_urls: &[String],
    downloads_dir: &Path,
    assets_root: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    for patch in patches {
        let kind = format!("patch-v{}-to-v{}", patch.from, patch.to);
        let zip_path = download_verified_asset_zip(
            app,
            &kind,
            base_urls,
            &patch.file,
            &patch.sha256,
            patch.size,
            downloads_dir,
            cancel,
        )?;
        emit_asset_download_progress(app, &kind, "installing", 0, None, None, None);
        install_asset_zip_merge(&zip_path, assets_root)?;
        write_asset_version(assets_root, patch.to)?;
        crate::commands::download_util::remove_installed_archive(&zip_path);
        emit_asset_download_progress(app, &kind, "installed", 0, None, None, None);
    }
    Ok(())
}

const PACK_RECEIPT: &str = ".installed-packs.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct InstalledPack {
    file: String,
    sha256: String,
    size: u64,
    // Check each pack's own files, even when multiple packs share a directory.
    files: Vec<(PathBuf, u64)>,
}

impl InstalledPack {
    fn intact(&self, root: &Path, pack: &AssetsPackRelease) -> bool {
        self.file == pack.file
            && self.size == pack.size
            && self.sha256.eq_ignore_ascii_case(&pack.sha256)
            && !self.files.is_empty()
            && self.files.iter().all(|(path, size)| {
                path.components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)))
                    && ASSET_DIRS.iter().any(|dir| path.starts_with(dir))
                    && root
                        .join(path)
                        .symlink_metadata()
                        .is_ok_and(|meta| meta.is_file() && meta.len() == *size)
            })
    }
}

fn install_base_pack_once(
    root: &Path,
    pack: &AssetsPackRelease,
    records: &mut Vec<InstalledPack>,
    download: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<(), String> {
    if records.iter().any(|r| r.intact(root, pack)) {
        return Ok(());
    }
    let archive = download()?;
    install_asset_zip_merge(&archive, root)?;
    let mut zip = ZipArchive::new(fs::File::open(&archive).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        if let Some(path) = entry.enclosed_name().filter(|_| entry.is_file()) {
            let relative = path.strip_prefix("assets").unwrap_or(&path);
            if ASSET_DIRS.iter().any(|dir| relative.starts_with(dir)) {
                files.push((relative.to_owned(), entry.size()));
            }
        }
    }
    records.retain(|r| r.file != pack.file);
    records.push(InstalledPack {
        file: pack.file.clone(),
        sha256: pack.sha256.clone(),
        size: pack.size,
        files,
    });
    crate::storage::write_json_atomic(&root.join(PACK_RECEIPT), records, "已安装素材分包")
}

pub(crate) fn download_and_install_asset_bundles_inner(
    app: crate::ProfileApp,
    force_base: bool,
    cancel: Arc<ResourceDownloadCancelState>,
) -> Result<AssetDownloadInstallResult, String> {
    let app_manifest = assets_app_manifest(&app)?;
    let assets_root = crate::commands::resource_storage::writable_tree(&app, "assets")?;
    cleanup_replaced_asset_trees(&assets_root);
    let local_status = asset_bundle_status_from_root(&assets_root, &app_manifest);
    let candidate_latest = app_manifest.candidate_latest_urls();
    let (_latest, remote, base_urls, _manifest_url) =
        fetch_assets_remote_manifest_with_mirrors_cancelable(&candidate_latest, &cancel.assets)?;
    let plan = asset_update_plan(
        local_status.current_version,
        local_status.imported_servants && local_status.imported_craft_essences,
        app_manifest.assets_version,
        &remote,
        force_base,
    );
    let downloads_dir = asset_downloads_dir(&assets_root);
    let target_version = plan.target_version();
    let mut deferred_cleanup_zips: Vec<PathBuf> = Vec::new();

    match &plan {
        AssetInstallPlan::None => {
            crate::commands::download_util::cleanup_installed_asset_downloads(&assets_root);
        }
        AssetInstallPlan::Base { packs, patches, .. } => {
            let mut records: Vec<InstalledPack> = crate::storage::read_json_or_default(
                &assets_root.join(PACK_RECEIPT),
                "已安装素材分包",
            )
            .unwrap_or_default();
            for pack in packs {
                ensure_download_not_cancelled(&cancel.assets)?;
                install_base_pack_once(&assets_root, pack, &mut records, || {
                    let zip = download_verified_asset_zip(
                        &app,
                        &pack.name,
                        &base_urls,
                        &pack.file,
                        &pack.sha256,
                        pack.size,
                        &downloads_dir,
                        &cancel.assets,
                    )?;
                    emit_asset_download_progress(
                        &app,
                        &pack.name,
                        "installing",
                        0,
                        None,
                        None,
                        None,
                    );
                    Ok(zip)
                })?;
                deferred_cleanup_zips.push(downloads_dir.join(archive_filename(&pack.file)?));
                emit_asset_download_progress(&app, &pack.name, "installed", 0, None, None, None);
            }
            apply_asset_patches(
                &app,
                patches,
                &base_urls,
                &downloads_dir,
                &assets_root,
                &cancel.assets,
            )?;
        }
        AssetInstallPlan::ForceBase { packs, patches, .. } => {
            let mut base_zip_paths = Vec::new();
            for pack in packs {
                let zip_path = download_verified_asset_zip(
                    &app,
                    &pack.name,
                    &base_urls,
                    &pack.file,
                    &pack.sha256,
                    pack.size,
                    &downloads_dir,
                    &cancel.assets,
                )?;
                base_zip_paths.push(zip_path);
            }
            ensure_download_not_cancelled(&cancel.assets)?;
            emit_asset_download_progress(&app, "base", "installing", 0, None, None, None);
            install_asset_zip_base_replace(&base_zip_paths, &assets_root)?;
            deferred_cleanup_zips.extend(base_zip_paths);
            emit_asset_download_progress(&app, "base", "installed", 0, None, None, None);

            apply_asset_patches(
                &app,
                patches,
                &base_urls,
                &downloads_dir,
                &assets_root,
                &cancel.assets,
            )?;
        }
        AssetInstallPlan::Patches { patches, .. } => {
            apply_asset_patches(
                &app,
                patches,
                &base_urls,
                &downloads_dir,
                &assets_root,
                &cancel.assets,
            )?;
        }
    }

    if let Some(version) = target_version {
        write_asset_version(&assets_root, version)?;
    }
    let _ = fs::remove_file(assets_root.join(PACK_RECEIPT));
    for zip_path in &deferred_cleanup_zips {
        crate::commands::download_util::remove_installed_archive(zip_path);
    }
    cleanup_replaced_asset_trees(&assets_root);
    refresh_asset_protocol_scope(&app)?;
    if target_version.is_some() {
        publish_change(&app, ResourceChange::Assets);
    }
    let final_status = asset_bundle_status_from_root(&assets_root, &app_manifest);
    Ok(AssetDownloadInstallResult {
        installed: !matches!(plan, AssetInstallPlan::None),
        installed_version: target_version,
        plan: plan.plan_type().to_string(),
        servant_files: final_status.servant_files,
        craft_essence_files: final_status.craft_essence_files,
        install_dir: assets_root.to_string_lossy().into_owned(),
    })
}

#[tauri::command]
pub(crate) async fn download_asset_bundles(
    app: crate::ProfileApp,
    force_base: Option<bool>,
    cancel_state: crate::ProfileState<Arc<ResourceDownloadCancelState>>,
) -> Result<AssetDownloadInstallResult, String> {
    let lease = ProfileWork::reserve(&app, Resource::Assets)?;
    let cancel_state = cancel_state.inner().clone();
    cancel_state.assets.store(false, Ordering::Relaxed);
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = lease;
        download_and_install_asset_bundles_inner(app, force_base.unwrap_or(false), cancel_state)
    })
    .await
    .map_err(|e| format!("素材包下载任务失败: {e}"))?
}

#[tauri::command]
pub(crate) fn cancel_resource_downloads(
    cancel_state: crate::ProfileState<Arc<ResourceDownloadCancelState>>,
) -> Result<(), String> {
    cancel_state.runtime.store(true, Ordering::Relaxed);
    cancel_state.assets.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub(crate) fn cancel_asset_operation(
    cancel_state: crate::ProfileState<Arc<ResourceDownloadCancelState>>,
) -> Result<(), String> {
    cancel_state.assets.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod resume_tests {
    use super::*;

    #[test]
    fn archive_cache_only_removes_files_under_downloads() {
        assert_eq!(archive_filename("bundles/v8/part.zip").unwrap(), "part.zip");
        assert_eq!(archive_filename(r"D:\tmp\part.zip").unwrap(), "part.zip");
        for invalid in ["", "packs/..", ".", "D:other.zip"] {
            assert!(archive_filename(invalid).is_err());
        }
    }

    fn make_pack(dir: &Path, name: &str) -> (AssetsPackRelease, PathBuf) {
        let file = format!("{name}-v8.zip");
        let path = dir.join(&file);
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file(
            format!("assets/{name}/1.png"),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"pixels").unwrap();
        zip.finish().unwrap();
        (
            AssetsPackRelease {
                name: name.into(),
                file,
                sha256: sha256_file(&path).unwrap(),
                size: path.metadata().unwrap().len(),
            },
            path,
        )
    }

    #[test]
    fn installing_a_zip_merge_detaches_existing_hard_links() {
        let temp = tempfile::tempdir().unwrap();
        let assets = temp.path().join("external/assets");
        fs::create_dir_all(assets.join("servants")).unwrap();
        let user = temp.path().join("project.png");
        let dest = assets.join("servants/1.png");
        fs::write(&user, b"original").unwrap();
        fs::hard_link(&user, &dest).unwrap();
        let (_, zip) = make_pack(temp.path(), "servants");
        install_asset_zip_merge(&zip, &assets).unwrap();
        assert_eq!(fs::read(user).unwrap(), b"original");
        assert_eq!(fs::read(dest).unwrap(), b"pixels");
    }

    #[test]
    fn verified_zip_uses_no_network_and_corruption_is_removed_before_retry() {
        let temp = tempfile::tempdir().unwrap();
        let (pack, path) = make_pack(temp.path(), "servants");
        let bytes = fs::read(&path).unwrap();
        let cancel = AtomicBool::new(false);
        assert!(
            obtain_verified_asset_zip(&path, &pack.sha256, pack.size, &cancel, || panic!(
                "unexpected network"
            ))
            .unwrap()
        );
        fs::write(&path, vec![0; bytes.len()]).unwrap();
        let mut calls = 0;
        assert!(
            !obtain_verified_asset_zip(&path, &pack.sha256, pack.size, &cancel, || {
                calls += 1;
                assert!(!path.exists());
                fs::write(&path, &bytes).unwrap();
                verify_asset_artifact(&path, &pack.sha256, pack.size)
            })
            .unwrap()
        );
        assert_eq!(calls, 1);
    }

    #[test]
    fn interrupted_base_skips_download_and_extraction_only_for_intact_pack() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("assets");
        let (first, zip) = make_pack(temp.path(), "servants");
        let (second, other) = make_pack(temp.path(), "ces");
        let mut records = vec![];
        install_base_pack_once(&root, &first, &mut records, || Ok(zip.clone())).unwrap();
        assert!(
            install_base_pack_once(&root, &second, &mut records, || Err("中断".into())).is_err()
        );
        let mut records =
            crate::storage::read_json_or_default(&root.join(PACK_RECEIPT), "分包").unwrap();
        install_base_pack_once(&root, &first, &mut records, || {
            panic!("unexpected repeat install")
        })
        .unwrap();
        install_base_pack_once(&root, &second, &mut records, || Ok(other)).unwrap();
        assert_eq!(records.len(), 2);
        fs::remove_file(root.join("servants/1.png")).unwrap();
        install_base_pack_once(&root, &first, &mut records, || Ok(zip)).unwrap();
        assert_eq!(fs::read(root.join("servants/1.png")).unwrap(), b"pixels");
    }
}
