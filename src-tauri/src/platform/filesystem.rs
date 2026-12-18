//! Host link and executable-permission semantics.
//! Archive root and path validation remain in the runtime installer.

use crate::commands::runtime::RuntimeFs;
use std::fs;
#[cfg(unix)]
use std::io::Read;
#[cfg(not(unix))]
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(any(windows, test))]
fn windows_long_path(path: &str) -> String {
    // Verbatim/device paths already specify their own parsing rules.
    if path.starts_with(r"\\?\") || path.starts_with(r"\\.\") {
        return path.to_owned();
    }
    let normalized = path.replace('/', "\\");
    let bytes = normalized.as_bytes();
    let (root, tail) = if let Some(unc) = normalized.strip_prefix(r"\\") {
        let mut parts = unc.splitn(3, '\\');
        let server = parts.next().unwrap_or_default();
        let share = parts.next().unwrap_or_default();
        if matches!(server, "?" | "." | "") || share.is_empty() {
            return normalized;
        }
        (
            format!(r"\\?\UNC\{server}\{share}"),
            parts.next().unwrap_or_default(),
        )
    } else if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\" {
        (format!(r"\\?\{}", &normalized[..2]), &normalized[3..])
    } else {
        return path.to_owned();
    };
    // Resolve parent segments before applying verbatim semantics. Never pop
    // the drive or UNC share, and never require the output to exist.
    let mut components = Vec::new();
    for part in tail.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                components.pop();
            }
            name => components.push(name),
        }
    }
    format!(r"{root}\{}", components.join("\\"))
}

impl RuntimeFs {
    pub(crate) fn long_path(path: &Path) -> PathBuf {
        #[cfg(windows)]
        if let Some(raw) = path.to_str() {
            return PathBuf::from(windows_long_path(raw));
        }
        path.to_path_buf()
    }

    pub(crate) fn persist(
        file: tempfile::NamedTempFile,
        publish: impl FnMut(tempfile::NamedTempFile) -> Result<fs::File, tempfile::PersistError>,
    ) -> std::io::Result<()> {
        #[cfg(windows)]
        let retry = is_transient_windows_lock;
        #[cfg(not(windows))]
        let retry = |_: &std::io::Error| false;
        persist_with_retry(file, publish, retry, std::thread::sleep)
    }
}

#[cfg(any(windows, test))]
fn is_transient_windows_lock(error: &std::io::Error) -> bool {
    // ACCESS_DENIED, SHARING_VIOLATION or LOCK_VIOLATION during atomic replacement.
    matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

fn persist_with_retry(
    mut file: tempfile::NamedTempFile,
    mut publish: impl FnMut(tempfile::NamedTempFile) -> Result<fs::File, tempfile::PersistError>,
    retry: impl Fn(&std::io::Error) -> bool,
    mut wait: impl FnMut(std::time::Duration),
) -> std::io::Result<()> {
    let mut delays = [50, 100, 150].into_iter();
    loop {
        match publish(file) {
            Ok(_) => return Ok(()),
            Err(err) if retry(&err.error) => {
                let Some(ms) = delays.next() else {
                    return Err(err.error);
                };
                file = err.file;
                wait(std::time::Duration::from_millis(ms));
            }
            Err(err) => return Err(err.error),
        }
    }
}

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
    symlink(target_path, RuntimeFs::long_path(output))
        .map_err(|e| format!("创建 runtime 符号链接失败: {e}"))
}

#[cfg(not(unix))]
pub(crate) fn extract_zip_symlink(
    entry: &mut zip::read::ZipFile<'_, fs::File>,
    output: &Path,
    _destination: &Path,
) -> Result<(), String> {
    let output = RuntimeFs::long_path(output);
    let mut out = crate::storage::staged_output(&output)
        .map_err(|e| format!("写入 runtime 文件失败: {e}"))?;
    io::copy(entry, &mut out).map_err(|e| format!("解压 runtime 文件失败: {e}"))?;
    out.flush()
        .map_err(|e| format!("写入 runtime 文件失败: {e}"))?;
    RuntimeFs::persist(out, |out| out.persist(&output))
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

    #[test]
    fn windows_long_paths_normalize_drive_unc_and_preserve_device_namespaces() {
        for (input, expected) in [
            (r"C:\foo\资源", r"\\?\C:\foo\资源"),
            (
                r"d:/a\./package/../_internal//model",
                r"\\?\d:\a\_internal\model",
            ),
            (r"\\server\share\file", r"\\?\UNC\server\share\file"),
            (r"//server/share/../a\./b/../c", r"\\?\UNC\server\share\a\c"),
            (r"\\?\C:\already\verbatim", r"\\?\C:\already\verbatim"),
            (r"\\.\pipe\mash", r"\\.\pipe\mash"),
            (r"C:\a\..\..", r"\\?\C:\"),
            ("relative/path", "relative/path"),
        ] {
            let actual = windows_long_path(input);
            assert_eq!(actual, expected);
            assert_eq!(windows_long_path(&actual), actual);
        }
    }

    #[test]
    fn windows_persist_retries_only_transient_locks_on_the_same_file() {
        for (code, expected) in [(32, 3), (33, 3), (5, 3), (3, 0), (183, 0), (2, 0)] {
            let file = tempfile::NamedTempFile::new().unwrap();
            let path = file.path().to_owned();
            let mut delays = Vec::new();
            let mut attempts = 0;
            let err = persist_with_retry(
                file,
                |file| {
                    attempts += 1;
                    assert_eq!(file.path(), path);
                    Err(tempfile::PersistError {
                        error: std::io::Error::from_raw_os_error(code),
                        file,
                    })
                },
                is_transient_windows_lock,
                |delay| delays.push(delay.as_millis()),
            )
            .unwrap_err();
            assert_eq!(err.raw_os_error(), Some(code));
            assert_eq!(attempts, expected + 1);
            assert_eq!(delays, [50, 100, 150][..expected]);
        }
    }

    #[test]
    fn windows_persist_publishes_the_original_bytes_when_the_lock_clears() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("runtime");
        let mut file = crate::storage::staged_output(&target).unwrap();
        std::io::Write::write_all(&mut file, b"complete").unwrap();
        let mut locked = true;
        persist_with_retry(
            file,
            |file| {
                if std::mem::take(&mut locked) {
                    return Err(tempfile::PersistError {
                        error: std::io::Error::from_raw_os_error(32),
                        file,
                    });
                }
                file.persist(&target)
            },
            is_transient_windows_lock,
            |delay| assert_eq!(delay.as_millis(), 50),
        )
        .unwrap();
        assert_eq!(fs::read(target).unwrap(), b"complete");
    }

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
