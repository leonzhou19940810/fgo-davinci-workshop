use super::*;
use crate::sync_util::MutexExt;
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
fn partial_download_never_writes_through_an_existing_hard_link() {
    for (resume, size) in [
        (true, None),
        (false, None),
        (true, Some(16)),
        (false, Some(16)),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let user = temp.path().join("user");
        let part = temp.path().join("runtime.zip.part");
        fs::write(&user, b"keep").unwrap();
        fs::hard_link(&user, &part).unwrap();
        let mut file = fresh_partial(&part, resume, size).unwrap();
        file.write_all(b"new").unwrap();
        drop(file);
        assert_eq!(fs::read(&user).unwrap(), b"keep");
        let bytes = fs::read(&part).unwrap();
        assert!(if resume {
            bytes.starts_with(b"keepnew")
        } else {
            bytes.starts_with(b"new")
        });
    }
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

fn spawn_range_test_server(
    payload: Arc<Mutex<Vec<u8>>>,
    etag: Arc<Mutex<String>>,
    fail_range_start: Arc<Mutex<Option<u64>>>,
    requested_ranges: Arc<Mutex<Vec<Option<String>>>>,
) -> (std::net::SocketAddr, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    use std::io::Read as _;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    let handle = std::thread::spawn(move || {
        let mut workers = Vec::new();
        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut conn, _)) => {
                    let _ = conn.set_nonblocking(false);
                    let payload = Arc::clone(&payload);
                    let etag = Arc::clone(&etag);
                    let fail_range_start = Arc::clone(&fail_range_start);
                    let requested_ranges = Arc::clone(&requested_ranges);
                    workers.push(std::thread::spawn(move || {
                        let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut buf = Vec::new();
                        let mut tmp = [0_u8; 1024];
                        while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            match conn.read(&mut tmp) {
                                Ok(0) | Err(_) => return,
                                Ok(n) => buf.extend_from_slice(&tmp[..n]),
                            }
                        }
                        let req_str = String::from_utf8_lossy(&buf);
                        let mut range_hdr = None;
                        let mut if_range_hdr = None;
                        for line in req_str.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.eq_ignore_ascii_case("range") {
                                    range_hdr = Some(v.trim().to_string());
                                } else if k.eq_ignore_ascii_case("if-range") {
                                    if_range_hdr = Some(v.trim().to_string());
                                }
                            }
                        }
                        requested_ranges.lock_or_recover().push(range_hdr.clone());
                        let data = payload.lock_or_recover().clone();
                        let cur_etag = etag.lock_or_recover().clone();
                        let total = data.len() as u64;

                        let if_range_matches = if_range_hdr
                            .as_deref()
                            .is_none_or(|v| v == cur_etag.as_str());

                        if let (Some(rh), true) = (range_hdr.as_deref(), if_range_matches) {
                            if let Some(spec) = rh.strip_prefix("bytes=") {
                                if let Some((s, e)) = spec.split_once('-') {
                                    let start: u64 = s.parse().unwrap_or(0);
                                    let end: u64 = if e.is_empty() {
                                        total.saturating_sub(1)
                                    } else {
                                        e.parse().unwrap_or(total.saturating_sub(1))
                                    };
                                    if fail_range_start
                                        .lock_or_recover()
                                        .is_some_and(|fs| fs == start)
                                    {
                                        let _ = conn.write_all(
                                            b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                        );
                                        let _ = conn.flush();
                                        return;
                                    }
                                    let slice = &data[start as usize..=end as usize];
                                    let header = format!(
                                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{total}\r\nAccept-Ranges: bytes\r\nETag: {cur_etag}\r\nConnection: close\r\n\r\n",
                                        slice.len()
                                    );
                                    let _ = conn.write_all(header.as_bytes());
                                    let _ = conn.write_all(slice);
                                    let _ = conn.flush();
                                    return;
                                }
                            }
                        }

                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nAccept-Ranges: bytes\r\nETag: {cur_etag}\r\nConnection: close\r\n\r\n"
                        );
                        let _ = conn.write_all(header.as_bytes());
                        let _ = conn.write_all(&data);
                        let _ = conn.flush();
                    }));
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
        for w in workers {
            let _ = w.join();
        }
    });
    (addr, stop, handle)
}

#[test]
fn parallel_ranged_download_resumes_after_chunk_error_and_invalidates_on_etag_change() {
    let payload_v1: Vec<u8> = (0..(128 * 1024)).map(|i| ((i * 31 + 7) % 251) as u8).collect();
    let payload_v2: Vec<u8> = (0..(128 * 1024)).map(|i| ((i * 17 + 3) % 251) as u8).collect();
    let payload = Arc::new(Mutex::new(payload_v1.clone()));
    let etag = Arc::new(Mutex::new("\"etag-v1\"".to_string()));
    let fail_start = Arc::new(Mutex::new(Some(64 * 1024_u64))); // Fail chunk 2 on first attempt
    let ranges = Arc::new(Mutex::new(Vec::new()));

    let (addr, stop, server) = spawn_range_test_server(
        Arc::clone(&payload),
        Arc::clone(&etag),
        Arc::clone(&fail_start),
        Arc::clone(&ranges),
    );
    let url = format!("http://{addr}/servant-images.zip");
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join(".downloads/servant-images.zip");
    let cancel = AtomicBool::new(false);
    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(STALL_READ_TIMEOUT)
        .build()
        .unwrap();
    let cfg = DownloadConfig {
        parallel_min_bytes: 64 * 1024,
        chunk_size_bytes: 32 * 1024,
        max_concurrency: 4,
        max_chunk_retries: 0,
    };

    // Attempt 1: chunk 2 (offset 64 KiB) returns 503 -> fails cleanly and keeps
    // validated .zip.part + .zip.part.meta with completed chunks persisted.
    let err = download_archive_streaming_with_config(
        client.clone(),
        "素材包",
        &url,
        &dest,
        cfg,
        &cancel,
        |_| {},
    )
    .unwrap_err();
    assert!(err.contains("503"), "unexpected err: {err}");
    assert!(!dest.exists());
    assert!(partial_file_path(&dest).is_file());
    let saved_meta = load_partial_meta(&partial_meta_path(&dest)).expect("meta preserved");
    assert!(saved_meta
        .completed_chunks
        .as_ref()
        .unwrap()
        .iter()
        .any(|&b| b));

    // Attempt 2: server recovers -> resumes ONLY incomplete chunks without re-fetching
    // already-completed chunks, assembling byte-for-byte exact payload_v1.
    *fail_start.lock_or_recover() = None;
    ranges.lock_or_recover().clear();
    download_archive_streaming_with_config(
        client.clone(),
        "素材包",
        &url,
        &dest,
        cfg,
        &cancel,
        |_| {},
    )
    .unwrap();
    let resume_reqs = ranges.lock_or_recover().clone();
    assert!(
        resume_reqs.iter().all(|r| r.is_some()),
        "resume should only issue ranged requests: {resume_reqs:?}"
    );
    assert!(
        resume_reqs.len() < 4,
        "completed chunks must not be re-downloaded on resume: {resume_reqs:?}"
    );
    assert_eq!(fs::read(&dest).unwrap(), payload_v1);
    assert!(!partial_meta_path(&dest).exists());

    // Attempt 3: seed a stale partial file for etag-v1, flip server to etag-v2/payload_v2 ->
    // If-Range mismatch triggers 200 OK, invalidates stale partial, and writes clean payload_v2!
    fs::remove_file(&dest).unwrap();
    fs::write(partial_file_path(&dest), vec![0_u8; payload_v1.len()]).unwrap();
    save_partial_meta(
        &partial_meta_path(&dest),
        &PartialDownloadMeta {
            source_url: url.clone(),
            total_bytes: payload_v1.len() as u64,
            validator: Some("\"etag-v1\"".to_string()),
            chunk_size: 32 * 1024,
            completed_chunks: Some(vec![true, false, false, false]),
        },
    );
    *payload.lock_or_recover() = payload_v2.clone();
    *etag.lock_or_recover() = "\"etag-v2\"".to_string();
    download_archive_streaming_with_config(
        client,
        "素材包",
        &url,
        &dest,
        cfg,
        &cancel,
        |_| {},
    )
    .unwrap();
    assert_eq!(fs::read(&dest).unwrap(), payload_v2);

    stop.store(true, Ordering::Relaxed);
    let _ = server.join();
}

#[test]
fn candidate_urls_prefer_mirrors_and_fall_back_to_upstream() {
    let manifest = crate::commands::assets::parse_assets_app_manifest(
        r#"{
            "assetsVersion": 24,
            "latestUrl": "https://mash.xiaotongx.com/mash/assets/latest.json",
            "mirrorLatestUrls": [
                "https://mirror-cn.example.com/mash/assets/latest.json",
                "  "
            ]
        }"#,
    )
    .unwrap();
    assert_eq!(
        manifest.candidate_latest_urls(),
        vec![
            "https://mirror-cn.example.com/mash/assets/latest.json".to_string(),
            "https://mash.xiaotongx.com/mash/assets/latest.json".to_string(),
        ]
    );

    let rt = crate::commands::runtime::parse_runtime_manifest(
        r#"{
            "platforms": {
                "darwin-aarch64": {
                    "runtimeVersion": "0.2.0",
                    "runtimeUrl": "https://mash.xiaotongx.com/runtime.zip",
                    "mirrorUrls": ["https://mirror-cn.example.com/runtime.zip"],
                    "runtimeSha256": "abc"
                }
            }
        }"#,
    )
    .unwrap();
    assert_eq!(
        rt.platforms["darwin-aarch64"].candidate_urls(),
        vec![
            "https://mirror-cn.example.com/runtime.zip".to_string(),
            "https://mash.xiaotongx.com/runtime.zip".to_string(),
        ]
    );
}

#[test]
fn multi_source_candidates_fall_back_on_mirror_failure() {
    use std::io::Read as _;

    // Bad mirror always replies 503; healthy upstream serves valid bytes.
    let bad_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let bad_addr = bad_listener.local_addr().unwrap();
    let bad_server = std::thread::spawn(move || {
        if let Ok((mut conn, _)) = bad_listener.accept() {
            let mut req = [0_u8; 512];
            let _ = conn.read(&mut req);
            let _ = conn.write_all(
                b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            let _ = conn.flush();
        }
    });

    let payload = b"upstream-mirror-fallback-ok".to_vec();
    let (good_addr, stop_good, good_server) = spawn_range_test_server(
        Arc::new(Mutex::new(payload.clone())),
        Arc::new(Mutex::new("\"etag-good\"".to_string())),
        Arc::new(Mutex::new(None)),
        Arc::new(Mutex::new(Vec::new())),
    );

    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join(".downloads/fallback.zip");
    let cancel = AtomicBool::new(false);
    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(STALL_READ_TIMEOUT)
        .build()
        .unwrap();

    download_archive_from_candidates_with_client(
        client,
        "素材包",
        &[
            format!("http://{bad_addr}/fallback.zip"),
            format!("http://{good_addr}/fallback.zip"),
        ],
        &dest,
        &cancel,
        |_| {},
    )
    .unwrap();

    stop_good.store(true, Ordering::Relaxed);
    let _ = bad_server.join();
    let _ = good_server.join();

    assert_eq!(fs::read(&dest).unwrap(), payload);
}

#[test]
fn cancel_during_first_mirror_aborts_without_touching_second_mirror_and_manifest_fetch_cancels() {
    let stalled_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    stalled_listener.set_nonblocking(true).unwrap();
    let stalled_addr = stalled_listener.local_addr().unwrap();
    let stop_stalled = Arc::new(AtomicBool::new(false));
    let accepted = Arc::new(AtomicBool::new(false));
    let stop_s = Arc::clone(&stop_stalled);
    let acc_s = Arc::clone(&accepted);
    let stalled_server = std::thread::spawn(move || {
        let mut held = Vec::new();
        while !stop_s.load(Ordering::Relaxed) {
            if let Ok((conn, _)) = stalled_listener.accept() {
                acc_s.store(true, Ordering::Release);
                held.push(conn);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(held);
    });

    let second_hit = Arc::new(AtomicBool::new(false));
    let second_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    second_listener.set_nonblocking(true).unwrap();
    let second_addr = second_listener.local_addr().unwrap();
    let stop_second = Arc::new(AtomicBool::new(false));
    let stop_2 = Arc::clone(&stop_second);
    let hit_2 = Arc::clone(&second_hit);
    let second_server = std::thread::spawn(move || {
        while !stop_2.load(Ordering::Relaxed) {
            if let Ok((_conn, _)) = second_listener.accept() {
                hit_2.store(true, Ordering::Release);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });

    // 1. Candidate download cancelled on mirror #1 must NEVER contact mirror #2.
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join(".downloads/cancelled.zip");
    let cancel = Arc::new(AtomicBool::new(false));
    let c1 = Arc::clone(&cancel);
    let a1 = Arc::clone(&accepted);
    std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(1);
        while !a1.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(40));
        c1.store(true, Ordering::Relaxed);
    });

    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(STALL_READ_TIMEOUT)
        .build()
        .unwrap();
    let started = Instant::now();
    let err = download_archive_from_candidates_with_client(
        client.clone(),
        "素材包",
        &[
            format!("http://{stalled_addr}/a.zip"),
            format!("http://{second_addr}/a.zip"),
        ],
        &dest,
        &cancel,
        |_| {},
    )
    .unwrap_err();
    assert_eq!(err, "已取消下载");
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(
        !second_hit.load(Ordering::Acquire),
        "second mirror must not be contacted after user cancellation"
    );

    // 2. fetch_text_cancelable aborts a stalled manifest endpoint promptly.
    accepted.store(false, Ordering::Release);
    let cancel2 = Arc::new(AtomicBool::new(false));
    let c2 = Arc::clone(&cancel2);
    let a2 = Arc::clone(&accepted);
    std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(1);
        while !a2.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(40));
        c2.store(true, Ordering::Relaxed);
    });
    let t0 = Instant::now();
    let err2 = fetch_text_cancelable_with_client(
        client,
        "远端素材包配置",
        &format!("http://{stalled_addr}/latest.json"),
        &cancel2,
    )
    .unwrap_err();
    assert_eq!(err2, "已取消下载");
    assert!(t0.elapsed() < Duration::from_secs(2));

    stop_stalled.store(true, Ordering::Relaxed);
    stop_second.store(true, Ordering::Relaxed);
    let _ = stalled_server.join();
    let _ = second_server.join();
}

#[test]
fn concurrent_chunk0_and_worker_mid_stream_drop_retries_without_progress_underflow() {
    use std::io::Read as _;

    let payload: Vec<u8> = (0..(128 * 1024)).map(|i| ((i * 29 + 11) % 251) as u8).collect();
    let payload_arc = Arc::new(payload.clone());
    let drop_chunk0_once = Arc::new(AtomicBool::new(true));
    let drop_chunk2_once = Arc::new(AtomicBool::new(true));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    let server = std::thread::spawn(move || {
        let mut workers = Vec::new();
        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut conn, _)) => {
                    let _ = conn.set_nonblocking(false);
                    let data = Arc::clone(&payload_arc);
                    let d0 = Arc::clone(&drop_chunk0_once);
                    let d2 = Arc::clone(&drop_chunk2_once);
                    workers.push(std::thread::spawn(move || {
                        let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut buf = Vec::new();
                        let mut tmp = [0_u8; 1024];
                        while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            match conn.read(&mut tmp) {
                                Ok(0) | Err(_) => return,
                                Ok(n) => buf.extend_from_slice(&tmp[..n]),
                            }
                        }
                        let req_str = String::from_utf8_lossy(&buf);
                        let mut range_hdr = None;
                        for line in req_str.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.eq_ignore_ascii_case("range") {
                                    range_hdr = Some(v.trim().to_string());
                                }
                            }
                        }
                        let total = data.len() as u64;
                        if let Some(rh) = range_hdr {
                            if let Some((s, e)) = rh
                                .strip_prefix("bytes=")
                                .and_then(|v| v.split_once('-'))
                            {
                                let start: u64 = s.parse().unwrap();
                                let end: u64 = e.parse().unwrap();
                                let slice = &data[start as usize..=end as usize];
                                let hdr = format!(
                                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{total}\r\nAccept-Ranges: bytes\r\nETag: \"etag-cc\"\r\nConnection: close\r\n\r\n",
                                    slice.len()
                                );
                                let _ = conn.write_all(hdr.as_bytes());
                                // Drop chunk 2 mid-body on first try after writing 8 KiB.
                                if start == 64 * 1024 && d2.swap(false, Ordering::AcqRel) {
                                    let _ = conn.write_all(&slice[..8 * 1024]);
                                    let _ = conn.flush();
                                    return;
                                }
                                let _ = conn.write_all(slice);
                                let _ = conn.flush();
                                return;
                            }
                        }
                        // Initial GET: write only 8 KiB then drop so chunk 0 must roll back
                        // ONLY its own 8 KiB while concurrent workers write other chunks.
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nAccept-Ranges: bytes\r\nETag: \"etag-cc\"\r\nConnection: close\r\n\r\n"
                        );
                        let _ = conn.write_all(hdr.as_bytes());
                        if d0.swap(false, Ordering::AcqRel) {
                            let _ = conn.write_all(&data[..8 * 1024]);
                        } else {
                            let _ = conn.write_all(&data);
                        }
                        let _ = conn.flush();
                    }));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
        for w in workers {
            let _ = w.join();
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join(".downloads/concurrent.zip");
    let cancel = AtomicBool::new(false);
    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(STALL_READ_TIMEOUT)
        .build()
        .unwrap();
    let cfg = DownloadConfig {
        parallel_min_bytes: 64 * 1024,
        chunk_size_bytes: 32 * 1024,
        max_concurrency: 4,
        max_chunk_retries: 2,
    };
    let max_seen = Arc::new(AtomicU64::new(0));
    let max_seen_cb = Arc::clone(&max_seen);
    let total_expected = payload.len() as u64;
    download_archive_streaming_with_config(
        client,
        "素材包",
        &format!("http://{addr}/concurrent.zip"),
        &dest,
        cfg,
        &cancel,
        |sample| {
            assert!(
                sample.downloaded_bytes <= total_expected,
                "progress counter underflowed or exceeded total: {} > {}",
                sample.downloaded_bytes,
                total_expected
            );
            max_seen_cb.fetch_max(sample.downloaded_bytes, Ordering::Relaxed);
        },
    )
    .unwrap();

    stop.store(true, Ordering::Relaxed);
    let _ = server.join();

    assert_eq!(fs::read(&dest).unwrap(), payload);
    assert_eq!(max_seen.load(Ordering::Relaxed), total_expected);
}

#[test]
fn sequential_resume_preserves_checkpoint_on_503_and_invalidates_on_206_validator_conflict() {
    let payload_v1 = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ".to_vec();
    let payload_v2 = b"ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ".to_vec();
    let payload = Arc::new(Mutex::new(payload_v1.clone()));
    let etag = Arc::new(Mutex::new("\"seq-v1\"".to_string()));
    let fail_start = Arc::new(Mutex::new(Some(20_u64)));
    let ranges = Arc::new(Mutex::new(Vec::new()));

    let (addr, stop, server) = spawn_range_test_server(
        Arc::clone(&payload),
        Arc::clone(&etag),
        Arc::clone(&fail_start),
        Arc::clone(&ranges),
    );
    let url = format!("http://{addr}/patch.zip");
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join(".downloads/patch.zip");
    let cancel = AtomicBool::new(false);
    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(STALL_READ_TIMEOUT)
        .build()
        .unwrap();

    // Seed sequential partial checkpoint (first 20 bytes already on disk).
    fs::create_dir_all(dest.parent().unwrap()).unwrap();
    fs::write(partial_file_path(&dest), &payload_v1[..20]).unwrap();
    save_partial_meta(
        &partial_meta_path(&dest),
        &PartialDownloadMeta {
            source_url: url.clone(),
            total_bytes: payload_v1.len() as u64,
            validator: Some("\"seq-v1\"".to_string()),
            chunk_size: 0,
            completed_chunks: None,
        },
    );

    // 1. Transient 503 during sequential resume must preserve the checkpoint on disk.
    let err = download_archive_streaming_with_client(
        client.clone(),
        "素材包",
        &url,
        &dest,
        &cancel,
        |_| {},
    )
    .unwrap_err();
    assert!(err.contains("503"), "unexpected err: {err}");
    assert!(partial_file_path(&dest).is_file());
    assert!(partial_meta_path(&dest).is_file());

    // 2. Server recovers -> resumes from byte 20 via `Range: bytes=20-` and completes payload_v1.
    *fail_start.lock_or_recover() = None;
    ranges.lock_or_recover().clear();
    download_archive_streaming_with_client(
        client.clone(),
        "素材包",
        &url,
        &dest,
        &cancel,
        |_| {},
    )
    .unwrap();
    assert_eq!(
        ranges.lock_or_recover().as_slice(),
        &[Some("bytes=20-".to_string())]
    );
    assert_eq!(fs::read(&dest).unwrap(), payload_v1);

    // 3. Validator conflict helper strictly flags differing validators of the same type.
    assert!(validators_conflict(Some("\"a\""), Some("\"b\"")));
    assert!(!validators_conflict(Some("\"a\""), Some("\"a\"")));
    assert!(!validators_conflict(Some("\"a\""), None));

    // 4. Stale sequential partial with old ETag receives 200 OK for v2 -> discards old bytes.
    fs::remove_file(&dest).unwrap();
    fs::write(partial_file_path(&dest), &payload_v1[..20]).unwrap();
    save_partial_meta(
        &partial_meta_path(&dest),
        &PartialDownloadMeta {
            source_url: url.clone(),
            total_bytes: payload_v1.len() as u64,
            validator: Some("\"seq-v1\"".to_string()),
            chunk_size: 0,
            completed_chunks: None,
        },
    );
    *payload.lock_or_recover() = payload_v2.clone();
    *etag.lock_or_recover() = "\"seq-v2\"".to_string();
    download_archive_streaming_with_client(client, "素材包", &url, &dest, &cancel, |_| {})
        .unwrap();
    assert_eq!(fs::read(&dest).unwrap(), payload_v2);

    stop.store(true, Ordering::Relaxed);
    let _ = server.join();
}
