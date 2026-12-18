//! Runtime ZIP validation and extraction helpers.

use super::{runtime_bundle_root, runtime_exe_name};
use crate::platform::{extract_zip_symlink, make_runtime_executable};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use zip::ZipArchive;

/// Platform-specific path and publication operations live in platform/filesystem.rs.
pub(crate) struct RuntimeFs;

pub(crate) fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(RuntimeFs::long_path(path))
        .map_err(|e| format!("无法打开 runtime 压缩包: {e}"))?;
    sha256_reader(&mut file)
}

pub(super) fn sha256_reader(file: &mut fs::File) -> Result<String, String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| format!("读取 runtime 压缩包失败: {e}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub(crate) fn zip_has_valid_root(relative: &Path, root: &str) -> bool {
    relative.components().next().and_then(|part| match part {
        std::path::Component::Normal(name) => name.to_str(),
        _ => None,
    }) == Some(root)
}

pub(crate) fn zip_entry_is_unix_symlink(entry: &zip::read::ZipFile<'_, fs::File>) -> bool {
    entry
        .unix_mode()
        .is_some_and(|mode| (mode & 0o170000) == 0o120000)
}

pub(crate) fn extract_zip_with_root(
    file: fs::File,
    destination: &Path,
    root: &str,
) -> Result<(), String> {
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("无法读取 runtime zip 压缩包: {e}"))?;

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| format!("读取 runtime zip 条目失败: {e}"))?;
        let Some(relative) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            return Err("runtime zip 内包含非法路径".to_string());
        };
        if !zip_has_valid_root(&relative, root) {
            return Err(format!("runtime zip 必须以 {root}/ 作为根目录"));
        }

        let output = RuntimeFs::long_path(&destination.join(&relative));
        let error =
            |action: &str, e: io::Error| format!("{action}失败（{}）: {e}", relative.display());
        if entry.name_raw().ends_with(b"/") {
            fs::create_dir_all(&output).map_err(|e| error("创建 runtime 目录", e))?;
            continue;
        }
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent).map_err(|e| error("创建 runtime 目录", e))?;
        }
        if zip_entry_is_unix_symlink(&entry) {
            extract_zip_symlink(&mut entry, &output, &RuntimeFs::long_path(destination))
                .map_err(|e| format!("{e}（{}）", relative.display()))?;
            continue;
        }
        let mut out =
            crate::storage::staged_output(&output).map_err(|e| error("写入 runtime 文件", e))?;
        io::copy(&mut entry, &mut out).map_err(|e| error("解压 runtime 文件", e))?;
        out.flush().map_err(|e| error("写入 runtime 文件", e))?;
        RuntimeFs::persist(out, |out| out.persist(&output))
            .map_err(|e| error("替换 runtime 文件", e))?;
    }

    Ok(())
}

pub(crate) fn extract_runtime_zip(file: fs::File, destination: &Path) -> Result<(), String> {
    extract_zip_with_root(file, destination, runtime_bundle_root())?;
    let exe = RuntimeFs::long_path(destination)
        .join(runtime_bundle_root())
        .join(runtime_exe_name());
    if !exe.is_file() {
        return Err(format!(
            "runtime zip 内未找到 {}/{}",
            runtime_bundle_root(),
            runtime_exe_name()
        ));
    }
    make_runtime_executable(&exe)?;
    Ok(())
}
