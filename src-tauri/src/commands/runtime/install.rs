//! Verified runtime bundle installation and version-record updates.

use super::{
    extract_runtime_zip, runtime_executable_path, runtime_version_dir, runtime_version_path,
    sha256_reader, RuntimeFs, RuntimeInstallResult, RuntimeManifest, RuntimeTrust,
    RuntimeVersionRecord,
};
use std::fs;
use std::path::Path;

pub(crate) fn import_runtime_bundle_from_zip_path(
    zip_path: &Path,
    manifest: &RuntimeManifest,
    runtime_root: &Path,
    platform: &str,
) -> Result<RuntimeInstallResult, String> {
    let zip_path = RuntimeFs::long_path(zip_path);
    if !zip_path.is_file() {
        return Err("选择的 runtime 压缩包不存在".to_string());
    }
    let artifact = manifest
        .platforms
        .get(platform)
        .ok_or_else(|| format!("当前平台不支持独立 CV runtime: {platform}"))?;
    let mut archive =
        fs::File::open(zip_path).map_err(|e| format!("无法打开 runtime 压缩包: {e}"))?;
    let actual_sha = sha256_reader(&mut archive)?;
    if !actual_sha.eq_ignore_ascii_case(&artifact.runtime_sha256) {
        return Err(format!(
            "runtime 压缩包 sha256 不匹配，期望 {}，实际 {}",
            artifact.runtime_sha256, actual_sha
        ));
    }
    let root = RuntimeFs::long_path(runtime_root);
    fs::create_dir_all(&root).map_err(|e| format!("创建 runtime 目录失败: {e}"))?;
    let version = artifact.runtime_version.as_str();
    let target = runtime_version_dir(&root, version);
    let version_path = runtime_version_path(&root);
    let staging = staging_path(&root);
    // Exclusive creation prevents a short-name collision from deleting another install.
    fs::create_dir(&staging).map_err(|e| format!("创建 runtime 临时目录失败: {e}"))?;

    let trust = extract_runtime_zip(archive, &staging)
        .and_then(|()| RuntimeTrust::measure(&staging, manifest, platform))
        .inspect_err(|_| {
            let _ = fs::remove_dir_all(&staging);
        })?;

    if target.exists() {
        fs::remove_dir_all(&target).map_err(|e| format!("替换旧 runtime 失败: {e}"))?;
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 runtime 目录失败: {e}"))?;
    }
    fs::rename(&staging, &target).map_err(|e| format!("安装 runtime 失败: {e}"))?;

    let record = RuntimeVersionRecord {
        version: version.to_string(),
        platform: platform.to_string(),
    };
    crate::storage::write_json_atomic(&version_path, &record, "runtime 版本记录")?;
    prune_superseded_runtime_versions(&root, version);

    let exe = runtime_executable_path(runtime_root, &artifact.runtime_version);
    Ok(RuntimeInstallResult {
        trust,
        installed_kind: "runtime".to_string(),
        installed_version: version.to_string(),
        platform: platform.to_string(),
        install_dir: runtime_version_dir(runtime_root, version)
            .to_string_lossy()
            .into_owned(),
        executable_path: Some(exe.to_string_lossy().into_owned()),
    })
}

fn staging_path(root: &Path) -> std::path::PathBuf {
    let uuid = uuid::Uuid::new_v4().simple().to_string();
    root.join(format!(".s-{}", &uuid[..8]))
}

fn prune_superseded_runtime_versions(runtime_root: &Path, active_version: &str) {
    let container = runtime_root.join("runtime");
    let Ok(entries) = fs::read_dir(&container) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name != active_version {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

#[cfg(test)]
#[test]
fn runtime_staging_uses_a_short_unique_component() {
    let root = Path::new("mash-cv");
    let staging = staging_path(root);
    let name = staging.file_name().unwrap().to_str().unwrap();
    assert_eq!(staging.parent(), Some(root));
    let suffix = name.strip_prefix(".s-").unwrap();
    assert_eq!(suffix.len(), 8);
    assert!(suffix.bytes().all(|byte| byte.is_ascii_hexdigit()));
}
