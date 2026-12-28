//! Read the chapter map and its spot listing, and open a spot. Nothing here enters a quest.
use crate::adb;
use crate::commands::automation::input_size_for_taps;
use crate::commands::automation::cn_nav::{
    CnModalDecision, FrameCapture, capture_frame, dismiss_safe_cn_modal_if_present,
    input_size_for_frame, observe_capture_with_recovery, probe_cn_modal,
};
use crate::commands::quest_map::ChapterMap;
use crate::device_operation::OperationCancellation;
use crate::screen::{NormRect, OcrFragment, Point, SidecarClient};
use std::path::Path;
use std::time::{Duration, Instant};
use super::NavError;
use super::readings::{
    ChapterCatalog, ListingPlaque, canonical, chapter_header_text, chapter_matches,
    is_map_hud_zone, listing_plaque, map_spots_confirm_chapter, spot_tap_point, unique_label,
};
use super::routing::{ListingRoute, PanAction, PanPlanner};

// Cover down to y = 0.950 so unobstructed bottom-band spots (e.g. LB5
// Atlantis 起航点 at x≈0.778, y≈0.878) are read directly, while PanPlanner
// filters static HUD corners (bottom-left Master HUD & bottom-right 菜单).
pub(super) const MAP_BODY_AREA: [f64; 4] = [0.025, 0.115, 0.95, 0.835];
const CORE_LISTING_PLAQUE_AREA: [f64; 4] = [0.14, 0.63, 0.27, 0.10];
const WIDE_LISTING_PLAQUE_AREA: [f64; 4] = [0.04, 0.24, 0.44, 0.60];
const LISTING_PLAQUE_AREA: [f64; 4] = [0.11, 0.565, 0.33, 0.215];
pub(super) const BUTTON_AREA: [f64; 4] = [0.01, 0.006, 0.126, 0.106];
// Include x up to 0.97 so the full right-edge orange unread badge (x ~= 0.926..0.958)
// is read cleanly while staying strictly left of the scrollbar (x >= 0.973).
pub(super) const BANNER_AREA: [f64; 4] = [0.5, 0.13, 0.47, 0.82];

pub(super) fn read(cv: &mut SidecarClient, frame: &Path, area: [f64; 4]) -> Result<Vec<OcrFragment>, String> {
    let [x, y, w, h] = area;
    Ok(cv
        .ocr_region(Some(frame), NormRect { x, y, w, h })?
        .fragments)
}

/// The map can need close to 20 seconds after a battle. Until then the screen
/// shows no menu and no text, which navigation takes for an unknown page.
const MAP_RELOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// A refused start logs in again. On 2026-12-27 that took 50 seconds, with
/// loading tips that carry text of their own.
const RELOGIN_TIMEOUT: Duration = Duration::from_secs(150);

#[derive(Default)]
pub(super) struct MapReload {
    relogin: bool,
    readable: u8,
    menu: u8,
    looks: u8,
}

impl MapReload {
    pub(super) fn new(relogin: bool) -> Self {
        Self {
            relogin,
            ..Self::default()
        }
    }

    /// Text without the menu may be a fading result, or a page that navigation
    /// can leave by itself. Only a page that stays is handed over. After a new
    /// login only the terminal counts, and a login bonus may still open on it.
    pub(super) fn over(&mut self, menu: bool, readable: bool, waited: Duration) -> bool {
        self.readable = if readable { self.readable + 1 } else { 0 };
        self.menu = if menu { self.menu + 1 } else { 0 };
        if self.relogin {
            // The bonus can hide both the menu and the title. Look for it now
            // and then, whatever else is readable.
            self.looks += 1;
            return self.menu >= 4 || self.looks >= 8 || waited >= RELOGIN_TIMEOUT;
        }
        menu || self.readable >= 3 || waited >= MAP_RELOAD_TIMEOUT
    }
}

/// Closes only registered read-only notices, such as the login bonus of a new
/// day. A timeout is left to navigation, which says what it sees.
pub(in crate::commands::automation) fn wait_for_map_after_battle(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    relogin: bool,
) -> Result<(), String> {
    let start = Instant::now();
    let mut reload = MapReload::new(relogin);
    let mut closed = 0_u8;
    loop {
        cancel.check()?;
        let mut look = || {
            capture_frame(cv, device, frame, cancel)?;
            if cv
                .find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?
                .found
            {
                return Ok::<_, String>((true, true));
            }
            let text = |rows: Vec<OcrFragment>| {
                rows.iter()
                    .any(|r| r.ocr_confidence >= 0.85 && !r.text.trim().is_empty())
            };
            Ok((
                false,
                text(read(cv, frame, BUTTON_AREA)?)
                    || text(read(cv, frame, [0.47, 0., 0.53, 0.12])?),
            ))
        };
        // One dropped frame or reading says nothing about the page.
        let (menu, readable) = look().unwrap_or((false, false));
        if reload.over(menu, readable, start.elapsed()) {
            cancel.check()?;
            // Navigation repeats this check and reports a dialog it must not close.
            let notice = (menu || readable || relogin)
                && closed < 3
                && input_size_for_frame(device, frame)
                    .and_then(|size| {
                        dismiss_safe_cn_modal_if_present(cv, frame, device, cancel, size)
                    })
                    .unwrap_or(false);
            // A loading tip can stay readable for long. It is not the terminal.
            let loading = relogin && !menu && start.elapsed() < RELOGIN_TIMEOUT;
            if !notice && !loading {
                return cancel.check();
            }
            closed += u8::from(notice);
            reload = MapReload::new(relogin);
        }
        cancel.wait(Duration::from_millis(500));
    }
}

const MAP_OCR_CONTEXT: &str = "章节地图 OCR: ";
const MAP_RETRY_OVERLAY: &str = "复核地图时出现弹窗";
const MAP_RETRY_MODAL_ERROR: &str = "未能确认地图无弹窗";

pub(super) fn map_retry_modal_blocked(error: &str) -> bool {
    error.starts_with(MAP_RETRY_OVERLAY) || error.starts_with(MAP_RETRY_MODAL_ERROR)
}

pub(super) fn read_map(
    cv: &mut SidecarClient,
    frame: &Path,
    cancel: &OperationCancellation,
    area: [f64; 4],
) -> Result<Vec<OcrFragment>, String> {
    cancel.check()?;
    let [x, y, w, h] = area;
    cv.ocr_chapter_map(frame, NormRect { x, y, w, h })
        .map_err(|err| format!("{MAP_OCR_CONTEXT}{err}"))
}

pub(super) fn ocr_timeout(error: &str) -> bool {
    // recv_timeout uses the same prefix for a timeout and a closed channel.
    if let Some((_, reason)) = error.split_once("sidecar response timeout: ") {
        return reason == std::sync::mpsc::RecvTimeoutError::Timeout.to_string();
    }
    if error.contains("sidecar response timeout (waiting for id=") {
        return true;
    }
    let detail = error
        .strip_prefix("sidecar internal error (RuntimeError): ")
        .or_else(|| error.strip_prefix("sidecar internal error (TimeoutError): "))
        .unwrap_or(error);
    let reason = detail
        .strip_prefix("OCR worker failed after retry: ")
        .unwrap_or(detail);
    reason.starts_with("OCR worker did not answer within ")
        || reason.starts_with("OCR worker exhausted ")
}

/// Retry only a failed map read, outside the frozen frame and before any
/// planner decision or input. Modal checks in the same observation are fatal.
pub(super) fn retry_map_frame<T>(
    mut observe: impl FnMut(bool) -> Result<T, String>,
    check_cancel: impl FnOnce() -> Result<(), String>,
) -> Result<T, String> {
    match observe(false) {
        Err(error) if error.strip_prefix(MAP_OCR_CONTEXT).is_some_and(ocr_timeout) => {
            check_cancel()?;
            observe(true)
        }
        result => result,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MapGeometry {
    capture: FrameCapture,
    display: Option<(u32, u32)>,
    control: Option<(u32, u32)>,
}

/// Retain the original mapping even when releasing the frozen frame fails.
#[derive(Default)]
pub(super) struct MapFrames {
    first: Option<MapGeometry>,
}

impl MapFrames {
    pub(super) fn check(
        &mut self,
        capture: FrameCapture,
        control: Option<(u32, u32)>,
        recovered: bool,
        display_size: impl FnOnce(bool) -> Option<(u32, u32)>,
        probe_modal: impl FnOnce() -> Result<CnModalDecision, String>,
    ) -> Result<((u32, u32), bool), String> {
        let retry = recovered || self.first.is_some();
        let display = display_size(retry);
        let current = MapGeometry {
            capture,
            display,
            control,
        };
        if retry && display.is_none() {
            return Err("未能复核当前显示尺寸，请重新定位".into());
        }
        if self.first.is_some_and(|first| first != current) {
            return Err("地图画面或输入映射已变化，请重新定位".into());
        }
        // Even a dismissible overlay can leave the chapter and spot labels
        // visible. A recapture is read-only and must never dismiss it or tap through it.
        if retry {
            let modal = probe_modal().map_err(|err| format!("{MAP_RETRY_MODAL_ERROR}（{err}）"))?;
            match modal {
                CnModalDecision::None => {}
                CnModalDecision::PauseDanger { reason, .. } => {
                    return Err(format!("{MAP_RETRY_OVERLAY}，{reason}"));
                }
                _ => return Err(format!("{MAP_RETRY_OVERLAY}，请处理后重新定位")),
            }
        }
        self.first = Some(current);
        Ok((input_size_for_taps(display, capture.pixels()), retry))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn observe<T>(
        &mut self,
        app: &crate::ProfileApp,
        cv: &mut SidecarClient,
        device: &adb::Adb,
        cancel: &OperationCancellation,
        frame: &Path,
        need_fresh: bool,
        mut read_only: impl FnMut(&mut SidecarClient, &Path, (u32, u32), bool) -> Result<T, String>,
    ) -> Result<T, String> {
        // Unfreeze can fail even after a conclusive geometry, modal or chapter
        // rejection. Preserve that refusal before observe_core tries to recover.
        let refusal = std::cell::Cell::new(None);
        observe_capture_with_recovery(
            app,
            cv,
            device,
            cancel,
            frame,
            need_fresh,
            |_| refusal.take().map_or(Ok(()), Err),
            |cv, frame, capture, recovered| {
                self.check(
                    capture,
                    cv.scrcpy_control(device).map(|control| control.size),
                    recovered,
                    |fresh| {
                        if fresh {
                            device.screen_size()
                        } else {
                            device.cached_screen_size()
                        }
                    },
                    || {
                        cancel.check()?;
                        probe_cn_modal(cv, frame, None)
                    },
                )
                .and_then(|(size, retry)| {
                    cancel.check()?;
                    read_only(cv, frame, size, retry)
                })
                .inspect_err(|err| {
                    if map_retry_modal_blocked(err)
                        || (cv.is_healthy() && !err.starts_with(MAP_OCR_CONTEXT))
                    {
                        refusal.set(Some(err.clone()));
                    }
                })
            },
        )
    }
}

pub(super) fn observe_map_frame<T>(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    frame: &Path,
    need_fresh: bool,
    mut read_only: impl FnMut(&mut SidecarClient, &Path, (u32, u32), bool) -> Result<T, String>,
) -> Result<T, String> {
    let mut frames = MapFrames::default();
    retry_map_frame(
        |retry| {
            frames.observe(
                app,
                cv,
                device,
                cancel,
                frame,
                need_fresh || retry,
                &mut read_only,
            )
        },
        || cancel.check(),
    )
}

// OC3 can leave the only usable anchors above the usual map crop and
// against the right edge. Keep both plaques on one canvas and exclude the
// fixed controls/title from the extra band. Never complete a clipped name.
pub(super) fn read_map_body(
    map: &ChapterMap,
    observe: impl FnOnce([f64; 4]) -> Result<Vec<OcrFragment>, String>,
) -> Result<Vec<OcrFragment>, String> {
    if canonical(&map.war) != "奏章III" {
        return observe(MAP_BODY_AREA);
    }
    let mut rows = observe([0.025, 0.03, 0.975, 0.92])?;
    rows.retain(|row| {
        let r = row.region;
        let x = r.x + r.w / 2.;
        let y = r.y + r.h / 2.;
        x <= 0.975 && (y >= MAP_BODY_AREA[1] || (r.x >= 0.145 && r.x + r.w <= 0.68))
    });
    Ok(rows)
}

fn safe_spot(point: Point) -> bool {
    point.y >= MAP_BODY_AREA[1] && !is_map_hud_zone(point)
}

impl PanPlanner {
    pub(super) fn next_safe(
        &mut self,
        rows: &[OcrFragment],
        map: &ChapterMap,
        spot: &str,
        names: &[String],
        target: (f64, f64),
        unreachable: &str,
    ) -> Result<PanAction, NavError> {
        match self.next(rows, map, spot, names, target, unreachable)? {
            // Check the actual disambiguated plaque. Keep all anchors for
            // the bounded pan, but offer no tap target in the top band.
            PanAction::Found(point) if !safe_spot(point) => {
                self.next(rows, map, spot, &[], target, unreachable)
            }
            action => Ok(action),
        }
    }
}

pub(super) fn read_chapter_header(
    map: &ChapterMap,
    mut observe: impl FnMut([f64; 4]) -> Result<Vec<OcrFragment>, String>,
) -> Result<Vec<OcrFragment>, String> {
    let primary = observe([0.47, 0., 0.53, 0.12])?;
    if chapter_matches(&primary, &map.war, &map.long_name) {
        return Ok(primary);
    }
    // A smaller detection canvas separates the white title from detailed map
    // scenery. Each observation must independently match the official name.
    let narrow = observe([0.65, 0., 0.35, 0.12])?;
    if chapter_matches(&narrow, &map.war, &map.long_name) {
        return Ok(narrow);
    }
    Ok(primary)
}

pub(super) fn other_chapter_visible(
    header: &[OcrFragment],
    map: &ChapterMap,
    catalog: &ChapterCatalog,
) -> bool {
    let title = canonical(&map.long_name);
    // A full title can contain another entry's short label (e.g. a rerun).
    // Only an exact header, optionally prefixed by this map's war, takes priority.
    let observed = chapter_header_text(header);
    if !title.is_empty()
        && (observed == title
            || observed.strip_prefix(&canonical(&map.war)) == Some(title.as_str()))
    {
        return false;
    }
    catalog.headers.iter().any(|(war, full)| {
        // The archive and the playable map can have different war labels
        // for the same chapter (e.g. Tunguska 9135). Blank titles are not IDs.
        let same = if title.is_empty() {
            war == &map.war && full == &map.long_name
        } else {
            canonical(full) == title
        };
        !same && chapter_matches(header, war, full)
    })
}

pub(super) fn observe_map_after_pan(
    map: &ChapterMap,
    catalog: &ChapterCatalog,
    button_area: [f64; 4],
    mut observe: impl FnMut([f64; 4]) -> Result<Vec<OcrFragment>, String>,
) -> Result<(Vec<OcrFragment>, Vec<OcrFragment>, Option<Vec<OcrFragment>>), String> {
    let header = read_chapter_header(map, &mut observe)?;
    if other_chapter_visible(&header, map, catalog) {
        return Err("拖动后识别到其他章节，请核对当前地图".into());
    }
    let buttons = observe(button_area)?;
    let spots =
        if map_controls_visible(&buttons) && !chapter_matches(&header, &map.war, &map.long_name) {
            Some(read_map_body(map, observe)?)
        } else {
            None
        };
    Ok((header, buttons, spots))
}

/// Read the wider area on the same confirmed drawer frame only.
pub(super) fn read_listing_plaque(
    map: &ChapterMap,
    names: &[String],
    final_attempt: bool,
    mut observe: impl FnMut([f64; 4]) -> Result<Vec<OcrFragment>, String>,
) -> Result<Vec<OcrFragment>, String> {
    let core = observe(CORE_LISTING_PLAQUE_AREA)?;
    if listing_plaque(&core, map, names) != ListingPlaque::Missing {
        return Ok(core);
    }
    let rows = observe(LISTING_PLAQUE_AREA)?;
    if final_attempt && listing_plaque(&rows, map, names) == ListingPlaque::Missing {
        return observe(WIDE_LISTING_PLAQUE_AREA);
    }
    Ok(rows)
}

impl ListingRoute<'_> {
    pub(super) fn read_plaque(
        &self,
        map: &ChapterMap,
        names: &[String],
        observe: impl FnMut([f64; 4]) -> Result<Vec<OcrFragment>, String>,
    ) -> Result<Vec<OcrFragment>, String> {
        read_listing_plaque(map, names, self.waits >= 2, observe)
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum OpenListingOutcome {
    Matched,
    NotOpened,
    WrongSpot(Point),
}

pub(super) fn unverified_listing(spot: &str) -> NavError {
    NavError::Uncertain(format!("未能核对「{spot}」的关卡列表，请查看模拟器"))
}

pub(super) fn verify_open_listing(
    map: &ChapterMap,
    spot: &str,
    names: &[String],
    mut observe: impl FnMut(bool) -> Result<Option<(Point, Vec<OcrFragment>)>, String>,
    mut wait: impl FnMut() -> Result<(), String>,
) -> Result<OpenListingOutcome, NavError> {
    let mut saw_close = false;
    for attempt in 0..3 {
        if attempt > 0 {
            wait()?;
        }
        if let Some((close, rows)) = observe(attempt == 2)? {
            saw_close = true;
            match listing_plaque(&rows, map, names) {
                ListingPlaque::Unique(true) => return Ok(OpenListingOutcome::Matched),
                ListingPlaque::Unique(false) => return Ok(OpenListingOutcome::WrongSpot(close)),
                ListingPlaque::Missing | ListingPlaque::Ambiguous => {}
            }
        }
    }
    if saw_close {
        // Never re-tap the map through an open or partially animated listing.
        return Err(unverified_listing(spot));
    }
    Ok(OpenListingOutcome::NotOpened)
}

/// Only a dropped tap can trigger a fresh map observation. A confirmed wrong
/// drawer gets one close and one label tap, never another icon tap.
pub(super) fn open_spot_at<C>(
    cv: &mut C,
    spot: &str,
    target: Point,
    mut try_open: impl FnMut(&mut C, Point) -> Result<OpenListingOutcome, NavError>,
    close_drawer: impl FnOnce(&mut C, Point) -> Result<Vec<OcrFragment>, String>,
) -> Result<bool, NavError> {
    use OpenListingOutcome::*;
    // Both the first Found point and a settled-camera reread pass here.
    // Check the plaque before spot_tap_point clamps its icon into the map.
    if !safe_spot(target) {
        return Err(unverified_listing(spot));
    }
    let icon = spot_tap_point(target);
    let can_retry = (icon.y - target.y).abs() > 1e-6;
    let closed_wrong_spot = match try_open(cv, icon)? {
        Matched => return Ok(true),
        NotOpened if !can_retry => return Ok(false),
        NotOpened => false,
        WrongSpot(close) => {
            if !can_retry {
                return Err(unverified_listing(spot));
            }
            let buttons = close_drawer(cv, close)?;
            let map_button =
                unique_label(&buttons, "返回").or_else(|| unique_label(&buttons, "管理室"));
            if map_button.is_none() || buttons.iter().any(|row| canonical(&row.text) == "关闭") {
                return Err(unverified_listing(spot));
            }
            true
        }
    };
    match try_open(cv, target) {
        Ok(Matched) => Ok(true),
        Ok(NotOpened) if !closed_wrong_spot => Ok(false),
        Err(error) if !closed_wrong_spot => Err(error),
        _ => Err(unverified_listing(spot)),
    }
}

fn retryable_pan_read(error: &str) -> bool {
    // A failed safety rescan can contain the same timeout text as map OCR.
    if map_retry_modal_blocked(error) {
        return false;
    }
    if error.contains("sidecar response timeout: ") {
        return ocr_timeout(error);
    }
    error.strip_prefix(MAP_OCR_CONTEXT).is_some_and(ocr_timeout)
        || error.contains("sidecar response timeout (waiting for id=")
        || error.contains("OCR worker failed after retry")
}

fn map_controls_visible(buttons: &[OcrFragment]) -> bool {
    unique_label(buttons, "返回")
        .or_else(|| unique_label(buttons, "管理室"))
        .is_some()
        && !buttons.iter().any(|row| canonical(&row.text) == "关闭")
}

fn confirmed_map_frame(
    map: &ChapterMap,
    competitors: &[std::collections::HashSet<String>],
    header: &[OcrFragment],
    buttons: &[OcrFragment],
    spots: Option<&[OcrFragment]>,
) -> bool {
    map_controls_visible(buttons)
        && (chapter_matches(header, &map.war, &map.long_name)
            || spots.is_some_and(|rows| map_spots_confirm_chapter(rows, &map.spots, competitors)))
}

/// A worker timeout may outlast a camera move or a screen transition. Do
/// not combine the previous chapter identity with coordinates from a new frame.
pub(super) fn reread_map_spots(
    map: &ChapterMap,
    catalog: &ChapterCatalog,
    mut observe: impl FnMut([f64; 4]) -> Result<Vec<OcrFragment>, String>,
) -> Result<Vec<OcrFragment>, String> {
    let (header, buttons, spots) = observe_map_after_pan(map, catalog, BUTTON_AREA, &mut observe)?;
    if !confirmed_map_frame(
        map,
        &catalog.competitors,
        &header,
        &buttons,
        spots.as_deref(),
    ) {
        return Err("未能读清当前章节地图，请待画面稳定后重新定位".into());
    }
    spots.map_or_else(|| read_map_body(map, observe), Ok)
}

pub(super) fn scan_map_spots(
    map: &ChapterMap,
    catalog: &ChapterCatalog,
    retry: bool,
    read_area: impl FnMut([f64; 4]) -> Result<Vec<OcrFragment>, String>,
) -> Result<Vec<OcrFragment>, String> {
    if retry {
        reread_map_spots(map, catalog, read_area)
    } else {
        read_map_body(map, read_area)
    }
}

pub(super) fn verify_map_after_pan(
    map: &ChapterMap,
    competitors: &[std::collections::HashSet<String>],
    mut observe: impl FnMut() -> Result<
        (Vec<OcrFragment>, Vec<OcrFragment>, Option<Vec<OcrFragment>>),
        String,
    >,
    mut reread: impl FnMut() -> Result<(), String>,
) -> Result<Option<Vec<OcrFragment>>, String> {
    for attempt in 0..3 {
        let (header, buttons, spots) = match observe() {
            Err(error) if attempt < 2 && retryable_pan_read(&error) => {
                reread()?;
                continue;
            }
            result => result?,
        };
        if confirmed_map_frame(map, competitors, &header, &buttons, spots.as_deref()) {
            return Ok(spots);
        }
        if attempt < 2 {
            reread()?;
        }
    }
    Err("未能读清当前章节地图，请待画面稳定后重新定位".into())
}

pub(super) fn abort_if_dangerous_resource_screen(
    cv: &mut SidecarClient,
    frame: &Path,
) -> Result<(), String> {
    check_resource_modal(probe_cn_modal(cv, frame, None)?)
}

pub(super) fn check_resource_modal(modal: CnModalDecision) -> Result<(), String> {
    match modal {
        CnModalDecision::PauseDanger { reason, .. } => Err(reason),
        _ => Ok(()),
    }
}
