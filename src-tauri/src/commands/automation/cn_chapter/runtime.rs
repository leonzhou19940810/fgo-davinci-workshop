//! Read current frames and execute the existing chapter-navigation decisions.
use super::readings::{
    archive_entry, archive_number, banner_match, canonical, chapter_header_text, chapter_matches,
    header_is_empty, is_main_interlude_archive, is_map_hud_zone, listing_plaque, map_identity,
    map_pan_swipe_endpoints, map_spots_confirm_chapter, pick_uncompleted_main_interlude_banner,
    resolve_free_card_title, spot_label, spot_name_has_distinct_coords, spot_point, spot_tap_point,
    unique_label, validate_free_entry, validate_free_entry_at, world_header, ChapterCatalog,
    ListingPlaque, MapIdentity, ARCHIVE_MAIN_INTERLUDE,
};
use super::routing::{
    without_menu,
    ChapterRoute, ListingAction, ListingRoute, ListingScroll, ListingScrollAction, MenuObservation,
    PanAction, PanPlanner, RouteAction,
};
use super::{ChapterQuestObservation, NavError};
use crate::adb;
use crate::commands::automation::{
    cn_bond_workflow,
    cn_daily::{
        ambiguous_ap_digits_region, located, merge_free_quest_ap, quest_row, quest_row_reading,
        quest_row_with_numeric_ap_reading, ApReading,
    },
    cn_enhancement_entry::{with_cn_menu_linked, with_cn_menu_session, CnMenuSession},
    cn_nav::{
        capture_frame, dismiss_safe_cn_modal_if_present, input_size_for_frame,
        observe_capture_with_recovery, observe_with_recovery, observe_with_recovery_checked,
        probe_cn_modal, tap_and_refresh, CnModalDecision, FrameCapture,
    },
    input_size_for_taps,
};
use crate::commands::quest_guide::{chapter_map_for, QuestGuideCache};
use crate::commands::quest_map::ChapterMap;
use crate::device_operation::OperationCancellation;
use crate::screen::{NormRect, OcrFragment, Point, SidecarClient, StoryQuestListView};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

// Cover down to y = 0.950 so unobstructed bottom-band spots (e.g. LB5
// Atlantis 起航点 at x≈0.778, y≈0.878) are read directly, while PanPlanner
// filters static HUD corners (bottom-left Master HUD & bottom-right 菜单).
pub(super) const MAP_BODY_AREA: [f64; 4] = [0.025, 0.115, 0.95, 0.835];
const CORE_LISTING_PLAQUE_AREA: [f64; 4] = [0.14, 0.63, 0.27, 0.10];
const WIDE_LISTING_PLAQUE_AREA: [f64; 4] = [0.04, 0.24, 0.44, 0.60];
const LISTING_PLAQUE_AREA: [f64; 4] = [0.11, 0.565, 0.33, 0.215];
const BUTTON_AREA: [f64; 4] = [0.01, 0.006, 0.126, 0.106];
// Right-hand free-quest card title + AP column; starts at 0.596 (strictly right of
// the green 自由关卡 badge) and spans to 0.881 for long titles & slight aspect drift.
const FREE_LISTING_AREA: [f64; 4] = [0.596, 0.13, 0.285, 0.70];
// Include x up to 0.97 so the full right-edge orange unread badge (x ~= 0.926..0.958)
// is read cleanly while staying strictly left of the scrollbar (x >= 0.973).
const BANNER_AREA: [f64; 4] = [0.5, 0.13, 0.47, 0.82];

fn read(cv: &mut SidecarClient, frame: &Path, area: [f64; 4]) -> Result<Vec<OcrFragment>, String> {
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

fn map_retry_modal_blocked(error: &str) -> bool {
    error.starts_with(MAP_RETRY_OVERLAY) || error.starts_with(MAP_RETRY_MODAL_ERROR)
}

fn read_map(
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

fn ocr_timeout(error: &str) -> bool {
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
    fn observe<T>(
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

fn observe_map_frame<T>(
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

fn unverified_listing(spot: &str) -> NavError {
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

struct Arrival {
    size: (u32, u32),
    header: Vec<OcrFragment>,
    buttons: Vec<OcrFragment>,
    map_spots: Option<Vec<OcrFragment>>,
    locations: Vec<OcrFragment>,
}

struct ChapterNavigation<'a> {
    app: &'a crate::ProfileApp,
    cv: &'a mut SidecarClient,
    frame: &'a Path,
    device: &'a adb::Adb,
    cancel: &'a OperationCancellation,
    size: (u32, u32),
}

pub(super) fn is_cn_terminal(
    terminal_title: bool,
    terminal_menu: bool,
    buttons: &[OcrFragment],
) -> bool {
    terminal_title
        || (terminal_menu
            && buttons
                .iter()
                .any(|r| r.ocr_confidence >= 0.85 && canonical(&r.text) == "通知"))
}

impl ChapterNavigation<'_> {
    fn reach(
        &mut self,
        map: &ChapterMap,
        catalog: &ChapterCatalog,
        spot_names: &[String],
        skip_cleared_banner: bool,
    ) -> Result<Arrival, NavError> {
        let headers = &catalog.headers;
        let mut shared_reads = 0;
        let mut route = ChapterRoute::with_skip_cleared_banner(skip_cleared_banner);
        let mut need_fresh = false;
        eprintln!(
            "[chapter route] target={} title={} skip_cleared_banner={}",
            map.war, map.long_name, skip_cleared_banner
        );
        for _ in 0..96 {
            self.cancel.check()?;
            let (size, view, map_spots, locations, identity) = observe_map_frame(
                self.app,
                self.cv,
                self.device,
                self.cancel,
                self.frame,
                need_fresh,
                |cv, frame, size, retry| {
                    if !retry {
                        abort_if_dangerous_resource_screen(cv, frame)?;
                    }
                    let header =
                        read_chapter_header(map, |area| read_map(cv, frame, self.cancel, area))?;
                    let buttons = read_map(cv, frame, self.cancel, BUTTON_AREA)?;
                    let menu_match =
                        cv.find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?;
                    let menu = menu_match.found;
                    let terminal_title = cv
                        .find_element_by_name(Some(frame), "Enhancement", "terminalTitle")?
                        .found;
                    let terminal = is_cn_terminal(terminal_title, menu, &buttons);
                    let on_map_buttons = unique_label(&buttons, "返回")
                        .or_else(|| unique_label(&buttons, "管理室"))
                        .is_some()
                        && unique_label(&buttons, "关闭").is_none();
                    let target_chapter = chapter_matches(&header, &map.war, &map.long_name);
                    let other_chapter = other_chapter_visible(&header, map, catalog);
                    let map_spots = if !terminal
                        && menu
                        && on_map_buttons
                        && !target_chapter
                        && !other_chapter
                        && archive_number(&header).is_none()
                    {
                        Some(read_map_body(map, |area| {
                            read_map(cv, frame, self.cancel, area)
                        })?)
                    } else {
                        None
                    };
                    let identity = map_spots.as_ref().map_or(MapIdentity::Unknown, |rows| {
                        map_identity(rows, &map.spots, &catalog.competitors)
                    });
                    let map_spots_confirmed = identity == MapIdentity::Confirmed;
                    let banners = if !map_spots_confirmed
                        && (terminal
                            || (!target_chapter && !other_chapter && world_header(&header))
                            || archive_number(&header).is_some()
                            || (menu
                                && unique_label(&buttons, "关闭").is_some()
                                && header_is_empty(&header)))
                    {
                        read(cv, frame, BANNER_AREA)?
                    } else {
                        vec![]
                    };
                    let terminal_badges = if skip_cleared_banner
                        && terminal
                        && banner_match(&banners, &map.war, &map.long_name).is_some()
                    {
                        cv.find_cn_terminal_banner_badges(frame)
                            .ok()
                            .map(|res| res.badges)
                    } else {
                        None
                    };
                    let locations = if !terminal && unique_label(&buttons, "关闭").is_some() {
                        read_listing_plaque(map, spot_names, false, |area| read(cv, frame, area))?
                    } else {
                        Vec::new()
                    };
                    Ok((
                        size,
                        MenuObservation {
                            header,
                            buttons,
                            banners,
                            menu,
                            menu_score: menu_match.score,
                            terminal,
                            map_spots_confirmed,
                            terminal_badges,
                        },
                        map_spots,
                        locations,
                        identity,
                    ))
                },
            )?;
            if identity == MapIdentity::Shared {
                shared_reads += 1;
                if shared_reads >= 3 {
                    return Err(NavError::Uncertain(
                        "当前地点同时属于多个章节，请核对章节地图后重试".into(),
                    ));
                }
                self.cancel.wait(Duration::from_millis(350));
                need_fresh = true;
                continue;
            }
            shared_reads = 0;
            self.size = size;
            eprintln!(
                "[chapter route] menu={} terminal={} map_spots_confirmed={} header={:?} banners={:?}",
                view.menu,
                view.terminal,
                view.map_spots_confirmed,
                view.header
                    .iter()
                    .map(|r| (&r.text, r.ocr_confidence))
                    .collect::<Vec<_>>(),
                view.banners
                    .iter()
                    .map(|r| (&r.text, r.ocr_confidence))
                    .collect::<Vec<_>>()
            );
            match route.next_typed(&view, map, headers)? {
                RouteAction::Arrived => {
                    return Ok(Arrival {
                        size,
                        header: view.header,
                        buttons: view.buttons,
                        map_spots,
                        locations,
                    })
                }
                RouteAction::Wait => {
                    need_fresh = true;
                }
                RouteAction::Tap(point) => {
                    eprintln!("[chapter route] tap {:.3},{:.3}", point.x, point.y);
                    self.cancel.check()?;
                    crate::touch::tap_humanized_with_cv(self.device, self.cv, self.size, point)?;
                    need_fresh = true;
                }
                RouteAction::Scroll { upward } => {
                    eprintln!("[chapter route] scroll upward={upward}");
                    let top = Point::new(0.72, 0.27).to_physical(self.size.0, self.size.1);
                    let bottom = Point::new(0.72, 0.74).to_physical(self.size.0, self.size.1);
                    let (from, to) = if upward { (top, bottom) } else { (bottom, top) };
                    self.cancel.check()?;
                    crate::touch::swipe_settled_with_cv(
                        self.device,
                        self.cv,
                        self.size,
                        from,
                        to,
                        420,
                        240,
                    )?;
                    need_fresh = true;
                }
            }
            self.cancel.wait(Duration::from_millis(650));
        }
        Err(NavError::Uncertain(
            "章节导航未到达目标，请查看模拟器后重新定位".into(),
        ))
    }
}

/// Shared chapter-map spot navigation used by both Free Quest (`chapter_quest`)
/// and Story Chapter (`locate_story_chapter_quest`) flows:
/// 1. Navigates to the chapter map (`ChapterNavigation::reach`).
/// 2. Verifies whether the target spot listing is already open (`ListingRoute`).
/// 3. Pans the chapter map toward `target` via `PanPlanner` (with adaptive scale,
///    duplicate-spot disambiguation, bottom-left recentering, and serpentine
///    sweep for untrusted-coordinate maps), taps the spot icon above its label
///    plaque, and verifies the opened spot listing header matches `spot_names`.
#[allow(clippy::too_many_arguments)]
fn open_chapter_spot_listing(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    map: &ChapterMap,
    catalog: &ChapterCatalog,
    spot: &str,
    spot_names: &[String],
    target: (f64, f64),
    unreachable_spot_error: String,
    skip_cleared_banner: bool,
) -> Result<(u32, u32), NavError> {
    let button_area = BUTTON_AREA;
    let size = input_size_for_frame(device, frame)?;
    let arrival = ChapterNavigation {
        app,
        cv,
        frame,
        device,
        cancel,
        size,
    }
    .reach(map, catalog, spot_names, skip_cleared_banner)?;

    let mut arrival = Some(arrival);
    let mut listing = ListingRoute {
        competitors: &catalog.competitors,
        ..Default::default()
    };
    let mut prefetched_rows: Option<Vec<OcrFragment>> = None;
    let mut need_fresh = false;
    let size = loop {
        cancel.check()?;
        let Arrival {
            size,
            header,
            buttons,
            map_spots,
            locations,
        } = match arrival.take() {
            Some(view) => view,
            None => observe_map_frame(
                app,
                cv,
                device,
                cancel,
                frame,
                need_fresh,
                |cv, frame, size, retry| {
                    if !retry {
                        abort_if_dangerous_resource_screen(cv, frame)?;
                    }
                    let header =
                        read_chapter_header(map, |area| read_map(cv, frame, cancel, area))?;
                    let buttons = read_map(cv, frame, cancel, button_area)?;
                    let close = unique_label(&buttons, "关闭").is_some();
                    let locations = if close {
                        listing.read_plaque(map, spot_names, |area| read(cv, frame, area))?
                    } else {
                        Vec::new()
                    };
                    let map_spots = if !close
                        && !chapter_matches(&header, &map.war, &map.long_name)
                        && !other_chapter_visible(&header, map, catalog)
                        && archive_number(&header).is_none()
                        && unique_label(&buttons, "返回")
                            .or_else(|| unique_label(&buttons, "管理室"))
                            .is_some()
                    {
                        Some(read_map_body(map, |area| {
                            read_map(cv, frame, cancel, area)
                        })?)
                    } else {
                        None
                    };
                    Ok(Arrival {
                        size,
                        header,
                        buttons,
                        map_spots,
                        locations,
                    })
                },
            )?,
        };
        let map_spots = map_spots.unwrap_or_default();
        match listing.next(&header, &buttons, &locations, &map_spots, map, spot_names)? {
            ListingAction::Read => return Ok(size),
            ListingAction::Map => {
                if !map_spots.is_empty() {
                    prefetched_rows = Some(map_spots);
                }
                break size;
            }
            ListingAction::Close(point) => {
                // Closing a spot listing on 3D maps (e.g. OC4 / LB7) slides the
                // camera back over ~0.8s; let it settle before sampling spot coords.
                cancel.check()?;
                crate::touch::tap_humanized_with_cv(device, cv, size, point)?;
                cancel.wait(Duration::from_millis(900));
                need_fresh = true;
                continue;
            }
            ListingAction::Wait => {}
        }
        cancel.wait(Duration::from_millis(if listing.closing { 450 } else { 350 }));
        need_fresh = true;
    };

    {
        let (w, h) = size;
        let scan_spots = |cv: &mut SidecarClient, fresh| {
            observe_map_frame(
                app,
                cv,
                device,
                cancel,
                frame,
                fresh,
                |cv, frame, current, retry| {
                    if current != size {
                        return Err("地图尺寸已变化，请重新定位".into());
                    }
                    scan_map_spots(map, catalog, retry, |area| {
                        read_map(cv, frame, cancel, area)
                    })
                },
            )
        };
        let mut planner = PanPlanner::new(map);
        let point = loop {
            let rows = match prefetched_rows.take() {
                Some(rows) => rows,
                None => scan_spots(cv, false)?,
            };
            let retry_wait = match planner.next_safe(
                &rows,
                map,
                spot,
                spot_names,
                target,
                &unreachable_spot_error,
            )? {
                PanAction::Found(point) => break point,
                PanAction::TapLayer(tab_point) => {
                    // LB7 layer jump needs ~2–2.5s to fly and settle.
                    cancel.check()?;
                    crate::touch::tap_humanized_with_cv(device, cv, size, tab_point)?;
                    cancel.wait(Duration::from_millis(2600));
                    500
                }
                PanAction::Drag(dx, dy) => {
                    let (from_pt, to_pt) = map_pan_swipe_endpoints(dx, dy);
                    let from = from_pt.to_physical(w, h);
                    let to = to_pt.to_physical(w, h);
                    cancel.check()?;
                    crate::touch::swipe_settled_with_cv(device, cv, size, from, to, 450, 240)?;
                    cancel.wait(Duration::from_millis(900));
                    400
                }
            };
            let mut pan_frames = MapFrames::default();
            prefetched_rows = verify_map_after_pan(
                map,
                &catalog.competitors,
                || {
                    pan_frames.observe(
                        app,
                        cv,
                        device,
                        cancel,
                        frame,
                        true,
                        |cv, frame, current, _| {
                            if current != size {
                                return Err("地图尺寸已变化，请重新定位".into());
                            }
                            observe_map_after_pan(map, catalog, button_area, |area| {
                                read_map(cv, frame, cancel, area)
                            })
                        },
                    )
                },
                || {
                    cancel.wait(Duration::from_millis(retry_wait));
                    cancel.check()
                },
            )?;
        };
        let ambiguous_spot = spot_name_has_distinct_coords(map, spot_names);
        let mut target_point = point;
        let try_open = |cv: &mut SidecarClient, point| -> Result<OpenListingOutcome, NavError> {
            cancel.check()?;
            crate::touch::tap_humanized_with_cv(device, cv, size, point)?;
            cancel.wait(Duration::from_millis(850));
            verify_open_listing(
                map,
                spot,
                spot_names,
                |final_attempt| {
                    cancel.check()?;
                    observe_with_recovery(app, cv, device, cancel, frame, true, |cv, frame, _| {
                        let Some(close) = unique_label(&read(cv, frame, button_area)?, "关闭")
                        else {
                            return Ok(None);
                        };
                        read_listing_plaque(map, spot_names, final_attempt, |area| {
                            read(cv, frame, area)
                        })
                        .map(|rows| Some((close, rows)))
                    })
                },
                || {
                    cancel.wait(Duration::from_millis(350));
                    cancel.check()
                },
            )
        };
        let mut open = false;
        for attempt in 0..2 {
            open = open_spot_at(cv, spot, target_point, try_open, |cv, close| {
                cancel.check()?;
                crate::touch::tap_humanized_with_cv(device, cv, size, close)?;
                cancel.wait(Duration::from_millis(900));
                observe_with_recovery(app, cv, device, cancel, frame, true, |cv, frame, _| {
                    read(cv, frame, button_area)
                })
            })?;
            if open || attempt > 0 || ambiguous_spot {
                break;
            }
            // If a 3D map camera was still settling when `point` was sampled
            // (or a single tap dropped), re-read the settled spot once.
            let settled_rows = scan_spots(cv, true)?;
            let Some(refreshed) = spot_point(&settled_rows, spot_names, map) else {
                break;
            };
            target_point = refreshed;
        }
        if !open {
            return Err(unverified_listing(spot));
        }
    }

    Ok(size)
}

pub(super) fn raid_spot_target<'a>(
    map: &'a ChapterMap,
    id: u32,
    title: &str,
) -> Result<&'a crate::commands::quest_map::MapSpot, String> {
    let mut matches = map.spots.iter().filter(|spot| {
        spot.quests
            .iter()
            .any(|q| q.id == id && q.kind == "raid" && q.name == title)
    });
    let spot = matches
        .next()
        .ok_or("未找到目标柱子战地点，请刷新关卡目录")?;
    if matches.next().is_some() || spot_label(&spot.name).is_empty() || canonical(title).is_empty()
    {
        return Err("无法唯一核对柱子战地点".into());
    }
    Ok(spot)
}

pub(super) struct RaidSpot {
    map: ChapterMap,
    catalog: ChapterCatalog,
    name: String,
    names: Vec<String>,
    target: (f64, f64),
}

impl RaidSpot {
    pub(super) async fn load(
        app: &crate::ProfileApp,
        quest: &crate::commands::quest_guide::ActivityQuest,
    ) -> Result<Self, String> {
        let cache = tauri::Manager::state::<QuestGuideCache>(app.global());
        let map = chapter_map_for(app.clone(), cache.clone(), quest.quest_id, true).await?;
        let catalog = cache
            .with_chapter_maps(|maps| ChapterCatalog::new(maps, &map))
            .await?;
        let spot = raid_spot_target(&map, quest.quest_id, &quest.title)?;
        Ok(Self {
            name: spot.name.clone(),
            names: std::iter::once(&spot.name)
                .chain(&spot.aliases)
                .cloned()
                .collect(),
            target: (spot.x, spot.y),
            map,
            catalog,
        })
    }

    pub(super) fn open(
        &self,
        app: &crate::ProfileApp,
        cv: &mut SidecarClient,
        frame: &Path,
        device: &adb::Adb,
        cancel: &OperationCancellation,
    ) -> Result<(), String> {
        open_chapter_spot_listing(
            app,
            cv,
            frame,
            device,
            cancel,
            &self.map,
            &self.catalog,
            &self.name,
            &self.names,
            self.target,
            format!(
                "当前地图无法继续定位，请将「{}」移至画面中央或核对开放进度",
                self.name
            ),
            false,
        )
        .map(|_| ())
        .map_err(NavError::into_message)
    }
}

pub(super) async fn chapter_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
    enter_at_ap: Option<u32>,
    read_free: bool,
    external_cancel: Option<Arc<AtomicBool>>,
) -> Result<ChapterQuestObservation, String> {
    chapter_quest_typed(
        &mut None,
        app,
        cache,
        quest_id,
        enter_at_ap,
        read_free,
        external_cancel,
        false,
    )
    .await
    .map(|card| card.view)
    .map_err(NavError::into_message)
}

pub(in crate::commands::automation) struct LocatedCard {
    pub(in crate::commands::automation) view: ChapterQuestObservation,
    point: Point,
    size: (u32, u32),
}

fn read_free_card(
    cv: &mut SidecarClient,
    frame: &Path,
    rows: &mut [OcrFragment],
    title_index: usize,
    view: &mut ChapterQuestObservation,
    guard: &FreeCardGuard,
) -> Result<Point, String> {
    // The daily AP readers take the first normalized match at >= 0.90. Anchor them
    // to the exact OCR fragment (or merged same-line title) verified by resolve_free_card_title.
    rows.swap(0, title_index);
    let mut anchored = rows.to_vec();
    anchored[0].ocr_confidence = anchored[0].ocr_confidence.max(0.90);
    let row = &anchored[0];
    let title = &row.text;
    let row_ap = quest_row_reading(&anchored, title)
        .map(|(_, ap)| ap)
        .unwrap_or(ApReading::Missing);
    view.ap = row_ap.confirmed();
    guard.record(&row_ap, None)?;
    let progress = cv.read_cn_free_quest(frame, row.region)?;
    view.progress = progress.progress;
    view.total = progress.total;
    view.reward_claimed = progress.reward_claimed;
    view.first_clear_crystal = progress.first_clear_crystal;
    view.evidence = progress.evidence;
    if progress.reward_conflict {
        guard.record_reward_conflict()?;
    }
    let sidecar_ap =
        ApReading::from_sidecar(progress.ap, progress.ap_conflict, progress.ap_observed);
    let mut ap = merge_free_quest_ap(row_ap, sidecar_ap);
    view.ap = ap.confirmed();
    guard.record(&ap, view.reward_claimed)?;
    if let Some(area) = ambiguous_ap_digits_region(&anchored, title) {
        let digits = cv.ocr_region(Some(frame), area)?.fragments;
        if let Some((_, numeric)) = quest_row_with_numeric_ap_reading(&anchored, title, &digits) {
            ap = merge_free_quest_ap(numeric, ap);
            view.ap = ap.confirmed();
            guard.record(&ap, view.reward_claimed)?;
        }
    }
    Ok(Point::new(
        row.region.x + row.region.w / 2.,
        row.region.y + row.region.h / 2.,
    ))
}

fn enter_card(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    card: &LocatedCard,
    external_cancel: Option<&AtomicBool>,
) -> Result<(), String> {
    cancel.check()?;
    if external_cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return Err("章节清理已停止".into());
    }
    crate::touch::tap_humanized_with_cv(device, cv, card.size, card.point)?;
    let deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < deadline {
        cancel.wait(Duration::from_millis(450));
        if observe_with_recovery(app, cv, device, cancel, frame, true, |cv, frame, _| {
            abort_if_dangerous_resource_screen(cv, frame)?;
            Ok(cv.detect(Some(frame))? == crate::screen::Screen::SupportSelect)
        })? {
            return cancel.check();
        }
    }
    Err("已点选一次原关卡，未读到助战列表。请核对游戏画面及自然 AP".into())
}

pub(super) struct LiveCardCheck {
    pub(super) live: ChapterQuestObservation,
    /// Verified title center and whether it matches the preceding position.
    pub(super) measurement: Result<(Point, bool), String>,
}

#[derive(Clone)]
enum FreeCardRejection {
    Danger(String),
    RewardConflict,
    Conflict,
    Price(u32),
    Claimed,
}

/// Evidence outlives the frozen frame, including errors from a later digit
/// read or unfreeze. None means a read-only probe with no entry authorization.
pub(super) struct FreeCardGuard {
    expected_ap: Option<u32>,
    confirmed_rejection: std::cell::RefCell<Option<FreeCardRejection>>,
}

impl FreeCardGuard {
    pub(super) fn new(expected_ap: Option<u32>) -> Self {
        Self {
            expected_ap,
            confirmed_rejection: std::cell::RefCell::new(None),
        }
    }

    pub(super) fn record_danger(&self, result: Result<(), String>) -> Result<(), String> {
        if let Err(reason) = result {
            *self.confirmed_rejection.borrow_mut() = Some(FreeCardRejection::Danger(reason.clone()));
            return Err(reason);
        }
        Ok(())
    }

    pub(super) fn record_reward_conflict(&self) -> Result<(), String> {
        *self.confirmed_rejection.borrow_mut() = Some(FreeCardRejection::RewardConflict);
        self.check(true)
    }

    pub(super) fn record(&self, reading: &ApReading, claimed: Option<bool>) -> Result<(), String> {
        let rejection = match reading {
            ApReading::Conflict => FreeCardRejection::Conflict,
            ApReading::Unique(actual) if *actual != self.expected_ap.unwrap_or(0) => {
                FreeCardRejection::Price(*actual)
            }
            _ if claimed == Some(true) => FreeCardRejection::Claimed,
            _ => return Ok(()),
        };
        *self.confirmed_rejection.borrow_mut() = Some(rejection);
        self.check(true)
    }

    pub(super) fn has_rejection(&self) -> bool {
        self.confirmed_rejection.borrow().is_some()
    }

    pub(super) fn check(&self, complete: bool) -> Result<(), String> {
        match self.confirmed_rejection.borrow().as_ref() {
            None => Ok(()),
            Some(FreeCardRejection::Danger(reason)) => Err(reason.clone()),
            Some(FreeCardRejection::RewardConflict) => {
                Err("首次报酬与已完成读数冲突，请重新核对".into())
            }
            Some(FreeCardRejection::Conflict) => {
                Err("当前关卡 AP 读数冲突，请重新核对 AP 后继续".into())
            }
            // Only a complete read-only probe may pass the original evidence
            // to the queue for reward accounting and natural-AP policy.
            Some(_) if complete && self.expected_ap.is_none() => Ok(()),
            Some(FreeCardRejection::Price(ap)) => {
                Err(format!("当前关卡消耗 {ap} AP，请重新核对后继续"))
            }
            Some(FreeCardRejection::Claimed) => {
                Err("当前关卡首通奖励已领取，请重新核对进度".into())
            }
        }
    }
}

pub(super) fn free_card_incomplete(view: &ChapterQuestObservation) -> bool {
    view.reward_claimed != Some(true)
        && view.first_clear_crystal != Some(false)
        && (view.reward_claimed.is_none()
            || view.first_clear_crystal.is_none()
            || view.ap.is_none()
            || view.progress.is_none()
            || view.total.is_none())
}

/// Bounded read-only reread when a freshly returned or animating free-quest
/// card has a transiently missing reward/crystal/progress/AP field (e.g.
/// drawer slide-in or Saint Quartz glint). Confirmed rejections (paid AP,
/// AP conflict, reward conflict, reward claimed) and danger modals stop immediately.
pub(super) fn settle_probed_free_card<T>(
    first: T,
    guard: &FreeCardGuard,
    view_of: impl Fn(&T) -> &ChapterQuestObservation,
    mut observe_again: impl FnMut(&FreeCardGuard) -> Result<Option<T>, String>,
    mut wait: impl FnMut() -> Result<(), String>,
) -> Result<T, String> {
    let mut current = first;
    for _ in 0..3 {
        guard.check(true)?;
        if guard.has_rejection() || !free_card_incomplete(view_of(&current)) {
            return Ok(current);
        }
        wait()?;
        let next = observe_again(guard);
        guard.check(next.is_ok())?;
        if let Some(card) = next? {
            current = card;
        }
    }
    guard.check(true)?;
    Ok(current)
}

/// Only the read-only check may repeat. Modal and capture failures propagate
/// immediately, as do confirmed changes to the reward or entry price.
pub(super) fn verify_probed_card(
    expected: &ChapterQuestObservation,
    probe: Point,
    expected_ap: u32,
    mut observe: impl FnMut(&FreeCardGuard, Point) -> Result<LiveCardCheck, String>,
    mut wait: impl FnMut() -> Result<(), String>,
) -> Result<Point, String> {
    const CHANGED: &str = "当前关卡列表或 AP 已变化，请重新核对 AP 后继续";
    validate_free_entry_at(expected, expected_ap)?;
    let guard = FreeCardGuard::new(Some(expected_ap));
    let mut retries = 0;
    let mut settled_candidate = None;
    loop {
        let observed = observe(&guard, settled_candidate.unwrap_or(probe));
        guard.check(observed.is_ok())?;
        let LiveCardCheck { live, measurement } = observed?;
        if live.reward_claimed == Some(true) || live.ap.is_some_and(|ap| ap != expected_ap) {
            validate_free_entry_at(&live, expected_ap)?;
        }
        let check = measurement.and_then(|reading| {
            validate_free_entry_at(&live, expected_ap)?;
            if (live.progress, live.total) != (expected.progress, expected.total) {
                return Err(CHANGED.into());
            }
            Ok(reading)
        });
        match check {
            Ok((point, settled)) => {
                // Bound every frame against the probe, even as the drawer decelerates.
                if (point.y - probe.y).abs() > 0.035 || (point.x - probe.x).abs() > 0.12 {
                    return Err(CHANGED.into());
                }
                if settled {
                    return Ok(point);
                }
                if retries == 2 {
                    return Err(CHANGED.into());
                }
                settled_candidate = Some(point);
            }
            // read_free_card also returns worker/transport failures through
            // measurement. Never accept a cached price after a failed check.
            Err(error) if ocr_timeout(&error) => return Err(error),
            Err(error) if settled_candidate.is_some() || retries == 2 => return Err(error),
            Err(_) => {}
        }
        retries += 1;
        wait()?;
    }
}

pub(in crate::commands::automation) async fn enter_probed_card(
    session: &mut Option<CnMenuSession>,
    app: crate::ProfileApp,
    mut card: LocatedCard,
    expected_ap: u32,
    stop: Arc<AtomicBool>,
) -> Result<ChapterQuestObservation, String> {
    if session.is_none() {
        return Err("本次定位会话已结束，请重新核对关卡".into());
    }
    let nav_app = app.clone();
    let view = with_cn_menu_session(
        session,
        app.clone(),
        Some(stop.clone()),
        move |cv, frame, device, cancel| {
            card.point = verify_probed_card(
                &card.view,
                card.point,
                expected_ap,
                |guard, previous| {
                    observe_with_recovery_checked(
                        &nav_app,
                        cv,
                        device,
                        cancel,
                        frame,
                        true,
                        |complete| guard.check(complete),
                        |cv, frame, size| {
                            guard.record_danger(abort_if_dangerous_resource_screen(cv, frame))?;
                            if size != card.size {
                                return Err("当前关卡列表或 AP 已变化，请重新核对 AP 后继续".into());
                            }
                            let mut rows = read(cv, frame, FREE_LISTING_AREA)?;
                            let mut live = card.view.clone();
                            let measurement =
                                resolve_free_card_title(&mut rows, &live.title).and_then(|index| {
                                    let Some(index) = index else {
                                        eprintln!(
                                            "[cn_chapter] enter_free_card title miss target={:?} rows={:?}",
                                            live.title,
                                            rows.iter()
                                                .map(|r| (&r.text, (r.ocr_confidence * 1000.0).round() / 1000.0, (r.region.x * 1000.0).round() / 1000.0, (r.region.y * 1000.0).round() / 1000.0))
                                                .collect::<Vec<_>>()
                                        );
                                        return Err("未能核对自由关标题".into());
                                    };
                                    let point = read_free_card(
                                        cv, frame, &mut rows, index, &mut live, guard,
                                    )?;
                                    let row = Some((point, live.ap));
                                    let settled = if expected_ap == 0 {
                                        validate_free_entry(&live)?;
                                        same_zero_ap_card(previous, row)
                                    } else {
                                        validate_free_entry_at(&live, expected_ap)?;
                                        same_ap_card(previous, expected_ap, row)
                                    };
                                    Ok((point, settled))
                                });
                            Ok(LiveCardCheck { live, measurement })
                        },
                    )
                },
                || {
                    cancel.wait(Duration::from_millis(350));
                    cancel.check()
                },
            )?;
            enter_card(&nav_app, cv, frame, device, cancel, &card, Some(&stop))?;
            Ok(card.view)
        },
    )
    .await?;
    cn_bond_workflow::remember_route(&app, view.quest_id, expected_ap, &view.title, false)?;
    Ok(view)
}

pub(super) fn same_zero_ap_card(point: Point, row: Option<(Point, Option<u32>)>) -> bool {
    same_ap_card(point, 0, row)
}

pub(super) fn same_ap_card(
    point: Point,
    expected_ap: u32,
    row: Option<(Point, Option<u32>)>,
) -> bool {
    matches!(row, Some((live, Some(ap))) if ap == expected_ap && (live.x - point.x).abs() <= 0.01
        && (live.y - point.y).abs() <= 0.01)
}

pub(super) async fn chapter_quest_typed(
    session: &mut Option<CnMenuSession>,
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
    enter_at_ap: Option<u32>,
    read_free: bool,
    external_cancel: Option<Arc<AtomicBool>>,
    skip_cleared_banner: bool,
) -> Result<LocatedCard, NavError> {
    let map = chapter_map_for(app.clone(), cache.clone(), quest_id, true).await?;
    let catalog = cache
        .with_chapter_maps(|maps| ChapterCatalog::new(maps, &map))
        .await?;
    let (spot, spot_names, title, target) = map
        .spots
        .iter()
        .find_map(|s| {
            s.quests
                .iter()
                .find(|q| {
                    q.id == quest_id
                        && if read_free {
                            q.kind == "free"
                        } else {
                            matches!(q.kind.as_str(), "free" | "main" | "raid")
                        }
                })
                .map(|q| {
                    (
                        s.name.clone(),
                        std::iter::once(s.name.clone())
                            .chain(s.aliases.iter().cloned())
                            .collect::<Vec<_>>(),
                        q.name.clone(),
                        (s.x, s.y),
                    )
                })
        })
        .filter(|(_, names, t, _)| {
            names.iter().any(|s| !spot_label(s).is_empty()) && !canonical(t).is_empty()
        })
        .ok_or_else(|| NavError::Uncertain("此关卡缺少可定位的地点或名称".into()))?;
    let remember_app = app.clone();
    let nav_app = app.clone();
    let remember_title = title.clone();
    let inner = with_cn_menu_session(
        session,
        app,
        external_cancel.clone(),
        move |cv, frame, device, cancel| -> Result<Result<LocatedCard, NavError>, String> {
            let size = match open_chapter_spot_listing(
                &nav_app,
                cv,
                frame,
                device,
                cancel,
                &map,
                &catalog,
                &spot,
                &spot_names,
                target,
                format!("当前地图无法继续定位，请将「{spot}」移至画面中央或核对开放进度"),
                skip_cleared_banner,
            ) {
                Ok(size) => size,
                Err(nav_err) => return Ok(Err(nav_err)),
            };

            let spot_is_ambiguous = spot_name_has_distinct_coords(&map, &spot_names);
            let mut scroller = ListingScroll::default();
            let guard = FreeCardGuard::new(enter_at_ap);
            let mut fresh = true;
            let card = loop {
                cancel.check()?;
                let (rows, empty_banner, observed) = observe_with_recovery_checked(
                    &nav_app, cv, device, cancel, frame, fresh,
                    |complete| guard.check(complete),
                    |cv, frame, size| {
                        guard.record_danger(abort_if_dangerous_resource_screen(cv, frame))?;
                        let mut rows = read(cv, frame, FREE_LISTING_AREA)?;
                        let mut view = ChapterQuestObservation {
                            quest_id,
                            title: title.clone(),
                            spot: spot.clone(),
                            ap: None,
                            progress: None,
                            total: None,
                            reward_claimed: None,
                            first_clear_crystal: None,
                            evidence: String::new(),
                        };
                        let point = if read_free {
                            resolve_free_card_title(&mut rows, &title)?
                                .map(|index| read_free_card(cv, frame, &mut rows, index, &mut view, &guard))
                                .transpose()?
                        } else {
                            resolve_free_card_title(&mut rows, &title)?.and_then(|index| {
                                rows.swap(0, index);
                                let mut anchored = rows.clone();
                                anchored[0].ocr_confidence = anchored[0].ocr_confidence.max(0.90);
                                let anchor_title = anchored[0].text.clone();
                                located(&anchored, &anchor_title).and_then(|(message, ap)| {
                                    view.evidence = message;
                                    view.ap = ap;
                                    quest_row(&anchored, &anchor_title).map(|(point, _)| point)
                                })
                            })
                        };
                        let Some(point) = point else {
                            let empty = read(cv, frame, [0.52, 0.40, 0.44, 0.2])?;
                            return Ok((rows, empty, None));
                        };
                        Ok((rows, Vec::new(), Some(LocatedCard { view, point, size })))
                    },
                )?;
                fresh = true;
                if let Some(card) = observed {
                    let card = if read_free {
                        settle_probed_free_card(
                            card,
                            &guard,
                            |c| &c.view,
                            |guard| {
                                observe_with_recovery_checked(
                                    &nav_app,
                                    cv,
                                    device,
                                    cancel,
                                    frame,
                                    true,
                                    |complete| guard.check(complete),
                                    |cv, frame, size| {
                                        guard.record_danger(abort_if_dangerous_resource_screen(
                                            cv, frame,
                                        ))?;
                                        let mut rows = read(cv, frame, FREE_LISTING_AREA)?;
                                        let mut view = ChapterQuestObservation {
                                            quest_id,
                                            title: title.clone(),
                                            spot: spot.clone(),
                                            ap: None,
                                            progress: None,
                                            total: None,
                                            reward_claimed: None,
                                            first_clear_crystal: None,
                                            evidence: String::new(),
                                        };
                                        let point = resolve_free_card_title(&mut rows, &title)?
                                            .map(|index| {
                                                read_free_card(
                                                    cv, frame, &mut rows, index, &mut view, guard,
                                                )
                                            })
                                            .transpose()?;
                                        Ok(point.map(|point| LocatedCard { view, point, size }))
                                    },
                                )
                            },
                            || {
                                cancel.wait(Duration::from_millis(350));
                                cancel.check()
                            },
                        )?
                    } else {
                        card
                    };
                    break card;
                }
                match scroller.next(&rows, &empty_banner, &spot, &title) {
                    ListingScrollAction::Found(_, _) => {
                        eprintln!(
                            "[cn_chapter] scroller matched title while probe missed target={:?} rows={:?}",
                            title,
                            rows.iter()
                                .map(|r| (&r.text, (r.ocr_confidence * 1000.0).round() / 1000.0, (r.region.x * 1000.0).round() / 1000.0, (r.region.y * 1000.0).round() / 1000.0))
                                .collect::<Vec<_>>()
                        );
                        return Ok(Err(NavError::Uncertain("未能核对自由关标题".into())));
                    }
                    ListingScrollAction::Locked(msg) => {
                        eprintln!(
                            "[cn_chapter] listing scroll locked spot={spot:?} target={title:?} rows={:?}",
                            rows.iter()
                                .map(|r| (&r.text, (r.ocr_confidence * 1000.0).round() / 1000.0, (r.region.x * 1000.0).round() / 1000.0, (r.region.y * 1000.0).round() / 1000.0))
                                .collect::<Vec<_>>()
                        );
                        if spot_is_ambiguous {
                            return Ok(Err(NavError::Uncertain(format!(
                                "同名地点「{spot}」列表中未见「{title}」，无法确认是否进入对应地点或尚未开放，请核对模拟器"
                            ))));
                        }
                        return Ok(Err(NavError::SpotLocked(msg)));
                    }
                    ListingScrollAction::Uncertain(msg) => {
                        eprintln!(
                            "[cn_chapter] listing scroll uncertain spot={spot:?} target={title:?} msg={msg:?} rows={:?}",
                            rows.iter()
                                .map(|r| (&r.text, (r.ocr_confidence * 1000.0).round() / 1000.0, (r.region.x * 1000.0).round() / 1000.0, (r.region.y * 1000.0).round() / 1000.0))
                                .collect::<Vec<_>>()
                        );
                        return Ok(Err(NavError::Uncertain(msg)));
                    }
                    ListingScrollAction::Wait => {
                        cancel.wait(Duration::from_millis(450));
                    }
                    ListingScrollAction::Scroll { upward } => {
                        let top = Point::new(0.74, 0.28).to_physical(size.0, size.1);
                        let bottom = Point::new(0.74, 0.74).to_physical(size.0, size.1);
                        let (from, to) = if upward { (top, bottom) } else { (bottom, top) };
                        cancel.check()?;
                        crate::touch::swipe_settled_with_cv(device, cv, size, from, to, 380, 220)?;
                        cancel.wait(Duration::from_millis(450));
                    }
                }
            };

            if let Some(expected) = enter_at_ap {
                if read_free {
                    validate_free_entry_at(&card.view, expected)?;
                }
                if card.view.ap != Some(expected) {
                    return Ok(Err(NavError::Uncertain(
                        "游戏中的 AP 与原关卡记录不一致，请重新核对后运行".into(),
                    )));
                }
                enter_card(&nav_app, cv, frame, device, cancel, &card, external_cancel.as_deref())?;
            }
            Ok(Ok(card))
        },
    )
    .await
    .map_err(NavError::Uncertain)?;
    let result = inner?;
    if let Some(ap) = enter_at_ap {
        cn_bond_workflow::remember_route(&remember_app, quest_id, ap, &remember_title, false)?;
    }
    Ok(result)
}

fn view_matches_any_chapter_title(
    view: &crate::screen::StoryQuestListView,
    chapter_quest_titles: &[String],
) -> bool {
    let canons: Vec<String> = chapter_quest_titles
        .iter()
        .map(|t| canonical(t))
        .filter(|t| !t.is_empty())
        .collect();
    view.rows.iter().filter(|r| !r.is_free_quest).any(|row| {
        let obs = canonical(&row.title);
        if obs.is_empty() {
            return false;
        }
        canons.iter().any(|cat| {
            obs == *cat
                || (obs.chars().count() >= 4
                    && cat.chars().count() >= 5
                    && (cat.contains(&obs) || obs.contains(cat)))
        })
    })
}

fn verified_next_story_spot(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    map: &ChapterMap,
    chapter_quest_titles: &[String],
) -> Result<Option<crate::screen::StoryQuestListView>, String> {
    capture_frame(cv, device, frame, cancel)?;
    abort_if_dangerous_resource_screen(cv, frame)?;
    let header = read_chapter_header(map, |area| read(cv, frame, area))?;
    if !chapter_matches(&header, &map.war, &map.long_name) {
        return Ok(None);
    }
    let size = input_size_for_frame(device, frame)?;
    Ok(
        try_open_next_map_spot(cv, frame, device, cancel, size, 6, SpotSearch::Catalog(chapter_quest_titles))?
            .filter(|view| view_matches_any_chapter_title(view, chapter_quest_titles)),
    )
}

// A blocked recapture must not start a second search that can dismiss the
// overlay or drag the map. Keep the existing fallback for ordinary misses.
pub(super) fn story_spot_fallback(
    error: NavError,
    story_push: bool,
    find_next: impl FnOnce() -> Result<Option<crate::screen::StoryQuestListView>, String>,
) -> Result<crate::screen::StoryQuestListView, String> {
    let message = error.into_message();
    if !story_push || map_retry_modal_blocked(&message) {
        return Err(message);
    }
    find_next()?.ok_or_else(|| format!("{message}，未能核实本章「下一个」地点"))
}

pub(super) async fn locate_story_chapter_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
    chapter_quest_titles: Vec<String>,
    story_push: bool,
    external_cancel: Option<Arc<AtomicBool>>,
) -> Result<crate::screen::StoryQuestListView, String> {
    let map = chapter_map_for(app.clone(), cache.clone(), quest_id, true).await?;
    let catalog = cache
        .with_chapter_maps(|maps| ChapterCatalog::new(maps, &map))
        .await?;
    let (spot, spot_names, title, target) = map
        .spots
        .iter()
        .find_map(|s| {
            s.quests
                .iter()
                .find(|q| q.id == quest_id && matches!(q.kind.as_str(), "main" | "event"))
                .map(|q| {
                    (
                        s.name.clone(),
                        std::iter::once(s.name.clone())
                            .chain(s.aliases.iter().cloned())
                            .collect::<Vec<_>>(),
                        q.name.clone(),
                        (s.x, s.y),
                    )
                })
        })
        .ok_or("国服目录中未找到该主线物语关卡的地图信息")?;

    let is_gate_list = map.width == 0 && map.height == 0;
    let is_offmap_sentinel = !is_gate_list
        && (spot_label(&spot).is_empty()
            || spot.trim() == "0"
            || target.0.abs() > 100_000.0
            || target.1.abs() > 100_000.0);

    let nav_app = app.clone();
    with_cn_menu_linked(
        app,
        external_cancel,
        move |cv, frame, device, cancel| {
            let read_list = |cv: &mut SidecarClient, frame: &Path| {
                if story_push {
                    abort_if_dangerous_resource_screen(cv, frame)?;
                }
                cv.read_cn_story_list(frame).map_err(|e| e.to_string())
            };
            if is_gate_list || is_offmap_sentinel {
                let current_view = read_list(cv, frame)?;
                if !current_view.rows.is_empty()
                    && view_matches_any_chapter_title(&current_view, &chapter_quest_titles)
                {
                    return Ok(current_view);
                }
                if story_push && is_offmap_sentinel {
                    if let Some(view) = verified_next_story_spot(
                        cv, frame, device, cancel, &map, &chapter_quest_titles,
                    )? {
                        return Ok(view);
                    }
                }
                if is_offmap_sentinel {
                    return Err(format!(
                        "「{title}」无固定地图地点，请先在游戏内打开该节列表后点「重新核对并继续」，或在清单中选择其他起始节次"
                    ));
                }
                let size = input_size_for_frame(device, frame)?;
                let reached = ChapterNavigation {
                    app: &nav_app,
                    cv,
                    frame,
                    device,
                    cancel,
                    size,
                }
                .reach(&map, &catalog, &[], false)
                .is_ok();
                if reached {
                    let view = observe_with_recovery(&nav_app, cv, device, cancel, frame, false, |cv, frame, _| {
                        read_list(cv, frame)
                    })?;
                    if !view.rows.is_empty() {
                        return Ok(view);
                    }
                }
                return Err(format!(
                    "未能自动进入「{}」的主线物语列表；请确认已在终端 → 主线物语解锁该章节后点「重新核对并继续」",
                    map.war
                ));
            }

            let opened = open_chapter_spot_listing(
                &nav_app,
                cv,
                frame,
                device,
                cancel,
                &map,
                &catalog,
                &spot,
                &spot_names,
                target,
                format!(
                    "当前地图未找到地点「{spot}」；若「{title}」已通关，请在清单中选择当前实际进度节次重新启动，否则请核对前置解锁进度"
                ),
                false,
            );
            if let Err(err) = opened {
                return story_spot_fallback(err, story_push, || {
                    verified_next_story_spot(cv, frame, device, cancel, &map, &chapter_quest_titles)
                });
            }
            observe_with_recovery(&nav_app, cv, device, cancel, frame, false, |cv, frame, _| {
                read_list(cv, frame)
            })
        },
    )
    .await
}

fn pending_story_row(row: &crate::screen::StoryQuestRow) -> bool {
    !row.is_free_quest
        && (!row.locked || row.item_cost)
        && row.cleared != Some(true)
        && !super::super::cn_chapter_clear::is_non_story_activity_title(&row.title)
}

fn has_uncleared_story_row(view: &crate::screen::StoryQuestListView) -> bool {
    view.rows.iter().any(pending_story_row)
}

impl crate::screen::StoryQuestListView {
    // Both newly opened spots and lists already on screen must be returned to
    // story_phase for item-price decisions. Keeping a list does not permit a tap.
    fn has_story_gate_or_cost(&self) -> bool {
        self.map_action.is_some()
            || !self.point_gate_text.is_empty()
            || self
                .rows
                .iter()
                .any(|r| pending_story_row(r) && (r.item_cost || r.ap.is_none()))
    }

    fn has_zero_ap_story(&self) -> bool {
        self.rows
            .iter()
            .any(|r| pending_story_row(r) && r.ap == Some(0))
    }

    pub(in crate::commands::automation) fn into_story_map_list(self) -> Option<Self> {
        (self.has_story_gate_or_cost() || self.has_zero_ap_story()).then_some(self)
    }
}

const SAFE_SUBPAGES: [&str; 19] = [
    "御主任务",
    "礼物盒",
    "个人空间",
    "编队",
    "强化",
    "商店",
    "活动报酬",
    "好友",
    "道具",
    "魔术礼装",
    "图鉴",
    "圣晶片交换",
    "达芬奇工房",
    "公告",
    "通知",
    "从者",
    "概念礼装",
    "指令纹章",
    "灵衣",
];

fn is_safe_closable_subpage_header(rows: &[crate::screen::OcrFragment]) -> bool {
    rows.iter().any(|f| {
        if f.ocr_confidence < 0.85 {
            return false;
        }
        let canon = canonical(&f.text);
        SAFE_SUBPAGES.iter().any(|kw| canon.contains(kw))
    })
}

pub(super) fn is_non_story_activity_chrome(
    header: &[OcrFragment],
    read_story_list: impl FnOnce() -> Result<crate::screen::StoryQuestListView, crate::screen::CvError>,
) -> Result<bool, String> {
    let header_non_story = header.iter().any(|f| {
        f.ocr_confidence >= 0.85
            && ["冠位戴冠战", "最终物资补给", "每日任务"]
                .iter()
                .any(|kw| canonical(&f.text).contains(kw))
    });
    if header_non_story {
        return Ok(true);
    }
    let list = read_story_list()?;
    Ok(!list.rows.is_empty()
        && list
            .rows
            .iter()
            .all(|r| super::super::cn_chapter_clear::is_non_story_activity_title(&r.title)))
}

fn dismiss_story_info_modal_if_present(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    size: (u32, u32),
) -> Result<bool, String> {
    dismiss_safe_cn_modal_if_present(cv, frame, device, cancel, size)
}

fn abort_if_dangerous_resource_screen(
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

#[derive(Clone, Copy)]
pub(super) enum SpotSearch<'a> {
    ZeroAp,
    CurrentMap,
    Catalog(&'a [String]),
}

pub(super) fn search_spot_pages(
    mut view: StoryQuestListView,
    search: SpotSearch<'_>,
    mut scroll: impl FnMut() -> Result<Option<StoryQuestListView>, String>,
) -> Result<Option<StoryQuestListView>, String> {
    let mut visited = Vec::new();
    loop {
        // Return price and gate evidence to the normal decision path. A
        // successful search never authorizes tapping a row.
        if view.has_story_gate_or_cost() {
            return Ok(Some(view));
        }
        let found = match search {
            SpotSearch::ZeroAp => view.has_zero_ap_story(),
            SpotSearch::CurrentMap => {
                super::super::cn_chapter_clear::blocked_story_push_view(&view, true)
                    || has_uncleared_story_row(&view)
            }
            SpotSearch::Catalog(titles) => view_matches_any_chapter_title(&view, titles),
        };
        if found {
            return Ok(Some(view));
        }
        if !view.can_scroll_story(&visited)? {
            return Ok(None);
        }
        visited.push(view.scroll_signature());
        let Some(next) = scroll()? else {
            return Err("未能核实地点列表，未确认到底，请手动核对后继续".into());
        };
        view = next;
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum InterludePage {
    Archive,
    Spot,
    Map,
    Other,
}

// The archive and ordinary spots share the top-left close button. Identify
// banners before attempting to read rows, including after pre-battle Back.
pub(super) fn interlude_page(
    header: &[OcrFragment],
    buttons: &[OcrFragment],
    banners: &[OcrFragment],
    terminal: bool,
    read_list: impl FnOnce() -> Result<StoryQuestListView, crate::screen::CvError>,
) -> Result<InterludePage, String> {
    if is_main_interlude_archive(header, buttons, banners, terminal) {
        return Ok(InterludePage::Archive);
    }
    if terminal
        || archive_number(header).is_some()
        || header.iter().any(|f| {
            f.ocr_confidence >= 0.85 && SAFE_SUBPAGES.contains(&canonical(&f.text).as_str())
        })
        || is_non_story_activity_chrome(header, read_list)?
    {
        return Ok(InterludePage::Other);
    }
    if unique_label(buttons, "关闭").is_some() {
        Ok(InterludePage::Spot)
    } else {
        Ok(InterludePage::Map)
    }
}

fn scan_open_spot(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    size: (u32, u32),
    search: SpotSearch<'_>,
) -> Result<Option<StoryQuestListView>, String> {
    let read_page = |cv: &mut SidecarClient| -> Result<StoryQuestListView, String> {
        for attempt in 0..3 {
            if attempt > 0 {
                cancel.wait(Duration::from_millis(350));
                super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
            }
            abort_if_dangerous_resource_screen(cv, frame)?;
            let view = cv.read_cn_story_list(frame).map_err(|e| e.to_string())?;
            if view.has_story_gate_or_cost()
                || (!view.rows.is_empty()
                    && unique_label(&read(cv, frame, BUTTON_AREA)?, "关闭").is_some())
            {
                return Ok(view);
            }
        }
        Err("未读清地点列表或关闭按钮，未确认到底，请手动核对后继续".into())
    };
    let found = search_spot_pages(read_page(cv)?, search, || {
        abort_if_dangerous_resource_screen(cv, frame)?;
        cancel.check()?;
        let from = Point::new(0.74, 0.76).to_physical(size.0, size.1);
        let to = Point::new(0.74, 0.28).to_physical(size.0, size.1);
        crate::touch::swipe_settled_with_cv(device, cv, size, from, to, 420, 240)?;
        cancel.wait(Duration::from_millis(750));
        super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
        read_page(cv).map(Some)
    })?;
    // Returning None always means both a confirmed bottom and a fresh
    // observation of the map. No caller may fall through to generic Back.
    if found.is_none() {
        close_story_spot(cv, frame, device, cancel, size)?;
    }
    Ok(found)
}

pub(super) fn returned_to_story_map(
    buttons: &[OcrFragment],
    menu: bool,
    terminal: bool,
    list_visible: bool,
) -> bool {
    menu && !list_visible
        && !is_cn_terminal(terminal, menu, buttons)
        && !buttons.iter().any(|row| canonical(&row.text) == "关闭")
        && map_hud(buttons) != MapHud::Transition
}

pub(super) fn verify_spot_closed(
    mut observe: impl FnMut() -> Result<bool, String>,
) -> Result<(), String> {
    for _ in 0..3 {
        if observe()? {
            return Ok(());
        }
    }
    Err("未确认地点列表已关闭并返回地图，已停止寻路，请核对后继续".into())
}

fn close_story_spot(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    size: (u32, u32),
) -> Result<(), String> {
    abort_if_dangerous_resource_screen(cv, frame)?;
    let close =
        unique_label(&read(cv, frame, BUTTON_AREA)?, "关闭").ok_or("地点列表已变化，未点击关闭")?;
    tap_and_refresh(cv, device, frame, cancel, size, close, 500)?;
    verify_spot_closed(|| {
        cancel.wait(Duration::from_millis(200));
        super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
        abort_if_dangerous_resource_screen(cv, frame)?;
        let buttons = read(cv, frame, BUTTON_AREA)?;
        let menu = cv
            .find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?
            .found;
        let terminal = cv
            .find_element_by_name(Some(frame), "Enhancement", "terminalTitle")?
            .found;
        let list_visible = !cv
            .read_cn_story_list(frame)
            .map_err(|e| e.to_string())?
            .rows
            .is_empty();
        Ok(returned_to_story_map(
            &buttons,
            menu,
            terminal,
            list_visible,
        ))
    })
}

#[derive(Default)]
pub(super) struct ViewportProbes(Vec<(&'static str, f64, f64)>);

impl ViewportProbes {
    pub(super) fn unprobed(&self, kind: &str, x: f64, y: f64) -> bool {
        !self.0.iter().any(|(prior, px, py)| {
            *prior == kind && (px - x).abs() < 0.015 && (py - y).abs() < 0.015
        })
    }

    pub(super) fn record(&mut self, kind: &'static str, x: f64, y: f64) {
        self.0.push((kind, x, y));
    }
}

pub(super) enum MapPass {
    Finished(Option<StoryQuestListView>),
    Unsettled,
    Descend,
}

// A fresh pass drops all globe coordinates, probes and pan history.
pub(super) fn search_map_layers(
    mut search: impl FnMut(bool) -> Result<MapPass, String>,
) -> Result<Option<StoryQuestListView>, String> {
    for child in [false, true] {
        match search(child)? {
            MapPass::Finished(view) => return Ok(view),
            MapPass::Descend => continue,
            MapPass::Unsettled if child => {
                return Err("奏章子地图转场未稳定，请等待画面稳定后点「重新核对并继续」".into());
            }
            // An initial non-map screen may still be routed via the archive.
            MapPass::Unsettled => return Ok(None),
        }
    }
    Err("白纸化地球地图层级反复变化，请手动核对".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MapHud {
    Globe,
    Chapter,
    Transition,
}

pub(super) fn map_hud(buttons: &[OcrFragment]) -> MapHud {
    let present = |label| buttons.iter().any(|r| canonical(&r.text) == label);
    if unique_label(buttons, "管理室").is_some() && !present("返回") {
        MapHud::Globe
    } else if unique_label(buttons, "返回").is_some() && !present("管理室") {
        MapHud::Chapter
    } else {
        MapHud::Transition
    }
}

// Transient frames are read-only. The caller must locate a new marker on
// the settled frame, never reuse one observed before the transition.
pub(super) fn settle_map_buttons(
    mut buttons: Vec<OcrFragment>,
    polls: usize,
    mut refresh: impl FnMut() -> Result<Vec<OcrFragment>, String>,
) -> Result<Vec<OcrFragment>, String> {
    for _ in 1..polls {
        if unique_label(&buttons, "关闭").is_some() || map_hud(&buttons) != MapHud::Transition {
            break;
        }
        buttons = refresh()?;
    }
    Ok(buttons)
}

fn read_settled_map_buttons(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    polls: usize,
) -> Result<Vec<OcrFragment>, String> {
    settle_map_buttons(read(cv, frame, BUTTON_AREA)?, polls, || {
        cancel.wait(Duration::from_millis(700));
        super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
        cancel.check()?;
        abort_if_dangerous_resource_screen(cv, frame)?;
        read(cv, frame, BUTTON_AREA)
    })
}

pub(super) fn refreshed_fallback(
    marker: &crate::screen::MapNextMarkerResult,
    kind: &str,
    point: Point,
) -> Option<Point> {
    let same = |x: f64, y: f64| (point.x - x).abs() < 0.015 && (point.y - y).abs() < 0.015;
    if kind == "下一个" {
        return (marker.found && same(marker.tap_x, marker.tap_y))
            .then(|| Point::new(marker.tap_x, marker.fallback_tap_y));
    }
    let mut badges = marker.spot_badges.iter().filter(|b| same(b.tap_x, b.tap_y));
    let badge = badges.next()?;
    badges.next().is_none().then(|| Point::new(badge.tap_x, badge.fallback_tap_y))
}

pub(super) enum SpotProbe {
    Primary,
    Fallback,
    Poll,
}

impl SpotProbe {
    // A fallback is a request to re-identify the target on the last guarded
    // frame. Neither map layer retains the old fallback coordinates.
    pub(super) fn resolve(
        self,
        kind: &str,
        original: Point,
        refresh: impl FnOnce() -> Result<crate::screen::MapNextMarkerResult, String>,
    ) -> Result<Option<Point>, String> {
        match self {
            Self::Poll => Ok(None),
            Self::Primary => Ok(Some(original)),
            Self::Fallback => refreshed_fallback(&refresh()?, kind, original)
                .map(Some)
                .ok_or_else(|| "地图标记已变化，未点击原备用位置".into()),
        }
    }
}

// Return true exclusively for a verified globe -> chapter transition.
pub(super) fn probe_map_spot_candidate(
    buttons: &[OcrFragment],
    child: bool,
    mut observe: impl FnMut(SpotProbe) -> Result<(Vec<OcrFragment>, bool), String>,
) -> Result<bool, String> {
    let origin = map_hud(buttons);
    if origin == MapHud::Transition || (child && origin != MapHud::Chapter) {
        return Err("未确认当前地图层级，未点击地点".into());
    }
    if origin == MapHud::Chapter {
        let mut next_tap = SpotProbe::Primary;
        for poll in 0..9 {
            let (opened, menu) = observe(std::mem::replace(&mut next_tap, SpotProbe::Poll))?;
            if unique_label(&opened, "关闭").is_some() {
                return Ok(false);
            }
            match map_hud(&opened) {
                MapHud::Globe => return Err("奏章地图已返回白纸化地球，未重复点击".into()),
                MapHud::Transition => continue,
                MapHud::Chapter if poll == 0 && menu => next_tap = SpotProbe::Fallback,
                MapHud::Chapter => return Ok(false),
            }
        }
        return Err("地点转场未稳定，未重复点击".into());
    }

    for tap in [SpotProbe::Primary, SpotProbe::Fallback] {
        let start = Instant::now();
        let mut next_tap = tap;
        let mut stayed_on_globe = true;
        for poll in 0..9 {
            let (opened, menu) = observe(std::mem::replace(&mut next_tap, SpotProbe::Poll))?;
            if unique_label(&opened, "关闭").is_some() {
                return Ok(false);
            }
            if map_hud(&opened) == MapHud::Chapter {
                return Ok(true);
            }
            // A blank or overlapping HUD is not proof that the globe stayed put.
            stayed_on_globe &= map_hud(&opened) == MapHud::Globe && menu;
            if poll == 8 || start.elapsed() >= Duration::from_millis(4500) {
                if !stayed_on_globe {
                    return Err("白纸化地球转场未稳定，未重复点击".into());
                }
                break;
            }
        }
    }
    Err("未能从白纸化地球进入奏章，请手动打开章节地图后继续".into())
}

/// If the current frame is an open chapter map, locate and open the next
/// playable 0 AP story / side-story spot:
/// 1. Wait for a stable map HUD before processing markers or info modals.
/// 2. Probe the floating gold `下一个` spot and any orange `(1)/(2)` spot badges
///    on the current viewport. Return item-cost rows for a manual pause.
/// 3. If nothing unlocked is visible yet, pan systematically across the map
///    quadrants to uncover off-screen side-quest spots (e.g. OC3 Dubai 特别观光关卡).
fn try_open_next_map_spot(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    size: (u32, u32),
    settle_polls: usize,
    search: SpotSearch<'_>,
) -> Result<Option<crate::screen::StoryQuestListView>, String> {
    search_map_layers(|child| {
        if child {
            // The Back label can appear before the zoom animation finishes.
            cancel.wait(Duration::from_millis(450));
            super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
        }
        search_map_layer(cv, frame, device, cancel, size, settle_polls, search, child)
    })
}

// Only the zero-cost interlude route handles tutorial overlays here. During
// a globe zoom an overlapping or duplicated map label is never a tap target.
pub(super) fn map_tutorial_allowed(search: SpotSearch<'_>, buttons: &[OcrFragment]) -> bool {
    matches!(search, SpotSearch::ZeroAp)
        && !buttons.iter().any(|r| matches!(canonical(&r.text).as_str(), "返回" | "管理室" | "关闭"))
}

pub(super) fn map_tutorial_target(
    close: Option<Point>,
    forward: &[OcrFragment],
    menu: bool,
) -> Option<(Point, u64)> {
    close.map(|point| (point, 750)).or_else(|| {
        crate::runner::detect_cn_tutorial_forward_button(forward, menu)
            .map(|point| (point, 650))
    })
}

fn search_map_layer(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    size: (u32, u32),
    settle_polls: usize,
    search: SpotSearch<'_>,
    child: bool,
) -> Result<MapPass, String> {
    let mut map_buttons = None;
    for attempt in 0..settle_polls.max(1) {
        cancel.check()?;
        abort_if_dangerous_resource_screen(cv, frame)?;
        let buttons = read(cv, frame, BUTTON_AREA)?;
        if unique_label(&buttons, "关闭").is_some() {
            // A closing animation can reveal an archive during settling.
            let header = read(cv, frame, [0.47, 0., 0.53, 0.12])?;
            let banners = if header_is_empty(&header) {
                read(cv, frame, BANNER_AREA)?
            } else {
                vec![]
            };
            if is_main_interlude_archive(&header, &buttons, &banners, false) {
                if child {
                    return Err("奏章转场后返回了物语目录，请重新核对地图".into());
                }
                return Ok(MapPass::Finished(None));
            }
            if let Some(view) = scan_open_spot(cv, frame, device, cancel, size, search)? {
                return Ok(MapPass::Finished(Some(view)));
            }
            map_buttons = Some(read_settled_map_buttons(cv, frame, device, cancel, settle_polls)?);
            break;
        }
        if map_hud(&buttons) == MapHud::Transition {
            if map_tutorial_allowed(search, &buttons) {
                let close = cv.find_element_by_name(Some(frame), "InterludeCompletion", "tutorial_close")
                    .ok().filter(|m| m.found).map(|m| Point::new(m.x, m.y));
                let (forward, menu) = if close.is_some() {
                    (Vec::new(), false)
                } else {
                    let menu = cv.find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?.found;
                    (read(cv, frame, [0.78, 0.88, 0.21, 0.11])?, menu)
                };
                if let Some((pt, delay)) = map_tutorial_target(close, &forward, menu) {
                    cancel.check()?;
                    tap_and_refresh(cv, device, frame, cancel, size, pt, delay)?;
                    continue;
                }
                if dismiss_story_info_modal_if_present(cv, frame, device, cancel, size)? {
                    continue;
                }
            }
            if attempt + 1 < settle_polls {
                cancel.wait(Duration::from_millis(700));
                super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
            }
            continue;
        }
        if dismiss_story_info_modal_if_present(cv, frame, device, cancel, size)? {
            continue;
        }
        map_buttons = Some(buttons);
        break;
    }
    let Some(mut buttons) = map_buttons else {
        return Ok(MapPass::Unsettled);
    };

    let origin = map_hud(&buttons);
    if origin == MapHud::Transition || (child && origin != MapHud::Chapter) {
        return Err("未确认当前地图层级，停止搜索".into());
    }

    // Sweep current viewport first, then perform a 4-row x 2-column snake scan
    // from bottom-right up to top-right so every pixel of a 2048x2048+ map is
    // covered (e.g. 马里昂酒店/郊外的沙漠/旧迪拜 in the lower half as well as
    // 迪拜海滩/商业街/迪拜机场 in the upper half).
    const PAN_MOVES: [Option<((f64, f64), (f64, f64))>; 10] = [
        None,
        Some(((0.76, 0.78), (0.24, 0.22))), // pan toward bottom-right
        Some(((0.76, 0.78), (0.24, 0.22))), // anchor bottom-right (马里昂酒店 / 郊外的沙漠)
        Some(((0.22, 0.50), (0.80, 0.50))), // row 3: bottom-left (旧迪拜)
        Some(((0.50, 0.24), (0.50, 0.78))), // step up to row 2 left
        Some(((0.80, 0.50), (0.22, 0.50))), // row 2: mid-right (市中心 / 马里昂酒店 / 商业街)
        Some(((0.50, 0.24), (0.50, 0.78))), // step up to row 1 right (商业街 / 迪拜机场)
        Some(((0.22, 0.50), (0.80, 0.50))), // row 1: upper-left (迪拜海滩 / 迪拜购物中心)
        Some(((0.50, 0.24), (0.50, 0.78))), // step up to row 0 top-left
        Some(((0.80, 0.50), (0.22, 0.50))), // row 0: top-right
    ];

    for (pan_idx, pan) in PAN_MOVES.iter().enumerate() {
        cancel.check()?;
        abort_if_dangerous_resource_screen(cv, frame)?;
        if pan_idx > 0 {
            buttons = read_settled_map_buttons(cv, frame, device, cancel, settle_polls)?;
            if map_hud(&buttons) != origin || unique_label(&buttons, "关闭").is_some() {
                return Err("地图层级已变化，停止移动地图".into());
            }
        }
        if let Some(((fx, fy), (tx, ty))) = pan {
            let from = Point::new(*fx, *fy).to_physical(size.0, size.1);
            let to = Point::new(*tx, *ty).to_physical(size.0, size.1);
            crate::touch::swipe_settled_with_cv(device, cv, size, from, to, 420, 220)?;
            cancel.wait(Duration::from_millis(650));
            super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
            abort_if_dangerous_resource_screen(cv, frame)?;
            buttons = read_settled_map_buttons(cv, frame, device, cancel, settle_polls)?;
            if map_hud(&buttons) != origin || unique_label(&buttons, "关闭").is_some() {
                return Err("移动后地图层级已变化，停止探测地点".into());
            }
            if dismiss_story_info_modal_if_present(cv, frame, device, cancel, size)? {
                abort_if_dangerous_resource_screen(cv, frame)?;
                buttons = read_settled_map_buttons(cv, frame, device, cancel, settle_polls)?;
            }
        }

        // A pan invalidates screen coordinates even when the marker layout
        // looks identical. Keep no screen-space keys outside this viewport.
        let mut probes = ViewportProbes::default();
        for probe_idx in 0..8 {
            cancel.check()?;
            abort_if_dangerous_resource_screen(cv, frame)?;
            if probe_idx > 0 {
                buttons = read_settled_map_buttons(cv, frame, device, cancel, settle_polls)?;
            }
            if map_hud(&buttons) != origin || unique_label(&buttons, "关闭").is_some() {
                return Err("地图层级已变化，停止探测地点".into());
            }
            let marker = cv
                .find_cn_map_next_marker(Some(frame))
                .map_err(|e| e.to_string())?;
            if probe_idx == 0 {
                eprintln!(
                    "[story auto] pan={pan_idx} next={}({:.3}) badges={}",
                    marker.found,
                    marker.score,
                    marker.spot_badges.len()
                );
            }
            if !marker.found {
                let header = read(cv, frame, [0.47, 0., 0.53, 0.14])?;
                let ooku = header.iter().any(|r| {
                    r.ocr_confidence >= 0.90
                        && (r.text.contains("大奥") || r.text.contains("德川回天迷宫"))
                });
                if ooku
                    || header
                        .iter()
                        .any(|r| r.text.contains("虚数") || r.text.contains("幻想急航"))
                {
                    let view = cv.read_cn_story_list(frame).map_err(|e| e.to_string())?;
                    if let Some(view) = view.into_story_map_list() {
                        return Ok(MapPass::Finished(Some(view)));
                    }
                    if !ooku {
                        return Err("虚数海图未确认无消耗声呐格或 0 AP 探查关，请手动核对".into());
                    }
                    // An orange badge alone proves neither the room's price
                    // nor the absence of a route choice. Do not probe it.
                    return Err(
                        "大奥未找到可核对的未清 0 AP 房间，可能是死路或机关，请手动选择路线".into(),
                    );
                }
            }
            let mut candidates: Vec<(&'static str, f64, f64)> = Vec::new();
            if marker.found {
                candidates.push(("下一个", marker.tap_x, marker.tap_y));
            }
            for badge in marker
                .spot_badges
                .iter()
                .filter(|_| matches!(search, SpotSearch::ZeroAp))
            {
                let dup = candidates.iter().any(|(_, cx, cy)| {
                    (*cx - badge.tap_x).abs() < 0.065 && (*cy - badge.tap_y).abs() < 0.085
                });
                if !dup {
                    candidates.push(("橙标地点", badge.tap_x, badge.tap_y));
                }
            }
            let next_candidate = candidates
                .into_iter()
                .find(|(kind, tx, ty)| probes.unprobed(kind, *tx, *ty));
            let Some((kind, tx, ty)) = next_candidate else {
                break;
            };
            eprintln!(
                "[story auto] pan={pan_idx} probe={probe_idx} map {kind} fresh_tap=({tx:.3},{ty:.3})"
            );
            let original = Point::new(tx, ty);
            if probe_map_spot_candidate(&buttons, child, |probe| {
                cancel.check()?;
                let tap = probe.resolve(kind, original, || {
                    cv.find_cn_map_next_marker(Some(frame)).map_err(|e| e.to_string())
                })?;
                if let Some(point) = tap {
                    cancel.check()?;
                    tap_and_refresh(cv, device, frame, cancel, size, point, 950)?;
                } else {
                    cancel.wait(Duration::from_millis(450));
                    super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
                }
                cancel.check()?;
                abort_if_dangerous_resource_screen(cv, frame)?;
                let buttons = read(cv, frame, BUTTON_AREA)?;
                let menu = cv
                    .find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?
                    .found;
                Ok((buttons, menu))
            })? {
                return Ok(MapPass::Descend);
            }
            if let Some(view) = scan_open_spot(cv, frame, device, cancel, size, search)? {
                return Ok(MapPass::Finished(Some(view)));
            }
            probes.record(kind, tx, ty);
        }
    }
    Ok(MapPass::Finished(None))
}

/// Automatically advance to the next 0 AP Main Interlude story quest list:
/// 1. If already on a chapter map (or inside a finished spot list of that map)
///    whose map shows the floating gold `下一个` story arrow, tap that spot
///    directly without leaving the chapter.
/// 2. Otherwise step back via the fixed top-left 关闭 / 返回 / 管理室 button to
///    Terminal, open the gold 主线物语 archive, enter the first uncompleted
///    chapter, and if it opens a map, tap its `下一个` spot automatically.
pub(super) async fn open_main_interlude_story_list(
    app: crate::ProfileApp,
    external_cancel: Option<Arc<AtomicBool>>,
    current_map_only: bool,
) -> Result<Option<crate::screen::StoryQuestListView>, String> {
    with_cn_menu_linked(
        app,
        external_cancel,
        move |cv, frame, device, cancel| {
            let size = input_size_for_frame(device, frame)?;

            let mut in_archive = false;
            let search = if current_map_only { SpotSearch::CurrentMap } else { SpotSearch::ZeroAp };
            // Phase 0: Check current chapter map first (closing a finished spot list once if needed).
            // First abort immediately on any AP-recovery or defeat/continue screen before any input.
            abort_if_dangerous_resource_screen(cv, frame)?;
            {
                cancel.check()?;
                let buttons = if current_map_only {
                    let buttons = read_settled_map_buttons(cv, frame, device, cancel, 8)?;
                    if map_hud(&buttons) == MapHud::Transition && unique_label(&buttons, "关闭").is_none() {
                        return Err("当前地图转场未稳定，请等待画面稳定后点「重新核对并继续」".into());
                    }
                    buttons
                } else {
                    read(cv, frame, BUTTON_AREA)?
                };
                let header = read(cv, frame, [0.47, 0., 0.53, 0.12])?;
                let menu = cv
                    .find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?
                    .found;
                let terminal_title = cv
                    .find_element_by_name(Some(frame), "Enhancement", "terminalTitle")?
                    .found;
                let terminal = is_cn_terminal(terminal_title, menu, &buttons);
                if menu && !terminal {
                    // Dismiss any centered info/unlock modal (`[关闭]`) that leaves
                    // outer `管理室` / `菜单` chrome undimmed in the background.
                    let dismissed = dismiss_story_info_modal_if_present(cv, frame, device, cancel, size)?;
                    // If resuming while a pure-story start confirmation dialog
                    // (`该任务没有战斗 / 是否开始任务？ [取消] [任务开始]`) or duplicate
                    // reward replacement dialog (`关于灵衣的替换 [取消] [开始]`) is
                    // covering the quest list, dismiss `取消` first so we can re-verify
                    // AP == 0 on the underlying quest list cleanly.
                    let has_story_confirm = if cv
                        .find_element_by_name(Some(frame), "InterludeList", "start_button")
                        .is_ok_and(|m| m.found)
                    {
                        let body = read(cv, frame, [0.20, 0.24, 0.60, 0.48])?;
                        crate::runner::is_cn_story_start_confirm_body(&body)
                            || crate::runner::is_cn_story_reward_replacement_body(&body)
                    } else {
                        let start_btns = read(cv, frame, [0.52, 0.70, 0.28, 0.16])?;
                        if start_btns
                            .iter()
                            .any(|f| f.ocr_confidence >= 0.90 && f.text.replace(' ', "").contains("开始"))
                        {
                            let body = read(cv, frame, [0.20, 0.24, 0.60, 0.40])?;
                            crate::runner::story_reward_replacement_start_button(&body, &start_btns)
                                .is_some()
                        } else {
                            false
                        }
                    };
                    if has_story_confirm {
                        let cancel_rows = read(cv, frame, [0.22, 0.70, 0.26, 0.16])?;
                        if let Some(cancel_pt) = unique_label(&cancel_rows, "取消") {
                            tap_and_refresh(cv, device, frame, cancel, size, cancel_pt, 700)?;
                            let resumed =
                                cv.read_cn_story_list(frame).map_err(|e| e.to_string())?;
                            if !resumed.point_gate_text.is_empty() || has_uncleared_story_row(&resumed) {
                                return Ok(Some(resumed));
                            }
                        }
                    }
                    let (header, buttons) = if dismissed || has_story_confirm {
                        abort_if_dangerous_resource_screen(cv, frame)?;
                        (read(cv, frame, [0.47, 0., 0.53, 0.12])?, read(cv, frame, BUTTON_AREA)?)
                    } else {
                        (header, buttons)
                    };
                    let banners = if unique_label(&buttons, "关闭").is_some() && header_is_empty(&header) {
                        read(cv, frame, BANNER_AREA)?
                    } else {
                        vec![]
                    };
                    let page = interlude_page(&header, &buttons, &banners, terminal, || cv.read_cn_story_list(frame))?;
                    in_archive = page == InterludePage::Archive;
                    if page == InterludePage::Spot {
                        if let Some(list) = scan_open_spot(cv, frame, device, cancel, size, search)? {
                            return Ok(Some(list));
                        }
                    }
                    if matches!(page, InterludePage::Map | InterludePage::Spot) {
                        if let Some(view) = try_open_next_map_spot(cv, frame, device, cancel, size, 8, search)? {
                            return Ok(Some(view));
                        }
                    }
                }
            }

            if current_map_only { return Ok(None); }

            // Phase 1: Reach the 主线物语 archive from any menu/map/list page.
            let mut terminal_states: Vec<Vec<(String, i32)>> = Vec::new();
            let mut upward = false;
            let mut scrolls: usize = 0;
            let mut back_steps: usize = 0;
            let mut missing_menu: usize = 0;
            for _ in 0..48 {
                if in_archive { break; }
                cancel.check()?;
                abort_if_dangerous_resource_screen(cv, frame)?;
                if dismiss_story_info_modal_if_present(cv, frame, device, cancel, size)? {
                    continue;
                }
                let header = read(cv, frame, [0.47, 0., 0.53, 0.12])?;
                let buttons = read(cv, frame, BUTTON_AREA)?;
                let menu_match =
                    cv.find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?;
                let menu = menu_match.found;
                let terminal_title = cv
                    .find_element_by_name(Some(frame), "Enhancement", "terminalTitle")?
                    .found;
                let terminal = is_cn_terminal(terminal_title, menu, &buttons);

                if !menu {
                    // Dismiss chapter/event tutorial overlays (diamond `[X]` at top-right,
                    // or multi-page tutorial bottom-right `[前进]`), post-battle reward
                    // continue prompts (`请点击游戏界面`), or residual story cutscenes.
                    if let Ok(m) = cv.find_element_by_name(
                        Some(frame),
                        "InterludeCompletion",
                        "tutorial_close",
                    ) {
                        if m.found {
                            tap_and_refresh(
                                cv,
                                device,
                                frame,
                                cancel,
                                size,
                                Point::new(m.x, m.y),
                                750,
                            )?;
                            continue;
                        }
                    }
                    let reward_pt = cv
                        .find_element_by_name(Some(frame), "InterludeCompletion", "reward_continue")
                        .ok()
                        .filter(|m| m.found)
                        .map(|m| Point::new(m.x, m.y))
                        .or_else(|| {
                            let bot_rect = crate::runner::CN_REWARD_CONTINUE_OCR_AREA;
                            read(cv, frame, [bot_rect.x, bot_rect.y, bot_rect.w, bot_rect.h])
                                .ok()
                                .and_then(|rows| crate::runner::cn_reward_continue_ocr_point(&rows))
                        });
                    if let Some(pt) = reward_pt {
                        tap_and_refresh(cv, device, frame, cancel, size, pt, 700)?;
                        continue;
                    }
                    let forward_rows = read(cv, frame, [0.78, 0.88, 0.21, 0.11])?;
                    if let Some(pt) = unique_label(&forward_rows, "前进") {
                        tap_and_refresh(cv, device, frame, cancel, size, pt, 650)?;
                        continue;
                    }
                    // When backing out from `助战选择` inside a `战斗前编队` quest, FGO asks
                    // `关卡中断 / 将返回关卡选择界面 / 将不消耗道具 [否] [是]`. Confirm `是`
                    // so we return directly to the spot quest list and re-verify AP == 0.
                    let abort_body = read(cv, frame, [0.25, 0.28, 0.50, 0.38])?;
                    let abort_yes = read(cv, frame, [0.53, 0.68, 0.26, 0.16])?;
                    if let Some(yes_pt) =
                        crate::runner::story_abort_quest_confirm_yes_button(&abort_body, &abort_yes)
                    {
                        back_steps += 1;
                        tap_and_refresh(cv, device, frame, cancel, size, yes_pt, 900)?;
                        continue;
                    }
                    let detected = cv
                        .detect(Some(frame))
                        .unwrap_or(crate::screen::Screen::Unknown);
                    if detected == crate::screen::Screen::BattleResultFriendRequest {
                        tap_and_refresh(
                            cv,
                            device,
                            frame,
                            cancel,
                            size,
                            crate::runner::BATTLE_RESULT_FRIEND_SKIP,
                            700,
                        )?;
                        continue;
                    }
                    if detected == crate::screen::Screen::InterludeStory {
                        let skip_pt = if cv
                            .find_element_by_name(Some(frame), "InterludeStory", "skip_confirm")
                            .is_ok_and(|m| m.found)
                        {
                            cv.find_element_by_name(Some(frame), "InterludeStory", "skip_yes")
                                .ok()
                                .filter(|m| m.found)
                                .map(|m| Point::new(m.x, m.y))
                        } else {
                            cv.find_element_by_name(Some(frame), "InterludeStory", "skip")
                                .ok()
                                .filter(|m| m.found)
                                .map(|m| Point::new(m.x, m.y))
                        };
                        if let Some(pt) = skip_pt {
                            tap_and_refresh(cv, device, frame, cancel, size, pt, 700)?;
                            continue;
                        }
                    }
                    let header_joined: String = header
                        .iter()
                        .filter(|r| r.ocr_confidence >= 0.85)
                        .map(|r| canonical(&r.text))
                        .collect();
                    let on_prebattle = matches!(
                        detected,
                        crate::screen::Screen::SupportSelect
                            | crate::screen::Screen::TeamConfirm
                            | crate::screen::Screen::TeamChange
                            | crate::screen::Screen::ServantSelect
                    ) || header_joined.contains("队伍确认")
                        || header_joined.contains("助战选择")
                        || header_joined.contains("选择助战")
                        || header_joined.contains("编成变更");
                    if on_prebattle && back_steps < 10 {
                        if let Some(back) = unique_label(&buttons, "返回") {
                            back_steps += 1;
                            tap_and_refresh(cv, device, frame, cancel, size, back, 800)?;
                            continue;
                        }
                    }

                    // If stranded on a safe non-spending subpage without bottom-right `菜单`
                    // (e.g. `御主任务`, `礼物盒`, `个人空间`, `商店`, `编队`), tap top-left
                    // `关闭` / `返回` to return to the main navigation flow cleanly.
                    if back_steps < 10 {
                        if let Some(close_or_back) = unique_label(&buttons, "关闭")
                            .or_else(|| unique_label(&buttons, "返回"))
                        {
                            let right_title = read(cv, frame, [0.80, 0., 0.20, 0.12])?;
                            if is_safe_closable_subpage_header(&header)
                                || is_safe_closable_subpage_header(&right_title)
                            {
                                back_steps += 1;
                                tap_and_refresh(
                                    cv,
                                    device,
                                    frame,
                                    cancel,
                                    size,
                                    close_or_back,
                                    750,
                                )?;
                                continue;
                            }
                        }
                    }

                    missing_menu += 1;
                    if missing_menu >= 8 {
                        return Err(format!(
                            "当前画面未检测到游戏菜单（{}），请回到终端或章节页面后点「重新核对并继续」",
                            without_menu(menu_match.score, header.iter().chain(&buttons))
                        ));
                    }
                    cancel.wait(Duration::from_millis(550));
                    capture_frame(cv, device, frame, cancel)?;
                    continue;
                }
                missing_menu = 0;

                // If dismissing an info modal revealed an open chapter map directly,
                // tap its gold `下一个` spot without leaving the chapter.
                if back_steps == 0
                    && !terminal
                    && unique_label(&buttons, "关闭").is_none()
                    && unique_label(&buttons, "返回")
                        .or_else(|| unique_label(&buttons, "管理室"))
                        .is_some()
                    && !is_non_story_activity_chrome(&header, || cv.read_cn_story_list(frame))?
                {
                    if let Some(view) = try_open_next_map_spot(cv, frame, device, cancel, size, 6, SpotSearch::ZeroAp)?
                    {
                        return Ok(Some(view));
                    }
                }

                let banners = if terminal
                    || archive_number(&header) == Some(ARCHIVE_MAIN_INTERLUDE)
                    || (unique_label(&buttons, "关闭").is_some() && header_is_empty(&header))
                {
                    read(cv, frame, BANNER_AREA)?
                } else {
                    vec![]
                };

                if !terminal && unique_label(&buttons, "关闭").is_some() {
                    match interlude_page(&header, &buttons, &banners, terminal, || cv.read_cn_story_list(frame))? {
                        InterludePage::Archive => {
                            in_archive = true;
                            break;
                        }
                        InterludePage::Spot => {
                            if let Some(view) = scan_open_spot(cv, frame, device, cancel, size, search)? {
                                return Ok(Some(view));
                            }
                            continue;
                        }
                        InterludePage::Other | InterludePage::Map => {}
                    }
                }

                if terminal {
                    if let Some(point) = archive_entry(&banners, ARCHIVE_MAIN_INTERLUDE) {
                        tap_and_refresh(cv, device, frame, cancel, size, point, 750)?;
                        continue;
                    }
                    let state: Vec<_> = banners
                        .iter()
                        .filter(|r| {
                            r.ocr_confidence >= 0.90
                                && !(r.region.y > 0.84
                                    && r.region.x > 0.85
                                    && canonical(&r.text) == "菜单")
                        })
                        .map(|r| (canonical(&r.text), (r.region.y * 30.).round() as i32))
                        .collect();
                    if terminal_states.contains(&state) || scrolls >= 16 {
                        if upward {
                            return Err("在国服终端未找到「主线物语」入口，请确认开放进度".into());
                        }
                        upward = true;
                        terminal_states.clear();
                        scrolls = 0;
                    }
                    terminal_states.push(state);
                    scrolls += 1;
                    let top = Point::new(0.72, 0.27).to_physical(size.0, size.1);
                    let bottom = Point::new(0.72, 0.74).to_physical(size.0, size.1);
                    let (from, to) = if upward { (top, bottom) } else { (bottom, top) };
                    cancel.check()?;
                    crate::touch::swipe_settled_with_cv(device, cv, size, from, to, 420, 240)?;
                    cancel.wait(Duration::from_millis(650));
                    capture_frame(cv, device, frame, cancel)?;
                    continue;
                }

                if let Some(back) = unique_label(&buttons, "关闭")
                    .or_else(|| unique_label(&buttons, "返回"))
                    .or_else(|| unique_label(&buttons, "管理室"))
                {
                    if back_steps >= 10 {
                        return Err("连续点击左上角返回后仍未回到终端，请检查模拟器画面后重试".into());
                    }
                    back_steps += 1;
                    tap_and_refresh(cv, device, frame, cancel, size, back, 650)?;
                    continue;
                }

                return Err("当前画面无可返回的终端入口，请回到游戏终端或章节地图后重试".into());
            }

            if !in_archive {
                return Err("未能自动进入「主线物语」，请查看模拟器画面后重试".into());
            }

            // Phase 2: Inside 主线物语, find and open the first uncompleted chapter,
            // then either start its direct quest list or tap its floating `下一个` spot.
            let mut archive_states: Vec<Vec<(String, i32)>> = Vec::new();
            let mut archive_upward = false;
            let mut archive_scrolls: usize = 0;
            for _ in 0..32 {
                cancel.check()?;
                let current_view = cv.read_cn_story_list(frame).map_err(|e| e.to_string())?;
                if !current_view.point_gate_text.is_empty() || has_uncleared_story_row(&current_view) {
                    return Ok(Some(current_view));
                }
                let banners = read(cv, frame, BANNER_AREA)?;
                if let Some((chapter_label, point)) =
                    pick_uncompleted_main_interlude_banner(&banners)
                {
                    let (x, y) = point.to_physical(size.0, size.1);
                    cancel.check()?;
                    device.tap(x, y)?;
                    for _ in 0..10 {
                        cancel.wait(Duration::from_millis(650));
                        capture_frame(cv, device, frame, cancel)?;
                        let header = read(cv, frame, [0.47, 0., 0.53, 0.12])?;
                        let buttons = read(cv, frame, BUTTON_AREA)?;
                        let next_banners = if unique_label(&buttons, "关闭").is_some()
                            && header_is_empty(&header)
                        {
                            read(cv, frame, BANNER_AREA)?
                        } else {
                            vec![]
                        };
                        if !is_main_interlude_archive(&header, &buttons, &next_banners, false) {
                            break;
                        }
                    }
                    let opened_view = cv.read_cn_story_list(frame).map_err(|e| e.to_string())?;
                    if !opened_view.point_gate_text.is_empty() || has_uncleared_story_row(&opened_view) {
                        return Ok(Some(opened_view));
                    }
                    if let Some(view) = try_open_next_map_spot(cv, frame, device, cancel, size, 14, SpotSearch::ZeroAp)?
                    {
                        return Ok(Some(view));
                    }
                    return Err(format!(
                        "已自动打开主线物语「{chapter_label}」，但未检测到可点击的「下一个」指引或未通关剧情列表；请核对画面（例如多层地图切换）后点「重新核对并继续」"
                    ));
                }
                let state: Vec<_> = banners
                    .iter()
                    .filter(|r| {
                        r.ocr_confidence >= 0.90
                            && !(r.region.y > 0.84
                                && r.region.x > 0.85
                                && canonical(&r.text) == "菜单")
                    })
                    .map(|r| (canonical(&r.text), (r.region.y * 30.).round() as i32))
                    .collect();
                if archive_states.contains(&state) || archive_scrolls >= 12 {
                    if archive_upward {
                        return Ok(None);
                    }
                    archive_upward = true;
                    archive_states.clear();
                    archive_scrolls = 0;
                }
                archive_states.push(state);
                archive_scrolls += 1;
                let top = Point::new(0.72, 0.27).to_physical(size.0, size.1);
                let bottom = Point::new(0.72, 0.74).to_physical(size.0, size.1);
                let (from, to) = if archive_upward {
                    (top, bottom)
                } else {
                    (bottom, top)
                };
                cancel.check()?;
                crate::touch::swipe_settled_with_cv(device, cv, size, from, to, 420, 240)?;
                cancel.wait(Duration::from_millis(650));
                capture_frame(cv, device, frame, cancel)?;
            }
            Ok(None)
        },
    )
    .await
}

#[cfg(test)]
mod subpage_exit_tests {
    use super::is_safe_closable_subpage_header;
    use crate::screen::{NormRect, OcrFragment};

    fn frag(text: &str, conf: f64) -> OcrFragment {
        OcrFragment {
            text: text.into(),
            region: NormRect {
                x: 0.82,
                y: 0.01,
                w: 0.16,
                h: 0.08,
            },
            ocr_confidence: conf,
        }
    }

    #[test]
    fn recognizes_safe_closable_fgo_subpages_and_rejects_unknown_headers() {
        assert!(is_safe_closable_subpage_header(&[frag("御主任务", 0.99)]));
        assert!(is_safe_closable_subpage_header(&[frag("礼物盒", 0.96)]));
        assert!(is_safe_closable_subpage_header(&[frag("个人空间", 0.95)]));
        assert!(!is_safe_closable_subpage_header(&[frag("御主任务", 0.50)]));
        assert!(!is_safe_closable_subpage_header(&[frag("AP恢复", 0.99)]));
        assert!(!is_safe_closable_subpage_header(&[frag("战斗败北", 0.99)]));
    }
}
