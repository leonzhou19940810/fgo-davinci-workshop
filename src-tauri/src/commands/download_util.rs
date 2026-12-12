//! Shared streaming archive downloader (cancel-responsive with stall timeouts)
//! and version-receipt-verified `.downloads` cleanup.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const STALL_READ_TIMEOUT: Duration = Duration::from_secs(60);
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(100);

pub(crate) struct DownloadProgressSample<'a> {
    pub phase: &'a str,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub bytes_per_second: Option<f64>,
    pub eta_seconds: Option<u64>,
}

async fn wait_for_cancel(cancel: &AtomicBool) {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        tokio::time::sleep(CANCEL_POLL_INTERVAL).await;
    }
}

async fn download_archive_async<F>(
    client: reqwest::Client,
    label: &str,
    url: &str,
    destination: &Path,
    cancel: &AtomicBool,
    on_progress: &mut F,
) -> Result<(), String>
where
    F: FnMut(DownloadProgressSample<'_>),
{
    let check_cancel = || -> Result<(), String> {
        if cancel.load(Ordering::Relaxed) {
            Err("已取消下载".to_string())
        } else {
            Ok(())
        }
    };

    check_cancel()?;
    let parent = destination
        .parent()
        .ok_or_else(|| format!("{label}下载路径缺少父目录"))?;
    fs::create_dir_all(parent).map_err(|e| format!("创建{label}下载目录失败: {e}"))?;
    let partial = destination.with_extension("zip.part");
    if partial.exists() {
        fs::remove_file(&partial).map_err(|e| format!("清理{label}下载临时文件失败: {e}"))?;
    }

    on_progress(DownloadProgressSample {
        phase: "connecting",
        downloaded_bytes: 0,
        total_bytes: None,
        bytes_per_second: None,
        eta_seconds: None,
    });

    let response = tokio::select! {
        biased;
        _ = wait_for_cancel(cancel) => {
            return Err("已取消下载".to_string());
        }
        res = client.get(url).send() => {
            res.map_err(|e| format!("下载{label}失败: {e}"))?
                .error_for_status()
                .map_err(|e| format!("下载{label}失败: {e}"))?
        }
    };

    let total = response.content_length();
    let mut file =
        fs::File::create(&partial).map_err(|e| format!("创建{label}下载文件失败: {e}"))?;
    let started = Instant::now();
    let mut downloaded = 0_u64;
    let mut last_emit = Instant::now();
    let mut response = response;

    on_progress(DownloadProgressSample {
        phase: "downloading",
        downloaded_bytes: 0,
        total_bytes: total,
        bytes_per_second: Some(0.0),
        eta_seconds: None,
    });

    loop {
        let next_chunk = tokio::select! {
            biased;
            _ = wait_for_cancel(cancel) => {
                drop(file);
                let _ = fs::remove_file(&partial);
                return Err("已取消下载".to_string());
            }
            chunk = response.chunk() => chunk,
        };
        let chunk = match next_chunk {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(&partial);
                return Err(format!("读取{label}下载流失败: {e}"));
            }
        };
        if let Err(err) = check_cancel() {
            drop(file);
            let _ = fs::remove_file(&partial);
            return Err(err);
        }
        if let Err(e) = file.write_all(&chunk) {
            drop(file);
            let _ = fs::remove_file(&partial);
            return Err(format!("写入{label}下载文件失败: {e}"));
        }
        downloaded += chunk.len() as u64;

        let now = Instant::now();
        if now.duration_since(last_emit).as_millis() >= 250 || total == Some(downloaded) {
            let elapsed = started.elapsed().as_secs_f64().max(0.001);
            let bytes_per_second = downloaded as f64 / elapsed;
            let eta_seconds = total.and_then(|value| {
                if bytes_per_second > 0.0 && value > downloaded {
                    Some(((value - downloaded) as f64 / bytes_per_second).ceil() as u64)
                } else {
                    None
                }
            });
            on_progress(DownloadProgressSample {
                phase: "downloading",
                downloaded_bytes: downloaded,
                total_bytes: total,
                bytes_per_second: Some(bytes_per_second),
                eta_seconds,
            });
            last_emit = now;
        }
    }

    if let Err(e) = file.flush() {
        drop(file);
        let _ = fs::remove_file(&partial);
        return Err(format!("写入{label}下载文件失败: {e}"));
    }
    drop(file);
    fs::rename(&partial, destination).map_err(|e| format!("保存{label}下载文件失败: {e}"))?;
    on_progress(DownloadProgressSample {
        phase: "downloaded",
        downloaded_bytes: downloaded,
        total_bytes: total,
        bytes_per_second: None,
        eta_seconds: None,
    });
    Ok(())
}

fn download_archive_streaming_with_client<F>(
    client: reqwest::Client,
    label: &str,
    url: &str,
    destination: &Path,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(DownloadProgressSample<'_>),
{
    let fut = download_archive_async(client, label, url, destination, cancel, &mut on_progress);
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.block_on(fut)
    } else {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("初始化{label}下载运行时失败: {e}"))?;
        rt.block_on(fut)
    }
}

/// Stream `url` to `destination` via an atomic `.zip.part` staging file.
/// Uses bounded connect + per-read stall timeouts and aborts within ~100ms
/// when `cancel` is signalled.
pub(crate) fn download_archive_streaming<F>(
    label: &str,
    url: &str,
    destination: &Path,
    cancel: &AtomicBool,
    on_progress: F,
) -> Result<(), String>
where
    F: FnMut(DownloadProgressSample<'_>),
{
    let client = reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(STALL_READ_TIMEOUT)
        .build()
        .map_err(|e| format!("创建{label}下载客户端失败: {e}"))?;
    download_archive_streaming_with_client(client, label, url, destination, cancel, on_progress)
}

/// Remove a downloaded archive after its contents have been verified and installed
/// (or rejected for digest mismatch), and prune `.downloads` when empty.
pub(crate) fn remove_installed_archive(zip_path: &Path) {
    let _ = fs::remove_file(zip_path);
    if let Some(parent) = zip_path.parent() {
        if parent.file_name().and_then(|n| n.to_str()) == Some(".downloads") {
            let _ = fs::remove_dir(parent);
        }
    }
}

/// Extract trailing `-v<N>.zip` integer asset version (e.g. `servant-images-v19.zip`
/// or `v23-to-v24.zip` -> `Some(19)` / `Some(24)`).
fn parse_asset_archive_version(file_name: &str) -> Option<u32> {
    let stem = file_name.strip_suffix(".zip")?;
    let (_, digits) = stem.rsplit_once("-v")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok()
}

/// Reclaim already-installed `.downloads/*-v<N>.zip` asset archives whose
/// version is `<= installed_version` AND whose mtime is `<= receipt_mtime` of
/// `assets-version.json`. Requiring `mtime <= receipt_mtime` ensures a newer
/// interrupted `ForceBase` re-download started after the last install receipt
/// is never deleted on restart.
pub(crate) fn cleanup_installed_asset_downloads(assets_root: &Path) -> u64 {
    #[derive(serde::Deserialize)]
    struct Receipt {
        version: u32,
    }
    let receipt_path = assets_root.join("assets-version.json");
    let Ok(receipt_mtime) = fs::metadata(&receipt_path).and_then(|m| m.modified()) else {
        return 0;
    };
    let Ok(raw) = fs::read_to_string(&receipt_path) else {
        return 0;
    };
    let Ok(receipt) = serde_json::from_str::<Receipt>(&raw) else {
        return 0;
    };
    let downloads_dir = assets_root.join(".downloads");
    let Ok(entries) = fs::read_dir(&downloads_dir) else {
        return 0;
    };
    let mut reclaimed = 0_u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(zip_mtime) = meta.modified() else {
            continue;
        };
        if zip_mtime <= receipt_mtime
            && parse_asset_archive_version(name).is_some_and(|v| v <= receipt.version)
            && fs::remove_file(&path).is_ok()
        {
            reclaimed = reclaimed.saturating_add(meta.len());
        }
    }
    let _ = fs::remove_dir(&downloads_dir);
    reclaimed
}

/// Reclaim already-installed `mash-cv-runtime-<platform>-v<semver>.zip` archives
/// whose semver is `<= installed_version` AND whose mtime is `<= receipt_mtime`
/// of `runtime/runtime-version.json`. Never removes `.zip.part`, newer versions,
/// or archives downloaded after the receipt was last written.
pub(crate) fn cleanup_installed_runtime_downloads(runtime_root: &Path) -> u64 {
    #[derive(serde::Deserialize)]
    struct Receipt {
        version: String,
        platform: String,
    }
    let receipt_path = runtime_root.join("runtime/runtime-version.json");
    let Ok(receipt_mtime) = fs::metadata(&receipt_path).and_then(|m| m.modified()) else {
        return 0;
    };
    let Ok(raw) = fs::read_to_string(&receipt_path) else {
        return 0;
    };
    let Ok(receipt) = serde_json::from_str::<Receipt>(&raw) else {
        return 0;
    };
    let Ok(installed_ver) = semver::Version::parse(&receipt.version) else {
        return 0;
    };
    let prefix = format!("mash-cv-runtime-{}-v", receipt.platform);
    let downloads_dir = runtime_root.join(".downloads");
    let Ok(entries) = fs::read_dir(&downloads_dir) else {
        return 0;
    };
    let mut reclaimed = 0_u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(ver_str) = name
            .strip_prefix(&prefix)
            .and_then(|rest| rest.strip_suffix(".zip"))
        else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(zip_mtime) = meta.modified() else {
            continue;
        };
        if zip_mtime <= receipt_mtime
            && semver::Version::parse(ver_str).is_ok_and(|v| v <= installed_ver)
            && fs::remove_file(&path).is_ok()
        {
            reclaimed = reclaimed.saturating_add(meta.len());
        }
    }
    let _ = fs::remove_dir(&downloads_dir);
    reclaimed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Arc;

    #[test]
    fn remove_installed_archive_deletes_zip_and_prunes_empty_downloads_dir() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join(".downloads");
        fs::create_dir_all(&downloads).unwrap();
        let zip = downloads.join("bundle.zip");
        fs::write(&zip, b"fake-zip").unwrap();

        remove_installed_archive(&zip);

        assert!(!zip.exists());
        assert!(!downloads.exists());
    }

    #[test]
    fn cleanup_installed_asset_downloads_keeps_newer_and_partial_archives() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join(".downloads");
        fs::create_dir_all(&downloads).unwrap();
        let installed_base = downloads.join("servant-images-v19.zip");
        let installed_patch = downloads.join("v23-to-v24.zip");
        let pending_upgrade = downloads.join("v24-to-v25.zip");
        let in_flight = downloads.join("v24-to-v25.zip.part");
        fs::write(&installed_base, vec![0_u8; 1024]).unwrap();
        fs::write(&installed_patch, vec![0_u8; 512]).unwrap();
        fs::write(&pending_upgrade, vec![0_u8; 256]).unwrap();
        fs::write(&in_flight, vec![0_u8; 128]).unwrap();

        // Without version receipt, nothing is removed.
        assert_eq!(cleanup_installed_asset_downloads(dir.path()), 0);
        assert!(installed_base.exists());

        // With version 24 receipt written after the earlier zips, only <= v24 zips
        // downloaded on/before the receipt are reclaimed.
        fs::write(dir.path().join("assets-version.json"), r#"{"version":24}"#).unwrap();
        // Simulate an interrupted ForceBase re-download written AFTER the receipt.
        std::thread::sleep(Duration::from_millis(20));
        let force_redownload = downloads.join("ce-images-v19.zip");
        fs::write(&force_redownload, vec![0_u8; 333]).unwrap();

        assert_eq!(cleanup_installed_asset_downloads(dir.path()), 1536);
        assert!(!installed_base.exists());
        assert!(!installed_patch.exists());
        assert!(pending_upgrade.exists());
        assert!(in_flight.exists());
        assert!(force_redownload.exists());
    }

    #[test]
    fn cleanup_installed_runtime_downloads_keeps_newer_semver_and_other_platforms() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join(".downloads");
        fs::create_dir_all(&downloads).unwrap();
        fs::create_dir_all(dir.path().join("runtime")).unwrap();
        let installed = downloads.join("mash-cv-runtime-darwin-aarch64-v0.2.0.zip");
        let older = downloads.join("mash-cv-runtime-darwin-aarch64-v0.1.9.zip");
        let newer = downloads.join("mash-cv-runtime-darwin-aarch64-v0.3.0.zip");
        let partial = downloads.join("mash-cv-runtime-darwin-aarch64-v0.3.0.zip.part");
        fs::write(&installed, vec![0_u8; 1000]).unwrap();
        fs::write(&older, vec![0_u8; 400]).unwrap();
        fs::write(&newer, vec![0_u8; 300]).unwrap();
        fs::write(&partial, vec![0_u8; 100]).unwrap();
        fs::write(
            dir.path().join("runtime/runtime-version.json"),
            r#"{"version":"0.2.0","platform":"darwin-aarch64"}"#,
        )
        .unwrap();

        assert_eq!(cleanup_installed_runtime_downloads(dir.path()), 1400);
        assert!(!installed.exists());
        assert!(!older.exists());
        assert!(newer.exists());
        assert!(partial.exists());
    }

    #[test]
    fn download_archive_streaming_cancels_promptly_when_server_stalls() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop_server = Arc::new(AtomicBool::new(false));
        let accepted = Arc::new(AtomicBool::new(false));
        let server_stop = Arc::clone(&stop_server);
        let server_accepted = Arc::clone(&accepted);
        let server = std::thread::spawn(move || {
            let mut held_conn = None;
            while !server_stop.load(Ordering::Relaxed) {
                if held_conn.is_none() {
                    if let Ok((conn, _)) = listener.accept() {
                        server_accepted.store(true, Ordering::Release);
                        held_conn = Some(conn);
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            drop(held_conn);
        });

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join(".downloads/stalled.zip");
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_trigger = Arc::clone(&cancel);
        let wait_accepted = Arc::clone(&accepted);
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(1);
            while !wait_accepted.load(Ordering::Acquire) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            std::thread::sleep(Duration::from_millis(50));
            cancel_trigger.store(true, Ordering::Relaxed);
        });

        // Bypass host HTTP proxy so the request hits our local stalled loopback server directly.
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(STALL_READ_TIMEOUT)
            .build()
            .unwrap();

        let started = Instant::now();
        let err = download_archive_streaming_with_client(
            client,
            "测试包",
            &format!("http://{addr}/stalled.zip"),
            &dest,
            &cancel,
            |_| {},
        )
        .unwrap_err();
        let elapsed = started.elapsed();
        stop_server.store(true, Ordering::Relaxed);
        let _ = server.join();

        assert!(accepted.load(Ordering::Acquire), "client must reach local stalled server");
        assert_eq!(err, "已取消下载");
        assert!(
            elapsed < Duration::from_secs(2),
            "cancellation should abort promptly instead of blocking until read timeout (took {elapsed:?})"
        );
        assert!(!dest.exists());
        assert!(!dest.with_extension("zip.part").exists());
    }

    #[test]
    fn download_archive_streaming_removes_partial_file_when_cancelled_mid_body() {
        use std::io::Read as _;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop_server = Arc::new(AtomicBool::new(false));
        let server_stop = Arc::clone(&stop_server);
        let server = std::thread::spawn(move || {
            let mut held_conn = None;
            while !server_stop.load(Ordering::Relaxed) {
                if held_conn.is_none() {
                    if let Ok((mut conn, _)) = listener.accept() {
                        let _ = conn.set_read_timeout(Some(Duration::from_millis(200)));
                        let mut req = [0_u8; 512];
                        let _ = conn.read(&mut req);
                        // Send headers + partial body, then stall mid-stream.
                        let _ = conn.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 100000\r\nConnection: close\r\n\r\npartial-bytes",
                        );
                        let _ = conn.flush();
                        held_conn = Some(conn);
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            drop(held_conn);
        });

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join(".downloads/midbody.zip");
        let part = dest.with_extension("zip.part");
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_trigger = Arc::clone(&cancel);
        let part_for_watcher = part.clone();
        let saw_part = Arc::new(AtomicBool::new(false));
        let saw_part_flag = Arc::clone(&saw_part);
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                if fs::metadata(&part_for_watcher).is_ok_and(|m| m.len() > 0) {
                    saw_part_flag.store(true, Ordering::Release);
                    cancel_trigger.store(true, Ordering::Relaxed);
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            cancel_trigger.store(true, Ordering::Relaxed);
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(STALL_READ_TIMEOUT)
            .build()
            .unwrap();

        let err = download_archive_streaming_with_client(
            client,
            "测试包",
            &format!("http://{addr}/midbody.zip"),
            &dest,
            &cancel,
            |_| {},
        )
        .unwrap_err();
        stop_server.store(true, Ordering::Relaxed);
        let _ = server.join();

        assert!(saw_part.load(Ordering::Acquire), "expected .zip.part to exist mid-body");
        assert_eq!(err, "已取消下载");
        assert!(!dest.exists());
        assert!(!part.exists(), ".zip.part must be removed on mid-body cancellation");
    }
}
