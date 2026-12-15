//! A location never grants execution rights. Only the manifest-verified ZIP
//! installer can establish the baseline used for every status, spawn and move.
use super::*;
use crate::commands::resource_storage::require_owned;
use crate::platform::{is_redirect, plain_directory};
use std::collections::BTreeMap;

const TRUST: &str = "runtime-trust.json";
const INVALID: &str = "CV 运行时未通过完整性校验，请重新下载或导入经过校验的运行时压缩包";

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RuntimeTrust {
    platform: String,
    version: String,
    archive_sha256: String,
    files: BTreeMap<PathBuf, String>,
}

fn fingerprint(
    root: &Path,
    path: &Path,
    files: &mut BTreeMap<PathBuf, String>,
) -> Result<(), String> {
    let error = |e: std::io::Error| format!("{INVALID}（{e}）");
    for entry in fs::read_dir(path).map_err(error)? {
        let entry = entry.map_err(error)?;
        let item = entry.path();
        let meta = item.symlink_metadata().map_err(error)?;
        let kind = meta.file_type();
        if is_redirect(&meta) && !kind.is_symlink() {
            return Err(INVALID.into());
        }
        let digest = if kind.is_symlink() {
            let link = fs::read_link(&item).map_err(error)?;
            if link.is_absolute() || !item.canonicalize().map_err(error)?.starts_with(root) {
                return Err(INVALID.into());
            }
            format!("link:{}", link.to_str().ok_or(INVALID)?)
        } else if kind.is_dir() {
            fingerprint(root, &item, files)?;
            continue;
        } else if kind.is_file() {
            sha256_file(&item)?
        } else {
            return Err(INVALID.into());
        };
        files.insert(
            item.strip_prefix(root).map_err(|_| INVALID)?.to_owned(),
            digest,
        );
    }
    Ok(())
}

impl RuntimeTrust {
    pub(super) fn measure(
        dir: &Path,
        manifest: &RuntimeManifest,
        platform: &str,
    ) -> Result<Self, String> {
        let artifact = manifest.platforms.get(platform).ok_or(INVALID)?;
        let bundle = dir.join(runtime_bundle_root());
        if ![dir, &bundle].iter().all(|p| plain_directory(p))
            || !bundle
                .join(runtime_exe_name())
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && !is_redirect(&m))
        {
            return Err(INVALID.into());
        }
        let canonical = dir.canonicalize().map_err(|_| INVALID)?;
        let mut files = BTreeMap::new();
        fingerprint(&canonical, &canonical, &mut files)?;
        Ok(Self {
            platform: platform.to_owned(),
            version: artifact.runtime_version.clone(),
            archive_sha256: artifact.runtime_sha256.to_ascii_lowercase(),
            files,
        })
    }

    pub(crate) fn save(&self, default: &Path) -> Result<(), String> {
        crate::storage::write_json_atomic(&default.join(TRUST), self, "运行时完整性记录")
    }

    fn load(default: &Path) -> Option<Self> {
        let path = default.join(TRUST);
        if !path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && !is_redirect(&m))
        {
            return None;
        }
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    pub(crate) fn verify_at(
        &self,
        root: &Path,
        manifest: &RuntimeManifest,
        platform: &str,
    ) -> Result<(), String> {
        let runtime = runtime_dir_at(root);
        if ![
            root.join("runtime"),
            runtime.clone(),
            runtime_base_root(&runtime),
        ]
        .iter()
        .all(|p| plain_directory(p))
        {
            return Err(INVALID.into());
        }
        let artifact = manifest.platforms.get(platform).ok_or(INVALID)?;
        let dir = runtime_version_dir(&runtime, &artifact.runtime_version);
        if Self::measure(&dir, manifest, platform)? != *self {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

pub(crate) fn checked_runtime_status(
    manifest: &RuntimeManifest,
    root: &Path,
    default: &Path,
    platform: &str,
) -> RuntimeStatus {
    let mut status = runtime_status_from_manifest(manifest, &runtime_dir_at(root), platform);
    if !status.runtime_installed {
        status.needs_verification = status.installed_runtime_version.is_some()
            || Path::new(&status.executable_path).is_file();
    } else {
        let trusted = require_owned(root, default).is_ok()
            && RuntimeTrust::load(default)
                .is_some_and(|trust| trust.verify_at(root, manifest, platform).is_ok());
        status.runtime_installed = trusted;
        status.installed = trusted;
        status.needs_verification = !trusted;
    }
    status
}

pub(crate) fn checked_runtime_paths(
    manifest: &RuntimeManifest,
    root: &Path,
    default: &Path,
    platform: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let status = checked_runtime_status(manifest, root, default, platform);
    if !status.runtime_installed {
        return Err(INVALID.into());
    }
    let runtime = runtime_dir_at(root);
    let version = &status.required_runtime_version;
    Ok((
        runtime_executable_path(&runtime, version),
        runtime_models_path(&runtime, version),
    ))
}

// A downloads-only cache has no executable installation to migrate.
pub(crate) fn migration_trust(
    manifest: &RuntimeManifest,
    old: &Path,
    default: &Path,
    platform: &str,
) -> Result<Option<RuntimeTrust>, String> {
    let runtime = runtime_dir_at(old);
    let base = runtime_base_root(&runtime);
    if !base.try_exists().map_err(|_| INVALID)? {
        return Ok(None);
    }
    let mut entries = fs::read_dir(&base).map_err(|_| INVALID)?.peekable();
    if entries.peek().is_none() {
        return Ok(None);
    }
    require_owned(old, default)?;
    let status = runtime_status_from_manifest(manifest, &runtime, platform);
    if !status.installed {
        return Err(INVALID.into());
    }
    for item in entries {
        let path = item.map_err(|_| INVALID)?.path();
        if path == runtime_version_path(&runtime)
            && path
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && !is_redirect(&m))
        {
            continue;
        }
        if path != runtime_version_dir(&runtime, &status.required_runtime_version) {
            return Err(format!("{INVALID}，也可关闭迁移并重新选择位置"));
        }
    }
    let trust = RuntimeTrust::load(default).ok_or(INVALID)?;
    trust.verify_at(old, manifest, platform)?;
    Ok(Some(trust))
}
