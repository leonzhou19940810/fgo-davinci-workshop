//! Host link and executable-permission semantics.
//! Archive root and path validation remain in the runtime installer.

use std::fs;
#[cfg(unix)]
use std::io::Read;
#[cfg(not(unix))]
use std::io::{self, Write};
use std::path::Path;

/// Windows junctions and other reparse points can redirect directory
/// traversal without reporting a regular file-system symlink.
pub(crate) fn is_redirect(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

pub(crate) fn plain_directory(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && !is_redirect(&m))
}

#[cfg(any(unix, test))]
fn relative_target_stays_within_root(root: &Path, link_parent: &Path, target: &Path) -> bool {
    if target.is_absolute() {
        return false;
    }

    let Ok(stripped_parent) = link_parent.strip_prefix(root) else {
        return false;
    };

    let mut parts: Vec<std::ffi::OsString> = stripped_parent
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(name) => Some(name.to_os_string()),
            _ => None,
        })
        .collect();

    for component in target.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::Normal(name) => parts.push(name.to_os_string()),
            std::path::Component::ParentDir => {
                if parts.pop().is_none() {
                    return false;
                }
            }
            std::path::Component::RootDir | std::path::Component::Prefix(_) => return false,
        }
    }

    true
}

#[cfg(unix)]
pub(crate) fn extract_zip_symlink(
    entry: &mut zip::read::ZipFile<'_, fs::File>,
    output: &Path,
    destination: &Path,
) -> Result<(), String> {
    use std::os::unix::fs::symlink;

    let mut target = String::new();
    entry
        .read_to_string(&mut target)
        .map_err(|e| format!("读取 runtime 符号链接失败: {e}"))?;
    let target = target.trim_end_matches('\0').trim();
    if target.is_empty() {
        return Err("runtime zip 内包含空符号链接目标".to_string());
    }
    let target_path = Path::new(target);
    let Some(parent) = output.parent() else {
        return Err("runtime 符号链接缺少父目录".to_string());
    };
    if !relative_target_stays_within_root(destination, parent, target_path) {
        return Err("runtime zip 内包含越界符号链接".to_string());
    }
    symlink(target_path, output).map_err(|e| format!("创建 runtime 符号链接失败: {e}"))
}

#[cfg(not(unix))]
pub(crate) fn extract_zip_symlink(
    entry: &mut zip::read::ZipFile<'_, fs::File>,
    output: &Path,
    _destination: &Path,
) -> Result<(), String> {
    let mut out =
        crate::storage::staged_output(output).map_err(|e| format!("写入 runtime 文件失败: {e}"))?;
    io::copy(entry, &mut out).map_err(|e| format!("解压 runtime 文件失败: {e}"))?;
    out.flush()
        .map_err(|e| format!("写入 runtime 文件失败: {e}"))?;
    out.persist(output)
        .map_err(|e| format!("替换 runtime 文件失败: {e}"))?;
    Ok(())
}

#[cfg(unix)]
pub(crate) fn make_runtime_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path)
        .map_err(|e| format!("读取 runtime 可执行权限失败: {e}"))?
        .permissions();
    permissions.set_mode(permissions.mode() | 0o755);
    fs::set_permissions(path, permissions).map_err(|e| format!("设置 runtime 可执行权限失败: {e}"))
}

#[cfg(not(unix))]
pub(crate) fn make_runtime_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
pub(crate) fn copy_symlink(src: &Path, dst: &Path) -> Result<(), String> {
    use std::os::unix::fs::symlink;

    let target = fs::read_link(src).map_err(|e| format!("read symlink failed: {e}"))?;
    symlink(target, dst).map_err(|e| format!("create symlink failed: {e}"))
}

#[cfg(not(unix))]
pub(crate) fn copy_symlink(src: &Path, dst: &Path) -> Result<(), String> {
    crate::storage::copy_file_atomic(src, dst)
        .map(|_| ())
        .map_err(|e| format!("copy symlink target failed: {e}"))
}

#[cfg(any(windows, test))]
fn is_protected_location(dir: &Path) -> bool {
    dir.iter().any(|part| {
        ["program files", "program files (x86)", "windows"]
            .iter()
            .any(|name| part.to_string_lossy().eq_ignore_ascii_case(name))
    })
}

#[cfg(windows)]
pub(crate) fn portable_resource_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let parent = exe.parent()?;
    let resolved = fs::canonicalize(parent).ok()?;
    if is_protected_location(&resolved)
        || ["ProgramFiles", "ProgramFiles(x86)", "SystemRoot"]
            .iter()
            .filter_map(std::env::var_os)
            .filter_map(|path| fs::canonicalize(path).ok())
            .any(|protected| resolved.starts_with(protected))
    {
        return None;
    }
    let target = parent.join("resources-data");
    if target.exists() && fs::canonicalize(&target).ok()? != resolved.join("resources-data") {
        return None;
    }
    Some(target)
}

#[cfg(not(windows))]
pub(crate) fn portable_resource_dir() -> Option<std::path::PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn resource_paths_reject_redirects_into_a_foreign_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("user-project");
        let alias = tmp.path().join("assets");
        std::fs::create_dir(&project).unwrap();
        std::os::unix::fs::symlink(&project, &alias).unwrap();
        assert!(super::plain_directory(&project));
        assert!(!super::plain_directory(&alias));
        assert!(super::is_redirect(&alias.symlink_metadata().unwrap()));
    }

    #[test]
    fn portable_storage_excludes_system_directories() {
        for path in [
            "C:/Program Files/FGO",
            "C:/PROGRAM FILES (x86)/App",
            "C:/Windows/apps",
        ] {
            assert!(is_protected_location(Path::new(path)));
        }
        assert!(!is_protected_location(Path::new("D:/DaVinci")));
    }

    #[test]
    fn archive_link_targets_allow_internal_parent_traversal() {
        let root = Path::new("runtime");
        assert!(relative_target_stays_within_root(
            root,
            &root.join("framework/Versions"),
            Path::new("../Current/library"),
        ));
        assert!(relative_target_stays_within_root(
            root,
            root,
            Path::new("./library"),
        ));
    }

    #[test]
    fn archive_link_targets_reject_escape_and_foreign_parent() {
        let root = Path::new("runtime");
        for target in ["../escape", "child/../../escape", "/escape"] {
            assert!(!relative_target_stays_within_root(
                root,
                root,
                Path::new(target)
            ));
        }
        assert!(!relative_target_stays_within_root(
            root,
            Path::new("outside"),
            Path::new("library"),
        ));
    }
}
