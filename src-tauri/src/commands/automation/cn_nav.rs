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
    story_optional_feature_prompt_cancel_button, CnStoryModalVerdict,
    STORY_INFO_MODAL_BUTTON_AREA, STORY_INFO_MODAL_TITLE_AREA,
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

const STREAM_CAPTURE_WAIT_SECS: f64 = 1.5;
const FRESH_STREAM_CAPTURE_WAIT_SECS: f64 = 0.45;

pub(crate) fn normalize_cjk_ocr_variants(text: &str) -> String {
    text.chars()
        .map(cjk_variants::normalize_cjk_ocr_variant)
        .collect()
}

pub(crate) fn canonical_alnum(text: &str) -> String {
    text.chars()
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
    observe_core(app, cv, device, cancel, check_observation, |cv| {
        cancel.check()?;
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
                        let tap_size = input_size_for_taps(device.cached_screen_size(), size);
                        read_only(cv, frame, tap_size)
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
        read_only(
            cv,
            frame,
            input_size_for_taps(device.cached_screen_size(), decoded),
        )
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
    if cv.stream_size().is_some() {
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
    let bytes = device.screenshot_png()?;
    let size = png::Decoder::new(bytes.as_slice())
        .read_info()
        .map_err(|e| e.to_string())?
        .info()
        .size();
    std::fs::write(frame, &bytes).map_err(|e| e.to_string())?;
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
    /// Safe optional non-spending feature prompt (e.g. calendar reminder opt-in) left-`取消`.
    DismissOptionalCancel(Point),
    /// No actionable modal present.
    None,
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
            return CnModalDecision::DismissStrategyTip(point);
        }
        CnStoryModalVerdict::SafeInfoClose(point) => {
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
    if let Some(point) =
        story_optional_feature_prompt_cancel_button(title_fragments, left_button_fragments)
    {
        return CnModalDecision::DismissOptionalCancel(point);
    }
    CnModalDecision::None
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
    let decision = arbitrate_cn_modal_from_unified(screen, &unified);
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

    /// Hard architectural guard (S2): every CN automation production module must
    /// capture frames through `cn_nav` (stream-first with ADB fallback) rather than
    /// calling raw `device.screenshot_png()` directly.
    #[test]
    fn cn_automation_uses_unified_capture_frame_not_raw_screenshot_png() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/commands/automation");
        let mut scanned = 0usize;
        let mut violations = Vec::new();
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
                let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                if !rel.starts_with("cn_") || rel == "cn_nav.rs" {
                    continue;
                }
                if rel.ends_with("/tests.rs") || rel.ends_with("_tests.rs") {
                    continue;
                }
                *scanned += 1;
                let content = std::fs::read_to_string(&path).unwrap();
                let prod_part = content.split("#[cfg(test)]").next().unwrap_or(&content);
                for (idx, line) in prod_part.lines().enumerate() {
                    let code = line.split("//").next().unwrap_or("");
                    if code.contains("screenshot_png(") {
                        violations.push(format!("{rel}:{}", idx + 1));
                    }
                }
            }
        }
        visit(&dir, &dir, &mut scanned, &mut violations);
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
