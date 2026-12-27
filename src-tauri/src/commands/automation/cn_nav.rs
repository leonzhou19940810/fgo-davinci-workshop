//! Unified CN automation navigation primitives:
//! - Cached `SidecarClient` borrowing with cancelable best-effort scrcpy stream
//!   startup, profile-managed bounded auto-recovery (3 restarts / 10 min), and
//!   3-minute idle hibernation.
//! - Stream-first observation (one pinned BGR snapshot per read-only closure) with
//!   liveness + `afterFrameId` fresh-frame enforcement and seamless ADB fallback.
//! - Humanized tap-and-refresh and total-order `ModalArbiter` (`probe_cn_modal` /
//!   `arbitrate_cn_modal`) shared across chapter navigation, startup recovery,
//!   and story phase loops.

use super::{
    adb, debug, input_size_for_taps, resolve_scrcpy_jar, spawn_configured_sidecar,
    take_or_spawn_sidecar, Server,
};
use crate::device_operation::OperationCancellation;
use crate::operation_log::{self, DebugSource};
use crate::runner::{
    classify_cn_story_modal, contains_ap_recovery_prompt, contains_explicit_revive_prompt,
    CnStoryModalVerdict, STORY_INFO_MODAL_BUTTON_AREA, STORY_INFO_MODAL_TITLE_AREA,
};
use crate::screen::{
    NormRect, OcrFragment, Point, Screen, SidecarClient, SidecarRecoveryState,
    StreamFrameSaveOutcome,
};
use crate::sync_util::MutexExt;
use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod cjk_variants;
pub(crate) mod modal_registry;

const STREAM_CAPTURE_WAIT_SECS: f64 = 1.5;
const FRESH_STREAM_CAPTURE_WAIT_SECS: f64 = 0.45;

pub(crate) fn normalize_cjk_ocr_variants(text: &str) -> String {
    text.chars()
        .map(cjk_variants::normalize_cjk_ocr_variant)
        .collect()
}

pub(crate) fn fold_full_width(c: char) -> char {
    match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap(),
        '\u{3000}' => ' ',
        _ => c,
    }
}

pub(crate) fn canonical_alnum(text: &str) -> String {
    text.chars()
        .map(fold_full_width)
        .filter(|c| c.is_alphanumeric())
        .map(cjk_variants::normalize_cjk_ocr_variant)
        .collect()
}

pub(crate) fn rect(x: f64, y: f64, w: f64, h: f64) -> NormRect {
    NormRect { x, y, w, h }
}

pub(crate) const STORY_MODAL_BODY_AREA: NormRect = NormRect {
    x: 0.16,
    y: 0.12,
    w: 0.68,
    h: 0.76,
};

pub(crate) const STORY_OPTIONAL_LEFT_BUTTON_AREA: NormRect = NormRect {
    x: 0.20,
    y: 0.70,
    w: 0.30,
    h: 0.16,
};

/// Single bounding box covering `STORY_MODAL_BODY_AREA`, `STORY_INFO_MODAL_TITLE_AREA`,
/// `STORY_INFO_MODAL_BUTTON_AREA`, `STORY_OPTIONAL_LEFT_BUTTON_AREA`,
/// `STORY_AUTO_FORMATION_BUTTON_AREA`, `STORY_DIALOGUE_BODY_AREA`, and the start-confirm
/// button region so modal arbitration runs ONE PP-OCRv6 pass per frame instead of 4+.
pub(crate) const STORY_MODAL_UNIFIED_AREA: NormRect = NormRect {
    x: 0.16,
    y: 0.08,
    w: 0.70,
    h: 0.84,
};

pub(crate) fn fragments_in_rect(fragments: &[OcrFragment], area: NormRect) -> Vec<OcrFragment> {
    fragments
        .iter()
        .filter(|f| {
            let cx = f.region.x + f.region.w * 0.5;
            let cy = f.region.y + f.region.h * 0.5;
            cx >= area.x
                && cx <= area.x + area.w
                && cy >= area.y
                && cy <= area.y + area.h
        })
        .cloned()
        .collect()
}

/// RAII lease borrowing the profile's shared `DebugSidecar` for CN menu/chapter
/// navigation, starting a cancelable best-effort live scrcpy video stream for
/// fast lossless frame capture, and returning healthy clients to the cache with
/// automatic 3-minute idle hibernation on drop.
pub(crate) struct CnSidecarGuard {
    client: Option<SidecarClient>,
    cache: Arc<Mutex<Option<SidecarClient>>>,
}

impl CnSidecarGuard {
    pub(crate) fn acquire(
        app: &crate::ProfileApp,
        device: &adb::Adb,
        cancel: &OperationCancellation,
    ) -> Result<Self, String> {
        let shared = app.state::<debug::DebugSidecar>();
        let cache = shared.0.clone();
        let mut client = take_or_spawn_sidecar(app, &shared, Server::Cn)?;
        try_start_cn_stream(app, &mut client, device, cancel);
        Ok(Self {
            client: Some(client),
            cache,
        })
    }
}

impl Deref for CnSidecarGuard {
    type Target = SidecarClient;
    fn deref(&self) -> &Self::Target {
        self.client
            .as_ref()
            .expect("CnSidecarGuard always holds SidecarClient until Drop")
    }
}

impl DerefMut for CnSidecarGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.client
            .as_mut()
            .expect("CnSidecarGuard always holds SidecarClient until Drop")
    }
}

impl Drop for CnSidecarGuard {
    fn drop(&mut self) {
        if let Some(client) = self.client.take() {
            client.return_to_cache_arc(Some(&self.cache));
        }
    }
}

fn try_start_cn_stream(
    app: &crate::ProfileApp,
    client: &mut SidecarClient,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) {
    if cancel.check().is_err() {
        return;
    }
    if client.stream_matches_device(device.serial(), device.display_id()) {
        return;
    }
    let Some(jar) = resolve_scrcpy_jar(app) else {
        return;
    };
    if !jar.is_file() {
        return;
    }
    if let Err(err) = client.start_stream(app, device, &jar, Some(cancel.cancel_flag())) {
        operation_log::emit_debug(
            app,
            DebugSource::Sidecar,
            format!("[cn_nav] scrcpy 流启动未就绪，自动回退 ADB 截屏: {err}"),
        );
    }
}

/// Replace an unhealthy/crashed sidecar in-place within the profile's managed
/// bounded restart budget (3 restarts per 10 minutes).
pub(crate) fn recover_sidecar_in_place(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<bool, String> {
    if cv.is_healthy() {
        return Ok(false);
    }
    cancel.check()?;
    let attempt = app
        .state::<SidecarRecoveryState>()
        .0
        .lock_or_recover()
        .try_record_restart(Instant::now())?;
    operation_log::emit_debug(
        app,
        DebugSource::Sidecar,
        format!("[cn_nav] CV 进程异常，触发第 {attempt}/3 次有界自愈重启"),
    );
    let mut fresh = spawn_configured_sidecar(app, Server::Cn)?;
    try_start_cn_stream(app, &mut fresh, device, cancel);
    *cv = fresh;
    Ok(true)
}

pub(super) fn observe_with_recovery_core<T>(
    mut is_healthy: impl FnMut() -> bool,
    mut recover: impl FnMut() -> Result<bool, String>,
    check_observation: impl Fn(bool) -> Result<(), String>,
    mut observe: impl FnMut() -> Result<T, String>,
) -> Result<T, String> {
    loop {
        if !is_healthy() {
            check_observation(false)?;
            recover()?;
        }
        let observed = observe();
        // A confirmed refusal survives even if releasing the frozen frame failed.
        check_observation(observed.is_ok())?;
        match observed {
            Ok(value) => return Ok(value),
            Err(err) => {
                if !is_healthy() {
                    recover()?;
                    continue;
                }
                return Err(err);
            }
        }
    }
}

/// Pins only the read-only phase. Inputs and durable receipts stay outside
/// the retry boundary, including when unwinding or losing the sidecar.
pub(crate) fn observe_with_recovery<T>(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    frame: &Path,
    require_newer: bool,
    read_only: impl FnMut(&mut SidecarClient, &Path, (u32, u32)) -> Result<T, String>,
) -> Result<T, String> {
    observe_with_recovery_checked(
        app,
        cv,
        device,
        cancel,
        frame,
        require_newer,
        |_| Ok(()),
        read_only,
    )
}

pub(super) fn observe_with_recovery_checked<T>(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    frame: &Path,
    require_newer: bool,
    check_observation: impl Fn(bool) -> Result<(), String>,
    mut read_only: impl FnMut(&mut SidecarClient, &Path, (u32, u32)) -> Result<T, String>,
) -> Result<T, String> {
    observe_capture_with_recovery(
        app,
        cv,
        device,
        cancel,
        frame,
        require_newer,
        check_observation,
        |cv, frame, capture, _| {
            read_only(
                cv,
                frame,
                input_size_for_taps(device.cached_screen_size(), capture.pixels()),
            )
        },
    )
}

/// Dimensions of the actual frozen image or decoded PNG, before tap mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FrameCapture {
    Scrcpy((u32, u32)),
    Adb((u32, u32)),
}

impl FrameCapture {
    pub(super) fn pixels(self) -> (u32, u32) {
        match self {
            Self::Scrcpy(size) | Self::Adb(size) => size,
        }
    }
}

pub(super) fn observe_capture_with_recovery<T>(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    frame: &Path,
    require_newer: bool,
    check_observation: impl Fn(bool) -> Result<(), String>,
    mut read_only: impl FnMut(&mut SidecarClient, &Path, FrameCapture, bool) -> Result<T, String>,
) -> Result<T, String> {
    let mut restarting = !cv.is_healthy();
    observe_core(app, cv, device, cancel, check_observation, |cv| {
        cancel.check()?;
        // observe_core may re-enter here after a failed freeze OR unfreeze,
        // without returning to the navigation caller's explicit retry loop.
        let recovered = std::mem::replace(&mut restarting, true);
        if cv.stream_matches_device(device.serial(), device.display_id()) {
            let wait = if require_newer {
                FRESH_STREAM_CAPTURE_WAIT_SECS
            } else {
                STREAM_CAPTURE_WAIT_SECS
            };
            match cv.freeze_stream_frame(Some(frame), wait, require_newer) {
                Ok(StreamFrameSaveOutcome::Saved { size }) => {
                    let observed = cv.read_frozen(|cv| {
                        cancel.check()?;
                        read_only(cv, frame, FrameCapture::Scrcpy(size), recovered)
                    });
                    if !cv.is_healthy() {
                        return Err("冻结帧释放失败".into());
                    }
                    return observed;
                }
                Ok(StreamFrameSaveOutcome::StaticScreenNoNewerFrame) => {}
                Ok(StreamFrameSaveOutcome::StreamDead(_)) => {
                    let _ = cv.stop_stream();
                }
                Err(e) if !cv.is_healthy() => return Err(e.to_string()),
                Err(_) => {
                    let _ = cv.stop_stream();
                }
            }
        }
        // Don't encode or wait on the same static/dead stream a second time.
        let decoded = capture_adb_frame(device, frame, cancel)?;
        read_only(cv, frame, FrameCapture::Adb(decoded), recovered)
    })
}

fn observe_core<T>(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    check_observation: impl Fn(bool) -> Result<(), String>,
    mut read: impl FnMut(&mut SidecarClient) -> Result<T, String>,
) -> Result<T, String> {
    let cv_cell = std::cell::RefCell::new(cv);
    observe_with_recovery_core(
        || cv_cell.borrow().is_healthy(),
        || recover_sidecar_in_place(app, &mut cv_cell.borrow_mut(), device, cancel),
        check_observation,
        || read(&mut cv_cell.borrow_mut()),
    )
}

/// Capture one lossless frame and execute a **read-only** CV/OCR observation
/// closure, transparently recovering from mid-run sidecar crashes within the
/// profile's bounded restart budget.
///
/// Only frame capture and `read_only` are retried — previously issued device
/// taps, swipes, and durable transaction receipts are never replayed.
pub(crate) fn observe_file_with_recovery<T>(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    frame: &Path,
    require_newer: bool,
    mut read_only: impl FnMut(&mut SidecarClient, &Path, (u32, u32)) -> Result<T, String>,
) -> Result<T, String> {
    observe_core(
        app,
        cv,
        device,
        cancel,
        |_| Ok(()),
        |cv| {
            let decoded = capture_frame_with_size_mode(cv, device, frame, cancel, require_newer)?;
            read_only(
                cv,
                frame,
                input_size_for_taps(device.cached_screen_size(), decoded),
            )
        },
    )
}

/// Capture one consistent lossless PNG snapshot into `frame`, preferring the
/// live scrcpy memory stream (`save_stream_frame_png_checked`) and seamlessly
/// falling back to ADB `screenshot_png` whenever the stream is dead or
/// `require_newer` sees a static screen.
///
/// Always returns the exact `(width, height)` of the captured snapshot written
/// to `frame`.
pub(crate) fn capture_frame_with_size_mode(
    cv: &mut SidecarClient,
    device: &adb::Adb,
    frame: &Path,
    cancel: &OperationCancellation,
    require_newer: bool,
) -> Result<(u32, u32), String> {
    cancel.check()?;
    if cv.stream_matches_device(device.serial(), device.display_id()) {
        let wait = if require_newer {
            FRESH_STREAM_CAPTURE_WAIT_SECS
        } else {
            STREAM_CAPTURE_WAIT_SECS
        };
        match cv.save_stream_frame_png_checked(frame, wait, require_newer) {
            Ok(StreamFrameSaveOutcome::Saved { size }) if size.0 > 0 && size.1 > 0 => {
                return Ok(size);
            }
            Ok(StreamFrameSaveOutcome::Saved { .. }) => {
                eprintln!("[cn_nav] stream frame returned invalid dimensions; falling back to ADB");
                let _ = cv.stop_stream();
            }
            Ok(StreamFrameSaveOutcome::StaticScreenNoNewerFrame) => {
                // Live stream is still healthy, but Android emitted no surface
                // update after input. Take one ADB frame for guaranteed fresh
                // post-action verification without tearing down the live stream.
            }
            Ok(StreamFrameSaveOutcome::StreamDead(reason)) => {
                eprintln!("[cn_nav] stream dead ({reason}); falling back to ADB");
                if cv.stream_size().is_some() {
                    let _ = cv.stop_stream();
                }
            }
            Err(err) => {
                if !cv.is_healthy() {
                    return Err(err.to_string());
                }
                eprintln!("[cn_nav] stream frame capture failed ({err}); falling back to ADB");
                let _ = cv.stop_stream();
            }
        }
    }
    capture_adb_frame(device, frame, cancel)
}

fn capture_adb_frame(
    device: &adb::Adb,
    frame: &Path,
    cancel: &OperationCancellation,
) -> Result<(u32, u32), String> {
    cancel.check()?;
    write_adb_frame(frame, &device.screenshot_png()?)
}

// Call only after the input has been submitted. The frame last read by OCR
// may be several frames behind the decoder head when the tap reaches the game.
fn refresh_after_input_with<C>(
    cv: &mut C,
    snapshot_head: impl FnOnce(&mut C) -> Option<u64>,
    wait: impl FnOnce() -> Result<(), String>,
    save_newer: impl FnOnce(&mut C) -> Option<u64>,
    capture_adb: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let baseline = snapshot_head(cv);
    wait()?;
    if let Some(after) = baseline {
        if save_newer(cv).is_some_and(|id| id > after) {
            return Ok(());
        }
    }
    capture_adb()
}

pub(super) fn refresh_after_input(
    cv: &mut SidecarClient,
    device: &adb::Adb,
    frame: &Path,
    cancel: &OperationCancellation,
    delay: Duration,
) -> Result<(), String> {
    cancel.check()?;
    refresh_after_input_with(
        cv,
        |cv| {
            // A zero-wait freeze samples the live head and sets last_frame_id
            // for the next get_frame(afterFrameId). Release it before waiting.
            if cv.stream_matches_device(device.serial(), device.display_id())
                && matches!(
                    cv.freeze_stream_frame(None, 0., false),
                    Ok(StreamFrameSaveOutcome::Saved { .. })
                )
            {
                cv.read_frozen(|cv| cv.stream_frame_id())
            } else {
                None
            }
        },
        || {
            cancel.wait(delay);
            cancel.check()
        },
        |cv| match cv.save_stream_frame_png_checked(frame, FRESH_STREAM_CAPTURE_WAIT_SECS, true) {
            Ok(StreamFrameSaveOutcome::Saved { .. }) => cv.stream_frame_id(),
            _ => None,
        },
        || capture_adb_frame(device, frame, cancel).map(|_| ()),
    )?;
    if !cv.is_healthy() {
        return Err("返回终端时画面连接中断".into());
    }
    Ok(())
}

/// Recheck a glyph lost in the encoded stream on the original display PNG.
/// Display lookup and screencap share the caller's remaining observation time.
pub(crate) fn capture_original_frame_until(
    device: &adb::Adb,
    frame: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    deadline: Instant,
) -> Result<(), String> {
    let bytes = device.screenshot_png_until(cancel, deadline)?;
    write_adb_frame(frame, &bytes).map(|_| ())
}

fn write_adb_frame(frame: &Path, bytes: &[u8]) -> Result<(u32, u32), String> {
    let size = png::Decoder::new(bytes)
        .read_info()
        .map_err(|e| e.to_string())?
        .info()
        .size();
    std::fs::write(frame, bytes).map_err(|e| e.to_string())?;
    Ok(size)
}

/// Capture one consistent lossless PNG snapshot into `frame`.
pub(crate) fn capture_frame_with_size(
    cv: &mut SidecarClient,
    device: &adb::Adb,
    frame: &Path,
    cancel: &OperationCancellation,
) -> Result<(u32, u32), String> {
    capture_frame_with_size_mode(cv, device, frame, cancel, false)
}

/// Capture one guaranteed post-action lossless PNG snapshot into `frame`,
/// requiring a strictly newer stream `frameId` or falling back to ADB.
pub(crate) fn capture_fresh_frame_with_size(
    cv: &mut SidecarClient,
    device: &adb::Adb,
    frame: &Path,
    cancel: &OperationCancellation,
) -> Result<(u32, u32), String> {
    capture_frame_with_size_mode(cv, device, frame, cancel, true)
}

/// Capture one consistent lossless PNG snapshot into `frame`.
pub(crate) fn capture_frame(
    cv: &mut SidecarClient,
    device: &adb::Adb,
    frame: &Path,
    cancel: &OperationCancellation,
) -> Result<(), String> {
    capture_frame_with_size(cv, device, frame, cancel).map(|_| ())
}

/// Capture one guaranteed post-action lossless PNG snapshot into `frame`.
pub(crate) fn capture_fresh_frame(
    cv: &mut SidecarClient,
    device: &adb::Adb,
    frame: &Path,
    cancel: &OperationCancellation,
) -> Result<(), String> {
    capture_fresh_frame_with_size(cv, device, frame, cancel).map(|_| ())
}

/// Resolve physical tap dimensions directly from the captured PNG header on
/// disk so tap coordinates always match the exact pixels in `frame` regardless
/// of stream handshake size or ADB fallback transitions.
pub(crate) fn input_size_for_frame(
    device: &adb::Adb,
    frame: &Path,
) -> Result<(u32, u32), String> {
    let file = std::fs::File::open(frame).map_err(|e| e.to_string())?;
    let size = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .map_err(|e| e.to_string())?
        .info()
        .size();
    Ok(input_size_for_taps(device.cached_screen_size(), size))
}

/// Perform a humanized tap (jitter + edge clamping), wait `wait_ms` for UI
/// transition, and capture a strictly fresh post-action frame.
pub(crate) fn tap_and_refresh(
    cv: &mut SidecarClient,
    device: &adb::Adb,
    frame: &Path,
    cancel: &OperationCancellation,
    size: (u32, u32),
    point: Point,
    wait_ms: u64,
) -> Result<(), String> {
    cancel.check()?;
    crate::touch::tap_humanized_with_cv(device, cv, size, point)?;
    if wait_ms > 0 {
        cancel.wait(Duration::from_millis(wait_ms));
    }
    capture_fresh_frame(cv, device, frame, cancel)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CnDangerKind {
    ApRecovery,
    DefeatOrRevive,
}

/// Total-order modal arbitration outcome shared across CN chapter navigation,
/// startup recovery, and story phase loops.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CnModalDecision {
    /// Dangerous AP recovery, spend, or defeat/revive prompt — MUST pause with zero taps.
    PauseDanger { kind: CnDangerKind, reason: String },
    /// Verified single-close pre-battle strategy tip (`攻略提示`).
    DismissStrategyTip(Point),
    /// Verified single-close read-only info modal (`编成限制` / `领取结果` / `新地点开放`).
    DismissInfo {
        point: Point,
        formation_constraint: bool,
    },
    /// Verified non-completion read-only notice from `SAFE_MODAL_REGISTRY`
    /// (e.g. `玩法说明` / `功能介绍` / `活动公告`) — dismisses without marking quest completion.
    DismissSafeNotice(Point),
    /// Safe optional non-spending feature prompt (e.g. calendar reminder opt-in) left-`取消`.
    DismissOptionalCancel(Point),
    /// No actionable modal present.
    None,
}

impl CnModalDecision {
    pub(crate) fn is_safe_dismiss(&self) -> bool {
        matches!(
            self,
            Self::DismissStrategyTip(_)
                | Self::DismissInfo { .. }
                | Self::DismissSafeNotice(_)
                | Self::DismissOptionalCancel(_)
        )
    }
}

/// Pure total-order modal arbiter shared across CN navigation & story flows:
/// 1. Explicit AP recovery (`Screen::APRecovery` or AP recovery wording in body/title) → `PauseDanger(ApRecovery)`.
/// 2. Explicit revive/spend prompts in body/title → `PauseDanger(DefeatOrRevive)`.
/// 3. Verified single-close strategy tips (`攻略提示`) and read-only info modals → `DismissStrategyTip` / `DismissInfo`.
/// 4. Remaining defeat wording without a verified strategy-tip header → `PauseDanger(DefeatOrRevive)`.
/// 5. Safe optional feature prompts (e.g. calendar reminder opt-in) → `DismissOptionalCancel`.
pub(crate) fn arbitrate_cn_modal(
    screen: Option<Screen>,
    body_fragments: &[OcrFragment],
    title_fragments: &[OcrFragment],
    center_button_fragments: &[OcrFragment],
    left_button_fragments: &[OcrFragment],
) -> CnModalDecision {
    if screen == Some(Screen::APRecovery)
        || contains_ap_recovery_prompt(body_fragments)
        || contains_ap_recovery_prompt(title_fragments)
    {
        return CnModalDecision::PauseDanger {
            kind: CnDangerKind::ApRecovery,
            reason: "出现 AP 恢复弹窗，已安全暂停，绝不消耗苹果或圣晶石".into(),
        };
    }
    if contains_explicit_revive_prompt(body_fragments)
        || contains_explicit_revive_prompt(title_fragments)
    {
        return CnModalDecision::PauseDanger {
            kind: CnDangerKind::DefeatOrRevive,
            reason: "检测到战斗败北、续关或资源消耗提示，已安全暂停，绝不消耗圣晶石或令咒".into(),
        };
    }
    match classify_cn_story_modal(body_fragments, title_fragments, center_button_fragments) {
        CnStoryModalVerdict::DangerousPrompt => {
            return CnModalDecision::PauseDanger {
                kind: CnDangerKind::DefeatOrRevive,
                reason: "检测到战斗败北、续关或资源消耗提示，已安全暂停，绝不消耗圣晶石或令咒"
                    .into(),
            };
        }
        CnStoryModalVerdict::SafeStrategyTipClose(point) => {
            if modal_registry::contains_strategy_tip_danger(body_fragments, title_fragments)
                || modal_registry::has_other_action_button(center_button_fragments, "关闭")
            {
                return CnModalDecision::None;
            }
            return CnModalDecision::DismissStrategyTip(point);
        }
        CnStoryModalVerdict::SafeInfoClose(point) => {
            // Verified reward receipts (`领取结果` etc.) stay on `DismissInfo` with
            // explicit-spend danger veto (`消耗`/`使用圣晶石`/`使用令咒` etc.).
            if modal_registry::is_verified_reward_receipt_header(title_fragments) {
                if modal_registry::contains_reward_receipt_danger(body_fragments, title_fragments)
                    || modal_registry::has_other_action_button(center_button_fragments, "关闭")
                {
                    return CnModalDecision::None;
                }
                return CnModalDecision::DismissInfo {
                    point,
                    formation_constraint: false,
                };
            }
            // Registered non-completion notices (`玩法说明`/`活动公告` etc.) take
            // precedence over generic legacy info matching so overlapping words like
            // `注意`/`关卡` never hijack them into `DismissInfo` (`completion_seen`)
            // or bypass CJK-normalized dual-button rejection.
            if modal_registry::matches_registered_safe_notice_text(body_fragments, title_fragments) {
                return match modal_registry::evaluate_registered_safe_modals(
                    body_fragments,
                    title_fragments,
                    center_button_fragments,
                    left_button_fragments,
                ) {
                    Some(matched)
                        if matched.action == modal_registry::SafeModalAction::DismissSafeNotice =>
                    {
                        CnModalDecision::DismissSafeNotice(matched.point)
                    }
                    _ => CnModalDecision::None,
                };
            }
            if modal_registry::contains_global_modal_danger(body_fragments, title_fragments)
                || modal_registry::has_other_action_button(center_button_fragments, "关闭")
            {
                return CnModalDecision::None;
            }
            let formation_constraint = title_fragments.iter().any(|f| {
                f.ocr_confidence >= 0.85
                    && (f.text.contains("编成条件")
                        || f.text.contains("编成限制")
                        || f.text.contains("攻略提示"))
            });
            return CnModalDecision::DismissInfo {
                point,
                formation_constraint,
            };
        }
        CnStoryModalVerdict::None => {}
    }
    if let Some(matched) = modal_registry::evaluate_registered_safe_modals(
        body_fragments,
        title_fragments,
        center_button_fragments,
        left_button_fragments,
    ) {
        return match matched.action {
            modal_registry::SafeModalAction::DismissSafeNotice => {
                CnModalDecision::DismissSafeNotice(matched.point)
            }
            modal_registry::SafeModalAction::DismissOptionalCancel => {
                CnModalDecision::DismissOptionalCancel(matched.point)
            }
        };
    }
    CnModalDecision::None
}

/// Arbitrate `unified` fragments first; whenever ANY safe dismissal decision is
/// produced, invoke `rescan_all_scores` (which queries RapidOCR at `minScore = 0.0`
/// on the same pinned frame) and re-arbitrate so RapidOCR's default `0.50` filter
/// can never silently drop dimmed/low-confidence danger/cost/revive words before
/// unified safety vetoes evaluate them.
pub(crate) fn resolve_cn_modal_with_safety_rescan(
    screen: Option<Screen>,
    unified_fragments: &[OcrFragment],
    rescan_all_scores: impl FnOnce() -> Result<Vec<OcrFragment>, String>,
) -> Result<CnModalDecision, String> {
    let initial = arbitrate_cn_modal_from_unified(screen, unified_fragments);
    if !initial.is_safe_dismiss() {
        return Ok(initial);
    }
    let full_fragments = rescan_all_scores()?;
    Ok(arbitrate_cn_modal_from_unified(screen, &full_fragments))
}

/// Arbitrate `frame` modals from a single unified OCR pass (`STORY_MODAL_UNIFIED_AREA`),
/// partitioning fragments by center into the exact body, title, center-button, and
/// left-button sub-regions. Returns both the decision and the full unified fragments
/// so callers like `observe_story_frame` can reuse them without extra OCR round-trips.
pub(crate) fn arbitrate_cn_modal_from_unified(
    screen: Option<Screen>,
    unified_fragments: &[OcrFragment],
) -> CnModalDecision {
    let body_rows = fragments_in_rect(unified_fragments, STORY_MODAL_BODY_AREA);
    let title_rows = fragments_in_rect(unified_fragments, STORY_INFO_MODAL_TITLE_AREA);
    let center_btn = fragments_in_rect(unified_fragments, STORY_INFO_MODAL_BUTTON_AREA);
    let left_btn = fragments_in_rect(unified_fragments, STORY_OPTIONAL_LEFT_BUTTON_AREA);
    arbitrate_cn_modal(screen, &body_rows, &title_rows, &center_btn, &left_btn)
}

/// Probe `frame` with the unified `ModalArbiter` using a single OCR pass over
/// `STORY_MODAL_UNIFIED_AREA` and return both the arbitration decision and the
/// captured fragments for downstream reuse on the same snapshot.
pub(crate) fn probe_cn_modal_with_fragments(
    cv: &mut SidecarClient,
    frame: &Path,
    screen_hint: Option<Screen>,
) -> Result<(CnModalDecision, Vec<OcrFragment>), String> {
    let screen = match screen_hint {
        Some(screen) => Some(screen),
        None => cv.detect(Some(frame)).ok(),
    };
    if screen == Some(Screen::APRecovery) {
        return Ok((
            CnModalDecision::PauseDanger {
                kind: CnDangerKind::ApRecovery,
                reason: "出现 AP 恢复弹窗，已安全暂停，绝不消耗苹果或圣晶石".into(),
            },
            Vec::new(),
        ));
    }
    let unified = cv
        .ocr_region(Some(frame), STORY_MODAL_UNIFIED_AREA)
        .map_err(|e| e.to_string())?
        .fragments;
    let decision = resolve_cn_modal_with_safety_rescan(screen, &unified, || {
        cv.ocr_region_with_min_score(Some(frame), STORY_MODAL_UNIFIED_AREA, 0.0)
            .map(|res| res.fragments)
            .map_err(|e| e.to_string())
    })?;
    Ok((decision, unified))
}

/// Probe `frame` with the unified `ModalArbiter` using distinct body, title,
/// center-button, and left-button OCR sub-regions partitioned from one snapshot pass.
/// Never bypasses dangerous AP/revive arbitration when `关闭`/`取消` is absent.
pub(crate) fn probe_cn_modal(
    cv: &mut SidecarClient,
    frame: &Path,
    screen_hint: Option<Screen>,
) -> Result<CnModalDecision, String> {
    probe_cn_modal_with_fragments(cv, frame, screen_hint).map(|(decision, _)| decision)
}

/// Probe `frame` with `ModalArbiter`: returns `Err` on any dangerous AP/revive
/// prompt, dismisses safe info/strategy-tip/calendar prompts (refreshing `frame`
/// and returning `Ok(true)`), or returns `Ok(false)` when no modal is visible.
pub(crate) fn dismiss_safe_cn_modal_if_present(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    size: (u32, u32),
) -> Result<bool, String> {
    match probe_cn_modal(cv, frame, None)? {
        CnModalDecision::PauseDanger { reason, .. } => Err(reason),
        CnModalDecision::DismissStrategyTip(point)
        | CnModalDecision::DismissInfo { point, .. }
        | CnModalDecision::DismissSafeNotice(point)
        | CnModalDecision::DismissOptionalCancel(point) => {
            tap_and_refresh(cv, device, frame, cancel, size, point, 700)?;
            Ok(true)
        }
        CnModalDecision::None => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::SidecarRecoveryBudget;
    use proptest::prelude::*;

    /// Read from the game on 2026-12-27 after the daily reset.
    fn login_bonus() -> Vec<OcrFragment> {
        [
            ("连续登录奖励", 1.0, 0.417, 0.15, 0.178, 0.062),
            ("每日登录时将获得各式奖励作为礼物！", 0.995, 0.351, 0.214, 0.321, 0.039),
            ("连续登录7日即可获得呼符以及★4芙芙！", 0.996, 0.347, 0.253, 0.31, 0.036),
            ("已获得", 0.993, 0.205, 0.356, 0.06, 0.061),
            ("2,000", 0.908, 0.258, 0.393, 0.032, 0.024),
            ("连续第2日", 1.0, 0.355, 0.427, 0.065, 0.029),
            ("武会", 0.415, 0.277, 0.484, 0.022, 0.021),
            ("连续第7日", 1.0, 0.731, 0.583, 0.065, 0.029),
            ("获得了第2日的登录奖励！", 0.983, 0.414, 0.63, 0.173, 0.032),
            ("请在礼物盒中领取。", 1.0, 0.427, 0.67, 0.143, 0.029),
            (
                "一旦连续登录中断，或到达第7日后，将会回到第1日重新开始。",
                1.0,
                0.311,
                0.696,
                0.374,
                0.028,
            ),
            ("关闭", 1.0, 0.466, 0.747, 0.067, 0.068),
            ("a tion", 0.925, 0.518, 0.832, 0.064, 0.019),
        ]
        .into_iter()
        .map(|(text, ocr_confidence, x, y, w, h)| OcrFragment {
            text: text.into(),
            ocr_confidence,
            region: NormRect { x, y, w, h },
        })
        .collect()
    }

    #[test]
    fn the_login_bonus_is_closed_as_a_notice_but_never_with_a_second_choice() {
        let rows = login_bonus();
        let CnModalDecision::DismissSafeNotice(point) =
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &rows)
        else {
            panic!("login bonus not closed");
        };
        assert!((point.x - 0.4995).abs() < 1e-6 && (point.y - 0.781).abs() < 1e-6);
        for (index, text) in [(11, "决定"), (12, "确定"), (8, "消耗圣晶石续关")] {
            let mut other = rows.clone();
            other[index].text = text.into();
            assert!(
                !arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &other).is_safe_dismiss(),
                "{text}"
            );
        }
    }

    #[test]
    fn post_tap_refresh_rejects_a_stalled_frame_decoded_during_ocr() {
        use std::cell::Cell;
        for (next, needs_adb) in [(2, true), (3, false)] {
            let head = Cell::new(1);
            let mut observed = head.get();
            head.set(2); // Frame 2 arrives during OCR, before touch submission.
            let head_at_tap = head.get();
            assert_eq!((observed, head_at_tap), (1, 2));
            let wait_started = Cell::new(false);
            let adb = Cell::new(false);
            refresh_after_input_with(
                &mut observed,
                |last| {
                    assert!(!wait_started.get());
                    *last = head.get();
                    Some(*last)
                },
                || {
                    wait_started.set(true);
                    head.set(next);
                    Ok(())
                },
                |last| {
                    assert!(wait_started.get());
                    assert_eq!(*last, head_at_tap);
                    Some(head.get()) // Even a stale "success" must fall back.
                },
                || {
                    adb.set(true);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(adb.get(), needs_adb);
        }
    }

    fn frag(text: &str, x: f64, y: f64) -> OcrFragment {
        OcrFragment {
            text: text.to_string(),
            region: NormRect {
                x,
                y,
                w: 0.18,
                h: 0.06,
            },
            ocr_confidence: 0.97,
        }
    }

    #[test]
    fn modal_arbiter_enforces_strict_total_order_danger_over_info_and_calendar() {
        let close = vec![frag("关闭", 0.46, 0.80)];
        let cancel = vec![frag("取消", 0.28, 0.78)];

        // Explicit AP recovery ALWAYS dominates even with distinct body/title and no 关闭/取消 button.
        let body_ap = vec![frag("行动力回复", 0.35, 0.42)];
        let title_empty: Vec<OcrFragment> = vec![];
        assert!(matches!(
            arbitrate_cn_modal(Some(Screen::Unknown), &body_ap, &title_empty, &[], &[]),
            CnModalDecision::PauseDanger {
                kind: CnDangerKind::ApRecovery,
                ..
            }
        ));

        // Explicit AP recovery still dominates even if strategy-tip title + close button exist.
        let title_tip = vec![frag("攻略提示", 0.42, 0.12)];
        assert!(matches!(
            arbitrate_cn_modal(Some(Screen::Unknown), &body_ap, &title_tip, &close, &cancel),
            CnModalDecision::PauseDanger {
                kind: CnDangerKind::ApRecovery,
                ..
            }
        ));

        // Clean strategy tip with gimmick text in body + title resolves to DismissStrategyTip.
        let body_tip = vec![frag("8回合未击败视为败北", 0.28, 0.42)];
        assert!(matches!(
            arbitrate_cn_modal(Some(Screen::Unknown), &body_tip, &title_tip, &close, &[]),
            CnModalDecision::DismissStrategyTip(_)
        ));

        // Clean calendar notice with left 取消 resolves to DismissOptionalCancel.
        let calendar = vec![frag("日历提醒订阅功能已实装", 0.30, 0.16)];
        assert!(matches!(
            arbitrate_cn_modal(Some(Screen::Unknown), &calendar, &calendar, &[], &cancel),
            CnModalDecision::DismissOptionalCancel(_)
        ));

        // Single-pass unified modal partitioning matches multi-region arbitration identically.
        let unified_tip = vec![
            frag("攻略提示", 0.42, 0.12),
            frag("8回合未击败视为败北", 0.28, 0.42),
            frag("关闭", 0.46, 0.80),
        ];
        assert!(matches!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &unified_tip),
            CnModalDecision::DismissStrategyTip(_)
        ));
        let unified_ap = vec![
            frag("攻略提示", 0.42, 0.12),
            frag("行动力回复", 0.35, 0.42),
            frag("关闭", 0.46, 0.80),
        ];
        assert!(matches!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &unified_ap),
            CnModalDecision::PauseDanger {
                kind: CnDangerKind::ApRecovery,
                ..
            }
        ));
        let unified_calendar = vec![
            frag("日历提醒订阅功能已实装", 0.30, 0.16),
            frag("取消", 0.26, 0.76),
        ];
        assert!(matches!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &unified_calendar),
            CnModalDecision::DismissOptionalCancel(_)
        ));
    }

    #[test]
    fn observe_with_recovery_retries_only_unhealthy_crashes_and_honors_budget() {
        let mut budget = SidecarRecoveryBudget::new(2, Duration::from_secs(600));
        let now = Instant::now();

        // 1. Healthy domain error must NOT trigger restart.
        let mut restarts = 0usize;
        let domain_err: Result<(), String> = observe_with_recovery_core(
            || true,
            || {
                restarts += 1;
                budget.try_record_restart(now).map(|_| true)
            },
            |_| Ok(()),
            || Err("未找到目标关卡".into()),
        );
        assert_eq!(domain_err.unwrap_err(), "未找到目标关卡");
        assert_eq!(restarts, 0);

        // 2. Mid-run unhealthy crash triggers bounded restart and retries read-only op cleanly.
        let healthy = std::cell::Cell::new(true);
        let mut attempts = 0usize;
        let recovered = observe_with_recovery_core(
            || healthy.get(),
            || {
                restarts += 1;
                budget.try_record_restart(now)?;
                healthy.set(true);
                Ok(true)
            },
            |_| Ok(()),
            || {
                attempts += 1;
                if attempts == 1 {
                    healthy.set(false);
                    Err("failed to write to sidecar: Broken pipe".into())
                } else {
                    Ok("recovered-frame")
                }
            },
        );
        assert_eq!(recovered.unwrap(), "recovered-frame");
        assert_eq!(restarts, 1);
        assert_eq!(attempts, 2);

        // 3. Repeated crashes exhaust the 2-restart budget and abort with circuit-breaker error.
        let exhausted: Result<(), String> = observe_with_recovery_core(
            || healthy.get(),
            || {
                restarts += 1;
                budget.try_record_restart(now)?;
                healthy.set(true);
                Ok(true)
            },
            |_| Ok(()),
            || {
                healthy.set(false);
                Err("sidecar disconnected".into())
            },
        );
        assert!(exhausted.unwrap_err().contains("已熔断停止"));
        assert_eq!(restarts, 3);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        /// P3 (S2 ModalArbiter): APRecovery screen or any explicit AP/revive text
        /// ALWAYS yields `PauseDanger` regardless of safe info/calendar fragments.
        #[test]
        fn prop_p3_modal_arbiter_danger_strictly_dominates_all_safe_dismissals(
            ap_screen in any::<bool>(),
            danger in prop_oneof![
                Just("行动力回复"),
                Just("AP恢复"),
                Just("使用圣晶石"),
                Just("使用令咒"),
                Just("是否续关"),
                Just("是否继续战斗"),
            ],
            safe_title in prop_oneof![
                Just("攻略提示"),
                Just("编成限制"),
                Just("领取结果"),
                Just("日历提醒订阅功能已实装"),
            ],
        ) {
            let screen = if ap_screen { Some(Screen::APRecovery) } else { Some(Screen::Unknown) };
            let title = vec![frag(safe_title, 0.36, 0.12)];
            let body = vec![frag(danger, 0.30, 0.42)];
            let close = vec![frag("关闭", 0.46, 0.80)];
            let cancel = vec![frag("取消", 0.28, 0.78)];
            let decision = arbitrate_cn_modal(screen, &body, &title, &close, &cancel);
            prop_assert!(
                matches!(decision, CnModalDecision::PauseDanger { .. }),
                "expected PauseDanger, got {:?}",
                decision
            );
        }
    }

    #[test]
    fn modal_arbiter_routes_registered_safe_notice_and_vetoes_on_danger() {
        let unified_guide = vec![
            frag("玩法说明", 0.42, 0.14),
            frag("可随时查看规则", 0.34, 0.42),
            frag("关闭", 0.44, 0.78),
        ];
        assert!(matches!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &unified_guide),
            CnModalDecision::DismissSafeNotice(_)
        ));

        // B1: Default 0.50 OCR pass drops a 0.40 danger fragment, then minScore=0.0 rescan vetoes it.
        let mut rescanned = false;
        let decision = resolve_cn_modal_with_safety_rescan(
            Some(Screen::Unknown),
            &unified_guide,
            || {
                rescanned = true;
                let mut full = unified_guide.clone();
                full.push(OcrFragment {
                    text: "消耗圣晶石".into(),
                    region: NormRect {
                        x: 0.34,
                        y: 0.50,
                        w: 0.20,
                        h: 0.06,
                    },
                    ocr_confidence: 0.40,
                });
                Ok(full)
            },
        )
        .unwrap();
        assert!(rescanned, "safe candidate must trigger minScore=0.0 safety rescan");
        assert_eq!(decision, CnModalDecision::None);

        // Non-modal screens MUST NOT incur an extra safety rescan.
        let mut idle_rescanned = false;
        let idle = resolve_cn_modal_with_safety_rescan(Some(Screen::Unknown), &[], || {
            idle_rescanned = true;
            Ok(Vec::new())
        })
        .unwrap();
        assert!(!idle_rescanned);
        assert_eq!(idle, CnModalDecision::None);

        // B2: Calendar opt-in unified through registry rejects Traditional danger markers (`購買`).
        let calendar_with_trad_buy = vec![
            frag("日历提醒订阅功能已实装", 0.30, 0.25),
            frag("購買礼包", 0.32, 0.44),
            frag("取消", 0.28, 0.78),
        ];
        assert_eq!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &calendar_with_trad_buy),
            CnModalDecision::None
        );

        // B2: Legacy SafeInfoClose (`编成限制`) rejects Traditional danger (`購買`) and `是否继续战斗`,
        // while preserving documented exceptions for `攻略提示` (`视为败北`) and `领取结果` (`圣晶石`).
        let info_with_trad_buy = vec![
            frag("编成限制", 0.42, 0.14),
            frag("購買提示", 0.34, 0.42),
            frag("关闭", 0.44, 0.78),
        ];
        assert_eq!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &info_with_trad_buy),
            CnModalDecision::None
        );

        let tip_with_retreat_and_defeat = vec![
            frag("攻略提示", 0.42, 0.14),
            frag("我方全员撤退外特殊条件视为败北", 0.34, 0.42),
            frag("关闭", 0.44, 0.78),
        ];
        // `撤退` rejects the strategy-tip exception, so `败北` escalates all the way to PauseDanger.
        assert!(matches!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &tip_with_retreat_and_defeat),
            CnModalDecision::PauseDanger {
                kind: CnDangerKind::DefeatOrRevive,
                ..
            }
        ));
        let tip_with_trad_buy = vec![
            frag("攻略提示", 0.42, 0.14),
            frag("購買增益道具", 0.34, 0.42),
            frag("关闭", 0.44, 0.78),
        ];
        // Traditional `購買` (missed by Simplified-only legacy list) is vetoed by `contains_strategy_tip_danger`.
        assert_eq!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &tip_with_trad_buy),
            CnModalDecision::None
        );
        let tip_pure_gimmick = vec![
            frag("攻略提示", 0.42, 0.14),
            frag("特定敌人未击破将视为败北", 0.34, 0.42),
            frag("关闭", 0.44, 0.78),
        ];
        assert!(matches!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &tip_pure_gimmick),
            CnModalDecision::DismissStrategyTip(_)
        ));
        let reward_receipt_sq = vec![
            frag("领取结果", 0.42, 0.14),
            frag("获得圣晶石 1 个", 0.34, 0.42),
            frag("关闭", 0.44, 0.78),
        ];
        assert!(matches!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &reward_receipt_sq),
            CnModalDecision::DismissInfo {
                formation_constraint: false,
                ..
            }
        ));
        // Round-2 Blocker 2: `领取结果` allows receiving `圣晶石` but MUST veto explicit spend (`消耗圣晶石`) at 0.40 conf.
        let reward_receipt_spend_low_conf = vec![
            frag("领取结果", 0.42, 0.14),
            OcrFragment {
                text: "消耗圣晶石".into(),
                region: NormRect {
                    x: 0.34,
                    y: 0.42,
                    w: 0.20,
                    h: 0.06,
                },
                ocr_confidence: 0.40,
            },
            frag("关闭", 0.44, 0.78),
        ];
        assert_eq!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &reward_receipt_spend_low_conf),
            CnModalDecision::None
        );

        // Round-2 Blocker 1: `玩法说明` with overlapping legacy keywords (`注意事项`/`关卡`) MUST still classify
        // as `DismissSafeNotice` (never `DismissInfo`), and Traditional dual buttons (`兌換`/`開始`/`決定`) MUST veto.
        let overlapping_guide = vec![
            frag("玩法说明", 0.42, 0.14),
            frag("本关卡注意事项如下", 0.34, 0.42),
            frag("关闭", 0.44, 0.78),
        ];
        assert!(matches!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &overlapping_guide),
            CnModalDecision::DismissSafeNotice(_)
        ));
        for trad_btn in ["兌換", "開始", "決定"] {
            let mut dual = overlapping_guide.clone();
            dual.push(frag(trad_btn, 0.50, 0.78));
            assert_eq!(
                arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &dual),
                CnModalDecision::None,
                "overlapping guide with Traditional button {trad_btn:?} must be vetoed"
            );
        }
        // Legacy non-registered info modal (`新地点开放`) also rejects Traditional dual buttons (`兌換`).
        let legacy_info_trad_dual = vec![
            frag("新地点开放", 0.42, 0.14),
            frag("关闭", 0.38, 0.78),
            frag("兌換", 0.50, 0.78),
        ];
        assert_eq!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &legacy_info_trad_dual),
            CnModalDecision::None
        );

        // B3: `是否继续战斗` at 0.60 conf + `玩法说明` + `关闭` MUST veto; `兌换` dual button MUST veto.
        let mut guide_with_continue_battle = unified_guide.clone();
        guide_with_continue_battle.push(OcrFragment {
            text: "是否继续战斗".into(),
            region: NormRect {
                x: 0.32,
                y: 0.50,
                w: 0.24,
                h: 0.06,
            },
            ocr_confidence: 0.60,
        });
        assert_eq!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &guide_with_continue_battle),
            CnModalDecision::None
        );

        let mut unified_with_high_conf_danger = unified_guide;
        unified_with_high_conf_danger.push(OcrFragment {
            text: "消耗圣晶石".into(),
            region: NormRect {
                x: 0.34,
                y: 0.50,
                w: 0.20,
                h: 0.06,
            },
            ocr_confidence: 0.95,
        });
        assert!(matches!(
            arbitrate_cn_modal_from_unified(Some(Screen::Unknown), &unified_with_high_conf_danger),
            CnModalDecision::PauseDanger {
                kind: CnDangerKind::DefeatOrRevive,
                ..
            }
        ));
    }

    /// Hard architectural guard (S2): every CN automation production module must
    /// capture frames through `cn_nav` (stream-first with ADB fallback) rather than
    /// calling raw `device.screenshot_png()` directly.
    #[test]
    fn cn_automation_uses_unified_capture_frame_not_raw_screenshot_png() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/automation");
        let mut scanned = 0usize;
        let mut violations = Vec::new();
        fn check(path: &Path, rel: &str, violations: &mut Vec<String>) {
            let content = std::fs::read_to_string(path).unwrap();
            let prod_part = content.split("#[cfg(test)]").next().unwrap_or(&content);
            for (idx, line) in prod_part.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                if code.contains("screenshot_png") {
                    violations.push(format!("{rel}:{}", idx + 1));
                }
            }
        }
        fn visit(root: &Path, current: &Path, scanned: &mut usize, violations: &mut Vec<String>) {
            for entry in std::fs::read_dir(current).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if name.starts_with("cn_") || current != root {
                        visit(root, &path, scanned, violations);
                    }
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if !rel.starts_with("cn_") || rel == "cn_nav.rs" {
                    continue;
                }
                if rel.ends_with("/tests.rs") || rel.ends_with("_tests.rs") {
                    continue;
                }
                *scanned += 1;
                check(&path, &rel, violations);
            }
        }
        visit(&dir, &dir, &mut scanned, &mut violations);
        let items = "runner/quest_items.rs";
        check(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("src")
                .join(items),
            items,
            &mut violations,
        );
        assert!(
            scanned >= 10,
            "expected at least 10 CN automation production modules, scanned {scanned}"
        );
        assert!(
            violations.is_empty(),
            "CN automation modules must capture via cn_nav::capture_frame*, not raw screenshot_png(): {violations:?}"
        );
    }
}
