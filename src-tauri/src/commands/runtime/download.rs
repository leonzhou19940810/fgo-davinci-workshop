//! Runtime artifact download, progress reporting, and install orchestration.

use super::{
    ensure_download_not_cancelled, import_runtime_bundle_from_zip_path, runtime_manifest,
    runtime_platform_key, runtime_root_dir, runtime_status_from_manifest,
    ResourceDownloadCancelState, RuntimeDownloadInstallResult, RuntimeDownloadProgress,
    RuntimeInstallResult, RuntimeManifest, RUNTIME_DOWNLOAD_PROGRESS_EVENT,
};
use crate::commands::download_util::{download_archive_streaming, remove_installed_archive};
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

pub(crate) fn download_runtime_artifact(
    app: &crate::ProfileApp,
    kind: &str,
    url: &str,
    destination: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    download_archive_streaming("runtime", url, destination, cancel, |sample| {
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

impl RuntimeDownloadContext<'_> {
    fn download_and_install(
        &self,
        kind: &str,
        url: &str,
        zip_path: &Path,
    ) -> Result<RuntimeInstallResult, String> {
        download_runtime_artifact(self.app, kind, url, zip_path, self.cancel)?;
        ensure_download_not_cancelled(self.cancel)?;
        emit_runtime_download_progress(self.app, kind, "installing", 0, None, None, None);
        let installed = match import_runtime_bundle_from_zip_path(
            zip_path,
            self.manifest,
            self.runtime_root,
            self.platform,
        ) {
            Ok(installed) => installed,
            Err(err) => {
                if err.contains("sha256 不匹配") {
                    remove_installed_archive(zip_path);
                }
                return Err(err);
            }
        };
        remove_installed_archive(zip_path);
        emit_runtime_download_progress(self.app, kind, "installed", 0, None, None, None);
        Ok(installed)
    }
}

pub(crate) fn download_and_install_runtime_bundles_inner(
    app: crate::ProfileApp,
    cancel: Arc<ResourceDownloadCancelState>,
    force: bool,
) -> Result<RuntimeDownloadInstallResult, String> {
    let manifest = runtime_manifest(&app)?;
    let platform = runtime_platform_key();
    let runtime_root = runtime_root_dir(&app);
    let status = runtime_status_from_manifest(&manifest, &runtime_root, &platform);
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
        installed.push(download.download_and_install(
            "runtime",
            &artifact.runtime_url,
            &zip_path,
        )?);
    }

    Ok(RuntimeDownloadInstallResult { installed })
}
