//! Sidecar process lifecycle, request transport, streaming, and cleanup.

use crate::sync_util::MutexExt;
use super::operations::RECOVERABLE_OCR_COMMAND_TIMEOUT;
use super::error::{template_response_error, CvError, CvResult};
use super::input::ScrcpyControl;
use super::protocol::{is_repeatable, request, SidecarCommand};
use super::recovery::{
    is_fatal_transport_error, is_timeout_transport_error, CONSECUTIVE_TIMEOUT_UNHEALTHY_THRESHOLD,
};
use super::transport::SidecarTransport;
use super::ConfirmFailure;
use crate::commands::settings::{
    TouchControlMode, TouchControlSettings, TouchControlSettingsState,
};
use crate::operation_log::{self, DebugSource};
use crate::server::{STREAM_BIT_RATE, STREAM_MAX_FPS, STREAM_MAX_SIZE};
use base64::Engine;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri_plugin_shell::process::CommandEvent;
use tauri_plugin_shell::ShellExt;

/// Idle cached sidecars are automatically hibernated (process shut down)
/// after 3 minutes of inactivity when no live stream is active, reclaiming
/// ~150-250 MB RAM between sessions.
const READ_RETRY_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const DEFAULT_SIDECAR_IDLE_TIMEOUT: Duration = Duration::from_secs(180);

/// Process-wide strictly monotonic token generator so two distinct
/// `SidecarClient` instances or watcher generations can never collide.
static NEXT_IDLE_TOKEN: AtomicU64 = AtomicU64::new(1);

fn monotonic_now_ms() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Outcome of saving a live scrcpy stream frame directly to a lossless PNG file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StreamFrameSaveOutcome {
    /// Frame written atomically; `size` is the exact encoded snapshot `(width, height)`.
    Saved { size: (u32, u32) },
    /// Live decoder is healthy, but no frame newer than `afterFrameId` arrived
    /// (e.g. completely static screen). Caller should take a one-shot ADB frame
    /// without tearing down the live stream.
    StaticScreenNoNewerFrame,
    /// Stream stopped or decoder died. Caller must fall back to ADB.
    StreamDead(String),
}

// A live decoder can also report an unrelated failure. Only the explicit
// negative reply from _freeze_stream_frame proves that the head is unchanged.
fn unchanged_frozen_frame(reply: &serde_json::Value) -> bool {
    reply["ok"] == false
        && reply["streamAlive"] == true
        && reply["error"] == "no newer frame available yet"
}

#[test]
fn a_live_stream_error_is_not_proof_of_an_unchanged_frame() {
    use serde_json::json;
    let mut reply = json!({"ok":false,"streamAlive":true,"error":"no newer frame available yet"});
    assert!(unchanged_frozen_frame(&reply));
    reply["streamAlive"] = json!(false);
    assert!(!unchanged_frozen_frame(&reply));
    reply["streamAlive"] = json!(true);
    reply["error"] = json!("frame read failed");
    assert!(!unchanged_frozen_frame(&reply));
    assert!(!unchanged_frozen_frame(&json!({"streamAlive":true})));
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SkillStateSample {
    pub frame_id: u64,
    #[serde(default)]
    pub static_frame: bool,
    pub core_luma: f64,
    pub menu_found: bool,
    pub slot_luma: Option<f64>,
    #[serde(with = "DialogReading")]
    pub dialog_probe: super::SkillUseDialogProbe,
}

#[derive(serde::Deserialize)]
#[serde(remote = "super::SkillUseDialogProbe", rename_all = "camelCase")]
struct DialogReading {
    found: bool,
    score: f64,
    mean_luma: f64,
    region: Option<super::NormRect>,
    error: Option<String>,
}

pub struct SidecarClient {
    #[cfg(test)]
    scripted_reply: Option<tests::ScriptedReply>,
    transport: Arc<Mutex<SidecarTransport>>,
    touch_settings: Arc<Mutex<TouchControlSettings>>,
    server: crate::Server,
    frozen_path: Option<PathBuf>,
    request_deadline: Option<Instant>,
    stream: Option<StreamSession>,
    healthy: bool,
    consecutive_timeouts: u32,
    pub(super) input_epoch: u64,
    ocr_stats: Option<super::ocr_stats::OcrStats>,
    idle_token: Arc<AtomicU64>,
    last_activity_ms: Arc<AtomicU64>,
    hibernation_watcher_id: Arc<AtomicU64>,
    pub(super) detection_screens: Option<Vec<String>>,
    pub(super) diagnostic_supported: bool,
    pub(crate) frame_black: bool,
    pub(crate) black_frame_duration_ms: u64,
    pub(super) diagnostic_enabled: bool,
    pub(crate) recognition_context: serde_json::Value,
    pub(crate) recognition_device: serde_json::Value,
}

/// Installed together after startup succeeds and cleared together on stop.
/// Video-only sessions remain valid when scrcpy input is unavailable.
struct StreamSession {
    size: (u32, u32),
    device: Option<(String, u32)>,
    control_mode: TouchControlMode,
    control: Option<ScrcpyControl>,
    last_frame_id: Option<u64>,
}

fn log_stream_start_without_sidecar_diagnostics(
    app: &crate::ProfileApp,
    adb: &crate::adb::Adb,
    request: &serde_json::Value,
    error: &str,
) {
    let device = adb.serial().map(|_| adb.diagnostic_device_info());
    let details = serde_json::json!({
        "error": error,
        "mashVersion": app.package_info().version.to_string(),
        "serial": adb.serial(),
        "emulator": adb.emulator_name(),
        "android": device,
        "displayId": adb.display_id(),
        "control": request["control"],
        "maxSize": request["maxSize"],
        "bitRate": request["bitRate"],
        "maxFps": request["maxFps"],
    });
    operation_log::emit_debug(
        app,
        DebugSource::App,
        format!("[scrcpy-startup] sidecarUnavailable {details}"),
    );
}

#[derive(Debug, Clone)]
pub struct TemplateLoadSpec {
    pub dir: PathBuf,
    pub key_prefix: Option<String>,
}

impl SidecarClient {
    /// Spawn the mash-cv sidecar and optionally load templates + config.
    ///
    /// ``server`` is forwarded to the sidecar via a `set_server` REPL call
    /// after templates / config are loaded so the sidecar can pin the
    /// matching OCR model on first use. Defaulting on the sidecar side
    /// means an older sidecar binary that doesn't recognize `set_server`
    /// degrades to JP-only behaviour rather than failing the spawn.
    pub fn spawn(
        app: &crate::ProfileApp,
        template_dirs: &[TemplateLoadSpec],
        config_paths: &[PathBuf],
        server: crate::Server,
    ) -> Result<Self, String> {
        let code_dir = crate::resolve_sidecar_code_dir(app)
            .ok_or_else(|| "未找到应用内置的 CV 代码，请重新安装应用".to_string())?;
        if !code_dir.join("mash_cv").is_dir() {
            return Err(format!(
                "未找到 mash-cv code 包 ({}). 请重新安装应用。",
                code_dir.display()
            ));
        }
        let (exe, models_dir) = crate::resolve_verified_sidecar(app)?;
        if !models_dir.is_dir() {
            return Err(format!(
                "未找到 mash-cv OCR 模型目录 ({}). 请先下载并安装当前版本需要的 CV runtime 包。",
                models_dir.display()
            ));
        }
        let servants_json = crate::resolve_servants_json_path(app)
            .ok_or_else(|| "从者汇总资源缺失或无效，请重新下载资源包".to_string())?;
        if !servants_json.is_file() {
            return Err(format!(
                "未找到从者元数据文件 ({})",
                servants_json.display()
            ));
        }

        let cmd = app
            .shell()
            .command(&exe)
            .env("MASH_CV_CODE_DIR", code_dir.to_string_lossy().to_string())
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env(
                "MASH_CV_MODELS_DIR",
                models_dir.to_string_lossy().to_string(),
            )
            .env(
                "MASH_CV_SERVANTS_JSON_PATH",
                servants_json.to_string_lossy().to_string(),
            )
            .env("PYTHONPATH", code_dir.to_string_lossy().to_string())
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1");
        let (mut rx, child) = cmd
            .spawn()
            .map_err(|e| format!("failed to spawn sidecar: {e}"))?;

        // Bridge the async tokio receiver into a sync std::mpsc channel so the
        // blocking runner thread can call recv() without an async runtime.
        let (line_tx, line_rx) = mpsc::channel::<String>();
        let log_app = app.clone();

        tauri::async_runtime::spawn(async move {
            while let Some(event) = rx.recv().await {
                match event {
                    CommandEvent::Stdout(bytes) => {
                        let line = String::from_utf8_lossy(&bytes).trim().to_string();
                        if !line.is_empty() {
                            if line_tx.send(line).is_err() {
                                break;
                            }
                        }
                    }
                    CommandEvent::Stderr(bytes) => {
                        let msg = String::from_utf8_lossy(&bytes);
                        for line in msg.lines().map(str::trim).filter(|line| !line.is_empty()) {
                            let message = format!("[mash-cv stderr] {line}");
                            eprintln!("{message}");
                            operation_log::emit_debug(&log_app, DebugSource::Sidecar, message);
                        }
                    }
                    CommandEvent::Error(e) => {
                        let message = format!("[mash-cv error] {e}");
                        eprintln!("{message}");
                        operation_log::emit_debug(&log_app, DebugSource::Sidecar, message);
                    }
                    CommandEvent::Terminated(status) => {
                        operation_log::emit_debug(
                            &log_app,
                            DebugSource::Sidecar,
                            format!(
                                "[mash-cv] process exited: code={:?}, signal={:?}",
                                status.code, status.signal
                            ),
                        );
                        break;
                    }
                    _ => {}
                }
            }
        });

        let mut client = Self {
            #[cfg(test)]
            scripted_reply: None,
            transport: Arc::new(Mutex::new(SidecarTransport {
                child: Some(child),
                line_rx,
                next_id: 1,
            })),
            touch_settings: app.state::<TouchControlSettingsState>().0.clone(),
            server,
            frozen_path: None,
            request_deadline: None,
            stream: None,
            healthy: true,
            consecutive_timeouts: 0,
            input_epoch: 0,
            ocr_stats: None,
            idle_token: Arc::new(AtomicU64::new(0)),
            last_activity_ms: Arc::new(AtomicU64::new(monotonic_now_ms())),
            hibernation_watcher_id: Arc::new(AtomicU64::new(0)),
            detection_screens: None,
            diagnostic_supported: false,
            frame_black: false,
            black_frame_duration_ms: 0,
            diagnostic_enabled: false,
            recognition_context: serde_json::json!({}),
            recognition_device: serde_json::json!({}),
        };

        // Wait for the sidecar to finish its cold-boot before sending any real
        // commands. The PyInstaller onefile bundle (OpenCV + PyAV) can take
        // 20-40s on macOS the first time it's extracted. A dedicated `ping`
        // response tells us Python's REPL is running and keeps subsequent
        // request/response pairs in lockstep.
        let ping = request(SidecarCommand::Ping, serde_json::json!({}))?;
        match client.send_recv_with_timeout(&ping, Duration::from_secs(90)) {
            Ok(resp) => {
                client.diagnostic_supported =
                    resp["recognitionDiagnosticsVersion"].as_u64() == Some(1);
                eprintln!("[mash-cv] ping -> {resp}");
            }
            Err(e) => {
                let detail = format!("sidecar did not become ready: {e}");
                eprintln!("[mash-cv startup] {detail}");
                return Err(detail);
            }
        }

        for (idx, dir) in template_dirs.iter().enumerate() {
            if dir.dir.is_dir() {
                let req = request(
                    SidecarCommand::LoadTemplates,
                    serde_json::json!({
                        "dir": dir.dir.to_string_lossy(),
                        "append": idx > 0,
                        "keyPrefix": dir.key_prefix.as_deref().unwrap_or(""),
                    }),
                )?;
                let context = format!("load_templates({})", dir.dir.display());
                let resp = client
                    .send_recv(&req)
                    .map_err(|e| format!("{context}: {e}"))?;
                Self::require_success(&resp, &context)?;
                eprintln!("[mash-cv] load_templates -> {resp}");
            } else {
                return Err(format!(
                    "templates directory missing: {}",
                    dir.dir.display()
                ));
            }
        }

        for (idx, path) in config_paths.iter().enumerate() {
            if path.exists() {
                let req = request(
                    SidecarCommand::LoadConfig,
                    serde_json::json!({
                        "path": path.to_string_lossy(),
                        "merge": idx > 0,
                    }),
                )?;
                let context = format!("load_config({})", path.display());
                let resp = client
                    .send_recv(&req)
                    .map_err(|e| format!("{context}: {e}"))?;
                Self::require_success(&resp, &context)?;
                eprintln!("[mash-cv] load_config -> {resp}");
            } else {
                return Err(format!("config path missing: {}", path.display()));
            }
        }

        // Tell the sidecar which server's OCR model to use. Sent after
        // templates + config so a fresh `_ocr_engine` rebuild sees the
        // right model on the first `find_supports` call. Failures are
        // logged but non-fatal: an older sidecar binary that doesn't
        // know `set_server` simply stays on its compile-time default.
        let req = request(
            SidecarCommand::SetServer,
            serde_json::json!({
                "server": server.to_string(),
            }),
        )?;
        match client.send_recv(&req) {
            Ok(resp) => eprintln!("[mash-cv] set_server -> {resp}"),
            Err(e) => eprintln!("[mash-cv] set_server failed (sidecar may be stale): {e}"),
        }

        client.recognition_context =
            crate::recognition_diagnostics::launch_context(&exe, &code_dir, config_paths, server);
        Ok(client)
    }

    pub(super) fn require_success(
        response: &serde_json::Value,
        context: &str,
    ) -> Result<(), String> {
        if let Some(error) = response.get("error").and_then(|value| value.as_str()) {
            return Err(format!("{context}: {error}"));
        }
        if response["ok"].as_bool() != Some(true) {
            return Err(format!("{context}: sidecar did not report success"));
        }
        Ok(())
    }

    pub(crate) fn is_healthy(&self) -> bool {
        self.healthy
    }

    pub(crate) fn server(&self) -> crate::Server {
        self.server
    }

    #[cfg(test)]
    pub(crate) fn idle_token(&self) -> u64 {
        self.idle_token.load(Ordering::Acquire)
    }

    pub(crate) fn touch_activity(&self) -> u64 {
        let token = NEXT_IDLE_TOKEN.fetch_add(1, Ordering::Relaxed);
        self.idle_token.store(token, Ordering::Release);
        self.last_activity_ms
            .store(monotonic_now_ms(), Ordering::Release);
        token
    }

    pub(crate) fn idle_elapsed(&self) -> Duration {
        let last = self.last_activity_ms.load(Ordering::Acquire);
        Duration::from_millis(monotonic_now_ms().saturating_sub(last))
    }

    fn claim_hibernation_watcher(&self) -> u64 {
        let watcher_id = NEXT_IDLE_TOKEN.fetch_add(1, Ordering::Relaxed);
        self.hibernation_watcher_id
            .store(watcher_id, Ordering::Release);
        watcher_id
    }

    /// Cache a healthy client into an `Arc`-backed shared slot and arm a
    /// self-rescheduling idle hibernation watcher (`DEFAULT_SIDECAR_IDLE_TIMEOUT`).
    pub(crate) fn return_to_cache_arc(self, cache: Option<&Arc<Mutex<Option<Self>>>>) {
        self.return_to_cache_arc_with_timeout(cache, DEFAULT_SIDECAR_IDLE_TIMEOUT);
    }

    pub(crate) fn return_to_cache_arc_with_timeout(
        mut self,
        cache: Option<&Arc<Mutex<Option<Self>>>>,
        idle_timeout: Duration,
    ) {
        if !self.is_healthy() {
            return;
        }
        if let Err(error) = self.prepare_for_cache() {
            eprintln!("[mash-cv] prepare sidecar for cache failed: {error}");
            return;
        }
        let Some(cache) = cache else {
            return;
        };
        self.touch_activity();
        let stored = {
            let mut cached = cache.lock_or_recover();
            if cached.is_none() {
                *cached = Some(self);
                true
            } else {
                false
            }
        };
        if stored && !idle_timeout.is_zero() {
            arm_idle_hibernation(cache, idle_timeout);
        }
    }

    pub fn use_battle_detection(&mut self) {
        self.detection_screens = Some(
            super::types::BATTLE_DETECTION_SCREENS
                .iter()
                .map(|name| name.to_string())
                .collect(),
        );
    }

    pub fn use_interlude_detection(&mut self) {
        self.use_battle_detection();
        if let Some(screens) = &mut self.detection_screens {
            screens.extend(
                [
                    "InterludeList",
                    "InterludeMap",
                    "InterludeStory",
                    "InterludeCompletion",
                ]
                .map(str::to_owned),
            );
        }
    }

    fn check_response(&mut self, response: &serde_json::Value) -> CvResult<()> {
        if let Some(error) = template_response_error(response) {
            self.healthy = false;
            return Err(error);
        }
        Ok(())
    }

    /// Send a JSON command and wait for the JSON response line.
    pub(super) fn send_recv(
        &mut self,
        request: &serde_json::Value,
    ) -> Result<serde_json::Value, CvError> {
        self.send_recv_with_timeout(request, Duration::from_secs(10))
    }

    fn record_transport_error(&mut self, error: &CvError) {
        let message = error.to_string();
        if is_fatal_transport_error(&message) {
            self.healthy = false;
        } else if is_timeout_transport_error(&message) {
            self.consecutive_timeouts = self.consecutive_timeouts.saturating_add(1);
            if self.consecutive_timeouts >= CONSECUTIVE_TIMEOUT_UNHEALTHY_THRESHOLD {
                self.healthy = false;
            }
        }
    }

    // Only the current observation's path aliases the frozen frame. Explicit
    // paths to other images (e.g. reference material) must stay on the wire.
    fn observation_request<'a>(
        &self,
        request: &'a serde_json::Value,
    ) -> std::borrow::Cow<'a, serde_json::Value> {
        if let Some(path) = self.frozen_path.as_deref() {
            if request["imagePath"].as_str().map(Path::new) == Some(path) {
                let mut payload = request.clone();
                if let Some(object) = payload.as_object_mut() {
                    object.remove("imagePath");
                }
                return std::borrow::Cow::Owned(payload);
            }
        }
        std::borrow::Cow::Borrowed(request)
    }

    /// Bound every exchange in one observation, including nested template
    /// probes. Never leak a workflow deadline into the shared client cache.
    pub(crate) fn with_request_deadline<T>(
        &mut self,
        end: Instant,
        observe: impl FnOnce(&mut Self) -> T,
    ) -> T {
        struct ScopedDeadline<'a>(&'a mut SidecarClient, Option<Instant>);
        impl Drop for ScopedDeadline<'_> {
            fn drop(&mut self) {
                self.0.request_deadline = self.1;
            }
        }
        let previous = self.request_deadline;
        self.request_deadline = Some(previous.map_or(end, |outer| outer.min(end)));
        let guard = ScopedDeadline(self, previous);
        observe(guard.0)
    }

    /// Like `send_recv` but with a caller-specified timeout. Used by commands
    /// that can legitimately take longer than 10s (sidecar cold boot, scrcpy
    /// handshake).
    ///
    /// Tags the outgoing request with a monotonic ``id`` and discards any
    /// response whose ``id`` doesn't match -- those are stale leftovers from
    /// a previously timed-out call still in flight from the sidecar.
    pub(super) fn send_recv_with_timeout(
        &mut self,
        request: &serde_json::Value,
        timeout: Duration,
    ) -> Result<serde_json::Value, CvError> {
        self.touch_activity();
        let request = self.observation_request(request);
        let timeout = if let Some(end) = self.request_deadline {
            let remaining = end.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("识别已超时".into());
            }
            timeout.min(remaining)
        } else {
            timeout
        };
        let mut result = self.exchange(&request, timeout);
        if let Err(error) = &result {
            self.record_transport_error(error);
            // One slow reply is not a dead sidecar. Ask once more; a second
            // timeout marks the client unhealthy as before.
            let wait = self.request_deadline.map_or(READ_RETRY_TIMEOUT, |end| {
                READ_RETRY_TIMEOUT.min(end.saturating_duration_since(Instant::now()))
            });
            if self.healthy
                && !wait.is_zero()
                && is_timeout_transport_error(&error.to_string())
                && is_repeatable(&request)
            {
                eprintln!("[mash-cv] 识别超时，重试一次：{error}");
                result = self.exchange(&request, wait);
                if let Err(error) = &result {
                    self.record_transport_error(error);
                }
            }
        }
        let response = result?;
        self.consecutive_timeouts = 0;
        self.check_response(&response)?;
        if let Some(stats) = &mut self.ocr_stats {
            stats.record(&response);
        }
        Ok(response)
    }

    pub(crate) fn invalidate_dialog_read(&mut self) {
        self.input_epoch = self.input_epoch.wrapping_add(1);
    }

    pub(crate) fn begin_battle_ocr_stats(&mut self) {
        self.ocr_stats = Some(Default::default());
        self.invalidate_dialog_read();
    }

    pub(crate) fn take_battle_ocr_stats(&mut self) -> Option<String> {
        self.ocr_stats.take()?.summary()
    }

    fn exchange(
        &mut self,
        request: &serde_json::Value,
        timeout: Duration,
    ) -> CvResult<serde_json::Value> {
        #[cfg(test)]
        if let Some(reply) = &mut self.scripted_reply {
            return reply(request);
        }
        self.transport
            .lock()
            .map_err(|_| CvError::from("sidecar transport lock poisoned"))?
            .send_recv(request, timeout)
    }

    /// Helper to inject `imagePath` into the request when the caller provided one.
    /// Passing `None` makes the sidecar read the latest frame from the scrcpy stream.
    pub(super) fn add_image_path(req: &mut serde_json::Value, image_path: Option<&Path>) {
        if let Some(p) = image_path {
            if let Some(obj) = req.as_object_mut() {
                obj.insert(
                    "imagePath".into(),
                    serde_json::Value::String(p.to_string_lossy().into_owned()),
                );
            }
        }
    }

    /// Start the scrcpy server on the device and begin streaming.
    /// Returns the negotiated codec (width, height) -- already downscaled by
    /// the device if `max_size` was non-zero, so this is what every decoded
    /// frame will measure, not the raw display size.
    pub fn start_stream(
        &mut self,
        app: &crate::ProfileApp,
        adb: &crate::adb::Adb,
        jar_path: &Path,
        cancel: Option<&AtomicBool>,
    ) -> Result<(u32, u32), CvError> {
        self.stream = None;
        let mode = self
            .touch_settings
            .lock()
            .map_err(|_| "touch settings lock poisoned")?
            .mode;
        let mut req = request(
            SidecarCommand::StartStream,
            serde_json::json!({
                "adbPath": adb.path().to_string_lossy(),
                "jarPath": jar_path.to_string_lossy(),
                "maxSize": STREAM_MAX_SIZE,
                "bitRate": STREAM_BIT_RATE,
                "maxFps": STREAM_MAX_FPS,
                "displayId": adb.display_id(),
                "emulatorName": adb.emulator_name(),
                "mashVersion": app.package_info().version.to_string(),
                "control": crate::touch::scrcpy_enabled(mode),
                "confirmRetry": cancel.is_some(),
            }),
        )?;
        if let Some(s) = adb.serial() {
            if let Some(obj) = req.as_object_mut() {
                obj.insert("serial".into(), serde_json::Value::String(s.to_string()));
            }
        }
        // The sidecar bounds each of its two attempts and runs short diagnostics
        // after cleanup. Leave time for both before expiring the IPC request.
        let resp = self
            .transport
            .lock()
            .map_err(|_| "sidecar transport lock poisoned")?
            .send_recv_with_retry_gate(&req, Duration::from_secs(110), cancel);
        let resp = match resp {
            Ok(resp) => resp,
            Err(error) => {
                self.healthy = false;
                if !cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                    log_stream_start_without_sidecar_diagnostics(app, adb, &req, &error.to_string());
                }
                return Err(error);
            }
        };
        self.check_response(&resp)?;
        if !resp["ok"].as_bool().unwrap_or(false) {
            let err = resp["error"].as_str().unwrap_or("unknown error");
            if resp["diagnosticsLogged"].as_bool() != Some(true)
                && !cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
            {
                log_stream_start_without_sidecar_diagnostics(app, adb, &req, err);
            }
            return Err(err.to_owned().into());
        }
        if let Err(error) = validate_stream_display(&resp, adb.display_id()) {
            let _ = self.stop_stream();
            return Err(error.into());
        }
        let w = resp["width"].as_u64().unwrap_or(0) as u32;
        let h = resp["height"].as_u64().unwrap_or(0) as u32;
        if w == 0 || h == 0 {
            return Err("start_stream returned invalid dimensions".into());
        }
        let control = if crate::touch::scrcpy_enabled(mode) {
            ScrcpyControl::from_stream_response(self.transport.clone(), &resp)
        } else {
            None
        };
        self.stream = Some(StreamSession {
            size: (w, h),
            device: adb
                .serial()
                .map(|serial| (serial.to_string(), adb.display_id())),
            control_mode: mode,
            control,
            last_frame_id: None,
        });
        self.recognition_context["stream"] = serde_json::json!({"width": w, "height": h,
            "maxSize": STREAM_MAX_SIZE, "bitRate": STREAM_BIT_RATE,
            "maxFps": STREAM_MAX_FPS, "displayId": adb.display_id()});
        Ok((w, h))
    }

    pub(crate) fn stream_matches_device(
        &self,
        device_serial: Option<&str>,
        display_id: u32,
    ) -> bool {
        self.matching_stream(device_serial, display_id).is_some()
    }

    fn matching_stream(
        &self,
        device_serial: Option<&str>,
        display_id: u32,
    ) -> Option<&StreamSession> {
        let stream = self.stream.as_ref()?;
        let (serial, display) = stream.device.as_ref()?;
        let mode = self.touch_settings.lock().ok()?.mode;
        (Some(serial.as_str()) == device_serial
            && *display == display_id
            && stream.control_mode == mode)
            .then_some(stream)
    }

    /// Input uses the same serialized IPC channel and is bound to this stream session.
    pub(crate) fn scrcpy_control(&self, adb: &crate::adb::Adb) -> Option<ScrcpyControl> {
        self.matching_stream(adb.serial(), adb.display_id())?
            .control
            .clone()
    }

    /// Select which battle-HUD digit reader the sidecar should use.
    pub fn set_digit_recognition_mode(&mut self, mode: &str) -> Result<(), CvError> {
        let req = request(
            SidecarCommand::SetDigitRecognitionMode,
            serde_json::json!({ "mode": mode }),
        )?;
        let resp = self.send_recv(&req)?;
        if !resp["ok"].as_bool().unwrap_or(false) {
            let err = resp["error"].as_str().unwrap_or("unknown error");
            return Err(format!("set_digit_recognition_mode failed: {err}").into());
        }
        Ok(())
    }

    /// Select the complete-number CNN-CTC reader for battle HUD values.
    pub fn set_sequence_recognition_mode(&mut self, mode: &str) -> Result<(), CvError> {
        let req = request(
            SidecarCommand::SetSequenceRecognitionMode,
            serde_json::json!({ "mode": mode }),
        )?;
        let resp = self.send_recv(&req)?;
        if !resp["ok"].as_bool().unwrap_or(false) {
            let err = resp["error"].as_str().unwrap_or("unknown error");
            return Err(format!("set_sequence_recognition_mode failed: {err}").into());
        }
        Ok(())
    }

    /// Stop the scrcpy server / decoder thread. Safe to call if not started.
    pub fn stop_stream(&mut self) -> Result<(), CvError> {
        let req = request(SidecarCommand::StopStream, serde_json::json!({}))?;
        let resp = self.send_recv(&req)?;
        if resp["running"].as_bool() == Some(false) {
            self.stream = None;
        }
        if !resp["ok"].as_bool().unwrap_or(false) {
            let err = resp["error"].as_str().unwrap_or("unknown error");
            return Err(format!("stop_stream failed: {err}").into());
        }
        self.stream = None;
        Ok(())
    }

    /// Release the disposable RapidOCR/ONNX worker without stopping the
    /// lightweight mash-cv process. Safe to call before OCR was initialized.
    pub fn release_ocr(&mut self) -> Result<(), CvError> {
        let req = request(SidecarCommand::ReleaseOcr, serde_json::json!({}))?;
        let resp = self.send_recv(&req)?;
        if !resp["ok"].as_bool().unwrap_or(false) {
            let err = resp["error"].as_str().unwrap_or("unknown error");
            return Err(format!("release_ocr failed: {err}").into());
        }
        Ok(())
    }

    /// Stop device I/O. The OCR worker has its own idle reap timer, so short
    /// transitions between navigation and support selection can reuse it.
    pub fn prepare_for_cache(&mut self) -> Result<(), CvError> {
        self.detection_screens = None;
        self.diagnostic_enabled = false;
        self.stop_stream()
    }

    /// Return the (width, height) of the live stream, if one was started.
    pub fn stream_size(&self) -> Option<(u32, u32)> {
        self.stream.as_ref().map(|stream| stream.size)
    }

    /// Return the latest decoded frame as a JPEG byte buffer. ``wait_seconds``
    /// is the maximum time the sidecar will block waiting for a fresh frame
    /// (0 = return immediately if none is cached).
    pub fn get_frame_jpeg(&mut self, wait_seconds: f64) -> Result<Vec<u8>, CvError> {
        let (b64, _, _) = self.get_frame_jpeg_base64(wait_seconds)?;
        Ok(base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("invalid base64 in jpegB64: {e}"))?)
    }

    pub(crate) fn stream_frame_id(&self) -> Option<u64> {
        self.stream.as_ref().and_then(|s| s.last_frame_id)
    }

    /// Only chapter navigation can opt in to a smaller detector on worker timeout.
    /// Cost, modal and quest-card reads use the normal ocr_region operation.
    pub(crate) fn ocr_chapter_map(
        &mut self,
        frame: &Path,
        region: super::NormRect,
    ) -> CvResult<Vec<super::OcrFragment>> {
        let req = request(
            SidecarCommand::OcrRegion,
            serde_json::json!({"imagePath": frame, "region": region, "chapterMap": true}),
        )?;
        let resp = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        if let Some(error) = resp["error"].as_str() {
            return Err(error.into());
        }
        Ok(serde_json::from_value::<super::OcrRegionResult>(resp)
            .map_err(|e| format!("invalid ocr_region response: {e}"))?
            .fragments)
    }

    pub(crate) fn sample_skill_state(
        &mut self,
        slot: Option<super::NormRect>,
    ) -> CvResult<Option<SkillStateSample>> {
        use crate::runner::{
            BATTLE_ACTION_MENU_ELEMENT, BATTLE_SCREEN, SKILL_USE_CONFIRM_REGION,
            SKILL_USE_DIALOG_REGION, SKILL_USE_DIALOG_TEMPLATE, SKILL_USE_DIALOG_THRESHOLD,
        };

        let req = request(
            SidecarCommand::SampleSkillState,
            serde_json::json!({
                "waitSeconds": 0.06,
                "afterFrameId": self.stream_frame_id(),
                "slotRegion": slot,
                "dialogTemplate": SKILL_USE_DIALOG_TEMPLATE,
                "dialogRegion": SKILL_USE_DIALOG_REGION,
                "dialogThreshold": SKILL_USE_DIALOG_THRESHOLD,
                "confirmRegion": SKILL_USE_CONFIRM_REGION,
                "menuScreen": BATTLE_SCREEN,
                "menuElement": BATTLE_ACTION_MENU_ELEMENT,
            }),
        )?;
        let resp = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        self.read_skill_state(resp)
    }

    fn read_skill_state(&mut self, resp: serde_json::Value) -> CvResult<Option<SkillStateSample>> {
        if resp["streamAlive"] == false {
            self.stream = None;
            return Err("sample_skill_state: scrcpy stream is dead".into());
        }
        if resp["streamAlive"] == true && resp["ok"] == false {
            // Live stream warmup or an inconclusive read. Keep polling without
            // treating missing evidence as an actionable HUD.
            return Ok(None);
        }
        Self::require_success(&resp, "sample_skill_state")?;
        let sample: SkillStateSample = serde_json::from_value(resp)
            .map_err(|error| format!("invalid skill sample: {error}"))?;
        if let Some(stream) = self.stream.as_mut() {
            stream.last_frame_id = Some(sample.frame_id);
        }
        Ok(Some(sample))
    }

    pub(crate) fn probe_battle_ready(&mut self) -> CvResult<(bool, bool)> {
        let req = request(SidecarCommand::ProbeBattleReady, serde_json::json!({}))?;
        let resp = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        Self::require_success(&resp, "probe_battle_ready")?;
        Ok((
            resp["attackFound"].as_bool().ok_or("missing attackFound")?,
            resp["menuFound"].as_bool().ok_or("missing menuFound")?,
        ))
    }

    #[cfg(test)]
    pub(crate) fn scripted_stream(
        reply: impl FnMut(&serde_json::Value) -> CvResult<serde_json::Value> + Send + Sync + 'static,
    ) -> Self {
        let mut cv = Self::scripted(reply);
        cv.stream = Some(StreamSession {
            size: (1920, 1080),
            device: None,
            control_mode: TouchControlMode::default(),
            control: None,
            last_frame_id: None,
        });
        cv
    }

    pub(crate) fn verify_confirmation_head(
        &mut self,
        after: u64,
        screen: super::Screen,
        slider: Option<&str>,
        regions: &[super::NormRect],
        baseline: &[f64],
    ) -> Result<u64, ConfirmFailure> {
        if !self.is_healthy() || self.stream_frame_id() != Some(after) {
            return Err("回复确认视频会话已变化".into());
        }
        let req = request(
            SidecarCommand::VerifyConfirmation,
            serde_json::json!({
                "afterFrameId": after, "screen": screen.to_string(), "apSliderTemplate": slider,
                "screenNames": self.detection_screens, "regions": regions, "baseline": baseline,
            }),
        )?;
        let reply = self.send_recv(&req)?;
        if reply["ok"] == false
            && reply["error"] == "stale confirmation"
            && reply["reason"] == "frame_unstable"
        {
            return Err(ConfirmFailure::FrameUnstable);
        }
        let id = reply["frameId"]
            .as_u64()
            .filter(|id| *id >= after && reply["ok"] == true && reply.get("error").is_none())
            .ok_or("解码器未确认最新画面")?;
        self.stream.as_mut().ok_or("视频流已关闭")?.last_frame_id = Some(id);
        Ok(id)
    }

    pub(crate) fn freeze_stream_frame(
        &mut self,
        path: Option<&Path>,
        wait: f64,
        require_newer: bool,
    ) -> Result<StreamFrameSaveOutcome, CvError> {
        let after = self
            .stream
            .as_ref()
            .and_then(|s| s.last_frame_id)
            .filter(|_| require_newer);
        self.freeze_frame_after(path, wait, after, require_newer)
    }

    fn freeze_frame_after(
        &mut self,
        path: Option<&Path>,
        wait: f64,
        after: Option<u64>,
        require_newer: bool,
    ) -> Result<StreamFrameSaveOutcome, CvError> {
        let req = request(
            SidecarCommand::FreezeStreamFrame,
            serde_json::json!({
                "waitSeconds": wait, "afterFrameId": after, "requireNewer":require_newer,
            }),
        )?;
        let result = self.send_recv(&req);
        let resp = match result {
            Ok(resp) => resp,
            Err(error) => {
                // A lost reply can still have pinned the Python frame.
                self.clear_frozen_frame();
                return Err(error);
            }
        };
        if resp["ok"] != true {
            if require_newer && unchanged_frozen_frame(&resp) {
                return Ok(StreamFrameSaveOutcome::StaticScreenNoNewerFrame);
            }
            return Ok(StreamFrameSaveOutcome::StreamDead(
                resp["error"]
                    .as_str()
                    .unwrap_or("stream unavailable")
                    .into(),
            ));
        }
        let id = resp["frameId"].as_u64().unwrap_or(0);
        let size = (
            resp["width"].as_u64().unwrap_or(0) as u32,
            resp["height"].as_u64().unwrap_or(0) as u32,
        );
        if resp["streamAlive"] != true || id <= after.unwrap_or(0) || size.0 == 0 || size.1 == 0 {
            self.clear_frozen_frame();
            return Err("invalid frozen stream frame".into());
        }
        if let Some(stream) = &mut self.stream {
            stream.last_frame_id = Some(id);
        }
        self.frozen_path = path.map(Path::to_owned);
        Ok(StreamFrameSaveOutcome::Saved { size })
    }

    pub(crate) fn read_frozen<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> T {
        struct FrozenFrame<'a>(&'a mut SidecarClient);
        impl Drop for FrozenFrame<'_> {
            fn drop(&mut self) {
                self.0.clear_frozen_frame();
            }
        }
        let guard = FrozenFrame(self);
        read(guard.0)
    }

    pub(crate) fn read_live_snapshot<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, CvError>,
    ) -> Result<T, CvError> {
        self.read_live_snapshot_after(None, read)
    }

    pub(crate) fn read_live_snapshot_after<T>(
        &mut self,
        after: Option<u64>,
        read: impl FnOnce(&mut Self) -> Result<T, CvError>,
    ) -> Result<T, CvError> {
        self.read_snapshot_with_wait(after, 0.45, read)
    }

    /// Sample the decoder head immediately after input, without waiting
    /// for another frame or running OCR on the baseline.
    pub(crate) fn sample_live_frame_id(&mut self) -> CvResult<u64> {
        self.read_snapshot_with_wait(None, 0., |cv| {
            cv.stream_frame_id()
                .ok_or_else(|| "视频流帧号不可用".into())
        })
    }

    fn read_snapshot_with_wait<T>(
        &mut self,
        after: Option<u64>,
        wait: f64,
        read: impl FnOnce(&mut Self) -> CvResult<T>,
    ) -> CvResult<T> {
        if !self.is_healthy() {
            return Err("识别进程不可用，无法读取快照".into());
        }
        // Keep the post-input baseline across polls. Detection or a pin
        // lookup may already have seen the first usable, now static frame.
        if after.is_some_and(|id| self.stream_frame_id().is_none_or(|last| last < id)) {
            return Err("助战视频流已变化".into());
        }
        match self.freeze_frame_after(None, wait, after, after.is_some())? {
            StreamFrameSaveOutcome::Saved { .. } => {
                // Drop still clears the frame on error. Preserve the original
                // typed failure even if cleanup also poisons the client.
                let result = self.read_frozen(read)?;
                if !self.is_healthy() {
                    return Err("释放助战快照失败".into());
                }
                Ok(result)
            }
            StreamFrameSaveOutcome::StreamDead(reason) => Err(reason.into()),
            StreamFrameSaveOutcome::StaticScreenNoNewerFrame => Err("没有可用助战快照".into()),
        }
    }

    pub(crate) fn clear_frozen_frame(&mut self) {
        self.frozen_path = None;
        let cleared = request(SidecarCommand::ClearFrozenFrame, serde_json::json!({}))
            .map_err(CvError::from)
            .and_then(|req| self.send_recv(&req))
            .is_ok_and(|reply| reply["ok"] == true);
        // Never return a client potentially holding stale pixels to the pool.
        if !cleared {
            self.healthy = false;
        }
    }

    /// Save the latest live decoded stream frame directly as a lossless PNG to
    /// `output_path` without transferring megabytes of base64 over stdio.
    ///
    /// Enforces stream liveness (`requireLive: true`) and optionally requires a
    /// frame strictly newer than the last captured `frameId` (`require_newer`),
    /// always returning the exact encoded snapshot dimensions.
    pub(crate) fn save_stream_frame_png_checked(
        &mut self,
        output_path: &Path,
        wait_seconds: f64,
        require_newer: bool,
    ) -> Result<StreamFrameSaveOutcome, CvError> {
        let mut payload = serde_json::json!({
            "format": "png",
            "waitSeconds": wait_seconds,
            "requireLive": true,
            "outputPath": output_path.to_string_lossy(),
        });
        if require_newer {
            if let Some(prev_id) = self.stream.as_ref().and_then(|s| s.last_frame_id) {
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert("afterFrameId".into(), serde_json::json!(prev_id));
                }
            }
        }
        let req = request(SidecarCommand::GetFrame, payload)?;
        let resp = self.send_recv(&req)?;
        if resp["streamAlive"] == false || !resp["ok"].as_bool().unwrap_or(false) {
            let err = resp["error"]
                .as_str()
                .unwrap_or("unknown error")
                .to_string();
            let stream_alive = resp["streamAlive"].as_bool();
            if require_newer && stream_alive == Some(true) {
                return Ok(StreamFrameSaveOutcome::StaticScreenNoNewerFrame);
            }
            if stream_alive == Some(false) || err.contains("stream not started") {
                self.stream = None;
            }
            return Ok(StreamFrameSaveOutcome::StreamDead(err));
        }
        if let (Some(stream), Some(frame_id)) = (self.stream.as_mut(), resp["frameId"].as_u64()) {
            stream.last_frame_id = Some(frame_id);
        }
        let width = resp["width"].as_u64().unwrap_or(0) as u32;
        let height = resp["height"].as_u64().unwrap_or(0) as u32;
        if resp["written"].as_bool() == Some(true) {
            if width == 0 || height == 0 {
                return Err("get_frame returned invalid dimensions".into());
            }
            return Ok(StreamFrameSaveOutcome::Saved {
                size: (width, height),
            });
        }
        let b64 = resp["pngB64"]
            .as_str()
            .ok_or_else(|| "get_frame missing pngB64".to_string())?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("invalid base64 in pngB64: {e}"))?;
        let size = png::Decoder::new(bytes.as_slice())
            .read_info()
            .map_err(|e| format!("failed to decode stream frame dimensions: {e}"))?
            .info()
            .size();
        std::fs::write(output_path, &bytes)
            .map_err(|e| format!("failed to write stream frame: {e}"))?;
        Ok(StreamFrameSaveOutcome::Saved { size })
    }

    /// Return the latest decoded frame as a lossless PNG byte buffer.
    pub fn get_frame_png(&mut self, wait_seconds: f64) -> Result<Vec<u8>, CvError> {
        let req = request(
            SidecarCommand::GetFrame,
            serde_json::json!({
                "format": "png",
                "waitSeconds": wait_seconds,
            }),
        )?;
        let resp = self.send_recv(&req)?;
        if !resp["ok"].as_bool().unwrap_or(false) {
            let err = resp["error"].as_str().unwrap_or("unknown error");
            return Err(format!("get_frame failed: {err}").into());
        }
        let b64 = resp["pngB64"]
            .as_str()
            .ok_or_else(|| "get_frame missing pngB64".to_string())?;
        Ok(base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("invalid base64 in pngB64: {e}"))?)
    }

    pub(super) fn observe_frame_status(&mut self, resp: &serde_json::Value) {
        self.frame_black = resp["frameBlack"].as_bool().unwrap_or(false);
        self.black_frame_duration_ms = if self.frame_black {
            resp["blackFrameDurationMs"].as_u64().unwrap_or(0)
        } else {
            0
        };
    }

    /// Return the latest decoded frame as base64 JPEG plus frame dimensions.
    pub fn get_frame_jpeg_base64(
        &mut self,
        wait_seconds: f64,
    ) -> Result<(String, u32, u32), CvError> {
        let req = request(
            SidecarCommand::GetFrame,
            serde_json::json!({
                "waitSeconds": wait_seconds,
            }),
        )?;
        let resp = self.send_recv(&req)?;
        if !resp["ok"].as_bool().unwrap_or(false) {
            let err = resp["error"].as_str().unwrap_or("unknown error");
            return Err(format!("get_frame failed: {err}").into());
        }
        let b64 = resp["jpegB64"]
            .as_str()
            .ok_or_else(|| "get_frame missing jpegB64".to_string())?;
        let width = resp["width"].as_u64().unwrap_or(0) as u32;
        let height = resp["height"].as_u64().unwrap_or(0) as u32;
        self.observe_frame_status(&resp);
        if let Some(stream) = self.stream.as_mut().filter(|_| width > 0 && height > 0) {
            stream.size = (width, height);
        }
        Ok((b64.to_string(), width, height))
    }

    /// Tell the sidecar to exit.
    pub fn shutdown(&mut self) {
        // Best-effort: ask the device-side scrcpy server to exit cleanly
        // before we kill the host process. Without this, abruptly killing the
        // sidecar mid-stream relies on scrcpy's `cleanup=true` to GC the
        // server -- which works most of the time but occasionally leaves a
        // zombie `app_process` on the device.
        if self.stream.is_some() {
            if let Err(e) = self.stop_stream() {
                eprintln!("[mash-cv] stop_stream during shutdown failed: {e}");
            }
        }
        if let Some(mut child) = self
            .transport
            .lock()
            .ok()
            .and_then(|mut transport| transport.child.take())
        {
            let req = request(SidecarCommand::Quit, serde_json::json!({}))
                .expect("empty sidecar quit request must serialize");
            let mut line = req.to_string();
            line.push('\n');
            let _ = child.write(line.as_bytes());
            std::thread::sleep(Duration::from_millis(150));
            let _ = child.kill();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleReapStep {
    Evicted,
    Reschedule(Duration),
    Done,
}

/// Evaluate whether the cached sidecar owned by `watcher_id` has been idle for
/// `idle_timeout` without an active stream. Always shuts down evicted clients
/// outside the cache lock.
fn step_idle_hibernation(
    cache: &Mutex<Option<SidecarClient>>,
    watcher_id: u64,
    idle_timeout: Duration,
) -> IdleReapStep {
    let mut evicted = None;
    let step = {
        let mut guard = cache.lock_or_recover();
        let Some(client) = guard.as_ref() else {
            return IdleReapStep::Done;
        };
        if client.hibernation_watcher_id.load(Ordering::Acquire) != watcher_id {
            return IdleReapStep::Done;
        }
        if client.stream_size().is_some() {
            // Active stream: stop watching until disconnect re-arms hibernation.
            return IdleReapStep::Done;
        }
        let elapsed = client.idle_elapsed();
        if elapsed >= idle_timeout {
            evicted = guard.take();
            IdleReapStep::Evicted
        } else {
            IdleReapStep::Reschedule(idle_timeout.saturating_sub(elapsed))
        }
    };
    if let Some(client) = evicted {
        eprintln!("[mash-cv] hibernating idle cached sidecar after inactivity timeout");
        drop(client);
        crate::commands::catalog::evict_idle_catalogs();
    }
    step
}

/// Arm (or re-arm) a self-rescheduling idle hibernation watcher for whichever
/// healthy, stream-less client currently resides in `cache`.
///
/// Covers:
/// - Runner / CN workflows returning a client to cache;
/// - In-place cached debug commands extending activity via `touch_activity()`;
/// - `debug_stream_disconnect` / `stop_debug_stream` turning a live stream idle.
pub(crate) fn arm_idle_hibernation(
    cache: &Arc<Mutex<Option<SidecarClient>>>,
    idle_timeout: Duration,
) {
    if idle_timeout.is_zero() {
        return;
    }
    let watcher_id = {
        let guard = cache.lock_or_recover();
        let Some(client) = guard.as_ref() else {
            return;
        };
        if !client.is_healthy() || client.stream_size().is_some() {
            return;
        }
        client.touch_activity();
        client.claim_hibernation_watcher()
    };
    let weak_cache = Arc::downgrade(cache);
    let task = async move {
        let mut wait = idle_timeout;
        loop {
            tokio::time::sleep(wait).await;
            let Some(strong) = weak_cache.upgrade() else {
                break;
            };
            let outcome = tokio::task::spawn_blocking(move || {
                step_idle_hibernation(&strong, watcher_id, idle_timeout)
            })
            .await
            .unwrap_or(IdleReapStep::Done);
            match outcome {
                IdleReapStep::Reschedule(remaining) => {
                    wait = remaining.max(Duration::from_millis(50));
                }
                IdleReapStep::Evicted | IdleReapStep::Done => break,
            }
        }
    };
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(task);
    } else {
        tauri::async_runtime::spawn(task);
    }
}

/// Evict and shut down a cached idle sidecar ONLY when its monotonic
/// `idle_token` still matches `expected_token` and no live stream is active.
/// Always drops/shuts down the process outside the cache lock.
#[cfg(test)]
pub(crate) fn reap_cached_sidecar_if_idle(
    cache: &Mutex<Option<SidecarClient>>,
    expected_token: u64,
) -> bool {
    let evicted = {
        let mut guard = cache.lock_or_recover();
        let should_evict = guard
            .as_ref()
            .is_some_and(|client| client.idle_token() == expected_token && client.stream_size().is_none());
        if should_evict {
            guard.take()
        } else {
            None
        }
    };
    if let Some(client) = evicted {
        eprintln!("[mash-cv] hibernating idle cached sidecar after inactivity timeout");
        drop(client);
        true
    } else {
        false
    }
}

fn validate_stream_display(response: &serde_json::Value, display_id: u32) -> Result<(), String> {
    // Old CV code only captures display 0. Never let it silently pair a
    // desktop frame with touches bound to a secondary game display.
    let captured = response
        .get("displayId")
        .and_then(serde_json::Value::as_u64);
    if captured == Some(u64::from(display_id)) || (display_id == 0 && captured.is_none()) {
        Ok(())
    } else {
        Err(format!(
            "视频流未确认目标显示屏 {display_id}，请更新 CV 代码后重试"
        ))
    }
}

impl Drop for SidecarClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests;
