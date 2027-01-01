//! Pure chapter-menu, map-panning, and spot quest-list transitions, independent of device input.
use super::readings::{
    archive_for, archive_number, banner_match, fold_look_alikes, has_unread_archive, terminal_archive_entry, canonical, chapter_matches,
    evaluate_banner_clear_status, fallback_archive_for, is_bottom_left_map_hud,
    is_bottom_right_map_hud, is_lb7_map, is_main_interlude_archive, is_map_hud_zone,
    under_interlude_label, lb7_layer_tab_point, lb7_preferred_layer, map_drag_scaled, map_geometry_trust,
    listing_spot_matches, map_spots_confirm_chapter, resolve_free_card_title, spot_label,
    spot_name_has_distinct_coords, spot_point_disambiguated, unique_label, world_header,
    BannerClearVerdict, ARCHIVE_MAIN_INTERLUDE,
};
use super::NavError;
use crate::commands::automation::cn_daily::quest_row;
use crate::commands::quest_map::ChapterMap;
use crate::screen::{OcrFragment, Point, TerminalBannerBadge};

const MAX_TERMINAL_SCROLLS: usize = 24;

/// True when an OCR fragment carries readable terminal/archive banner text rather
/// than bare AP/countdown/UI chrome (so empty or AP-only reads never masquerade
/// as confirmed list bounds for `NavError::ChapterNotFound`).
fn is_readable_banner_fragment(text: &str) -> bool {
    let c = canonical(text);
    if c.is_empty() {
        return false;
    }
    let stripped: String = c
        .chars()
        .filter(|ch| !ch.is_ascii_digit() && !matches!(ch, '/' | '.' | '+' | ':' | '-'))
        .collect();
    if stripped.is_empty()
        || matches!(
            stripped.as_str(),
            "AP" | "LV"
                | "LEVEL"
                | "CLEAR"
                | "NEW"
                | "NEXT"
                | "FREE"
                | "EVENT"
                | "菜单"
                | "返回"
                | "关闭"
                | "管理室"
                | "消费AP"
                | "消耗AP"
                | "剩余"
                | "剩余天"
                | "剩余小时"
                | "剩余分钟"
                | "活动"
                | "关卡"
        )
    {
        return false;
    }
    let cjk = stripped.chars().filter(|ch| (*ch as u32) >= 0x4E00).count();
    let alpha = stripped.chars().filter(|ch| ch.is_alphabetic()).count();
    cjk >= 2 || alpha >= 3
}

/// True when a quest-row OCR fragment carries a readable quest title rather than
/// bare AP cost, recommended level, progress counters, or static card labels.
fn is_readable_quest_title_fragment(text: &str) -> bool {
    let c = canonical(text);
    if c.is_empty()
        || matches!(
            c.as_str(),
            "自由"
                | "自由关卡"
                | "主线"
                | "主线关卡"
                | "报酬"
                | "首通"
                | "剩余"
                | "进行度"
                | "战利品"
                | "推荐等级"
                | "建议等级"
                | "活动"
                | "关卡"
        )
    {
        return false;
    }
    let stripped: String = c
        .chars()
        .filter(|ch| !ch.is_ascii_digit() && !matches!(ch, '/' | '.' | '+' | ':' | '-'))
        .collect();
    if stripped.is_empty()
        || matches!(
            stripped.as_str(),
            "AP" | "LV"
                | "LEVEL"
                | "CLEAR"
                | "NEW"
                | "NEXT"
                | "FREE"
                | "消费AP"
                | "消耗AP"
                | "推荐等级"
                | "建议等级"
                | "推荐LV"
                | "建议LV"
                | "剩余"
                | "进行度"
        )
    {
        return false;
    }
    let cjk = stripped.chars().filter(|ch| (*ch as u32) >= 0x4E00).count();
    let alpha = stripped.chars().filter(|ch| ch.is_alphabetic()).count();
    cjk >= 1 || alpha >= 2
}

#[derive(Default)]
pub(super) struct ChapterRoute {
    previous_click: Option<String>,
    unchanged: usize,
    search_states: Vec<Vec<(String, i32)>>,
    upward: bool,
    scrolls: usize,
    last_page: String,
    missing_menu: usize,
    unsettled_ui_frames: usize,
    saw_known_page: bool,
    back_steps: usize,
    tried_archives: Vec<&'static str>,
    seeking_fallback_archive: Option<&'static str>,
    empty_banner_frames: usize,
    saw_readable_down_end: bool,
    saw_readable_up_end: bool,
    skip_cleared_banner: bool,
    recentered_banner: bool,
    saw_unread_archive: bool,
    /// The archive whose banner was tapped last, until the terminal shows again.
    opened_archive: Option<&'static str>,
    /// Looks at the opened page that did not tell which page it is.
    unclear_looks: usize,
    archive_taps: usize,
}

/// A page slides in piece by piece: 关闭 can stand there before the title does.
const UNCLEAR_LOOKS: usize = 5;
const MAX_ARCHIVE_TAPS: usize = 3;

#[derive(Debug)]
pub(super) enum RouteAction {
    Arrived,
    Tap(Point),
    Scroll { upward: bool },
    Wait,
}

pub(super) enum ListingAction {
    Read,
    Map,
    Close(Point),
    Wait,
}

#[derive(Default)]
pub(super) struct ListingRoute<'a> {
    pub(super) competitors: &'a [std::collections::HashSet<String>],
    pub(super) closed_unknown_listing: bool,
    pub(super) closing: bool,
    pub(super) waits: usize,
    pub(super) button_waits: usize,
    pub(super) map_seen: bool,
}

impl ListingRoute<'_> {
    pub(super) fn next(
        &mut self,
        header: &[OcrFragment],
        buttons: &[OcrFragment],
        locations: &[OcrFragment],
        map_spots: &[OcrFragment],
        map: &ChapterMap,
        target_names: &[String],
    ) -> Result<ListingAction, String> {
        let map_button = unique_label(buttons, "返回").or_else(|| unique_label(buttons, "管理室"));
        let same_chapter = chapter_matches(header, &map.war, &map.long_name)
            || (map_button.is_some()
                && unique_label(buttons, "关闭").is_none()
                && map_spots_confirm_chapter(map_spots, &map.spots, self.competitors));
        if self.closing {
            self.map_seen |= map_button.is_some();
            if same_chapter && map_button.is_some() {
                self.closing = false;
                self.waits = 0;
                return Ok(ListingAction::Map);
            }
            self.waits += 1;
            if self.waits >= 12 {
                return Err(if self.map_seen {
                    "已回到地图，但未读清当前章节，请待画面稳定后重试"
                } else {
                    "旧地点列表未关闭，请手动回到章节地图后重试"
                }
                .into());
            }
            return Ok(ListingAction::Wait);
        }
        if !same_chapter {
            return Err("未能读清当前章节，请待画面稳定后重新定位".into());
        }
        if let Some(close) = unique_label(buttons, "关闭") {
            self.button_waits = 0;
            if let Some(target) = listing_spot_matches(locations, map, target_names) {
                if target && !spot_name_has_distinct_coords(map, target_names) {
                    return Ok(ListingAction::Read);
                }
                self.closing = true;
                self.waits = 0;
                return Ok(ListingAction::Close(close));
            }
            self.waits += 1;
            if self.waits < 3 {
                return Ok(ListingAction::Wait);
            }
            if self.closed_unknown_listing {
                return Err("未能核对当前地点列表，请手动回到章节地图后重试".into());
            }
            self.closed_unknown_listing = true;
            self.closing = true;
            self.waits = 0;
            return Ok(ListingAction::Close(close));
        }
        if map_button.is_some() {
            self.button_waits = 0;
            return Ok(ListingAction::Map);
        }
        // Wait through transient chapter-entry animations where the top-right header
        // fades in before the top-left `管理室`/`返回`/`关闭` button finishes sliding in.
        self.button_waits += 1;
        if self.button_waits < 6 {
            return Ok(ListingAction::Wait);
        }
        Err("未能核对章节地图或地点列表，请重新定位".into())
    }
}

pub(super) struct MenuObservation {
    pub(super) header: Vec<OcrFragment>,
    pub(super) buttons: Vec<OcrFragment>,
    pub(super) banners: Vec<OcrFragment>,
    pub(super) menu: bool,
    pub(super) menu_score: f64,
    pub(super) terminal: bool,
    pub(super) map_spots_confirmed: bool,
    pub(super) terminal_badges: Option<Vec<TerminalBannerBadge>>,
}

/// The title screen, a battle, an unfinished login and a menu button that was
/// just missed all look the same to the user. Reports come without a screenshot,
/// so the error has to tell them apart.
pub(super) fn without_menu<'a>(
    score: f64,
    rows: impl IntoIterator<Item = &'a OcrFragment>,
) -> String {
    let texts: Vec<_> = rows
        .into_iter()
        .map(|r| r.text.trim())
        .filter(|text| !text.is_empty())
        .take(3)
        .collect();
    let seen = if texts.is_empty() {
        "没有读到菜单文字".into()
    } else {
        format!("只读到「{}」", texts.join("、"))
    };
    format!("{seen}，菜单按钮相似度 {score:.2}")
}

impl ChapterRoute {
    pub(super) fn with_skip_cleared_banner(skip_cleared_banner: bool) -> Self {
        Self {
            skip_cleared_banner,
            ..Self::default()
        }
    }

    /// The archive this page belongs to. Its number stands at the very edge of the
    /// screen and is the first thing to go unread, so 主线记录 alone counts as the
    /// archive whose banner was just tapped. A number that was read always wins.
    pub(super) fn archive_here(
        &self,
        header: &[OcrFragment],
        buttons: &[OcrFragment],
    ) -> Option<&'static str> {
        archive_number(header).or_else(|| {
            let opened = self.opened_archive.filter(|&a| a != ARCHIVE_MAIN_INTERLUDE)?;
            unique_label(buttons, "关闭")?;
            header
                .iter()
                .any(|r| r.ocr_confidence >= 0.9 && r.text.replace(' ', "").starts_with("主线记录"))
                .then_some(opened)
        })
    }

    /// Opens an archive, but not over and over when its page is never recognised.
    fn open_archive(
        &mut self,
        number: &'static str,
        point: Point,
        page: String,
    ) -> Result<RouteAction, NavError> {
        if self.archive_taps >= MAX_ARCHIVE_TAPS {
            return Err(NavError::Uncertain(format!(
                "打开「{}」{MAX_ARCHIVE_TAPS} 次都没认出里面的页面。请先在游戏里手动打开目标章节的地图，再重新开始",
                if number == ARCHIVE_MAIN_INTERLUDE {
                    "主线物语".into()
                } else {
                    format!("主线记录 {number}")
                }
            )));
        }
        self.archive_taps += 1;
        self.opened_archive = Some(number);
        self.unclear_looks = 0;
        self.previous_click = Some(page);
        Ok(RouteAction::Tap(point))
    }

    #[cfg(test)]
    pub(super) fn next(
        &mut self,
        view: &MenuObservation,
        map: &ChapterMap,
        headers: &[(String, String)],
    ) -> Result<RouteAction, String> {
        self.next_typed(view, map, headers)
            .map_err(NavError::into_message)
    }

    pub(super) fn next_typed(
        &mut self,
        view: &MenuObservation,
        map: &ChapterMap,
        headers: &[(String, String)],
    ) -> Result<RouteAction, NavError> {
        let in_target_chapter = !view.terminal
            && (chapter_matches(&view.header, &map.war, &map.long_name)
                || view.map_spots_confirmed);
        let in_other_chapter = !view.terminal
            && headers
                .iter()
                .any(|(war, full)| chapter_matches(&view.header, war, full));
        let world =
            !view.terminal && !in_target_chapter && !in_other_chapter && world_header(&view.header);
        let archive = self.archive_here(&view.header, &view.buttons).or_else(|| {
            is_main_interlude_archive(&view.header, &view.buttons, &view.banners, view.terminal)
                .then_some(ARCHIVE_MAIN_INTERLUDE)
        });
        let page = if view.terminal {
            "terminal".into()
        } else if in_target_chapter {
            format!("chapter-map:{}", canonical(&map.long_name))
        } else if world {
            match (
                unique_label(&view.buttons, "返回"),
                unique_label(&view.buttons, "管理室"),
            ) {
                (Some(_), None) => "ordeal-world:region".into(),
                (None, Some(_)) => "ordeal-world:globe".into(),
                // A fading or overlapping control is not evidence of a page change.
                _ => {
                    self.unsettled_ui_frames += 1;
                    if self.unsettled_ui_frames >= 8 {
                        return Err(NavError::Uncertain(
                            "未能核对白纸化地球页面，请查看模拟器后重新定位".into(),
                        ));
                    }
                    return Ok(RouteAction::Wait);
                }
            }
        } else if let Some(number) = archive {
            format!("archive-{number}")
        } else if view.menu && view.header.is_empty() && view.buttons.is_empty() {
            // When returning to CN Terminal or switching between Ordeal Call views,
            // FGO renders the bottom-right `菜单` button ~0.3-0.6s BEFORE top-left
            // controls and top-right headers finish sliding in. Wait without
            // clearing `previous_click` or `recentered_banner`, and share the
            // consecutive unsettled-frame cap with Ordeal Call control transitions.
            self.unsettled_ui_frames += 1;
            if self.unsettled_ui_frames >= 8 {
                return Err(NavError::Uncertain("请从国服终端或章节地图开始定位".into()));
            }
            return Ok(RouteAction::Wait);
        } else {
            view.header
                .iter()
                .chain(view.buttons.iter())
                .filter(|r| r.ocr_confidence >= 0.9)
                .map(|r| canonical(&r.text))
                .collect()
        };
        if self.previous_click.as_ref() == Some(&page) {
            self.unsettled_ui_frames = 0;
            self.unchanged += 1;
            if self.unchanged >= 8 {
                return Err(NavError::Uncertain(
                    "章节菜单未切换，请查看模拟器后重新定位".into(),
                ));
            }
            return Ok(RouteAction::Wait);
        }
        // Going back at the first unclear look would close the archive just opened,
        // find it on the terminal and open it again without end. What was tapped stays
        // known meanwhile, or the archive showing once more would be tapped again.
        let unclear = view.menu
            && !view.terminal
            && !in_target_chapter
            && !in_other_chapter
            && !world
            && archive.is_none();
        if unclear && self.opened_archive.is_some() && self.unclear_looks < UNCLEAR_LOOKS {
            self.unclear_looks += 1;
            return Ok(RouteAction::Wait);
        }
        self.previous_click = None;
        self.unchanged = 0;
        if !view.menu {
            self.missing_menu += 1;
            if self.missing_menu >= 8 {
                let seen = without_menu(view.menu_score, view.header.iter().chain(&view.buttons));
                return Err(NavError::Uncertain(format!(
                    "未能读取章节菜单（{seen}）。请先在游戏里回到终端，或打开目标地图，再重新开始"
                )));
            }
            return Ok(RouteAction::Wait);
        }
        self.missing_menu = 0;
        if in_target_chapter {
            let has_top_left_control = unique_label(&view.buttons, "关闭").is_some()
                || unique_label(&view.buttons, "返回").is_some()
                || unique_label(&view.buttons, "管理室").is_some();
            if has_top_left_control {
                self.unsettled_ui_frames = 0;
                return Ok(RouteAction::Arrived);
            }
            // During chapter-entry transitions (e.g. LB6 Avalon), FGO can fade in the
            // bottom-right `菜单` and top-right chapter header before the top-left
            // `管理室`/`返回`/`关闭` button finishes sliding in. Wait for it instead of
            // returning an incomplete Arrival that immediately fails ListingRoute.
            self.unsettled_ui_frames += 1;
            if self.unsettled_ui_frames < 8 {
                return Ok(RouteAction::Wait);
            }
            return Err(NavError::Uncertain(
                "未能核对章节地图或地点列表，请重新定位".into(),
            ));
        }
        if page != self.last_page {
            self.search_states.clear();
            self.upward = false;
            self.scrolls = 0;
            self.empty_banner_frames = 0;
            self.saw_readable_down_end = false;
            self.saw_readable_up_end = false;
            self.recentered_banner = false;
            self.last_page = page.clone();
            if archive.is_some() && archive == self.seeking_fallback_archive {
                self.seeking_fallback_archive = None;
            }
        }
        let primary_archive = archive_for(&map.war, &map.long_name);
        let fallback_archive = fallback_archive_for(&map.war, &map.long_name);

        if view.terminal || world || archive.is_some() {
            if view.terminal {
                self.opened_archive = None;
            }
            self.unclear_looks = 0;
            self.back_steps = 0;
            self.unsettled_ui_frames = 0;
            self.saw_known_page = true;
            let is_appendix = |row: &OcrFragment| {
                row.ocr_confidence >= 0.85
                    && canonical(&row.text)
                        .to_ascii_lowercase()
                        .contains("appendix")
            };
            let hit = banner_match(&view.banners, &map.war, &map.long_name).filter(|hit| {
                // An appendix caption may include the chapter suffix in the same card.
                !world
                    || !view.banners.iter().any(|row| {
                        is_appendix(row)
                            && (row.region.y + row.region.h * 0.5 - hit.tap.y).abs() <= 0.12
                    })
            });
            if let Some(hit) = hit {
                let interlude = archive == Some(ARCHIVE_MAIN_INTERLUDE);
                let judged = if view.terminal {
                    Some(hit.clone())
                } else if interlude {
                    under_interlude_label(&hit, &view.banners)
                } else {
                    None
                };
                // The list opens a little scrolled, which hides the label of its first
                // banner. Unjudged, a finished one would be tapped, and that does nothing.
                if interlude
                    && self.skip_cleared_banner
                    && judged.is_none()
                    && hit.top_body_y.is_some_and(|y| y < 0.30)
                    && !self.recentered_banner
                {
                    self.recentered_banner = true;
                    return Ok(RouteAction::Scroll { upward: true });
                }
                if let Some(judged) = judged.filter(|_| self.skip_cleared_banner) {
                    match evaluate_banner_clear_status(
                        &judged,
                        &view.banners,
                        view.terminal_badges.as_deref(),
                    ) {
                        BannerClearVerdict::ConfirmedCleared => {
                            let label = if map.war.trim().is_empty() || map.war.trim() == "-" {
                                map.long_name
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            } else {
                                map.war.clone()
                            };
                            return Err(NavError::ChapterAlreadyCleared(format!(
                                "终端核对「{label}」已「完成」且无未通角标，整章已清完，自动跳过"
                            )));
                        }
                        BannerClearVerdict::NeedsRecenter { upward } if !self.recentered_banner => {
                            self.recentered_banner = true;
                            return Ok(RouteAction::Scroll { upward });
                        }
                        BannerClearVerdict::HasUnread
                        | BannerClearVerdict::NeedsRecenter { .. }
                        | BannerClearVerdict::UncertainEnter => {}
                    }
                }
                self.previous_click = Some(page);
                return Ok(RouteAction::Tap(hit.tap));
            }
            if world {
                if let Some(back) = unique_label(&view.buttons, "返回") {
                    if !self.recentered_banner
                        && view.banners.iter().any(|row| {
                            is_appendix(row)
                                || (row.ocr_confidence >= 0.85
                                    && row.region.y <= 0.30
                                    && canonical(&row.text) == "完成")
                        })
                    {
                        // Scroll toward the list start: runtime swipes top -> bottom.
                        self.recentered_banner = true;
                        return Ok(RouteAction::Scroll { upward: true });
                    }
                    self.previous_click = Some(page);
                    return Ok(RouteAction::Tap(back));
                }
            }
            if view.terminal {
                self.saw_unread_archive |= has_unread_archive(&view.banners);
                let wanted_archive = primary_archive.or(self.seeking_fallback_archive);
                if let Some(arch) = wanted_archive {
                    if !self.tried_archives.contains(&arch) {
                        if let Some(point) = terminal_archive_entry(&view.banners, arch) {
                            return self.open_archive(arch, point, page);
                        }
                    }
                }
            } else if let Some(current_arch) = archive {
                let allowed = primary_archive == Some(current_arch)
                    || (fallback_archive == Some(current_arch)
                        && !self.tried_archives.contains(&current_arch));
                if !allowed {
                    if let Some(back) = unique_label(&view.buttons, "关闭")
                        .or_else(|| unique_label(&view.buttons, "返回"))
                    {
                        self.previous_click = Some(page);
                        return Ok(RouteAction::Tap(back));
                    }
                }
            }
            let readable_banners: Vec<&OcrFragment> = view
                .banners
                .iter()
                .filter(|r| {
                    r.ocr_confidence >= 0.90
                        && !(r.region.y > 0.84 && r.region.x > 0.85 && canonical(&r.text) == "菜单")
                })
                .collect();
            let has_readable_banner = readable_banners
                .iter()
                .any(|r| is_readable_banner_fragment(&r.text));
            let state: Vec<(String, i32)> = readable_banners
                .into_iter()
                .map(|r| (canonical(&r.text), (r.region.y * 30.).round() as i32))
                .collect();
            if state.is_empty() || !has_readable_banner {
                self.empty_banner_frames += 1;
                if self.empty_banner_frames >= 4 {
                    return Err(NavError::Uncertain(
                        "终端或章节列表横幅未能读清，请确认画面稳定后重试".into(),
                    ));
                }
                return Ok(RouteAction::Wait);
            }
            self.empty_banner_frames = 0;
            let reached_end = self.search_states.contains(&state);
            if !reached_end && self.scrolls >= MAX_TERMINAL_SCROLLS {
                return Err(NavError::Uncertain(
                    "终端列表滚动已达上限但未确认扫至尽头，请查看模拟器后重试".into(),
                ));
            }
            if reached_end {
                if self.upward {
                    self.saw_readable_up_end = true;
                    if let Some(current_arch) = archive {
                        if fallback_archive == Some(current_arch)
                            && !self.tried_archives.contains(&current_arch)
                        {
                            self.tried_archives.push(current_arch);
                            if let Some(back) = unique_label(&view.buttons, "关闭")
                                .or_else(|| unique_label(&view.buttons, "返回"))
                            {
                                self.previous_click = Some(page);
                                return Ok(RouteAction::Tap(back));
                            }
                        }
                    }
                    if view.terminal {
                        if let Some(fallback) = fallback_archive {
                            if self.seeking_fallback_archive.is_none()
                                && !self.tried_archives.contains(&fallback)
                            {
                                self.seeking_fallback_archive = Some(fallback);
                                self.upward = false;
                                self.search_states.clear();
                                self.scrolls = 0;
                                self.saw_readable_down_end = false;
                                self.saw_readable_up_end = false;
                                if let Some(point) = terminal_archive_entry(&view.banners, fallback) {
                                    return self.open_archive(fallback, point, page);
                                }
                                self.search_states.push(state);
                                self.scrolls += 1;
                                return Ok(RouteAction::Scroll { upward: false });
                            }
                        }
                    }
                    let label = if map.war.trim().is_empty() || map.war.trim() == "-" {
                        map.long_name.split_whitespace().collect::<Vec<_>>().join(" ")
                    } else {
                        map.war.clone()
                    };
                    // The chapter may be behind an entry that was seen but not read.
                    // Calling it closed would skip all of its quests without a word.
                    let hidden = (primary_archive.is_some() || fallback_archive.is_some())
                        && self.saw_unread_archive;
                    if self.saw_readable_down_end && self.saw_readable_up_end && !hidden {
                        return Err(NavError::ChapterNotFound(format!(
                            "终端中未找到「{label}」，请核对章节开放进度"
                        )));
                    }
                    return Err(NavError::Uncertain(format!(
                        "未能完整核对终端列表中的「{label}」，请查看模拟器后重试"
                    )));
                }
                self.saw_readable_down_end = true;
                // Every banner passes once more on the way up, except those already here.
                self.saw_unread_archive = has_unread_archive(&view.banners);
                self.upward = true;
                self.search_states.clear();
                self.scrolls = 0;
            }
            self.search_states.push(state);
            self.scrolls += 1;
            return Ok(RouteAction::Scroll {
                upward: self.upward,
            });
        }
        // Any non-terminal menu screen with the fixed top-left 关闭 / 返回 / 管理室
        // control (chapter map, spot list, Chaldea Gate, Grand Duel list, etc.)
        // safely steps one layer back toward Terminal without manual intervention.
        if let Some(back) = unique_label(&view.buttons, "关闭")
            .or_else(|| unique_label(&view.buttons, "返回"))
            .or_else(|| unique_label(&view.buttons, "管理室"))
        {
            self.unsettled_ui_frames = 0;
            self.saw_known_page = true;
            if self.back_steps >= 10 {
                return Err(NavError::Uncertain(
                    "连续返回后仍未回到国服终端，请检查模拟器画面后重试".into(),
                ));
            }
            self.back_steps += 1;
            self.previous_click = Some(page);
            return Ok(RouteAction::Tap(back));
        }
        // Only tolerate transient non-empty unrecognized frames when we are
        // mid-navigation (we already observed a valid menu/map page earlier in
        // this route); starting cold on an unrelated screen (e.g. Battle) fails fast.
        if self.saw_known_page && self.unsettled_ui_frames < 3 {
            self.unsettled_ui_frames += 1;
            return Ok(RouteAction::Wait);
        }
        Err(NavError::Uncertain("请从国服终端或章节地图开始定位".into()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum PanAction {
    Found(Point),
    Drag(f64, f64),
    TapLayer(Point),
}

const EXPLORE_DRAGS: &[(f64, f64)] = &[(0.18, -0.22), (-0.20, 0.0), (0.0, 0.24)];

const SERPENTINE_SWEEP: &[(f64, f64)] = &[
    (-0.20, 0.0),
    (-0.20, 0.0),
    (0.0, -0.26),
    (0.20, 0.0),
    (0.20, 0.0),
    (0.20, 0.0),
    (0.20, 0.0),
    (0.0, -0.26),
    (-0.20, 0.0),
    (-0.20, 0.0),
    (-0.20, 0.0),
    (-0.20, 0.0),
    (0.0, 0.26),
    (0.0, 0.26),
    (0.0, 0.26),
    (0.20, 0.0),
    (0.20, 0.0),
    (0.0, 0.26),
];

/// Catalog units per screen. The zoom is the same on every chapter map.
pub(super) const MAP_SCALE: (f64, f64) = (960.0, 540.0);

/// Pure map-panning state machine covering:
/// - Adaptive pixel-per-screen calibration from consecutive frames,
/// - Strict total drag budget scaled to map dimensions (e.g. OC4 2048×3440 -> 30 drags),
/// - Duplicate-spot disambiguation via sibling anchors,
/// - Automatic bounded recentering for bottom-left Master HUD & bottom-right `菜单` spots,
/// - Single bounded boosted stall retry (counted against `max_pans`),
/// - Fail-closed `NavError::Uncertain` on unreachable/unseen map spots (never infers
///   `SpotLocked` from map projection alone),
/// - Deterministic serpentine sweep when catalog coordinates are untrusted (e.g. LB7).
pub(super) struct PanPlanner {
    pub(super) geometry_trusted: bool,
    pub(super) scale: (f64, f64),
    /// How far the map moves for a drag of one, per axis.
    gain: (f64, f64),
    lb7_mode: bool,
    max_pans: usize,
    drags_issued: usize,
    visited: Vec<Vec<(String, i32, i32)>>,
    last_drag: Option<(f64, f64)>,
    last_anchor: Option<(String, Point, (f64, f64))>,
    sweep_index: usize,
    explore_index: usize,
    lb7_layer_queue: Option<Vec<usize>>,
    lb7_layer_cursor: usize,
    recenter_attempts: usize,
    stall_retries: usize,
}

impl PanPlanner {
    pub(super) fn new(map: &ChapterMap) -> Self {
        let lb7_mode = is_lb7_map(map);
        let geometry_trusted = map_geometry_trust(map);
        let max_dim = map.width.max(map.height) as usize;
        let max_pans = if lb7_mode {
            10
        } else if !geometry_trusted {
            SERPENTINE_SWEEP.len()
        } else if max_dim == 0 {
            16
        } else {
            (max_dim / 110).clamp(16, 30)
        };
        Self {
            geometry_trusted,
            scale: MAP_SCALE,
            gain: (1.0, 1.0),
            lb7_mode,
            max_pans,
            drags_issued: 0,
            visited: Vec::new(),
            last_drag: None,
            last_anchor: None,
            sweep_index: 0,
            explore_index: 0,
            lb7_layer_queue: None,
            lb7_layer_cursor: 0,
            recenter_attempts: 0,
            stall_retries: 0,
        }
    }

    fn calibrate_from_last_anchor(&mut self, rows: &[OcrFragment]) {
        let Some((anchor_lbl, prev_pt, prev_drag)) = self.last_anchor.take() else {
            return;
        };
        let mut hits = rows
            .iter()
            .filter(|r| r.ocr_confidence >= 0.92 && spot_label(&r.text) == anchor_lbl);
        let Some(curr) = hits.next() else {
            return;
        };
        if hits.next().is_some() {
            return;
        }
        let curr_pt = Point::new(
            curr.region.x + curr.region.w * 0.5,
            curr.region.y + curr.region.h * 0.5,
        );
        let obs_dx = curr_pt.x - prev_pt.x;
        let obs_dy = curr_pt.y - prev_pt.y;
        // The zoom of a map does not change, so a difference is the drag's own: an
        // emulator may take only half of it over. Taking that for another zoom made
        // every further drag shorter until the spot was given up.
        let follow = |drag: f64, moved: f64, before: f64| {
            if drag.abs() >= 0.08 && moved.abs() >= 0.04 && moved.signum() == drag.signum() {
                (moved / drag).clamp(0.4, 1.25)
            } else {
                before
            }
        };
        self.gain = (
            follow(prev_drag.0, obs_dx, self.gain.0),
            follow(prev_drag.1, obs_dy, self.gain.1),
        );
    }

    pub(super) fn next(
        &mut self,
        rows: &[OcrFragment],
        map: &ChapterMap,
        spot: &str,
        spot_names: &[String],
        target: (f64, f64),
        unreachable_spot_error: &str,
    ) -> Result<PanAction, NavError> {
        // On LB7, the 9 right-edge layer jump buttons (x >= 0.85) share exact names
        // with 6 map spots (e.g. 奇琴伊察/伊斯塔乌基/索索亚乌基/梅兹蒂特兰/亚亚乌基/特拉特拉乌基).
        // Strip the right-edge sidebar before spot matching so we NEVER tap a layer
        // tab as if it were a map spot plaque.
        let filtered_lb7: Vec<OcrFragment>;
        let map_rows: &[OcrFragment] = if self.lb7_mode {
            filtered_lb7 = rows
                .iter()
                .filter(|r| r.region.x < 0.85)
                .cloned()
                .collect();
            &filtered_lb7
        } else {
            rows
        };

        self.calibrate_from_last_anchor(map_rows);

        if let Some(point) =
            spot_point_disambiguated(map_rows, spot_names, target, map, self.scale)
        {
            if is_bottom_left_map_hud(point) {
                if self.recenter_attempts < 2 && self.drags_issued < self.max_pans {
                    self.recenter_attempts += 1;
                    self.drags_issued += 1;
                    let drag = (0.22, -0.26);
                    self.last_drag = Some(drag);
                    return Ok(PanAction::Drag(drag.0, drag.1));
                }
                return Err(NavError::Uncertain("请将地点移到地图中央后重试".into()));
            }
            if is_bottom_right_map_hud(point) {
                if self.recenter_attempts < 2 && self.drags_issued < self.max_pans {
                    self.recenter_attempts += 1;
                    self.drags_issued += 1;
                    let drag = (-0.22, -0.26);
                    self.last_drag = Some(drag);
                    return Ok(PanAction::Drag(drag.0, drag.1));
                }
                return Err(NavError::Uncertain("请将地点移到地图中央后重试".into()));
            }
            return Ok(PanAction::Found(point));
        }

        if self.lb7_mode {
            let queue = self.lb7_layer_queue.get_or_insert_with(|| {
                let mut order = Vec::with_capacity(9);
                if let Some(pref) = lb7_preferred_layer(spot_names) {
                    order.push(pref);
                }
                for layer in 1..=9 {
                    if !order.contains(&layer) {
                        order.push(layer);
                    }
                }
                order
            });
            if let Some(&layer) = queue.get(self.lb7_layer_cursor) {
                self.lb7_layer_cursor += 1;
                return Ok(PanAction::TapLayer(lb7_layer_tab_point(rows, layer)));
            }
            return Err(NavError::Uncertain(unreachable_spot_error.into()));
        }

        // Exclude static HUD zones (Master portrait / SQ / AP / 菜单) from map
        // movement signatures so static HUD digits never trigger false stalls
        // over empty ocean.
        let state: Vec<_> = map_rows
            .iter()
            .filter(|r| {
                if r.ocr_confidence < 0.92 {
                    return false;
                }
                let center = Point::new(r.region.x + r.region.w * 0.5, r.region.y + r.region.h * 0.5);
                !is_map_hud_zone(center)
            })
            .map(|r| {
                (
                    canonical(&r.text),
                    (r.region.x * 30.).round() as i32,
                    (r.region.y * 30.).round() as i32,
                )
            })
            .collect();

        if self.drags_issued >= self.max_pans {
            return Err(NavError::Uncertain(unreachable_spot_error.into()));
        }

        if !self.geometry_trusted {
            // Non-LB7 untrusted coordinates: deterministic 18-step serpentine sweep.
            self.visited.push(state);
            while self.sweep_index < SERPENTINE_SWEEP.len() {
                let drag = SERPENTINE_SWEEP[self.sweep_index];
                self.sweep_index += 1;
                self.drags_issued += 1;
                self.last_drag = Some(drag);
                return Ok(PanAction::Drag(drag.0, drag.1));
            }
            return Err(NavError::Uncertain(unreachable_spot_error.into()));
        }

        let drag_opt = map_drag_scaled(map_rows, &map.spots, target, self.scale, self.gain);
        if !state.is_empty() && self.visited.contains(&state) {
            if let Some((drag, anchor_lbl, anchor_pt)) = drag_opt {
                if self.stall_retries == 0 {
                    self.stall_retries = 1;
                    self.drags_issued += 1;
                    let boosted = (
                        (drag.0 * 1.35).clamp(-0.34, 0.34),
                        (drag.1 * 1.35).clamp(-0.34, 0.34),
                    );
                    self.last_drag = Some(boosted);
                    self.last_anchor = Some((anchor_lbl, anchor_pt, boosted));
                    return Ok(PanAction::Drag(boosted.0, boosted.1));
                }
            }
            return Err(NavError::Uncertain(unreachable_spot_error.into()));
        }
        self.stall_retries = 0;
        self.visited.push(state);

        if let Some((drag, anchor_lbl, anchor_pt)) = drag_opt {
            self.drags_issued += 1;
            self.last_drag = Some(drag);
            self.last_anchor = Some((anchor_lbl, anchor_pt, drag));
            return Ok(PanAction::Drag(drag.0, drag.1));
        }
        if let Some((dx, dy)) = self.last_drag.take() {
            self.drags_issued += 1;
            let drag = (dx * 0.65, dy * 0.65);
            return Ok(PanAction::Drag(drag.0, drag.1));
        }
        // Some chapter maps (e.g. LB5 奥林波斯 initial view) open with the only
        // nearby spot half-obscured behind the bottom-left Master HUD; try up to
        // 3 bounded exploratory drags to uncover a readable anchor before pausing.
        if let Some(&drag) = EXPLORE_DRAGS.get(self.explore_index) {
            self.explore_index += 1;
            self.drags_issued += 1;
            return Ok(PanAction::Drag(drag.0, drag.1));
        }
        Err(NavError::Uncertain(format!(
            "未能读到可定位的地名，请将「{spot}」附近的地点移至画面中央"
        )))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum ListingScrollAction {
    Found(Point, Option<u32>),
    Scroll { upward: bool },
    Wait,
    Locked(String),
    Uncertain(String),
}

/// Pure spot quest-list scroll state machine:
/// checks current visible rows for an exact title match, fails fast on
/// `"没有相关任务"`, waits on empty OCR frames (escalating to `Uncertain`,
/// never `Locked`), otherwise scrolls down until 2 repeated non-empty
/// signatures then scrolls back up until 2 repeated non-empty signatures.
/// Exhausting `MAX_SWIPES` without confirming both ends returns `Uncertain`.
#[derive(Default)]
pub(super) struct ListingScroll {
    upward: bool,
    swipes: usize,
    last_sig: Option<Vec<(String, i32)>>,
    repeat_count: usize,
    empty_frames: usize,
    confirmed_down_end: bool,
}

/// Titles start at 0.61, everything else that is readable on a card further right.
const TITLE_LEFT_LIMIT: f64 = 0.65;

/// The same titles in the same places, give or take the last movement of a swipe.
fn same_listing(a: &[(String, i32)], b: &[(String, i32)]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|((a, ay), (b, by))| a == b && (ay - by).abs() <= 1)
}

impl ListingScroll {
    const MAX_SWIPES: usize = 24;
    const MAX_EMPTY_FRAMES: usize = 4;

    pub(super) fn next(
        &mut self,
        rows: &[OcrFragment],
        empty_banner: &[OcrFragment],
        spot: &str,
        title: &str,
    ) -> ListingScrollAction {
        let mut scratch = rows.to_vec();
        match resolve_free_card_title(&mut scratch, title) {
            Ok(Some(idx)) => {
                scratch.swap(0, idx);
                scratch[0].ocr_confidence = scratch[0].ocr_confidence.max(0.90);
                let anchor_title = scratch[0].text.clone();
                if let Some((point, ap)) = quest_row(&scratch, &anchor_title) {
                    return ListingScrollAction::Found(point, ap);
                }
            }
            Ok(None) => {}
            Err(msg) => return ListingScrollAction::Uncertain(msg),
        }
        if empty_banner
            .iter()
            .any(|r| r.ocr_confidence >= 0.90 && canonical(&r.text) == "没有相关任务")
        {
            return ListingScrollAction::Locked(format!("「{spot}」当前没有相关任务"));
        }
        let readable_rows: Vec<&OcrFragment> = rows
            .iter()
            .filter(|r| r.ocr_confidence >= 0.90)
            .collect();
        // On a list that stands still the class icons pulse, 新！ and 失败时无消耗 shine,
        // notices take turns and the map shows through. Only the titles count, each at a
        // fixed height above the price of its card.
        let mid = |r: &OcrFragment| r.region.y + r.region.h * 0.5;
        let prices: Vec<f64> = readable_rows
            .iter()
            .filter(|r| r.region.x < TITLE_LEFT_LIMIT)
            .filter(|r| {
                let text = canonical(&r.text);
                text.strip_prefix("AP").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()))
            })
            .map(|r| mid(r))
            .collect();
        let above_price = |r: &OcrFragment| prices.iter().any(|p| (0.08..=0.12).contains(&(p - mid(r))));
        let below_price = |r: &OcrFragment| prices.iter().any(|p| (0.02..=0.08).contains(&(mid(r) - p)));
        let mut titles: Vec<&OcrFragment> = readable_rows
            .into_iter()
            .filter(|r| r.region.x < TITLE_LEFT_LIMIT && !below_price(r))
            .filter(|r| is_readable_quest_title_fragment(&r.text) && canonical(&r.text) != "新")
            .collect();
        if titles.iter().any(|r| above_price(r)) {
            titles.retain(|r| above_price(r));
        }
        let sig: Vec<(String, i32)> = titles
            .into_iter()
            .map(|r| (fold_look_alikes(&canonical(&r.text)), (r.region.y * 30.).round() as i32))
            .collect();
        if sig.is_empty() {
            self.empty_frames += 1;
            if self.empty_frames >= Self::MAX_EMPTY_FRAMES {
                return ListingScrollAction::Uncertain(format!(
                    "未能读清「{spot}」的关卡标题列表，请待画面稳定后重试"
                ));
            }
            return ListingScrollAction::Wait;
        }
        self.empty_frames = 0;
        if self.last_sig.as_ref().is_some_and(|last| same_listing(last, &sig)) {
            self.repeat_count += 1;
            if self.repeat_count >= 2 {
                if !self.upward {
                    self.confirmed_down_end = true;
                    self.upward = true;
                    self.repeat_count = 0;
                    self.last_sig = Some(sig);
                } else if self.confirmed_down_end {
                    return ListingScrollAction::Locked(format!(
                        "已完整扫描「{spot}」列表，未显示「{title}」（可能尚未开放或前置未通关）"
                    ));
                } else {
                    return ListingScrollAction::Uncertain(format!(
                        "未能完整核对「{spot}」列表中的「{title}」，请核对模拟器后重试"
                    ));
                }
            }
        } else {
            self.repeat_count = 0;
            self.last_sig = Some(sig);
        }
        if self.swipes >= Self::MAX_SWIPES {
            return ListingScrollAction::Uncertain(format!(
                "扫描「{spot}」列表已达上限，未能确认「{title}」是否开放，请核对模拟器后重试"
            ));
        }
        self.swipes += 1;
        ListingScrollAction::Scroll {
            upward: self.upward,
        }
    }
}
