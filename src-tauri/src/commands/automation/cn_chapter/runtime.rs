//! Reach a chapter from the terminal and open the listing of one spot.
use super::map_view::{
    BANNER_AREA, BUTTON_AREA, MapFrames, OpenListingOutcome, abort_if_dangerous_resource_screen,
    observe_map_after_pan, observe_map_frame, open_spot_at, other_chapter_visible, read,
    read_chapter_header, read_listing_plaque, read_map, read_map_body, scan_map_spots,
    unverified_listing, verify_map_after_pan, verify_open_listing,
};
use crate::adb;
use crate::commands::automation::cn_nav::{input_size_for_frame, observe_with_recovery};
use crate::commands::quest_guide::{QuestGuideCache, chapter_map_for};
use crate::commands::quest_map::ChapterMap;
use crate::device_operation::OperationCancellation;
use crate::screen::{OcrFragment, Point, SidecarClient};
use std::path::Path;
use std::time::Duration;
use super::NavError;
use super::readings::{
    is_main_interlude_archive,
    ChapterCatalog, MapIdentity, archive_number, banner_match, Slide, SlideLook, canonical, chapter_matches,
    header_is_empty, map_identity, map_pan_swipe_endpoints, missed_label_area, spot_label,
    spot_name_has_distinct_coords, spot_point, unique_label, world_header,
};
use super::routing::{
    ChapterRoute, ListingAction, ListingRoute, MenuObservation, PanAction, PanPlanner,
    RouteAction, MAP_SCALE,
};

pub(super) struct Arrival {
    size: (u32, u32),
    header: Vec<OcrFragment>,
    buttons: Vec<OcrFragment>,
    map_spots: Option<Vec<OcrFragment>>,
    locations: Vec<OcrFragment>,
}

pub(super) struct ChapterNavigation<'a> {
    pub(super) app: &'a crate::ProfileApp,
    pub(super) cv: &'a mut SidecarClient,
    pub(super) frame: &'a Path,
    pub(super) device: &'a adb::Adb,
    pub(super) cancel: &'a OperationCancellation,
    pub(super) size: (u32, u32),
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
    pub(super) fn reach(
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
        // A list still slides after its page opened. A tap would hit what comes next.
        let mut slide = Slide::default();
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
                    let archive = route.archive_here(&header, &buttons);
                    let map_spots = if !terminal
                        && menu
                        && on_map_buttons
                        && !target_chapter
                        && !other_chapter
                        && archive.is_none()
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
                            || archive.is_some()
                            || (menu
                                && unique_label(&buttons, "关闭").is_some()
                                && header_is_empty(&header)))
                    {
                        read(cv, frame, BANNER_AREA)?
                    } else {
                        vec![]
                    };
                    // The header of 主线物语 is empty. Only its banners tell what it is.
                    let marked = terminal || is_main_interlude_archive(&header, &buttons, &banners, terminal);
                    let terminal_badges = if skip_cleared_banner
                        && marked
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
            match slide.look(&view.banners) {
                SlideLook::AtRest => {}
                SlideLook::Again => {
                    need_fresh = true;
                    continue;
                }
                SlideLook::NeverRests => {
                    return Err(NavError::Uncertain(
                        "终端或章节列表一直在移动，请等画面稳定后重试".into(),
                    ));
                }
            }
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
                    slide.expect_page();
                }
                RouteAction::Tap(point) => {
                    eprintln!("[chapter route] tap {:.3},{:.3}", point.x, point.y);
                    self.cancel.check()?;
                    crate::touch::tap_humanized_with_cv(self.device, self.cv, self.size, point)?;
                    need_fresh = true;
                    slide = Slide::default();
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
pub(super) fn open_chapter_spot_listing(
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
        let names: Vec<_> = spot_names.iter().map(|s| spot_label(s)).collect();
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
                    let mut rows = scan_map_spots(map, catalog, retry, |area| {
                        read_map(cv, frame, cancel, area)
                    })?;
                    // On the same frame, or the name could belong to a map moved since.
                    if let Some(area) = missed_label_area(&rows, map, spot_names, target, MAP_SCALE) {
                        let is_target = |r: &OcrFragment| names.contains(&spot_label(&r.text));
                        let mut closer = read_map(cv, frame, cancel, area)?;
                        closer.retain(is_target);
                        if !closer.is_empty() {
                            rows.retain(|r| !is_target(r));
                            rows.append(&mut closer);
                        }
                    }
                    Ok(rows)
                },
            )
        };
        let mut planner = PanPlanner::new(map);
        let point = loop {
            let rows = match prefetched_rows.take() {
                // Read before the target was known to be missing. Look again, closer.
                Some(rows) if missed_label_area(&rows, map, spot_names, target, MAP_SCALE).is_some() => {
                    scan_spots(cv, false)?
                }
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
