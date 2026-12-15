//! Shared streaming archive downloader (HTTP Range resume, bounded multi-chunk
//! concurrent download for large archives, multi-source mirror fallback, and
//! cancel-responsive stall timeouts) plus version-receipt-verified `.downloads` cleanup.

use std::collections::VecDeque;
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const STALL_READ_TIMEOUT: Duration = Duration::from_secs(60);
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(100);
const PARALLEL_MIN_BYTES: u64 = 8 * 1024 * 1024;
const DEFAULT_CHUNK_SIZE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_CONCURRENT_CHUNKS: usize = 4;
const MAX_CHUNK_RETRIES: usize = 3;

#[derive(Clone, Copy, Debug)]
struct DownloadConfig {
    parallel_min_bytes: u64,
    chunk_size_bytes: u64,
    max_concurrency: usize,
    max_chunk_retries: usize,
}

impl Default for DownloadConfig {
    fn default() -> Self {
        Self {
            parallel_min_bytes: PARALLEL_MIN_BYTES,
            chunk_size_bytes: DEFAULT_CHUNK_SIZE_BYTES,
            max_concurrency: MAX_CONCURRENT_CHUNKS,
            max_chunk_retries: MAX_CHUNK_RETRIES,
        }
    }
}

pub(crate) struct DownloadProgressSample<'a> {
    pub phase: &'a str,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub bytes_per_second: Option<f64>,
    pub eta_seconds: Option<u64>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct PartialDownloadMeta {
    source_url: String,
    total_bytes: u64,
    validator: Option<String>,
    chunk_size: u64,
    /// `None` => sequential byte-offset resume (`0..file.len()`).
    /// `Some(bits)` => fixed-size ranged chunks pre-allocated to `total_bytes`.
    completed_chunks: Option<Vec<bool>>,
}

fn partial_file_path(destination: &Path) -> PathBuf {
    destination.with_extension("zip.part")
}

fn partial_meta_path(destination: &Path) -> PathBuf {
    destination.with_extension("zip.part.meta")
}

fn remove_partial_files(destination: &Path) {
    let _ = fs::remove_file(partial_file_path(destination));
    let _ = fs::remove_file(partial_meta_path(destination));
}

fn save_partial_meta(path: &Path, meta: &PartialDownloadMeta) {
    let _ = crate::storage::write_json_atomic(path, meta, "断点记录");
}

// Never obtain a writable handle by opening a pre-existing .part. Resume
// from a read-only snapshot and keep the new handle for all later writes.
fn fresh_partial(path: &Path, resume: bool, length: Option<u64>) -> std::io::Result<fs::File> {
    let mut staged = crate::storage::staged_output(path)?;
    if resume {
        std::io::copy(&mut fs::File::open(path)?, &mut staged)?;
    }
    if let Some(size) = length {
        staged.as_file().set_len(size)?;
    }
    staged.persist(path).map_err(|e| e.error)
}

fn load_partial_meta(path: &Path) -> Option<PartialDownloadMeta> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn extract_validator(headers: &reqwest::header::HeaderMap) -> Option<String> {
    if let Some(etag) = headers
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty() && !v.starts_with("W/") && !v.starts_with("w/"))
    {
        return Some(etag.to_string());
    }
    headers
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string)
}

fn validators_conflict(expected: Option<&str>, actual: Option<&str>) -> bool {
    match (expected, actual) {
        (Some(exp), Some(act)) => {
            let exp_is_etag = exp.starts_with('"');
            let act_is_etag = act.starts_with('"');
            exp_is_etag == act_is_etag && exp != act
        }
        _ => false,
    }
}

fn accepts_byte_ranges(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get(reqwest::header::ACCEPT_RANGES)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|token| token.trim().eq_ignore_ascii_case("bytes")))
}

fn parse_content_range(headers: &reqwest::header::HeaderMap) -> Option<(u64, u64, u64)> {
    let raw = headers
        .get(reqwest::header::CONTENT_RANGE)?
        .to_str()
        .ok()?
        .trim();
    let rest = raw
        .strip_prefix("bytes ")
        .or_else(|| raw.strip_prefix("BYTES "))?;
    let (span, total_str) = rest.split_once('/')?;
    let (start_str, end_str) = span.split_once('-')?;
    let start: u64 = start_str.trim().parse().ok()?;
    let end: u64 = end_str.trim().parse().ok()?;
    let total: u64 = total_str.trim().parse().ok()?;
    if start > end || end >= total {
        return None;
    }
    Some((start, end, total))
}

fn chunk_bounds(chunk_index: usize, chunk_size: u64, total_bytes: u64) -> (u64, u64) {
    let start = (chunk_index as u64) * chunk_size;
    let end = (start + chunk_size).min(total_bytes) - 1;
    (start, end)
}

async fn wait_for_cancel(cancel: &AtomicBool) {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        tokio::time::sleep(CANCEL_POLL_INTERVAL).await;
    }
}

async fn sleep_cancelable(duration: Duration, cancel: &AtomicBool) -> Result<(), String> {
    tokio::select! {
        biased;
        _ = wait_for_cancel(cancel) => Err("已取消下载".to_string()),
        _ = tokio::time::sleep(duration) => Ok(()),
    }
}

struct ProgressTracker<'a, F> {
    started: Instant,
    last_emit: Instant,
    session_bytes: u64,
    total_bytes: Option<u64>,
    on_progress: &'a mut F,
}

impl<'a, F: FnMut(DownloadProgressSample<'_>)> ProgressTracker<'a, F> {
    fn new(total_bytes: Option<u64>, on_progress: &'a mut F) -> Self {
        let now = Instant::now();
        Self {
            started: now,
            last_emit: now,
            session_bytes: 0,
            total_bytes,
            on_progress,
        }
    }

    fn emit_progress(&mut self, downloaded_total: u64, added_session_bytes: u64, force: bool) {
        self.session_bytes = self.session_bytes.saturating_add(added_session_bytes);
        let now = Instant::now();
        if !force
            && now.duration_since(self.last_emit).as_millis() < 250
            && self.total_bytes != Some(downloaded_total)
        {
            return;
        }
        let elapsed = self.started.elapsed().as_secs_f64().max(0.001);
        let bytes_per_second = self.session_bytes as f64 / elapsed;
        let eta_seconds = self.total_bytes.and_then(|value| {
            if bytes_per_second > 0.0 && value > downloaded_total {
                Some(((value - downloaded_total) as f64 / bytes_per_second).ceil() as u64)
            } else {
                None
            }
        });
        (self.on_progress)(DownloadProgressSample {
            phase: "downloading",
            downloaded_bytes: downloaded_total,
            total_bytes: self.total_bytes,
            bytes_per_second: Some(bytes_per_second),
            eta_seconds,
        });
        self.last_emit = now;
    }
}

#[derive(Debug)]
enum ChunkRunError {
    Cancelled,
    ResumeInvalidated,
    Aborted,
    Failed(String),
}

fn write_at_offset(file: &Mutex<fs::File>, offset: u64, bytes: &[u8]) -> Result<(), String> {
    let mut guard = file
        .lock()
        .map_err(|_| "下载文件写入锁异常".to_string())?;
    guard
        .seek(SeekFrom::Start(offset))
        .map_err(|e| format!("定位下载文件偏移失败: {e}"))?;
    guard
        .write_all(bytes)
        .map_err(|e| format!("写入下载文件失败: {e}"))?;
    Ok(())
}

async fn stream_chunk_0_from_response<F: FnMut(DownloadProgressSample<'_>)>(
    mut response: reqwest::Response,
    chunk0_len: u64,
    file: &Mutex<fs::File>,
    downloaded_total: &AtomicU64,
    progress: &Mutex<ProgressTracker<'_, F>>,
    abort: &AtomicBool,
    cancel: &AtomicBool,
    label: &str,
) -> Result<(), (ChunkRunError, u64)> {
    let mut written = 0_u64;
    while written < chunk0_len {
        if cancel.load(Ordering::Relaxed) {
            return Err((ChunkRunError::Cancelled, written));
        }
        if abort.load(Ordering::Relaxed) {
            return Err((ChunkRunError::Aborted, written));
        }
        let next_chunk = tokio::select! {
            biased;
            _ = wait_for_cancel(cancel) => return Err((ChunkRunError::Cancelled, written)),
            chunk = response.chunk() => chunk,
        };
        let bytes = match next_chunk {
            Ok(Some(b)) => b,
            Ok(None) => {
                return Err((
                    ChunkRunError::Failed(format!(
                        "读取{label}首分片提前结束（{written}/{chunk0_len} bytes）"
                    )),
                    written,
                ));
            }
            Err(e) => {
                return Err((
                    ChunkRunError::Failed(format!("读取{label}下载流失败: {e}")),
                    written,
                ));
            }
        };
        if cancel.load(Ordering::Relaxed) {
            return Err((ChunkRunError::Cancelled, written));
        }
        let take = (chunk0_len - written).min(bytes.len() as u64) as usize;
        if take > 0 {
            if let Err(e) = write_at_offset(file, written, &bytes[..take]) {
                return Err((ChunkRunError::Failed(e), written));
            }
            written += take as u64;
            let total_now = downloaded_total.fetch_add(take as u64, Ordering::Relaxed) + take as u64;
            if let Ok(mut guard) = progress.lock() {
                guard.emit_progress(total_now, take as u64, false);
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn fetch_single_range_chunk<F: FnMut(DownloadProgressSample<'_>)>(
    client: &reqwest::Client,
    label: &str,
    url: &str,
    chunk_index: usize,
    chunk_size: u64,
    total_bytes: u64,
    validator: Option<&str>,
    file: &Mutex<fs::File>,
    downloaded_total: &AtomicU64,
    progress: &Mutex<ProgressTracker<'_, F>>,
    abort: &AtomicBool,
    cancel: &AtomicBool,
    max_retries: usize,
) -> Result<(), ChunkRunError> {
    let (start, end) = chunk_bounds(chunk_index, chunk_size, total_bytes);
    let expected_len = end - start + 1;
    let range_header = format!("bytes={start}-{end}");

    let mut last_err = String::new();
    for attempt in 0..=max_retries {
        if cancel.load(Ordering::Relaxed) {
            return Err(ChunkRunError::Cancelled);
        }
        if abort.load(Ordering::Relaxed) {
            return Err(ChunkRunError::Aborted);
        }
        if attempt > 0 {
            let backoff = Duration::from_millis(300 * (1_u64 << (attempt - 1).min(3)));
            sleep_cancelable(backoff, cancel)
                .await
                .map_err(|_| ChunkRunError::Cancelled)?;
        }

        let mut req = client
            .get(url)
            .header(reqwest::header::RANGE, &range_header);
        if let Some(val) = validator {
            req = req.header(reqwest::header::IF_RANGE, val);
        }

        let resp_res = tokio::select! {
            biased;
            _ = wait_for_cancel(cancel) => return Err(ChunkRunError::Cancelled),
            res = req.send() => res,
        };
        let mut resp = match resp_res {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("下载{label}分片 {chunk_index} 失败: {e}");
                continue;
            }
        };

        let status = resp.status();
        if status == reqwest::StatusCode::OK || status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE
        {
            return Err(ChunkRunError::ResumeInvalidated);
        }
        if status != reqwest::StatusCode::PARTIAL_CONTENT {
            last_err = format!("下载{label}分片 {chunk_index} 返回非预期状态: {status}");
            if status.is_client_error() && status != reqwest::StatusCode::TOO_MANY_REQUESTS {
                return Err(ChunkRunError::Failed(last_err));
            }
            continue;
        }
        let resp_validator = extract_validator(resp.headers());
        if validators_conflict(validator, resp_validator.as_deref()) {
            return Err(ChunkRunError::ResumeInvalidated);
        }
        let Some((cr_start, cr_end, cr_total)) = parse_content_range(resp.headers()) else {
            return Err(ChunkRunError::ResumeInvalidated);
        };
        if cr_start != start || cr_end != end || cr_total != total_bytes {
            return Err(ChunkRunError::ResumeInvalidated);
        }

        let mut written = 0_u64;
        let mut read_failed = false;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(ChunkRunError::Cancelled);
            }
            if abort.load(Ordering::Relaxed) {
                return Err(ChunkRunError::Aborted);
            }
            let next_chunk = tokio::select! {
                biased;
                _ = wait_for_cancel(cancel) => return Err(ChunkRunError::Cancelled),
                chunk = resp.chunk() => chunk,
            };
            match next_chunk {
                Ok(Some(bytes)) => {
                    if written.saturating_add(bytes.len() as u64) > expected_len {
                        last_err = format!("下载{label}分片 {chunk_index} 超出预期长度");
                        read_failed = true;
                        break;
                    }
                    write_at_offset(file, start + written, &bytes)
                        .map_err(ChunkRunError::Failed)?;
                    let added = bytes.len() as u64;
                    written += added;
                    let total_now = downloaded_total.fetch_add(added, Ordering::Relaxed) + added;
                    if let Ok(mut guard) = progress.lock() {
                        guard.emit_progress(total_now, added, false);
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    last_err = format!("读取{label}分片 {chunk_index} 流失败: {e}");
                    read_failed = true;
                    break;
                }
            }
        }
        if !read_failed && written == expected_len {
            return Ok(());
        }
        // Roll back uncommitted partial-chunk progress counter before retrying this chunk.
        if written > 0 {
            downloaded_total.fetch_sub(written, Ordering::Relaxed);
        }
        if !read_failed {
            last_err = format!(
                "下载{label}分片 {chunk_index} 字节不完整（{written}/{expected_len}）"
            );
        }
    }
    Err(ChunkRunError::Failed(last_err))
}

#[allow(clippy::too_many_arguments)]
async fn run_parallel_ranged_download<F: FnMut(DownloadProgressSample<'_>)>(
    client: &reqwest::Client,
    label: &str,
    url: &str,
    destination: &Path,
    mut meta: PartialDownloadMeta,
    initial_chunk0_response: Option<reqwest::Response>,
    config: DownloadConfig,
    cancel: &AtomicBool,
    on_progress: &mut F,
) -> Result<(), ChunkRunError> {
    let partial = partial_file_path(destination);
    let meta_path = partial_meta_path(destination);
    let total_bytes = meta.total_bytes;
    let chunk_size = meta.chunk_size;
    let completed = meta
        .completed_chunks
        .as_ref()
        .ok_or_else(|| ChunkRunError::Failed("缺少分片状态".into()))?;
    let mut resumed_bytes = 0_u64;
    let mut pending = VecDeque::new();
    for (idx, &done) in completed.iter().enumerate() {
        if done {
            let (s, e) = chunk_bounds(idx, chunk_size, total_bytes);
            resumed_bytes += e - s + 1;
        } else if idx != 0 || initial_chunk0_response.is_none() {
            pending.push_back(idx);
        }
    }

    let file = fresh_partial(
        &partial,
        initial_chunk0_response.is_none(),
        Some(total_bytes),
    )
    .map_err(|e| ChunkRunError::Failed(format!("创建{label}临时文件失败: {e}")))?;
    let file = Mutex::new(file);
    let pending = Mutex::new(pending);
    let meta_guard = Mutex::new(meta.clone());
    let downloaded_total = AtomicU64::new(resumed_bytes);
    let abort = AtomicBool::new(false);

    on_progress(DownloadProgressSample {
        phase: "downloading",
        downloaded_bytes: resumed_bytes,
        total_bytes: Some(total_bytes),
        bytes_per_second: Some(0.0),
        eta_seconds: None,
    });
    let progress = Mutex::new(ProgressTracker::new(Some(total_bytes), on_progress));

    let mark_completed = |chunk_idx: usize| {
        if let Ok(mut guard) = meta_guard.lock() {
            if let Some(ref mut bits) = guard.completed_chunks {
                if let Some(slot) = bits.get_mut(chunk_idx) {
                    *slot = true;
                }
            }
            if guard.validator.is_some() {
                save_partial_meta(&meta_path, &guard);
            }
        }
    };

    let worker = |worker_id: usize| {
        let file = &file;
        let pending = &pending;
        let downloaded_total = &downloaded_total;
        let progress = &progress;
        let abort = &abort;
        let validator = meta.validator.as_deref();
        let max_workers = config.max_concurrency.max(1);
        async move {
            if worker_id >= max_workers {
                return Ok::<(), ChunkRunError>(());
            }
            loop {
                if cancel.load(Ordering::Relaxed) {
                    abort.store(true, Ordering::Relaxed);
                    return Err(ChunkRunError::Cancelled);
                }
                if abort.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let next_idx = {
                    let Ok(mut q) = pending.lock() else {
                        return Err(ChunkRunError::Failed("下载任务队列锁异常".into()));
                    };
                    q.pop_front()
                };
                let Some(chunk_idx) = next_idx else {
                    return Ok(());
                };
                match fetch_single_range_chunk(
                    client,
                    label,
                    url,
                    chunk_idx,
                    chunk_size,
                    total_bytes,
                    validator,
                    file,
                    downloaded_total,
                    progress,
                    abort,
                    cancel,
                    config.max_chunk_retries,
                )
                .await
                {
                    Ok(()) => mark_completed(chunk_idx),
                    Err(err) => {
                        abort.store(true, Ordering::Relaxed);
                        return Err(err);
                    }
                }
            }
        }
    };

    let has_initial_chunk0 = initial_chunk0_response.is_some();
    let chunk0_task = async {
        let Some(resp) = initial_chunk0_response else {
            return Ok::<(), ChunkRunError>(());
        };
        let (s, e) = chunk_bounds(0, chunk_size, total_bytes);
        let chunk0_len = e - s + 1;
        match stream_chunk_0_from_response(
            resp,
            chunk0_len,
            &file,
            &downloaded_total,
            &progress,
            &abort,
            cancel,
            label,
        )
        .await
        {
            Ok(()) => {
                mark_completed(0);
                Ok(())
            }
            Err((ChunkRunError::Cancelled, _)) => {
                abort.store(true, Ordering::Relaxed);
                Err(ChunkRunError::Cancelled)
            }
            Err((_, own_written)) if !abort.load(Ordering::Relaxed) => {
                // Roll back ONLY chunk 0's own written bytes (never another worker's progress).
                if own_written > 0 {
                    downloaded_total.fetch_sub(own_written, Ordering::Relaxed);
                }
                match fetch_single_range_chunk(
                    client,
                    label,
                    url,
                    0,
                    chunk_size,
                    total_bytes,
                    meta.validator.as_deref(),
                    &file,
                    &downloaded_total,
                    &progress,
                    &abort,
                    cancel,
                    config.max_chunk_retries,
                )
                .await
                {
                    Ok(()) => {
                        mark_completed(0);
                        Ok(())
                    }
                    Err(err) => {
                        abort.store(true, Ordering::Relaxed);
                        Err(err)
                    }
                }
            }
            Err((err, own_written)) => {
                if own_written > 0 {
                    downloaded_total.fetch_sub(own_written, Ordering::Relaxed);
                }
                Err(err)
            }
        }
    };

    let worker_slots = if has_initial_chunk0 {
        config.max_concurrency.saturating_sub(1).max(1)
    } else {
        config.max_concurrency.max(1)
    };
    let (r0, r1, r2, r3, r4) = tokio::join!(
        chunk0_task,
        worker(0),
        worker(if worker_slots > 1 { 1 } else { usize::MAX }),
        worker(if worker_slots > 2 { 2 } else { usize::MAX }),
        worker(if worker_slots > 3 { 3 } else { usize::MAX }),
    );

    let first_err = [r0, r1, r2, r3, r4]
        .into_iter()
        .filter_map(Result::err)
        .min_by_key(|err| match err {
            ChunkRunError::Cancelled => 0,
            ChunkRunError::ResumeInvalidated => 1,
            ChunkRunError::Failed(_) => 2,
            ChunkRunError::Aborted => 3,
        });
    if let Some(err) = first_err {
        drop(file);
        meta = meta_guard.into_inner().unwrap_or(meta);
        match err {
            ChunkRunError::Cancelled | ChunkRunError::ResumeInvalidated => {
                remove_partial_files(destination);
            }
            ChunkRunError::Failed(_) | ChunkRunError::Aborted => {
                let any_done = meta
                    .completed_chunks
                    .as_ref()
                    .is_some_and(|bits| bits.iter().any(|&b| b));
                if meta.validator.is_some() && any_done {
                    save_partial_meta(&meta_path, &meta);
                } else {
                    remove_partial_files(destination);
                }
            }
        }
        return Err(err);
    }

    meta = meta_guard.into_inner().unwrap_or(meta);
    let all_done = meta
        .completed_chunks
        .as_ref()
        .is_some_and(|bits| bits.iter().all(|&b| b));
    if !all_done {
        drop(file);
        return Err(ChunkRunError::Failed(format!("下载{label}分片未全部完成")));
    }
    if let Ok(mut guard) = file.lock() {
        if let Err(e) = guard.flush() {
            drop(guard);
            remove_partial_files(destination);
            return Err(ChunkRunError::Failed(format!("写入{label}下载文件失败: {e}")));
        }
    }
    drop(file);
    let actual_len = fs::metadata(&partial).map(|m| m.len()).unwrap_or(0);
    if actual_len != total_bytes {
        remove_partial_files(destination);
        return Err(ChunkRunError::Failed(format!(
            "下载{label}长度不匹配（{actual_len}/{total_bytes}）"
        )));
    }
    let _ = fs::remove_file(&meta_path);
    fs::rename(&partial, destination)
        .map_err(|e| ChunkRunError::Failed(format!("保存{label}下载文件失败: {e}")))?;
    drop(progress);
    on_progress(DownloadProgressSample {
        phase: "downloaded",
        downloaded_bytes: total_bytes,
        total_bytes: Some(total_bytes),
        bytes_per_second: None,
        eta_seconds: None,
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn stream_sequential_response<F: FnMut(DownloadProgressSample<'_>)>(
    mut response: reqwest::Response,
    label: &str,
    url: &str,
    destination: &Path,
    mut downloaded: u64,
    total: Option<u64>,
    append: bool,
    accepts_ranges: bool,
    validator: Option<String>,
    cancel: &AtomicBool,
    on_progress: &mut F,
) -> Result<(), String> {
    let partial = partial_file_path(destination);
    let meta_path = partial_meta_path(destination);
    let mut file = fresh_partial(&partial, append, None)
        .map_err(|e| format!("创建{label}下载文件失败: {e}"))?;

    on_progress(DownloadProgressSample {
        phase: "downloading",
        downloaded_bytes: downloaded,
        total_bytes: total,
        bytes_per_second: Some(0.0),
        eta_seconds: None,
    });
    let mut tracker = ProgressTracker::new(total, on_progress);

    loop {
        let next_chunk = tokio::select! {
            biased;
            _ = wait_for_cancel(cancel) => {
                drop(file);
                remove_partial_files(destination);
                return Err("已取消下载".to_string());
            }
            chunk = response.chunk() => chunk,
        };
        let chunk = match next_chunk {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(e) => {
                let _ = file.flush();
                drop(file);
                if accepts_ranges
                    && validator.is_some()
                    && downloaded > 0
                    && total.is_some_and(|t| downloaded < t)
                {
                    save_partial_meta(
                        &meta_path,
                        &PartialDownloadMeta {
                            source_url: url.to_string(),
                            total_bytes: total.unwrap(),
                            validator,
                            chunk_size: 0,
                            completed_chunks: None,
                        },
                    );
                } else {
                    remove_partial_files(destination);
                }
                return Err(format!("读取{label}下载流失败: {e}"));
            }
        };
        if cancel.load(Ordering::Relaxed) {
            drop(file);
            remove_partial_files(destination);
            return Err("已取消下载".to_string());
        }
        if let Err(e) = file.write_all(&chunk) {
            drop(file);
            remove_partial_files(destination);
            return Err(format!("写入{label}下载文件失败: {e}"));
        }
        let added = chunk.len() as u64;
        downloaded += added;
        tracker.emit_progress(downloaded, added, false);
    }

    if let Err(e) = file.flush() {
        drop(file);
        remove_partial_files(destination);
        return Err(format!("写入{label}下载文件失败: {e}"));
    }
    drop(file);
    if let Some(expected_total) = total {
        if downloaded != expected_total {
            if accepts_ranges && validator.is_some() && downloaded > 0 && downloaded < expected_total
            {
                save_partial_meta(
                    &meta_path,
                    &PartialDownloadMeta {
                        source_url: url.to_string(),
                        total_bytes: expected_total,
                        validator,
                        chunk_size: 0,
                        completed_chunks: None,
                    },
                );
            } else {
                remove_partial_files(destination);
            }
            return Err(format!(
                "读取{label}下载流不完整（{downloaded}/{expected_total} bytes）"
            ));
        }
    }
    let _ = fs::remove_file(&meta_path);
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

async fn download_archive_async<F>(
    client: reqwest::Client,
    label: &str,
    url: &str,
    destination: &Path,
    config: DownloadConfig,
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

    let partial = partial_file_path(destination);
    let meta_path = partial_meta_path(destination);

    on_progress(DownloadProgressSample {
        phase: "connecting",
        downloaded_bytes: 0,
        total_bytes: None,
        bytes_per_second: None,
        eta_seconds: None,
    });

    // 1. Try resuming a validated partial download (ranged chunks OR sequential offset).
    if partial.is_file() {
        if let Some(meta) = load_partial_meta(&meta_path) {
            if meta.source_url == url && meta.validator.is_some() && meta.total_bytes > 0 {
                if let Some(ref bits) = meta.completed_chunks {
                    let expected_chunks = meta.total_bytes.div_ceil(meta.chunk_size.max(1)) as usize;
                    let part_len = fs::metadata(&partial).map(|m| m.len()).unwrap_or(0);
                    if meta.chunk_size > 0
                        && bits.len() == expected_chunks
                        && part_len == meta.total_bytes
                        && bits.iter().any(|&b| b)
                    {
                        match run_parallel_ranged_download(
                            &client,
                            label,
                            url,
                            destination,
                            meta,
                            None,
                            config,
                            cancel,
                            on_progress,
                        )
                        .await
                        {
                            Ok(()) => return Ok(()),
                            Err(ChunkRunError::Cancelled) => return Err("已取消下载".to_string()),
                            Err(ChunkRunError::Failed(e)) => return Err(e),
                            Err(ChunkRunError::Aborted) => {
                                return Err(format!("下载{label}分片已中止"))
                            }
                            Err(ChunkRunError::ResumeInvalidated) => {
                                remove_partial_files(destination);
                            }
                        }
                    } else {
                        remove_partial_files(destination);
                    }
                } else {
                    let existing_len = fs::metadata(&partial).map(|m| m.len()).unwrap_or(0);
                    if existing_len > 0 && existing_len < meta.total_bytes {
                        let range_header = format!("bytes={existing_len}-");
                        let mut req = client
                            .get(url)
                            .header(reqwest::header::RANGE, &range_header);
                        if let Some(ref val) = meta.validator {
                            req = req.header(reqwest::header::IF_RANGE, val);
                        }
                        let response = tokio::select! {
                            biased;
                            _ = wait_for_cancel(cancel) => {
                                remove_partial_files(destination);
                                return Err("已取消下载".to_string());
                            }
                            res = req.send() => {
                                res.map_err(|e| format!("下载{label}失败: {e}"))?
                            }
                        };
                        let resp_status = response.status();
                        if resp_status == reqwest::StatusCode::PARTIAL_CONTENT {
                            let resp_val = extract_validator(response.headers());
                            let validator_ok =
                                !validators_conflict(meta.validator.as_deref(), resp_val.as_deref());
                            if validator_ok {
                                if let Some((start, end, total)) =
                                    parse_content_range(response.headers())
                                {
                                    if start == existing_len
                                        && total == meta.total_bytes
                                        && end + 1 == total
                                    {
                                        let val = resp_val.or(meta.validator);
                                        return stream_sequential_response(
                                            response,
                                            label,
                                            url,
                                            destination,
                                            existing_len,
                                            Some(total),
                                            true,
                                            true,
                                            val,
                                            cancel,
                                            on_progress,
                                        )
                                        .await;
                                    }
                                }
                            }
                            remove_partial_files(destination);
                        } else if resp_status == reqwest::StatusCode::OK {
                            remove_partial_files(destination);
                            let total = response.content_length();
                            let accepts_ranges = accepts_byte_ranges(response.headers());
                            let val = extract_validator(response.headers());
                            return stream_sequential_response(
                                response,
                                label,
                                url,
                                destination,
                                0,
                                total,
                                false,
                                accepts_ranges,
                                val,
                                cancel,
                                on_progress,
                            )
                            .await;
                        } else if resp_status == reqwest::StatusCode::TOO_MANY_REQUESTS
                            || resp_status.is_server_error()
                        {
                            // Keep validated partial checkpoint on transient 429/5xx errors.
                            return Err(format!("下载{label}失败: HTTP {resp_status}"));
                        } else {
                            remove_partial_files(destination);
                        }
                    } else {
                        remove_partial_files(destination);
                    }
                }
            } else {
                remove_partial_files(destination);
            }
        } else {
            remove_partial_files(destination);
        }
    } else if meta_path.exists() {
        let _ = fs::remove_file(&meta_path);
    }

    // 2. Fresh download (single GET; upgrades to parallel ranged download when
    //    the archive is large and the server advertises `Accept-Ranges: bytes`).
    for restart in 0..=1 {
        check_cancel()?;
        let response = tokio::select! {
            biased;
            _ = wait_for_cancel(cancel) => {
                remove_partial_files(destination);
                return Err("已取消下载".to_string());
            }
            res = client.get(url).send() => {
                res.map_err(|e| format!("下载{label}失败: {e}"))?
                    .error_for_status()
                    .map_err(|e| format!("下载{label}失败: {e}"))?
            }
        };

        let total = response.content_length();
        let accepts_ranges = accepts_byte_ranges(response.headers());
        let validator = extract_validator(response.headers());

        if restart == 0
            && accepts_ranges
            && config.max_concurrency > 1
            && total.is_some_and(|t| t >= config.parallel_min_bytes && t > config.chunk_size_bytes)
        {
            let total_bytes = total.unwrap();
            let chunk_size = config.chunk_size_bytes;
            let num_chunks = total_bytes.div_ceil(chunk_size) as usize;
            let meta = PartialDownloadMeta {
                source_url: url.to_string(),
                total_bytes,
                validator,
                chunk_size,
                completed_chunks: Some(vec![false; num_chunks]),
            };
            if meta.validator.is_some() {
                save_partial_meta(&meta_path, &meta);
            }
            match run_parallel_ranged_download(
                &client,
                label,
                url,
                destination,
                meta,
                Some(response),
                config,
                cancel,
                on_progress,
            )
            .await
            {
                Ok(()) => return Ok(()),
                Err(ChunkRunError::Cancelled) => return Err("已取消下载".to_string()),
                Err(ChunkRunError::Failed(e)) => return Err(e),
                Err(ChunkRunError::Aborted) => return Err(format!("下载{label}分片已中止")),
                Err(ChunkRunError::ResumeInvalidated) => {
                    // Server rejected Range or changed ETag mid-download: fall back once
                    // to a clean single-stream GET.
                    remove_partial_files(destination);
                    continue;
                }
            }
        }

        return stream_sequential_response(
            response,
            label,
            url,
            destination,
            0,
            total,
            false,
            accepts_ranges,
            validator,
            cancel,
            on_progress,
        )
        .await;
    }

    Err(format!("下载{label}失败：远端文件在下载期间发生变化，请重试"))
}

fn download_archive_streaming_with_client<F>(
    client: reqwest::Client,
    label: &str,
    url: &str,
    destination: &Path,
    cancel: &AtomicBool,
    on_progress: F,
) -> Result<(), String>
where
    F: FnMut(DownloadProgressSample<'_>),
{
    download_archive_streaming_with_config(
        client,
        label,
        url,
        destination,
        DownloadConfig::default(),
        cancel,
        on_progress,
    )
}

fn download_archive_streaming_with_config<F>(
    client: reqwest::Client,
    label: &str,
    url: &str,
    destination: &Path,
    config: DownloadConfig,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(DownloadProgressSample<'_>),
{
    let fut = download_archive_async(
        client,
        label,
        url,
        destination,
        config,
        cancel,
        &mut on_progress,
    );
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

async fn fetch_text_cancelable_async(
    client: reqwest::Client,
    label: &str,
    url: &str,
    cancel: &AtomicBool,
) -> Result<String, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消下载".to_string());
    }
    let response = tokio::select! {
        biased;
        _ = wait_for_cancel(cancel) => return Err("已取消下载".to_string()),
        res = client.get(url).send() => {
            res.map_err(|e| format!("读取{label}失败: {e}"))?
                .error_for_status()
                .map_err(|e| format!("读取{label}失败: {e}"))?
        }
    };
    tokio::select! {
        biased;
        _ = wait_for_cancel(cancel) => Err("已取消下载".to_string()),
        body = response.text() => body.map_err(|e| format!("读取{label}失败: {e}")),
    }
}

fn fetch_text_cancelable_with_client(
    client: reqwest::Client,
    label: &str,
    url: &str,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let fut = fetch_text_cancelable_async(client, label, url, cancel);
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.block_on(fut)
    } else {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("初始化{label}客户端运行时失败: {e}"))?;
        rt.block_on(fut)
    }
}

/// Fetch a remote text manifest with bounded timeout and ~100ms cancellation
/// responsiveness (never blocks up to 10s after the user clicks cancel).
pub(crate) fn fetch_text_cancelable(
    label: &str,
    url: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<String, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消下载".to_string());
    }
    let client = reqwest::Client::builder()
        .connect_timeout(timeout)
        .timeout(timeout)
        .build()
        .map_err(|e| format!("创建下载客户端失败: {e}"))?;
    fetch_text_cancelable_with_client(client, label, url, cancel)
}

fn download_archive_from_candidates_with_client<F>(
    client: reqwest::Client,
    label: &str,
    urls: &[String],
    destination: &Path,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(DownloadProgressSample<'_>),
{
    if urls.is_empty() {
        return Err(format!("缺少{label}下载地址"));
    }
    let mut last_error = None;
    for (idx, url) in urls.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            remove_partial_files(destination);
            return Err("已取消下载".to_string());
        }
        match download_archive_streaming_with_client(
            client.clone(),
            label,
            url,
            destination,
            cancel,
            &mut on_progress,
        ) {
            Ok(()) => return Ok(()),
            Err(err) => {
                if cancel.load(Ordering::Relaxed) || err == "已取消下载" {
                    return Err(err);
                }
                last_error = Some(err);
                if idx + 1 < urls.len() {
                    // Never carry a partial file across distinct mirror URLs.
                    remove_partial_files(destination);
                }
            }
        }
    }
    Err(last_error.unwrap_or_else(|| format!("下载{label}失败")))
}

/// Try each candidate URL in order (e.g. domestic mirrors first, then upstream
/// R2 fallback). Aborts immediately on user cancellation.
pub(crate) fn download_archive_from_candidates<F>(
    label: &str,
    urls: &[String],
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
    download_archive_from_candidates_with_client(
        client,
        label,
        urls,
        destination,
        cancel,
        on_progress,
    )
}

/// Remove a downloaded archive after its contents have been verified and installed
/// (or rejected for digest mismatch), and prune `.downloads` when empty.
pub(crate) fn remove_installed_archive(zip_path: &Path) {
    let _ = fs::remove_file(zip_path);
    remove_partial_files(zip_path);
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
}
