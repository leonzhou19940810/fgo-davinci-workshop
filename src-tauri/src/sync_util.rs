//! Panic-safe lock recovery, global panic logging, and worker thread isolation.

use std::any::Any;
use std::fs::OpenOptions;
use std::io::Write;
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, Once};
use std::time::{SystemTime, UNIX_EPOCH};

/// Acquire a `std::sync::Mutex` without propagating poison panics across threads.
/// If a previous holder panicked, logs the recovery once to stderr and returns
/// the inner guard so unrelated workflows keep running.
#[inline]
pub(crate) fn lock_or_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| {
        eprintln!("[sync] recovered poisoned mutex guard");
        poisoned.into_inner()
    })
}

/// Extension method allowing drop-in replacement of `.lock().unwrap()` with
/// `.lock_or_recover()` on `Mutex<T>` and `Arc<Mutex<T>>`.
pub(crate) trait MutexExt<T> {
    fn lock_or_recover(&self) -> MutexGuard<'_, T>;
}

impl<T> MutexExt<T> for Mutex<T> {
    #[inline]
    fn lock_or_recover(&self) -> MutexGuard<'_, T> {
        lock_or_recover(self)
    }
}

/// Extract a human-readable message from a caught panic payload.
pub(crate) fn panic_payload_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "未知内部异常".to_string()
    }
}

/// Execute a background automation worker inside `catch_unwind` so a panic in
/// one task never terminates the whole desktop application or leaves UI state
/// permanently stuck in "running".
pub(crate) fn run_isolated_worker<F, C>(worker_name: &str, body: F, on_panic: C)
where
    F: FnOnce(),
    C: FnOnce(String),
{
    if let Err(payload) = panic::catch_unwind(AssertUnwindSafe(body)) {
        let message = panic_payload_message(payload.as_ref());
        eprintln!("[worker-panic] {worker_name}: {message}");
        let _ = panic::catch_unwind(AssertUnwindSafe(|| on_panic(message)));
    }
}

static PANIC_HOOK_ONCE: Once = Once::new();

/// Install a process-wide panic hook that writes structured diagnostics to
/// stderr and appends a best-effort record to `operation-log.jsonl` without
/// touching any mutex-guarded application state.
pub(crate) fn install_global_panic_hook(data_root: PathBuf) {
    PANIC_HOOK_ONCE.call_once(move || {
        let prev = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let location = info
                .location()
                .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
                .unwrap_or_else(|| "unknown".to_string());
            let message = panic_payload_message(info.payload());
            eprintln!("[panic] {location}: {message}");

            let timestamp_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let record = serde_json::json!({
                "timestampMs": timestamp_ms,
                "level": "error",
                "source": "panic",
                "message": format!("内部异常已拦截 ({location}): {message}"),
            });
            let log_path = data_root.join("operation-log.jsonl");
            if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_path) {
                let _ = writeln!(file, "{record}");
            }

            prev(info);
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::Arc;

    #[test]
    fn lock_or_recover_returns_inner_value_after_poisoning() {
        let shared = Arc::new(Mutex::new(41_u32));
        let poisoned = Arc::clone(&shared);
        let _ = std::thread::spawn(move || {
            let mut guard = poisoned.lock().unwrap();
            *guard = 42;
            panic!("intentional poison");
        })
        .join();

        assert!(shared.is_poisoned());
        let guard = shared.lock_or_recover();
        assert_eq!(*guard, 42);
    }

    #[test]
    fn run_isolated_worker_catches_panic_and_invokes_cleanup() {
        let mut captured = String::new();
        run_isolated_worker(
            "test-worker",
            || panic!("simulated worker crash"),
            |msg| captured = msg,
        );
        assert_eq!(captured, "simulated worker crash");
    }

    fn strip_cfg_test_items(src: &str) -> String {
        let bytes = src.as_bytes();
        let n = bytes.len();
        let mut out = String::with_capacity(n);
        let mut i = 0;
        let mut copy_from = 0;
        while let Some(rel) = src[i..].find("#[cfg(test)]") {
            let idx = i + rel;
            out.push_str(&src[copy_from..idx]);
            let mut j = idx + "#[cfg(test)]".len();
            // Skip whitespace, line comments, and sibling attributes.
            while j < n {
                if bytes[j].is_ascii_whitespace() {
                    j += 1;
                } else if bytes[j..].starts_with(b"//") {
                    j = bytes[j..]
                        .iter()
                        .position(|&c| c == b'\n')
                        .map_or(n, |k| j + k + 1);
                } else if bytes[j..].starts_with(b"#[") {
                    let mut depth = 1_usize;
                    j += 2;
                    while j < n && depth > 0 {
                        match bytes[j] {
                            b'[' => depth += 1,
                            b']' => depth -= 1,
                            _ => {}
                        }
                        j += 1;
                    }
                } else {
                    break;
                }
            }
            // Skip the annotated item (`;`, balanced `{...}`, or struct-field `,`).
            let mut brace_depth = 0_usize;
            let mut paren_depth = 0_usize;
            let mut saw_brace = false;
            let mut in_str = false;
            while j < n {
                let b = bytes[j];
                if in_str {
                    if b == b'\\' {
                        j = (j + 2).min(n);
                        continue;
                    }
                    if b == b'"' {
                        in_str = false;
                    }
                    j += 1;
                    continue;
                }
                if bytes[j..].starts_with(b"//") {
                    j = bytes[j..]
                        .iter()
                        .position(|&c| c == b'\n')
                        .map_or(n, |k| j + k + 1);
                    continue;
                }
                match b {
                    b'"' => in_str = true,
                    b'(' => paren_depth += 1,
                    b')' => paren_depth = paren_depth.saturating_sub(1),
                    b'{' => {
                        brace_depth += 1;
                        saw_brace = true;
                    }
                    b'}' => {
                        brace_depth = brace_depth.saturating_sub(1);
                        if saw_brace && brace_depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    b';' if brace_depth == 0 && paren_depth == 0 => {
                        j += 1;
                        break;
                    }
                    b',' if brace_depth == 0 && paren_depth == 0 && !saw_brace => {
                        j += 1;
                        break;
                    }
                    _ => {}
                }
                j += 1;
            }
            copy_from = j;
            i = j;
        }
        out.push_str(&src[copy_from..]);
        out
    }

    /// Hard architectural guard: production Rust code under `src-tauri/src/`
    /// must never call `.lock().unwrap()` or `.lock().expect(...)`, preventing
    /// mutex-poison cascades across background workers.
    #[test]
    fn production_rust_forbids_panicking_mutex_lock_unwrap() {
        fn is_test_source(rel: &Path) -> bool {
            let file_name = rel
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if file_name == "tests.rs"
                || file_name.ends_with("_tests.rs")
                || file_name.ends_with("_test.rs")
                || file_name == "acceptance.rs"
            {
                return true;
            }
            rel.components().any(|c| {
                c.as_os_str()
                    .to_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("tests"))
            })
        }

        fn visit(src_root: &Path, dir: &Path, scanned: &mut usize, violations: &mut Vec<String>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    visit(src_root, &path, scanned, violations);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let Ok(rel) = path.strip_prefix(src_root) else {
                    continue;
                };
                if is_test_source(rel) {
                    continue;
                }
                *scanned += 1;
                let Ok(content) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let prod = strip_cfg_test_items(&content);
                // Strip line comments so doc examples don't false-trigger, then
                // normalize whitespace to catch multiline `.lock()\n    .unwrap()`.
                let code_only: String = prod
                    .lines()
                    .map(|line| line.split("//").next().unwrap_or(""))
                    .collect();
                let compact: String = code_only.chars().filter(|c| !c.is_whitespace()).collect();
                if compact.contains(".lock().unwrap(") || compact.contains(".lock().expect(") {
                    violations.push(rel.display().to_string());
                }
            }
        }

        let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut scanned = 0_usize;
        let mut violations = Vec::new();
        visit(&src_root, &src_root, &mut scanned, &mut violations);
        assert!(
            scanned >= 100,
            "Guard test expected to scan >= 100 production Rust files, only scanned {scanned}"
        );
        violations.sort();
        assert!(
            violations.is_empty(),
            "Found forbidden production `.lock().unwrap()/expect()` in:\n{}",
            violations.join("\n")
        );
    }
}
