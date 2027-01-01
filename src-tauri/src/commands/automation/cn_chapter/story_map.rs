//! Find the next story spot on the chapter map.
use super::map_view::{
    BANNER_AREA, BUTTON_AREA, abort_if_dangerous_resource_screen, map_retry_modal_blocked, read,
    read_chapter_header,
};
use super::runtime::{ChapterNavigation, is_cn_terminal, open_chapter_spot_listing};
use crate::adb;
use crate::commands::automation::cn_enhancement_entry::with_cn_menu_linked;
use crate::commands::automation::cn_nav::{
    capture_frame, dismiss_safe_cn_modal_if_present, input_size_for_frame,
    observe_with_recovery, tap_and_refresh,
};
use crate::commands::quest_guide::{QuestGuideCache, chapter_map_for};
use crate::commands::quest_map::ChapterMap;
use crate::device_operation::OperationCancellation;
use crate::screen::look::{watch_page, Look, PAGE};
use crate::screen::{OcrFragment, Point, SidecarClient, StoryQuestListView};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use super::NavError;
use super::readings::{
    ChapterCatalog, canonical, chapter_matches, header_is_empty, is_main_interlude_archive,
    spot_label, unique_label,
};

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

/// For a quest the catalogue gives no place. None is an answer about the game: this is
/// the map of the chapter, it stood still, and a full sweep met no 「下一个」. Whatever
/// could not be read is an error instead.
fn marked_story_spot(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    map: &ChapterMap,
    chapter_quest_titles: &[String],
) -> Result<Option<StoryQuestListView>, String> {
    let other = format!("没能核实当前是不是「{}」的地图，未移动地图", map.war);
    watch_page(PAGE, |_| {
        super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
        abort_if_dangerous_resource_screen(cv, frame)?;
        let header = read_chapter_header(map, |area| read(cv, frame, area))?;
        let here = chapter_matches(&header, &map.war, &map.long_name);
        Ok(Look::when(here, (), &other))
    })?;
    let size = input_size_for_frame(device, frame)?;
    let search = SpotSearch::Catalog(chapter_quest_titles);
    match sweep_map(cv, frame, device, cancel, size, 6, search)? {
        (Some(view), _) if view_matches_any_chapter_title(&view, chapter_quest_titles) => {
            Ok(Some(view))
        }
        (Some(_), _) => Err("打开的地点不是本章的剧情，未点击关卡".into()),
        (None, true) => Ok(None),
        (None, false) => Err("看到了「下一个」或地图没停稳，但没读清对应的关卡".into()),
    }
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

/// 「序幕」 opens more than one chapter. An open list proves which chapter it belongs to
/// only by a title that no other chapter has.
pub(super) fn titles_of_this_chapter_only(maps: &[ChapterMap], map: &ChapterMap, titles: &[String]) -> Vec<String> {
    let others: HashSet<String> = maps
        .iter()
        // Reruns repeat the titles of the same story under the same name.
        .filter(|m| m.long_name != map.long_name && m.war != map.war)
        .flat_map(|m| m.spots.iter().flat_map(|s| s.quests.iter()))
        .map(|q| canonical(&q.name))
        .collect();
    titles.iter().filter(|t| !others.contains(&canonical(t))).cloned().collect()
}

pub(crate) enum StoryQuestPlace {
    List(StoryQuestListView),
    /// The map of this chapter is open and has nothing marked 「下一个」. Only for quests
    /// that the catalogue gives no place on the map.
    NothingNext,
    /// The game itself marks the whole chapter 「完成」, with no number left on it.
    ChapterCleared(String),
}

/// What an error of the way there means: a finished chapter is not one.
fn cleared_or(error: NavError) -> Result<StoryQuestPlace, String> {
    match error {
        NavError::ChapterAlreadyCleared(message) => Ok(StoryQuestPlace::ChapterCleared(message)),
        error => Err(error.into_message()),
    }
}

pub(super) async fn locate_story_chapter_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
    chapter_quest_titles: Vec<String>,
    story_push: bool,
    external_cancel: Option<Arc<AtomicBool>>,
) -> Result<StoryQuestPlace, String> {
    let map = chapter_map_for(app.clone(), cache.clone(), quest_id, true).await?;
    let (catalog, own_titles) = cache
        .with_chapter_maps(|maps| {
            (
                ChapterCatalog::new(maps, &map),
                titles_of_this_chapter_only(maps, &map, &chapter_quest_titles),
            )
        })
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
                let known = if story_push { &chapter_quest_titles } else { &own_titles };
                if !current_view.rows.is_empty() && view_matches_any_chapter_title(&current_view, known) {
                    return Ok(StoryQuestPlace::List(current_view));
                }
                if is_offmap_sentinel && !story_push {
                    // The last list may belong to another chapter. Stand on the right
                    // map first, then follow the marker the game puts there.
                    let size = input_size_for_frame(device, frame)?;
                    let way = ChapterNavigation { app: &nav_app, cv: &mut *cv, frame, device, cancel, size }
                        .reach(&map, &catalog, &[], true);
                    if let Err(error) = way {
                        return cleared_or(error);
                    }
                    let marked =
                        marked_story_spot(cv, frame, device, cancel, &map, &chapter_quest_titles)?;
                    return Ok(marked.map_or(StoryQuestPlace::NothingNext, StoryQuestPlace::List));
                }
                if story_push && is_offmap_sentinel {
                    if let Some(view) = verified_next_story_spot(
                        cv, frame, device, cancel, &map, &chapter_quest_titles,
                    )? {
                        return Ok(StoryQuestPlace::List(view));
                    }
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
                .reach(&map, &catalog, &[], !story_push);
                if let Err(NavError::ChapterAlreadyCleared(message)) = reached {
                    return Ok(StoryQuestPlace::ChapterCleared(message));
                }
                if reached.is_ok() {
                    let view = observe_with_recovery(&nav_app, cv, device, cancel, frame, false, |cv, frame, _| {
                        read_list(cv, frame)
                    })?;
                    if !view.rows.is_empty() {
                        return Ok(StoryQuestPlace::List(view));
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
                !story_push,
            );
            if let Err(err) = opened {
                if matches!(err, NavError::ChapterAlreadyCleared(_)) {
                    return cleared_or(err);
                }
                return story_spot_fallback(err, story_push, || {
                    verified_next_story_spot(cv, frame, device, cancel, &map, &chapter_quest_titles)
                })
                .map(StoryQuestPlace::List);
            }
            observe_with_recovery(&nav_app, cv, device, cancel, frame, false, |cv, frame, _| {
                read_list(cv, frame)
            })
            .map(StoryQuestPlace::List)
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

pub(super) fn has_uncleared_story_row(view: &crate::screen::StoryQuestListView) -> bool {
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

    fn has_story_within(&self, max_ap: u32) -> bool {
        self.rows
            .iter()
            .any(|r| pending_story_row(r) && r.ap.is_some_and(|ap| ap <= max_ap))
    }

    pub(in crate::commands::automation) fn into_story_map_list(self, max_ap: u32) -> Option<Self> {
        (self.has_story_gate_or_cost() || self.has_story_within(max_ap)).then_some(self)
    }
}

pub(super) const SAFE_SUBPAGES: [&str; 19] = [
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

pub(super) fn is_safe_closable_subpage_header(rows: &[crate::screen::OcrFragment]) -> bool {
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

pub(super) fn dismiss_story_info_modal_if_present(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    size: (u32, u32),
) -> Result<bool, String> {
    dismiss_safe_cn_modal_if_present(cv, frame, device, cancel, size)
}

#[derive(Clone, Copy)]
pub(super) enum SpotSearch<'a> {
    /// Main Interlude spots with a story that costs at most this much AP.
    Interlude(u32),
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
            SpotSearch::Interlude(max_ap) => view.has_story_within(max_ap),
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

pub(super) fn scan_open_spot(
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

/// The sonar map of 虚数大海战 has cells instead of spots. 奏章Ⅰ 虚数罗针内界 is an
/// ordinary map that shares only the word 虚数, so its own words rule the sea out.
pub(super) fn is_imaginary_sea(header: &[OcrFragment]) -> bool {
    let title: String = header.iter().map(|r| canonical(&r.text)).collect();
    let has = |words: &[&str]| words.iter().any(|word| title.contains(word));
    has(&["幻想急航", "幻想海沟", "虚数大海战", "虚数怪理"])
        || (title.contains("虚数") && !has(&["罗针", "内界", "平面", "之月", "奏章"]))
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

pub(super) fn read_settled_map_buttons(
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
/// playable story / side-story spot:
/// 1. Wait for a stable map HUD before processing markers or info modals.
/// 2. Probe the floating gold `下一个` spot and any orange `(1)/(2)` spot badges
///    on the current viewport. Return item-cost rows for a manual pause.
/// 3. If nothing unlocked is visible yet, pan systematically across the map
///    quadrants to uncover off-screen side-quest spots (e.g. OC3 Dubai 特别观光关卡).
pub(super) fn try_open_next_map_spot(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    size: (u32, u32),
    settle_polls: usize,
    search: SpotSearch<'_>,
) -> Result<Option<crate::screen::StoryQuestListView>, String> {
    sweep_map(cv, frame, device, cancel, size, settle_polls, search).map(|(view, _)| view)
}

/// Without a list, the second value says whether the map really has no 「下一个」: it
/// stood still, was swept in full, and no marker showed up anywhere.
fn sweep_map(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    size: (u32, u32),
    settle_polls: usize,
    search: SpotSearch<'_>,
) -> Result<(Option<StoryQuestListView>, bool), String> {
    let (mut settled, mut marked) = (true, false);
    let view = search_map_layers(|child| {
        if child {
            // The Back label can appear before the zoom animation finishes.
            cancel.wait(Duration::from_millis(450));
            super::super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
        }
        let pass =
            search_map_layer(cv, frame, device, cancel, size, settle_polls, search, child, &mut marked)?;
        settled &= !matches!(pass, MapPass::Unsettled);
        Ok(pass)
    })?;
    Ok((view, settled && !marked))
}

// Only the interlude route handles tutorial overlays here. During
// a globe zoom an overlapping or duplicated map label is never a tap target.
pub(super) fn map_tutorial_allowed(search: SpotSearch<'_>, buttons: &[OcrFragment]) -> bool {
    matches!(search, SpotSearch::Interlude(_))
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
    marked: &mut bool,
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
            *marked |= marker.found;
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
                if ooku || is_imaginary_sea(&header) {
                    let view = cv.read_cn_story_list(frame).map_err(|e| e.to_string())?;
                    let max_ap = match search {
                        SpotSearch::Interlude(max_ap) => max_ap,
                        SpotSearch::CurrentMap | SpotSearch::Catalog(_) => 0,
                    };
                    if let Some(view) = view.into_story_map_list(max_ap) {
                        return Ok(MapPass::Finished(Some(view)));
                    }
                    if !ooku {
                        return Err("虚数海图未确认无消耗声呐格或可推进的探查关，请手动核对".into());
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
                .filter(|_| matches!(search, SpotSearch::Interlude(_)))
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
