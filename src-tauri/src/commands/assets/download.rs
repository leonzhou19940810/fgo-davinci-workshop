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
    let filename = file
        .rsplit('/')
        .next()
        .filter(|value| !value.is_empty())
        .unwrap_or(kind);
    let zip_path = downloads_dir.join(filename);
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
        if let Err(err) = download_asset_artifact_candidates(app, kind, &single, &zip_path, cancel) {
            if cancel.load(Ordering::Relaxed) || err == "已取消下载" {
                return Err(err);
            }
            last_error = Some(err);
            if idx + 1 < candidate_urls.len() {
                crate::commands::download_util::remove_installed_archive(&zip_path);
            }
            continue;
        }
        match verify_asset_artifact(&zip_path, sha256, size) {
            Ok(()) => {
                ensure_download_not_cancelled(cancel)?;
                return Ok(zip_path);
            }
            Err(err) => {
                crate::commands::download_util::remove_installed_archive(&zip_path);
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

pub(crate) fn download_and_install_asset_bundles_inner(
    app: crate::ProfileApp,
    force_base: bool,
    cancel: Arc<ResourceDownloadCancelState>,
) -> Result<AssetDownloadInstallResult, String> {
    let app_manifest = assets_app_manifest(&app)?;
    let assets_root = app_assets_dir(&app);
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
        AssetInstallPlan::None => {}
        AssetInstallPlan::Base { packs, patches, .. } => {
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
                emit_asset_download_progress(&app, &pack.name, "installing", 0, None, None, None);
                install_asset_zip_merge(&zip_path, &assets_root)?;
                deferred_cleanup_zips.push(zip_path);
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
