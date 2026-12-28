//! Several project files that only make sense together. The old contents are put
//! aside first; until that record is gone the change has not happened, so a
//! failed write or a closed app leads back to the state before it.

use super::*;
use crate::storage::write_bytes_atomic;

const RECORD: &str = "formation_undo.json";
const LABEL: &str = "编队保存";

#[derive(serde::Serialize, serde::Deserialize)]
struct Previous {
    /// Relative to the profile folder, one entry per path component.
    path: Vec<String>,
    contents: Option<String>,
}

pub(super) struct NewFile {
    pub(super) path: Vec<String>,
    pub(super) contents: Vec<u8>,
}

fn locate(root: &Path, path: &[String]) -> PathBuf {
    path.iter().fold(root.to_path_buf(), |dir, part| dir.join(part))
}

fn read_text(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("读取{LABEL}文件失败（{}）：{error}", path.display())),
    }
}

fn remove(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("移除{LABEL}文件失败（{}）：{error}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Callers hold ProjectStoreLock and pass the write itself, so a test can fail it.
pub(super) fn commit_with(
    root: &Path,
    files: Vec<NewFile>,
    mut write: impl FnMut(&Path, &[u8]) -> Result<(), String>,
) -> Result<(), String> {
    let mut changed = Vec::new();
    let mut previous = Vec::new();
    for file in files {
        let contents = read_text(&locate(root, &file.path))?;
        if contents.as_deref().map(str::as_bytes) == Some(&file.contents) {
            continue;
        }
        previous.push(Previous {
            path: file.path.clone(),
            contents,
        });
        changed.push(file);
    }
    // One file is already replaced as a whole.
    if let [file] = changed.as_slice() {
        return write(&locate(root, &file.path), &file.contents);
    }
    if changed.is_empty() {
        return Ok(());
    }
    write_json_atomic(&root.join(RECORD), &previous, LABEL)?;
    let result = changed
        .iter()
        .try_for_each(|file| write(&locate(root, &file.path), &file.contents))
        .and_then(|()| remove(&root.join(RECORD)));
    result.map_err(|error| match recover(root) {
        Ok(()) => error,
        Err(recovery) => format!("{error}；{recovery}"),
    })
}

/// Put back what an unfinished change had replaced.
pub(super) fn recover(root: &Path) -> Result<(), String> {
    let record = root.join(RECORD);
    let Some(text) = read_text(&record)? else {
        return Ok(());
    };
    let Ok(previous) = serde_json::from_str::<Vec<Previous>>(&text) else {
        // It is written whole, so this is damage from outside. Every project file
        // is still readable by itself; keep the record for a look and go on.
        eprintln!("[projects] {} 无法识别，已另存", record.display());
        return fs::rename(&record, root.join("formation_undo.damaged.json"))
            .map_err(|error| format!("另存{LABEL}记录失败：{error}"));
    };
    previous
        .iter()
        .try_for_each(|file| {
            let path = locate(root, &file.path);
            // Untouched files stay untouched: one that another program holds open
            // could not be replaced now either.
            if read_text(&path)? == file.contents {
                return Ok(());
            }
            match &file.contents {
                Some(contents) => write_bytes_atomic(&path, contents.as_bytes(), LABEL),
                None => remove(&path),
            }
        })
        .and_then(|()| remove(&record))
        .map_err(|error| format!("上次编队保存未完成，恢复原编队失败，稍后会再试：{error}"))
}
