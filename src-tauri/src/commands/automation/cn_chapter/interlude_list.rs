//! Reach the story list of a Main Interlude chapter from the archive.
use super::next_chapter::{enter_next_chapter, on_terminal, CHAPTER_FINISHED};
use super::map_view::{BANNER_AREA, BUTTON_AREA, abort_if_dangerous_resource_screen, read};
use super::runtime::{is_cn_terminal};
use super::story_map::{
    MapHud, SAFE_SUBPAGES, SpotSearch, dismiss_story_info_modal_if_present,
    has_uncleared_story_row, is_non_story_activity_chrome, is_safe_closable_subpage_header,
    map_hud, read_settled_map_buttons, scan_open_spot, try_open_next_map_spot,
};
use crate::commands::automation::cn_enhancement_entry::with_cn_menu_linked;
use crate::commands::automation::cn_nav::{capture_frame, capture_fresh_frame, input_size_for_frame, tap_and_refresh};
use crate::screen::{OcrFragment, Point, StoryQuestListView};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use super::readings::{
    ARCHIVE_MAIN_INTERLUDE, archive_entry, archive_number, banners_at_rest, canonical, header_is_empty,
    is_main_interlude_archive, pick_uncompleted_main_interlude_banner, unique_label,
};
use super::routing::without_menu;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum InterludePage {
    Archive,
    Spot,
    Map,
    Other,
}

/// Shown after eight looks without 返回, 管理室 or 关闭: the game is elsewhere, so
/// waiting longer cannot help.
pub(super) const NOT_ON_A_MAP: &str = "没有看到主线地图。请先在游戏里回到终端，或进入要推的章节地图，再点「重新核对并继续」。如果已经在地图上，请截图并导出诊断包反馈";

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

/// Automatically advance to the next Main Interlude story quest list:
/// 1. If already on a chapter map (or inside a finished spot list of that map)
///    whose map shows the floating gold `下一个` story arrow, tap that spot
///    directly without leaving the chapter.
/// 2. Otherwise step back via the fixed top-left 关闭 / 返回 / 管理室 button to
///    Terminal, open the gold 主线物语 archive, enter the first uncompleted
///    chapter, and if it opens a map, tap its `下一个` spot automatically.
///
/// With `current_map_only` nothing is left by itself. A game on the terminal is
/// taken into the chapter it marks as next, unless `from_terminal` is false.
pub(super) async fn open_main_interlude_story_list(
    app: crate::ProfileApp,
    external_cancel: Option<Arc<AtomicBool>>,
    current_map_only: bool,
    from_terminal: bool,
    max_ap: u32,
) -> Result<Option<crate::screen::StoryQuestListView>, String> {
    with_cn_menu_linked(
        app,
        external_cancel,
        move |cv, frame, device, cancel| {
            let size = input_size_for_frame(device, frame)?;

            let mut in_archive = false;
            let search = if current_map_only { SpotSearch::CurrentMap } else { SpotSearch::Interlude(max_ap) };
            // Phase 0: Check current chapter map first (closing a finished spot list once if needed).
            // First abort immediately on any AP-recovery or defeat/continue screen before any input.
            abort_if_dangerous_resource_screen(cv, frame)?;
            {
                cancel.check()?;
                let buttons = if current_map_only {
                    let on_map = |buttons: &[OcrFragment]| {
                        map_hud(buttons) != MapHud::Transition || unique_label(buttons, "关闭").is_some()
                    };
                    let mut buttons = Vec::new();
                    if !on_terminal(cv, frame)? {
                        buttons = read_settled_map_buttons(cv, frame, device, cancel, 8)?;
                    }
                    if !on_map(&buttons) && on_terminal(cv, frame)? {
                        if !from_terminal {
                            return Err(CHAPTER_FINISHED.into());
                        }
                        enter_next_chapter(cv, frame, device, cancel, size)?;
                        buttons = read_settled_map_buttons(cv, frame, device, cancel, 12)?;
                    }
                    if !on_map(&buttons) {
                        return Err(NOT_ON_A_MAP.into());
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
            let mut terminal_before: Vec<OcrFragment> = Vec::new();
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
                    if let Some(view) = try_open_next_map_spot(cv, frame, device, cancel, size, 6, SpotSearch::Interlude(max_ap))?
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

                if !terminal {
                    terminal_before.clear();
                }
                if terminal {
                    if let Some(point) = archive_entry(&banners, ARCHIVE_MAIN_INTERLUDE) {
                        // The list still slides after 关闭. Tap what stays in place.
                        if !banners_at_rest(&terminal_before, &banners) {
                            terminal_before = banners;
                            capture_fresh_frame(cv, device, frame, cancel)?;
                            continue;
                        }
                        terminal_before.clear();
                        tap_and_refresh(cv, device, frame, cancel, size, point, 750)?;
                        continue;
                    }
                    terminal_before.clear();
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
                    if let Some(view) = try_open_next_map_spot(cv, frame, device, cancel, size, 14, SpotSearch::Interlude(max_ap))?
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
