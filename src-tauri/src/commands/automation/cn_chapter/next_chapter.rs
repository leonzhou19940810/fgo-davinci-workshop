//! Enter the chapter the game points to with 「下一个」 on the terminal.
//!
//! The game always starts on the terminal and goes back to it after a chapter,
//! so a story run asked to push "the current map" often begins there.
use super::interlude_list::NOT_ON_A_MAP;
use super::map_view::{abort_if_dangerous_resource_screen, read, BANNER_AREA, BUTTON_AREA};
use super::readings::canonical;
use super::runtime::is_cn_terminal;
use super::story_map::dismiss_story_info_modal_if_present;
use crate::adb;
use crate::commands::automation::cn_nav::{capture_fresh_frame, probe_cn_modal, tap_and_refresh};
use crate::device_operation::OperationCancellation;
use crate::screen::look::{watch_page, Look, Steady, PAGE};
use crate::screen::{MapNextMarkerResult, OcrFragment, Point, SidecarClient};
use std::path::Path;

pub(super) const CHAPTER_FINISHED: &str =
    "游戏回到了终端，这一章应该推完了。要接着推下一章，请点「重新核对并继续」";
const NO_NEXT_CHAPTER: &str = "终端上没有找到「下一个」标记。请在游戏里进入要推的章节地图，再点「重新核对并继续」；如果主线已经全部推完，就不用再推了";

const COVERED: &str = "终端上的弹窗没有关掉，请手动关闭后点「重新核对并继续」";
/// Login rewards, friend points and the like open one after another.
const NOTICE_LIMIT: u32 = 3;

/// From the marker down to the middle of the banner it points to.
const MARKER_TO_BANNER: f64 = 0.11;
/// Banners that never lead to a main story map.
const OTHER_BANNERS: [&str; 7] =
    ["活动", "限时", "剩余", "复刻", "戴冠战", "迦勒底之门", "主线物语"];

pub(super) fn on_terminal(cv: &mut SidecarClient, frame: &Path) -> Result<bool, String> {
    let title = cv.find_element_by_name(Some(frame), "Enhancement", "terminalTitle")?.found;
    let menu = cv.find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?.found;
    let buttons = read(cv, frame, BUTTON_AREA)?;
    Ok(is_cn_terminal(title, menu, &buttons))
}

/// The banner under the marker, once it is far enough up to be tapped.
fn marked_banner(marker: &MapNextMarkerResult) -> Option<Point> {
    let point = Point::new(marker.marker_x, marker.marker_y + MARKER_TO_BANNER);
    (marker.found && (0.50..=0.92).contains(&point.x) && point.y <= 0.84).then_some(point)
}

fn is_story_banner(rows: &[OcrFragment]) -> bool {
    let text: String = rows.iter().map(|r| canonical(&r.text)).collect();
    !OTHER_BANNERS.iter().any(|word| text.contains(word))
}

/// What a scroll left on screen. The notices above the list change by themselves.
fn list_state(rows: &[OcrFragment]) -> Vec<(String, i32)> {
    rows.iter()
        .filter(|r| r.ocr_confidence >= 0.90 && r.region.y > 0.36)
        .filter(|r| canonical(&r.text) != "菜单")
        .map(|r| (canonical(&r.text), (r.region.y * 30.).round() as i32))
        .collect()
}

fn next_chapter_banner(cv: &mut SidecarClient, frame: &Path) -> Result<Option<Point>, String> {
    let marker = cv.find_cn_map_next_marker(Some(frame)).map_err(|e| e.to_string())?;
    let Some(point) = marked_banner(&marker) else {
        return Ok(None);
    };
    let rows = read(cv, frame, [0.50, point.y - 0.07, 0.47, 0.15])?;
    Ok(is_story_banner(&rows).then_some(point))
}

/// One settled page of the list: the marked chapter, if it is there, and the rows.
type TerminalPage = (Option<Point>, Vec<(String, i32)>);

fn same_page(a: &TerminalPage, b: &TerminalPage) -> bool {
    match (a.0, b.0) {
        (Some(a), Some(b)) => (a.x - b.x).abs() < 0.02 && (a.y - b.y).abs() < 0.03,
        (None, None) => true,
        _ => false,
    }
}

/// None when a notice covers the list and has to be closed first. The list may still
/// be moving, so two looks in a row have to agree.
fn read_page(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<Option<TerminalPage>, String> {
    let mut steady = Steady::default();
    watch_page(PAGE, |look| {
        cancel.check()?;
        if look > 0 {
            capture_fresh_frame(cv, device, frame, cancel)?;
        }
        abort_if_dangerous_resource_screen(cv, frame)?;
        if probe_cn_modal(cv, frame, None)?.is_safe_dismiss() {
            return Ok(Look::Seen(None));
        }
        if !on_terminal(cv, frame)? {
            steady.forget();
            return Ok(Look::NotYet(NOT_ON_A_MAP.into()));
        }
        let page = (
            next_chapter_banner(cv, frame)?,
            list_state(&read(cv, frame, BANNER_AREA)?),
        );
        Ok(match steady.accept(page, same_page, "终端列表一直在移动，请等画面稳定后点「重新核对并继续」") {
            Look::Seen(page) => Look::Seen(Some(page)),
            Look::NotYet(reason) => Look::NotYet(reason),
        })
    })
}

pub(super) fn enter_next_chapter(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    size: (u32, u32),
) -> Result<(), String> {
    let mut notices = 0;
    for upward in [false, true] {
        let mut seen = Vec::new();
        for _ in 0..16 {
            let Some((banner, state)) = read_page(cv, frame, device, cancel)? else {
                notices += 1;
                if notices > NOTICE_LIMIT {
                    return Err(COVERED.into());
                }
                dismiss_story_info_modal_if_present(cv, frame, device, cancel, size)?;
                continue;
            };
            if let Some(point) = banner {
                eprintln!("[story auto] terminal next chapter {:.3},{:.3}", point.x, point.y);
                return tap_and_refresh(cv, device, frame, cancel, size, point, 1200);
            }
            if seen.contains(&state) {
                break;
            }
            seen.push(state);
            let top = Point::new(0.72, 0.27).to_physical(size.0, size.1);
            let bottom = Point::new(0.72, 0.74).to_physical(size.0, size.1);
            let (from, to) = if upward { (top, bottom) } else { (bottom, top) };
            cancel.check()?;
            crate::touch::swipe_settled_with_cv(device, cv, size, from, to, 420, 240)?;
            capture_fresh_frame(cv, device, frame, cancel)?;
        }
    }
    Err(NO_NEXT_CHAPTER.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Marker positions and rows as read from real terminals of 1 to 9 December 2026.
    fn banner(x: f64, y: f64, rows: &[&str]) -> Option<Point> {
        let rows: Vec<_> = rows
            .iter()
            .map(|t| json!({"text": t, "ocrConfidence": 0.99, "region": {"x": 0.73, "y": y, "w": 0.1, "h": 0.04}}))
            .collect();
        let mut cv = SidecarClient::scripted(move |req| {
            Ok(match req["cmd"].as_str().unwrap() {
                "ocr_region" => json!({ "fragments": rows }),
                _ => json!({"found": true, "score": 0.93, "markerX": x, "markerY": y,
                    "tapX": x, "tapY": y + 0.165, "fallbackTapY": y + 0.245, "spotBadges": []}),
            })
        });
        next_chapter_banner(&mut cv, Path::new("frame.png")).unwrap()
    }

    #[test]
    fn the_marked_chapter_is_opened_from_the_terminal() {
        for y in [0.2171, 0.3431, 0.3912, 0.4236] {
            let point = banner(0.5992, y, &["下一个", "终章_序"]).unwrap();
            assert!((point.x - 0.5992).abs() < 1e-6 && (point.y - y - 0.11).abs() < 1e-6);
        }
        // Half hidden at the bottom: scroll on instead of tapping its edge.
        assert!(banner(0.5992, 0.76, &["下一个", "终章_序"]).is_none());
        // The gold mark never sits left of the banner list.
        assert!(banner(0.24, 0.39, &["下一个"]).is_none());
    }

    #[test]
    fn a_mark_on_anything_but_a_story_chapter_is_left_alone() {
        for row in ["限时活动", "活动举办时间剩余6日", "冠位戴冠战", "迦勒底之门", "主线物语"] {
            assert!(banner(0.5992, 0.39, &["下一个", row]).is_none(), "{row}");
        }
    }

    #[test]
    fn a_banner_that_is_still_moving_is_not_settled() {
        let at = |y| (Some(Point::new(0.6, y)), Vec::new());
        assert!(same_page(&at(0.50), &at(0.51)));
        assert!(!same_page(&at(0.50), &at(0.60)));
        assert!(!same_page(&at(0.50), &(None, Vec::new())));
    }

    #[test]
    fn the_rotating_notices_do_not_count_as_a_scrolled_list() {
        let row = |text: &str, y| OcrFragment {
            text: text.into(),
            ocr_confidence: 0.99,
            region: crate::screen::NormRect { x: 0.6, y, w: 0.1, h: 0.04 },
        };
        let a = [row("新年2027", 0.22), row("迦勒底之门", 0.46), row("菜单", 0.88)];
        let b = [row("福袋召唤", 0.22), row("迦勒底之门", 0.46)];
        assert_eq!(list_state(&a), list_state(&b));
        assert_ne!(list_state(&a), list_state(&[row("迦勒底之门", 0.20), row("冠位戴冠战", 0.41)]));
    }
}
