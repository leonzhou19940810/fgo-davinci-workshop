//! Runtime artifact download, progress reporting, and install orchestration.

use super::{
    checked_runtime_status, ensure_download_not_cancelled, import_runtime_bundle_from_zip_path,
    runtime_manifest, runtime_platform_key, ResourceDownloadCancelState,
    RuntimeDownloadInstallResult, RuntimeDownloadProgress, RuntimeInstallResult, RuntimeManifest,
    RUNTIME_DIR_NAME, RUNTIME_DOWNLOAD_PROGRESS_EVENT,
};
use crate::commands::download_util::{
    download_archive_from_candidates, remove_installed_archive,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub(crate) fn runtime_downloads_dir(runtime_root: &Path) -> PathBuf {
    runtime_root.join(".downloads")
}

pub(crate) fn emit_runtime_download_progress(
    app: &crate::ProfileApp,
    kind: &str,
    phase: &str,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    bytes_per_second: Option<f64>,
    eta_seconds: Option<u64>,
) {
    app.emit(
        RUNTIME_DOWNLOAD_PROGRESS_EVENT,
        RuntimeDownloadProgress {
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

pub(crate) fn download_runtime_artifact_candidates(
    app: &crate::ProfileApp,
    kind: &str,
    urls: &[String],
    destination: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    download_archive_from_candidates("runtime", urls, destination, cancel, |sample| {
        emit_runtime_download_progress(
            app,
            kind,
            sample.phase,
            sample.downloaded_bytes,
            sample.total_bytes,
            sample.bytes_per_second,
            sample.eta_seconds,
        );
    })
}

struct RuntimeDownloadContext<'a> {
    app: &'a crate::ProfileApp,
    cancel: &'a AtomicBool,
    manifest: &'a RuntimeManifest,
    runtime_root: &'a Path,
    platform: &'a str,
}

// The importer verifies SHA-256 against the platform manifest before extraction.
// A valid archive with a local installation error must survive a retry.
pub(crate) fn install_cached_runtime(
    zip_path: &Path,
    manifest: &RuntimeManifest,
    root: &Path,
    platform: &str,
    default: &Path,
) -> Result<Option<RuntimeInstallResult>, String> {
    if !zip_path.is_file() {
        return Ok(None);
    }
    match import_runtime_bundle_from_zip_path(zip_path, manifest, root, platform) {
        Ok(result) => {
            result.trust.save(default)?;
            remove_installed_archive(zip_path);
            Ok(Some(result))
        }
        Err(error) if error.contains("sha256 不匹配") => {
            remove_installed_archive(zip_path);
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

impl RuntimeDownloadContext<'_> {
    fn download_and_install(
        &self,
        kind: &str,
        urls: &[String],
        zip_path: &Path,
    ) -> Result<RuntimeInstallResult, String> {
        ensure_download_not_cancelled(self.cancel)?;
        if let Some(result) = install_cached_runtime(
            zip_path,
            self.manifest,
            self.runtime_root,
            self.platform,
            &crate::paths::app_data_dir(self.app),
        )? {
            emit_runtime_download_progress(self.app, kind, "installed", 0, None, None, None);
            return Ok(result);
        }
        if urls.is_empty() {
            return Err("缺少 runtime 下载地址".to_string());
        }
        let mut last_error = None;
        for (idx, url) in urls.iter().enumerate() {
            ensure_download_not_cancelled(self.cancel)?;
            let single = [url.clone()];
            if let Err(err) =
                download_runtime_artifact_candidates(self.app, kind, &single, zip_path, self.cancel)
            {
                if self.cancel.load(std::sync::atomic::Ordering::Relaxed) || err == "已取消下载"
                {
                    return Err(err);
                }
                last_error = Some(err);
                if idx + 1 < urls.len() {
                    remove_installed_archive(zip_path);
                }
                continue;
            }
            ensure_download_not_cancelled(self.cancel)?;
            emit_runtime_download_progress(self.app, kind, "installing", 0, None, None, None);
            match import_runtime_bundle_from_zip_path(
                zip_path,
                self.manifest,
                self.runtime_root,
                self.platform,
            ) {
                Ok(installed) => {
                    installed
                        .trust
                        .save(&crate::paths::app_data_dir(self.app))?;
                    remove_installed_archive(zip_path);
                    emit_runtime_download_progress(
                        self.app, kind, "installed", 0, None, None, None,
                    );
                    return Ok(installed);
                }
                Err(err) => {
                    if err.contains("sha256 不匹配") {
                        remove_installed_archive(zip_path);
                        last_error = Some(err);
                        continue;
                    }
                    return Err(err);
                }
            }
        }
        Err(last_error.unwrap_or_else(|| "下载 runtime 失败".to_string()))
    }
}

pub(crate) fn download_and_install_runtime_bundles_inner(
    app: crate::ProfileApp,
    cancel: Arc<ResourceDownloadCancelState>,
    force: bool,
) -> Result<RuntimeDownloadInstallResult, String> {
    let manifest = runtime_manifest(&app)?;
    let platform = runtime_platform_key();
    let default = crate::paths::app_data_dir(&app);
    let runtime_root =
        crate::commands::resource_storage::writable_tree(&app, "runtime")?.join(RUNTIME_DIR_NAME);
    let status = checked_runtime_status(
        &manifest,
        &crate::paths::effective_resource_root(&app),
        &default,
        &platform,
    );
    let artifact = manifest
        .platforms
        .get(&platform)
        .ok_or_else(|| format!("当前平台不支持独立 CV runtime: {platform}"))?;
    let downloads_dir = runtime_downloads_dir(&runtime_root);
    let mut installed = Vec::new();
    let download = RuntimeDownloadContext {
        app: &app,
        cancel: &cancel.runtime,
        manifest: &manifest,
        runtime_root: &runtime_root,
        platform: &platform,
    };

    if force || !status.runtime_installed {
        let filename = format!(
            "mash-cv-runtime-{platform}-v{}.zip",
            artifact.runtime_version
        );
        let zip_path = downloads_dir.join(filename);
        let candidate_urls = artifact.candidate_urls();
        let result = download.download_and_install("runtime", &candidate_urls, &zip_path)?;
        installed.push(result);
    }

    crate::commands::download_util::cleanup_installed_runtime_downloads(&runtime_root);
    Ok(RuntimeDownloadInstallResult { installed })
}
