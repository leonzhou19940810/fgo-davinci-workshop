//! CN enhancement menu navigation, servant levels, and EXP inventory.
use crate::sync_util::MutexExt;
#[path = "cn_ember_batch.rs"]
mod batch;
#[path = "cn_grail.rs"]
mod grail;
#[path = "cn_servant_scan.rs"]
pub(super) mod scan;
#[path = "cn_ember_target.rs"]
mod target;
use super::{adb, input_size_for_taps, AdbDeviceSettings, Server};
use crate::device_operation::{OperationCancellation, ReserveError};
use crate::device_operation::{DeviceOperation, DeviceOperationCoordinator, DeviceOperationLease};
use crate::screen::{OcrFragment, Point, Screen, SidecarClient};
pub(crate) use batch::*;
pub(crate) use grail::*;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};
pub(crate) use target::*;

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Page {
    CloseServantList,
    ReturnFromServant,
    Terminal,
    TerminalMenu,
    ScrollToStart,
    ScrollToBond,
    EnhancementMenu,
    SelectBondTarget,
    Arrived,
}

#[derive(Clone, Copy, PartialEq)]
enum Destination {
    Servant,
    Bond,
    CraftEssence,
}

impl Destination {
    /// The row to tap in the enhancement menu, for pages below the servant one.
    fn menu_entry(self) -> Option<&'static str> {
        match self {
            Self::Servant => None,
            Self::Bond => Some("bondEntry"),
            Self::CraftEssence => Some("craftEssenceEntry"),
        }
    }
}

/// Every page the pellet runner goes on from by itself. The list also stands behind
/// its filter and order dialogs.
const CRAFT_ESSENCE_PAGES: [&str; 8] = [
    "button_enhancement_ce_select_ce_mark",
    "button_enhancement_ce_lock_mode_active",
    "dialog_enhancement_ce_recommend_material",
    "dialog_enhancement_ce_recommend_empty",
    "dialog_enhancement_ce_enhanced_material_warning",
    "dialog_enhancement_ce_confirm",
    "dialog_enhancement_ce_confirm_compact",
    "text_exp_overflow",
];

/// The bottom menu is also visible on the summon page and underneath
/// recovery dialogs. Check foreground evidence before interpreting controls.
pub(super) fn bond_foreground_danger(rows: &[OcrFragment]) -> bool {
    bond_danger_word(rows).is_some()
}

/// Names the evidence with a fixed word, never with text read from the screen.
fn bond_danger_word(rows: &[OcrFragment]) -> Option<&'static str> {
    use super::cn_nav::modal_registry;
    use crate::screen::ocr_text::canonical_alnum;
    use crate::runner::{
        contains_ap_recovery_prompt, contains_explicit_revive_prompt, inventory_full,
        shows_bond_level_up, shows_master_level_up,
    };
    // `行动力已全部回复` of a level-up is not an offer to refill it.
    if shows_master_level_up(rows) {
        return None;
    }
    let text = rows
        .iter()
        .map(|r| canonical_alnum(&r.text))
        .collect::<String>()
        .to_uppercase();
    if contains_ap_recovery_prompt(rows) {
        return Some("行动力回复");
    }
    if contains_explicit_revive_prompt(rows) {
        return Some("续关");
    }
    if inventory_full::classify(rows).is_some() {
        return Some("背包已满");
    }
    if modal_registry::has_other_action_button(rows, "关闭") {
        return Some("操作按钮");
    }
    [
        "回复",
        "恢复",
        "续关",
        "复活",
        "撤退",
        "战败",
        "令咒",
        "使用圣晶石",
        "购买",
        "商店",
        "召唤",
        "抽卡",
        "兑换",
        "消费",
        "是否执行",
        "决定",
        "取消",
        "通信错误",
        "重试",
        "果实",
        "苹果",
        "补充AP",
        "AP补充",
        "支付",
        "抽取",
    ]
    .into_iter()
    // `黄金果实1个` of a bond level-up is a gift, not an offer to eat one.
    .find(|word| text.contains(word) && !(*word == "果实" && shows_bond_level_up(rows)))
    .or_else(|| {
        (text.contains("圣晶石") && (text.contains("使用") || text.contains("消耗")))
            .then_some("圣晶石")
    })
}

const UNSAFE_PAGE: &str = "当前为回复、召唤、商店或其他操作确认画面，已停止梦火导航";

fn unsafe_page(word: &str) -> String {
    format!("{UNSAFE_PAGE}（识别到「{word}」）")
}

/// Farming a raid returns to its map, not to the terminal. The map has the same
/// bottom menu and AP timer, but a 关闭 button where the terminal shows 通知.
fn raid_map(rows: &[OcrFragment]) -> bool {
    use crate::screen::ocr_text::canonical_alnum;
    let seen = |label: &str, x: std::ops::Range<f64>| {
        rows.iter().any(|r| {
            let b = r.region;
            (0.85..=1.).contains(&r.ocr_confidence)
                && x.contains(&(b.x + b.w / 2.))
                && b.y + b.h / 2. < 0.12
                && canonical_alnum(&r.text) == label
        })
    };
    seen("关闭", 0.0..0.14) && seen("人理诈称天球马里斯迦勒底亚斯", 0.5..1.0)
}

pub(super) struct BondFrame {
    pub(super) screen: Screen,
    pub(super) rows: Vec<OcrFragment>,
    entry: Option<(Page, Point)>,
}

impl BondFrame {
    pub(super) fn at_entry(&self) -> bool {
        self.entry.is_some()
    }
}

// Only a verified terminal can own these HUD labels. Keep whole words and
// punctuation so a cost question or a summon button cannot match a menu tab.
fn terminal_hud(row: &OcrFragment, page: Page) -> bool {
    use crate::screen::ocr_text::{fold_full_width, normalize_cjk_ocr_variants};
    use std::sync::LazyLock;
    static TIMER: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^(?:完全回复剩余|距离下一次回复剩余)[0-9]+:?[0-9]{2}(?::?[0-9]{2})?$")
            .unwrap()
    });
    let b = row.region;
    let text: String = normalize_cjk_ocr_variants(&row.text)
        .chars()
        .map(fold_full_width)
        .filter(|c| !c.is_whitespace())
        .collect();
    if b.x < 0.36 && b.y >= 0.88 && TIMER.is_match(&text) {
        return true;
    }
    if page != Page::TerminalMenu || b.w > 0.10 || b.h > 0.09 {
        return false;
    }
    let near =
        |x: f64, y: f64| (b.x + b.w / 2. - x).abs() <= 0.025 && (b.y + b.h / 2. - y).abs() <= 0.025;
    match text.as_str() {
        "召唤" => near(0.50, 0.89),
        "商店" => near(0.63, 0.89),
        "关闭" => near(0.927, 0.654),
        // Small caption above the summon tab, not the summon-page title.
        "剧情召唤" => b.w <= 0.065 && b.h <= 0.045 && near(0.50, 0.683),
        _ => false,
    }
}

// Both CN event banners use action words. Require the terminal landmark
// and the complete dated banner. Never exempt an entire rectangle, an
// isolated title or any summon / purchase button in front of the banner.
fn remove_terminal_banner(rows: &mut Vec<OcrFragment>) {
    use crate::screen::ocr_text::canonical_alnum;
    use std::sync::LazyLock;
    static EXCHANGE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"^兑换时间(?:[0-9]{4}年[0-9]{1,2}月[0-9]{1,2}日周[一二三四五六日]){2}为止$",
        )
        .unwrap()
    });
    static SUMMON: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^[0-9]{1,2}月[0-9]{1,2}日周[一二三四五六日][0-9]{4}为止$").unwrap()
    });
    let at = |r: &OcrFragment, x: f64, y: f64| {
        (0.88..=1.).contains(&r.ocr_confidence)
            && (r.region.x - x).abs() < 0.015
            && (r.region.y - y).abs() < 0.015
    };
    if !rows
        .iter()
        .any(|r| at(r, 0.56, 0.682) && r.text == "迦勒底之门")
    {
        return;
    }
    let title = |r: &OcrFragment| at(r, 0.681, 0.172) && r.text == "魔力棱镜兑换限定";
    let period =
        |r: &OcrFragment| at(r, 0.640, 0.296) && EXCHANGE.is_match(&canonical_alnum(&r.text));
    if rows.iter().any(title) && rows.iter().any(period) {
        rows.retain(|r| !title(r) && !period(r));
        return;
    }
    let heading = |r: &OcrFragment| at(r, 0.773, 0.136) && r.text == "圣晶石召唤";
    let caption = |r: &OcrFragment| at(r, 0.797, 0.228) && r.text == "推荐召唤";
    let slogan = |r: &OcrFragment| at(r, 0.55, 0.269) && r.text == "推荐召唤！";
    if rows.iter().any(heading)
        && rows.iter().any(caption)
        && rows.iter().any(slogan)
        && rows
            .iter()
            .any(|r| at(r, 0.727, 0.281) && SUMMON.is_match(&canonical_alnum(&r.text)))
        && !rows
            .iter()
            .any(|r| r.text.contains("消耗") || r.text.contains("使用"))
    {
        rows.retain(|r| !heading(r) && !caption(r) && !slogan(r));
    }
}

pub(super) fn read_bond_frame(cv: &mut SidecarClient, frame: &Path) -> Result<BondFrame, String> {
    let (label, _) = cv.detect_label_full(Some(frame))?;
    let screen = label.parse().unwrap_or(Screen::Unknown);
    if screen == Screen::APRecovery
        || ["summon", "shop", "revive", "purchase"]
            .iter()
            .any(|s| label.to_ascii_lowercase().contains(s))
    {
        return Err(unsafe_page(&label));
    }
    let mut rows = cv
        .ocr_region_with_min_score(Some(frame), super::cn_nav::rect(0., 0., 1., 1.), 0.)?
        .fragments;
    // Resolve the underlying page read-only. No entry (including Arrived)
    // can be returned until the foreground has passed the vetoes below.
    let mut entry = if screen == Screen::Unknown {
        let notice = rows.iter().any(|r| {
            let at = r.region;
            (0.85..=1.).contains(&r.ocr_confidence)
                && at.x + at.w / 2. < 0.14
                && at.y + at.h / 2. < 0.12
                && crate::screen::ocr_text::canonical_alnum(&r.text) == "通知"
        });
        locate_page(cv, frame, Destination::Bond, notice || raid_map(&rows))?
    } else {
        None
    };
    if let Some((page @ (Page::Terminal | Page::TerminalMenu), _)) = entry {
        if page == Page::Terminal {
            remove_terminal_banner(&mut rows);
        }
        rows.retain(|r| !terminal_hud(r, page));
    }
    if let Some(word) = bond_danger_word(&rows) {
        return Err(unsafe_page(word));
    }
    if rows.iter().any(|r| {
        r.region.y < 0.12
            && r.region.x > 0.60
            && matches!(
                crate::screen::ocr_text::canonical_alnum(&r.text).as_str(),
                "达芬奇工房" | "Shop"
            )
    }) {
        return Err(unsafe_page("达芬奇工房"));
    }
    if rows.iter().any(|r| {
        let s = crate::screen::ocr_text::canonical_alnum(&r.text);
        (s == "关闭" && r.region.y > 0.15)
            || matches!(s.as_str(), "连续出击" | "请点击游戏界面" | "牵绊等级提升")
    }) {
        entry = None;
    }
    Ok(BondFrame {
        screen,
        rows,
        entry,
    })
}

fn read_page(
    cv: &mut SidecarClient,
    frame: &Path,
    destination: Destination,
) -> Result<Option<(Page, Point)>, String> {
    if destination == Destination::Bond {
        return Ok(read_bond_frame(cv, frame)?.entry);
    }
    locate_page(cv, frame, destination, false)
}

fn locate_page(
    cv: &mut SidecarClient,
    frame: &Path,
    destination: Destination,
    terminal_notice: bool,
) -> Result<Option<(Page, Point)>, String> {
    let page = resolve_page(destination, terminal_notice, &mut |screen, element| {
        cv.find_element_by_name(Some(frame), screen, element)
            .map(|m| m.found.then_some(Point::new(m.x, m.y)))
            .map_err(|e| e.to_string())
    })?;
    if page.is_none() && destination == Destination::Bond && bond_selector_text(cv, frame)? {
        return Ok(Some((Page::Arrived, Point::new(0., 0.))));
    }
    Ok(page)
}

fn verified_bond_selector_header(rows: &[crate::screen::OcrFragment], luma: f64) -> bool {
    // Both complete instructions survived a rescaled BlueStacks capture
    // (mean header luma 179) and a cropped MuMu capture (177). Reject dimmed
    // backgrounds just as the selector template does.
    let line = |text: &str, y: f64| {
        rows.iter().any(|row| {
            let r = row.region;
            (0.92..=1.).contains(&row.ocr_confidence)
                && crate::screen::ocr_text::canonical_alnum(&row.text) == text
                && (r.x + r.w / 2. - 0.265).abs() < 0.045
                && (r.y + r.h / 2. - y).abs() < 0.015
        })
    };
    luma >= 150.
        && line("请选择需要进行牵绊等级上限开放的从者", 0.044)
        && line("执行开放时需要同时拥有上限开放所需道具", 0.078)
}

pub(super) fn bond_selector_text(cv: &mut SidecarClient, frame: &Path) -> Result<bool, String> {
    let area = super::cn_nav::rect(0.12, 0., 0.33, 0.13);
    let luma = cv.read_region_color(Some(frame), area)?.mean_luma;
    if luma < 150. {
        return Ok(false);
    }
    Ok(verified_bond_selector_header(
        &cv.ocr_region(Some(frame), area)?.fragments,
        luma,
    ))
}

fn resolve_page(
    destination: Destination,
    terminal_notice: bool,
    locate: &mut impl FnMut(&str, &str) -> Result<Option<Point>, String>,
) -> Result<Option<(Page, Point)>, String> {
    if destination == Destination::CraftEssence {
        const SCREEN: &str = "CraftEssenceEnhancement";
        if let Some(title) = locate(SCREEN, "icon_enhancement_result")? {
            if locate(SCREEN, "element_enhancement_ce_stripe")?.is_some() {
                return Ok(Some((Page::Arrived, title)));
            }
        }
        for key in CRAFT_ESSENCE_PAGES {
            if let Some(point) = locate(SCREEN, key)? {
                return Ok(Some((Page::Arrived, point)));
            }
        }
    }
    if let Some(entry_key) = destination.menu_entry() {
        if locate("ServantEnhancement", "detect")?.is_some() {
            if locate("ServantEnhancement", "variants.servantSelect.detect")?.is_some() {
                if let Some(point) = locate("ServantEnhancement", "closeTargetList")? {
                    return Ok(Some((Page::CloseServantList, point)));
                }
            }
            if locate("ServantEnhancement", "variants.main.detect")?.is_some() {
                if let Some(point) = locate("ServantEnhancement", "backToEnhancementMenu")?
                    .or(locate("ServantEnhancement", "closeTargetList")?)
                {
                    return Ok(Some((Page::ReturnFromServant, point)));
                }
            }
        }
        if destination == Destination::Bond && locate("Enhancement", "bondTitle")?.is_some() {
            if let Some(list) = locate("Enhancement", "bondSelect")? {
                return Ok(Some((Page::Arrived, list)));
            }
            for key in ["bondEmpty", "bondReselect"] {
                if let Some(point) = locate("Enhancement", key)? {
                    return Ok(Some((Page::SelectBondTarget, point)));
                }
            }
            return Ok(None);
        }
        if let Some(title) = locate("Enhancement", "synthesisMenuTitle")? {
            // The enhancement menu and subpages share similar titles. Only
            // scroll a confirmed menu with its own close and bottom menu buttons.
            if locate("ServantEnhancement", "closeTargetList")?.is_some()
                && locate("Enhancement", "terminalMenu")?.is_some()
            {
                if let Some(entry) = locate("Enhancement", entry_key)? {
                    return Ok(Some((Page::EnhancementMenu, entry)));
                }
                let step = if locate("Enhancement", "servantEntry")?.is_some() {
                    Page::ScrollToBond
                } else {
                    Page::ScrollToStart
                };
                return Ok(Some((step, title)));
            }
        }
    } else {
        if let Some(title) = locate("ServantEnhancement", "detect")? {
            if locate("ServantEnhancement", "variants.main.detect")?.is_some()
                || locate("ServantEnhancement", "variants.servantSelect.detect")?.is_some()
            {
                return Ok(Some((Page::Arrived, title)));
            }
        }
        if let Some(entry) = locate("Enhancement", "servantEntry")? {
            return Ok(Some((Page::EnhancementMenu, entry)));
        }
        if let Some(title) = locate("Enhancement", "synthesisMenuTitle")? {
            if locate("ServantEnhancement", "closeTargetList")?.is_some()
                && locate("Enhancement", "terminalMenu")?.is_some()
            {
                return Ok(Some((Page::ScrollToStart, title)));
            }
        }
    }
    if destination == Destination::Servant
        || locate("Enhancement", "terminalTitle")?.is_some()
        || terminal_notice
    {
        if let Some(icon) = locate("Enhancement", "terminalEnhance")? {
            return Ok(Some((Page::TerminalMenu, icon)));
        }
        if let Some(button) = locate("Enhancement", "terminalMenu")? {
            return Ok(Some((Page::Terminal, button)));
        }
    }
    Ok(None)
}

type MenuObservation = ((u32, u32), Option<(Page, Point)>);

fn navigation_observation(
    destination: Destination,
    need_fresh: bool,
    mut read: impl FnMut(bool) -> Result<MenuObservation, String>,
) -> Result<MenuObservation, String> {
    let twice = destination.menu_entry().is_some();
    let first = read(need_fresh || twice)?;
    if twice {
        if let Some((page, point)) = first.1 {
            if page != Page::Arrived {
                let (size, next) = read(true)?;
                return Ok((
                    size,
                    next.filter(|(p, pos)| {
                        *p == page
                            && (point.x - pos.x).abs() < 0.02
                            && (point.y - pos.y).abs() < 0.02
                    }),
                ));
            }
        }
    }
    Ok(first)
}

fn navigate<T>(
    app: crate::ProfileApp,
    selected: Option<String>,
    lease: &DeviceOperationLease,
    destination: Destination,
    on_arrival: impl FnOnce(
        &mut SidecarClient,
        &Path,
        &adb::Adb,
        &OperationCancellation,
    ) -> Result<T, String>,
) -> Result<T, String> {
    let mut device = adb::Adb::new(&app, selected);
    device.connect_for_automation()?;
    lease.bind_device(device.serial().ok_or("ADB 尚未连接")?)?;
    let cancellation = lease.cancellation();
    let mut cv = super::cn_nav::CnSidecarGuard::acquire(&app, &device, &cancellation)?;
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let frame = temp.path().join("entry.png");
    let mut previous = None;
    let mut scrolls = 0;
    let mut need_fresh = false;
    let mut deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        cancellation.check()?;
        let (size, resolved) = navigation_observation(destination, need_fresh, |fresh| {
            super::cn_nav::observe_with_recovery(
                &app,
                &mut cv,
                &device,
                &cancellation,
                &frame,
                fresh,
                |cv, frame, size| Ok((size, read_page(cv, frame, destination)?)),
            )
        })?;
        need_fresh = false;
        if let Some((page, point)) = resolved {
            if page == Page::Arrived {
                cancellation.check()?;
                return on_arrival(&mut cv, &frame, &device, &cancellation);
            }
            if matches!(page, Page::ScrollToBond | Page::ScrollToStart)
                && previous.is_none_or(|prior| prior < Page::EnhancementMenu)
            {
                if scrolls >= 6 {
                    break;
                }
                cancellation.check()?;
                let top = Point::new(0.78, 0.22).to_physical(size.0, size.1);
                let bottom = Point::new(0.78, 0.78).to_physical(size.0, size.1);
                let (from, to) = if page == Page::ScrollToBond {
                    (bottom, top)
                } else {
                    (top, bottom)
                };
                crate::touch::swipe_settled_with_cv(&device, &cv, size, from, to, 380, 240)?;
                scrolls += 1;
                need_fresh = true;
                cancellation.wait(Duration::from_millis(550));
                continue;
            }
            if previous.is_none_or(|prior| page > prior) {
                cancellation.check()?;
                crate::touch::tap_humanized_with_cv(&device, &cv, size, point)?;
                previous = Some(page);
                need_fresh = true;
                deadline = Instant::now() + Duration::from_secs(6);
            }
        }
        cancellation.wait(Duration::from_millis(450));
    }
    Err("未识别到下一步。请将国服停在终端或强化菜单后重试".into())
}

#[tauri::command]
pub(crate) async fn open_cn_servant_enhancement(app: crate::ProfileApp) -> Result<(), String> {
    open_cn_enhancement_page(app, Destination::Servant, None).await
}

#[tauri::command]
pub(crate) async fn open_cn_bond_limit(app: crate::ProfileApp) -> Result<(), String> {
    open_cn_bond_limit_linked(app, None).await
}

pub(super) async fn open_cn_bond_limit_linked(
    app: crate::ProfileApp,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Result<(), String> {
    open_cn_enhancement_page(app, Destination::Bond, cancel).await
}

/// Walks to the craft essence page for a task that already holds the device. Pages the
/// task goes on from by itself are left as they are.
pub(super) fn open_cn_craft_essence_enhancement(
    app: &crate::ProfileApp,
    selected: Option<String>,
    lease: &DeviceOperationLease,
) -> Result<(), String> {
    navigate(
        app.clone(),
        selected,
        lease,
        Destination::CraftEssence,
        |_, _, _, _| Ok(()),
    )
}

async fn open_cn_enhancement_page(
    app: crate::ProfileApp,
    destination: Destination,
    external_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Result<(), String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("此导航使用国服菜单".into());
    }
    let selected = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone();
    let lease = app
        .state::<DeviceOperationCoordinator>()
        .reserve(DeviceOperation::NavigateMenus)?;
    let _link =
        crate::device_operation::CancellationLink::new(external_cancel, lease.cancellation());
    lease.cancellation().check()?;
    tauri::async_runtime::spawn_blocking(move || {
        navigate(app, selected, &lease, destination, |_, _, _, _| Ok(()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SelectedServantLevel {
    pub(crate) current: u32,
    pub(crate) cap: u32,
    pub(crate) remaining: Option<u64>,
    pub(crate) name: Option<String>,
    pub(crate) ember_class: Option<String>,
}

fn number_in(
    cv: &mut SidecarClient,
    frame: &Path,
    region: crate::screen::NormRect,
) -> Result<Option<u64>, String> {
    let mut read = |region| {
        cv.ocr_region(Some(frame), region)
            .map(|r| r.fragments)
            .map_err(|e| e.to_string())
    };
    let parts = read(region)?;
    if let [(number, _)] = numbers(&parts).as_slice() {
        // One half of a longer number can be all that was read.
        if !parts.iter().any(cut_off) {
            return Ok(Some(*number));
        }
    }
    let Some(pieces) = pieces(&parts) else {
        return Ok(None);
    };
    // The height of the box decides whether a number is read in one piece. The
    // second reading must be whole and agree with the pieces.
    let changed = |x: f64, h: f64| crate::screen::NormRect {
        x: region.x - x,
        y: region.y + region.h * (1. - h) / 2.,
        w: region.w + x * 2.,
        h: region.h * h,
    };
    for area in [changed(0., 0.76), changed(0.005, 1.35)] {
        let again = read(area)?;
        if let [(number, _)] = numbers(&again).as_slice() {
            if !again.iter().any(cut_off) && joins(&pieces, *number) {
                return Ok(Some(*number));
            }
        }
    }
    Ok(None)
}

fn cut_off(f: &OcrFragment) -> bool {
    let text = f.text.trim();
    text.starts_with([',', '，']) || text.ends_with([',', '，'])
}

/// The EXP left to the next level is printed up to a fixed right edge. On 2026-12-27
/// "20,311,500" touched the edge of a tight box and only the "11" inside it was read.
/// Such a piece ends too early, and a whole number is never above the level's own EXP.
fn ends_at(parts: &[OcrFragment], edge: f64, level: u32) -> Option<u64> {
    let [(number, at)] = numbers(parts)[..] else {
        return None;
    };
    let whole = (at.x + at.w - edge).abs() < 6. / 960.;
    let cut = parts.iter().any(cut_off);
    let possible = (1..120).contains(&level) && number <= crate::commands::automation::level_experience(level);
    (whole && !cut && possible).then_some(number)
}

/// `area` leaves room around the number, `wide` more, for when it comes in halves.
fn remaining_in(
    cv: &mut SidecarClient,
    frame: &Path,
    [area, wide]: [crate::screen::NormRect; 2],
    edge: f64,
    level: u32,
) -> Result<Option<u64>, String> {
    for region in [area, wide] {
        let parts = cv
            .ocr_region(Some(frame), region)
            .map_err(|e| e.to_string())?
            .fragments;
        if let Some(number) = ends_at(&parts, edge, level) {
            return Ok(Some(number));
        }
    }
    Ok(None)
}

/// 2026-12-27: "8,741,400" was read as "8,741," and "1,400", which share the 1, and
/// "367,200" as "367," with 0.87 and "7,200". One unclear piece is possible as well.
fn pieces(parts: &[OcrFragment]) -> Option<Vec<String>> {
    let mut found: Vec<_> = parts
        .iter()
        .filter(|f| f.ocr_confidence >= 0.50 && f.text.chars().any(|c| c.is_ascii_digit()))
        .collect();
    found.sort_by(|a, b| a.region.x.total_cmp(&b.region.x));
    if let [left, right] = found.as_slice() {
        let (a, b) = (left.region, right.region);
        let same_line = ((a.y + a.h / 2.) - (b.y + b.h / 2.)).abs() < a.h.min(b.h) / 2.;
        if !same_line || b.x >= a.x + a.w {
            return None;
        }
    }
    let digits = |f: &&OcrFragment| {
        let text = f.text.trim().replace([',', '，'], "");
        text.chars().all(|c| c.is_ascii_digit()).then_some(text)
    };
    (1..=2)
        .contains(&found.len())
        .then(|| found.iter().map(digits).collect())?
}

fn joins(pieces: &[String], whole: u64) -> bool {
    let whole = whole.to_string();
    match pieces {
        [one] => whole.starts_with(one.as_str()) || whole.ends_with(one.as_str()),
        [left, right] => {
            whole.starts_with(left.as_str())
                && whole.ends_with(right.as_str())
                && whole.len() > left.len().max(right.len())
                // They overlap, so at least one digit was read twice.
                && whole.len() < left.len() + right.len()
        }
        _ => false,
    }
}

fn numbers(parts: &[OcrFragment]) -> Vec<(u64, crate::screen::NormRect)> {
    parts
        .iter()
        .filter(|f| f.ocr_confidence >= 0.88)
        .filter_map(|f| {
            let text = f.text.trim().replace([',', '，'], "");
            Some((text.parse().ok()?, f.region))
        })
        .collect()
}

/// The level left of the slash. The cut-off stroke of 级 at the left edge can pass for a
/// digit, as it did beside a level 1 on 2026-12-26, but is half as wide as one. Only for
/// these large digits: in a price it could be a real leading 1.
fn level_beside_label(parts: &[OcrFragment], left: f64) -> Option<u64> {
    let stroke = |r: &crate::screen::NormRect| r.w < 0.014 && r.x < left + 0.004;
    match numbers(parts).as_slice() {
        [(number, _)] => Some(*number),
        [(a, x), (b, y)] => match (stroke(x), stroke(y)) {
            (true, false) => Some(*b),
            (false, true) => Some(*a),
            _ => None,
        },
        _ => None,
    }
}

/// Field order returns the stream to the cache before releasing device ownership.
pub(super) struct CnMenuSession {
    cv: super::cn_nav::CnSidecarGuard,
    temp: tempfile::TempDir,
    device: adb::Adb,
    _link: crate::device_operation::CancellationLink,
    lease: DeviceOperationLease,
}

#[derive(Debug, PartialEq, Eq)]
struct MenuSelection {
    server: Server,
    serial: Option<String>,
    revision: u64,
}

impl MenuSelection {
    fn read(app: &crate::ProfileApp) -> Self {
        let server = *app.state::<Mutex<Server>>().lock_or_recover();
        let settings = app.state::<Mutex<AdbDeviceSettings>>();
        let settings = settings.lock_or_recover();
        Self {
            server,
            serial: settings.selected_adb_serial.clone(),
            revision: settings.selection_revision,
        }
    }

    fn reserve(
        read: impl Fn() -> Self,
        reserve: impl FnOnce() -> Result<DeviceOperationLease, String>,
    ) -> Result<(Self, DeviceOperationLease), String> {
        let expected = read();
        if expected.server != Server::Cn {
            return Err("此功能使用国服游戏菜单".into());
        }
        let lease = reserve()?;
        // A -> B -> A invalidates the old request even though the serial matches.
        if read() != expected {
            return Err("游戏区服或设备已变化，请重新核对后继续".into());
        }
        Ok((expected, lease))
    }
}

// Called only inside the blocking connector. Unlinked actions remain one-shot.
fn reserve_menu_navigation(
    coordinator: &DeviceOperationCoordinator,
    external_cancel: Option<&AtomicBool>,
) -> Result<DeviceOperationLease, String> {
    let start = Instant::now();
    reserve_menu_navigation_with(
        external_cancel,
        || coordinator.reserve_typed(DeviceOperation::NavigateMenus),
        || start.elapsed(),
        std::thread::sleep,
    )
}

fn reserve_menu_navigation_with(
    external_cancel: Option<&AtomicBool>,
    mut reserve: impl FnMut() -> Result<DeviceOperationLease, ReserveError>,
    now: impl Fn() -> Duration,
    mut wait: impl FnMut(Duration),
) -> Result<DeviceOperationLease, String> {
    let cancelled = || external_cancel.is_some_and(|flag| flag.load(Ordering::Acquire));
    let deadline = now() + Duration::from_secs(4);
    loop {
        if cancelled() {
            return Err("操作已停止".into());
        }
        let busy = match reserve() {
            Err(error @ ReserveError::Busy(DeviceOperation::NavigateMenus))
                if external_cancel.is_some() =>
            {
                error
            }
            result => return result.map_err(ReserveError::into_message),
        };
        let retry_at = deadline.min(now() + Duration::from_millis(200));
        // Match CancellationLink's cadence without increasing reserve frequency.
        loop {
            if cancelled() {
                return Err("操作已停止".into());
            }
            let current = now();
            if current >= deadline {
                return Err(busy.into_message());
            }
            if current >= retry_at {
                break;
            }
            wait((retry_at - current).min(Duration::from_millis(25)));
        }
    }
}

impl CnMenuSession {
    fn connect(
        app: &crate::ProfileApp,
        external_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) -> Result<Self, String> {
        let (selection, lease) = MenuSelection::reserve(
            || MenuSelection::read(app),
            || {
                reserve_menu_navigation(
                    &app.state::<DeviceOperationCoordinator>(),
                    external_cancel.as_deref(),
                )
            },
        )?;
        let cancel = lease.cancellation();
        let link = crate::device_operation::CancellationLink::new(external_cancel.clone(), cancel.clone());
        cancel.check()?;
        let mut device = adb::Adb::new(app, selection.serial);
        device.connect_for_game()?;
        lease.bind_device(device.serial().ok_or("ADB 尚未连接")?)?;
        if let Some(external) = &external_cancel {
            app.state::<super::ChapterClearWorkflowStore>()
                .check_story_lease(app, external, &cancel)?;
        }
        let mut cv = super::cn_nav::CnSidecarGuard::acquire(app, &device, &cancel)?;
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let frame = temp.path().join("enhancement.png");
        super::cn_nav::observe_file_with_recovery(
            app,
            &mut cv,
            &device,
            &cancel,
            &frame,
            false,
            |_, _, _| Ok(()),
        )?;
        Ok(Self {
            cv,
            temp,
            device,
            _link: link,
            lease,
        })
    }
}

pub(super) async fn with_cn_menu_session<T: Send + 'static>(
    session: &mut Option<CnMenuSession>,
    app: crate::ProfileApp,
    external_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    read: impl FnOnce(&mut SidecarClient, &Path, &adb::Adb, &OperationCancellation) -> Result<T, String>
        + Send
        + 'static,
) -> Result<T, String> {
    let current = session.take();
    let hold = crate::device_operation::current_hold();
    let (connected, result) = tauri::async_runtime::spawn_blocking(move || {
        let mut connected = match current {
            Some(existing) => existing,
            None => crate::device_operation::with_hold(hold, || {
                CnMenuSession::connect(&app, external_cancel)
            })?,
        };
        let cancel = connected.lease.cancellation();
        cancel.check()?;
        let frame = connected.temp.path().join("enhancement.png");
        let result = read(&mut connected.cv, &frame, &connected.device, &cancel)?;
        cancel.check()?;
        Ok::<_, String>((connected, result))
    })
    .await
    .map_err(|e| e.to_string())??;
    *session = Some(connected);
    Ok(result)
}

fn ember_class_name(class: &str) -> Option<&'static str> {
    Some(match class {
        "saber" => "剑",
        "archer" => "弓",
        "lancer" => "枪",
        "rider" => "骑",
        "caster" => "术",
        "assassin" => "暗",
        "berserker" => "狂",
        _ => return None,
    })
}

fn checked_level_pair(split: Option<(u64, u64)>, line: Option<&str>) -> Option<(u64, u64)> {
    let combined = line.and_then(|text| {
        let (left, right) = text.trim().split_once('/')?;
        Some((left.trim().parse().ok()?, right.trim().parse().ok()?))
    });
    if combined.is_some() && split.is_some() && combined != split {
        return None;
    }
    combined
        .or(split)
        .filter(|&(current, cap)| current > 0 && current <= cap && cap <= 120)
}

/// Only the ember planner shows the name and class, which cost two more readings.
fn selected_servant(cv: &mut SidecarClient, frame: &Path) -> Result<SelectedServantLevel, String> {
    let mut level = selected_level(cv, frame)?;
    (level.name, level.ember_class) = name_and_class(cv, frame);
    Ok(level)
}

fn selected_level(cv: &mut SidecarClient, frame: &Path) -> Result<SelectedServantLevel, String> {
    use crate::screen::NormRect;
    let mut find = |target| {
        cv.find_element_by_name(Some(frame), "ServantEnhancement", target)
            .map_err(|e| e.to_string())
    };
    if !find("detect")?.found
        || !find("variants.main.detect")?.found
        || !find("targetSelected")?.found
    {
        return Err("请在国服从者强化页选好目标从者，再读取等级".into());
    }
    let slash = find("levelSlash")?;
    let unreadable = "等级数字未能辨认，请手动填写";
    let bounds = slash.region.filter(|_| slash.found).ok_or(unreadable)?;
    let read_box = |x, y, w, h| NormRect { x, y, w, h };
    let start = bounds.x + bounds.w;
    let left = 656. / 1920.;
    let current = cv
        .ocr_region(Some(frame), read_box(left, 682. / 1080., bounds.x - left, 62. / 1080.))
        .map_err(|e| e.to_string())?;
    let current = level_beside_label(&current.fragments, left);
    let cap = number_in(cv, frame, read_box(start, 0.628, 0.463 - start, 0.065))?;
    let line = cv
        .ocr_region(
            Some(frame),
            read_box(652. / 1920., 680. / 1080., 248. / 1920., 64. / 1080.),
        )
        .map_err(|e| e.to_string())?;
    let confident_line = match line.fragments.as_slice() {
        [single] if single.ocr_confidence >= 0.92 => Some(single.text.as_str()),
        _ => None,
    };
    let (current, cap) = checked_level_pair(current.zip(cap), confident_line).ok_or(unreadable)?;
    let remaining = if current == cap {
        Some(0)
    } else {
        remaining_in(
            cv,
            frame,
            [
                read_box(488. / 960., 360. / 540., 128. / 960., 36. / 540.),
                read_box(440. / 960., 360. / 540., 180. / 960., 36. / 540.),
            ],
            610. / 960.,
            current as u32,
        )?
    };
    Ok(SelectedServantLevel {
        current: current as u32,
        cap: cap as u32,
        remaining,
        name: None,
        ember_class: None,
    })
}

fn name_and_class(cv: &mut SidecarClient, frame: &Path) -> (Option<String>, Option<String>) {
    let read_box = |x, y, w, h| crate::screen::NormRect { x, y, w, h };
    let name = cv
        .ocr_region(Some(frame), read_box(0.0475, 0.8578, 0.215, 0.0422))
        .ok()
        .and_then(|r| r.fragments.into_iter().find(|f| f.ocr_confidence >= 0.90))
        .map(|f| f.text)
        .filter(|s| s.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)));
    let ember_class = name
        .as_deref()
        .and_then(|name| {
            let catalog = crate::commands::catalog::selectable_servants_data().ok()?;
            let normalized = name.replace('奧', "奥");
            let classes: std::collections::BTreeSet<_> = catalog
                .iter()
                .filter(|s| {
                    s.name_cn == normalized
                        || s.name_cn_server.as_deref() == Some(&normalized)
                        || s.recognition_names_cn.contains(&normalized)
                })
                .map(|s| s.class.to_lowercase())
                .collect();
            if classes.len() != 1 {
                return None;
            }
            Some(ember_class_name(classes.first()?).unwrap_or("").to_owned())
        })
        .or_else(|| {
            let result = cv
                .ocr_region(
                    Some(frame),
                    read_box(128. / 1920., 865. / 1080., 331. / 1920., 75. / 1080.),
                )
                .ok()?;
            result
                .fragments
                .iter()
                .filter(|f| f.ocr_confidence >= 0.92)
                .find_map(|f| {
                    ember_class_name(&f.text.trim().to_ascii_lowercase()).map(str::to_owned)
                })
        });
    (name, ember_class)
}

pub(super) async fn with_cn_menu<T: Send + 'static>(
    app: crate::ProfileApp,
    read: impl FnOnce(&mut SidecarClient, &Path, &adb::Adb, &OperationCancellation) -> Result<T, String>
        + Send
        + 'static,
) -> Result<T, String> {
    with_cn_menu_linked(app, None, read).await
}

pub(crate) async fn with_cn_menu_linked<T: Send + 'static>(
    app: crate::ProfileApp,
    external_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    read: impl FnOnce(&mut SidecarClient, &Path, &adb::Adb, &OperationCancellation) -> Result<T, String>
        + Send
        + 'static,
) -> Result<T, String> {
    with_cn_menu_session(&mut None, app, external_cancel, read).await
}

#[tauri::command]
pub(crate) async fn read_cn_servant_level(
    app: crate::ProfileApp,
) -> Result<SelectedServantLevel, String> {
    let app_for_read = app.clone();
    with_cn_menu(app, move |cv, frame, device, cancel| {
        super::cn_nav::observe_with_recovery(
            &app_for_read,
            cv,
            device,
            cancel,
            frame,
            false,
            |cv, frame, _| selected_servant(cv, frame),
        )
    })
    .await
}

#[tauri::command]
pub(crate) async fn read_cn_ember_stock(
    app: crate::ProfileApp,
) -> Result<crate::screen::EmberStock, String> {
    let app_for_read = app.clone();
    with_cn_menu(app, move |cv, frame, device, cancel| {
        read_stock(&app_for_read, cv, frame, device, cancel)
    })
    .await
}

fn read_stock(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<crate::screen::EmberStock, String> {
    let find = |cv: &mut SidecarClient, frame: &Path, key: &str| -> Result<Option<Point>, String> {
        let m = cv
            .find_element_by_name(Some(frame), "ServantEnhancement", key)
            .map_err(|e| e.to_string())?;
        Ok(m.found.then_some(Point::new(m.x, m.y)))
    };
    let missing = "请打开国服从者强化页并选好强化对象，或停在从者选择页";
    enum InitialStockState {
        AlreadyInList(crate::screen::EmberStock),
        OpenList { size: (u32, u32), open: Point },
    }
    // A page that is still fading in is looked at again for a while.
    let mut look = 0;
    let initial = loop {
        let seen = super::cn_nav::observe_with_recovery(
        app,
        cv,
        device,
        cancel,
        frame,
        look > 0,
        |cv, frame, size| {
            if find(cv, frame, "variants.servantSelect.detect")?.is_some() {
                return Ok(InitialStockState::AlreadyInList(
                    cv.read_ember_stock(frame).map_err(|e| e.to_string())?,
                ));
            }
            if find(cv, frame, "variants.main.detect")?.is_none() {
                return Err(missing.into());
            }
            let open = find(cv, frame, "targetSelected")?.ok_or(missing)?;
            Ok(InitialStockState::OpenList { size, open })
        },
    );
        look += 1;
        match seen {
            Err(_) if look < 8 => {
                cancel.wait(Duration::from_millis(300));
                cancel.check()?;
            }
            other => break other?,
        }
    };
    let (size, open) = match initial {
        InitialStockState::AlreadyInList(stock) => return Ok(stock),
        InitialStockState::OpenList { size, open } => (size, open),
    };
    let wait_page = |cv: &mut SidecarClient, key: &str| -> Result<(u32, u32), String> {
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            cancel.wait(Duration::from_millis(260));
            let (fresh_size, found) = super::cn_nav::observe_with_recovery(
                app,
                cv,
                device,
                cancel,
                frame,
                true,
                |cv, frame, size| Ok((size, find(cv, frame, key)?.is_some())),
            )?;
            if found {
                return Ok(fresh_size);
            }
        }
        Err("强化页面未能确认，请查看模拟器再重试".into())
    };
    cancel.check()?;
    crate::touch::tap_humanized_with_cv(device, cv, size, open)?;
    wait_page(cv, "variants.servantSelect.detect")?;
    // The title is known while the page is still dark, this button only in full light.
    wait_page(cv, "closeTargetList")?;
    let stock = super::cn_nav::observe_with_recovery(
        app,
        cv,
        device,
        cancel,
        frame,
        false,
        |cv, frame, _| cv.read_ember_stock(frame).map_err(|e| e.to_string()),
    );
    // OCR can take seconds. Recheck the list and its close button on a fresh
    // frame before restoring the selected servant.
    wait_page(cv, "closeTargetList")?;
    let (close_size, close_point) = super::cn_nav::observe_with_recovery(
        app,
        cv,
        device,
        cancel,
        frame,
        true,
        |cv, frame, size| {
            if find(cv, frame, "variants.servantSelect.detect")?.is_none() {
                return Err("游戏页面已变化，请再次读取库存".into());
            }
            let pt = find(cv, frame, "closeTargetList")?
                .ok_or("未识别从者列表关闭按钮，请手动返回后重试")?;
            Ok((size, pt))
        },
    )?;
    cancel.check()?;
    crate::touch::tap_humanized_with_cv(device, cv, close_size, close_point)?;
    wait_page(cv, "variants.main.detect")?;
    stock
}

#[cfg(test)]
mod tests {
    use super::checked_level_pair;
    #[test]
    fn a_long_number_read_in_two_overlapping_halves_is_joined_only_by_a_second_reading() {
        use super::{joins, numbers, pieces};
        use crate::screen::OcrFragment;
        let part = |text: &str, x: f64, w: f64| OcrFragment {
            text: text.into(),
            ocr_confidence: 0.94,
            region: crate::screen::NormRect { x, y: 0.678, w, h: 0.044 },
        };
        // As read from the game on 2026-12-27, level 109 with 8,741,400 left.
        let read = [part("8,741,", 0.537, 0.061), part("1,400", 0.582, 0.055)];
        assert_eq!(numbers(&read).len(), 2);
        let halves = pieces(&read).unwrap();
        assert!(joins(&halves, 8_741_400));
        for wrong in [87_411_400, 8_741, 1_400, 8_741_500, 9_741_400, 8_741_001_400] {
            assert!(!joins(&halves, wrong), "{wrong}");
        }
        // Two numbers beside each other stay two numbers.
        assert!(pieces(&[part("8,741", 0.50, 0.03), part("400", 0.55, 0.03)]).is_none());
        // One piece needs a second reading that contains it.
        let one = pieces(&[part("8,741,", 0.50, 0.09)]).unwrap();
        assert!(joins(&one, 8_741_400) && !joins(&one, 9_741_400));
        assert!(pieces(&[]).is_none());
        // The price in the dialog, whose first half was a little less clear.
        let mut unclear = part("367,", 0.570, 0.030);
        unclear.ocr_confidence = 0.87;
        let price = pieces(&[unclear, part("7,200", 0.595, 0.058)]).unwrap();
        assert!(joins(&price, 367_200) && !joins(&price, 3_677_200) && !joins(&price, 7_200));
        assert!(pieces(&[part("Lv8", 0.50, 0.06), part("400", 0.55, 0.03)]).is_none());
    }

    #[test]
    fn a_piece_of_the_remaining_exp_is_never_taken_for_all_of_it() {
        use super::{ends_at, OcrFragment};
        let part = |text: &str, x: f64, w: f64| OcrFragment {
            text: text.into(),
            ocr_confidence: 0.99,
            region: crate::screen::NormRect { x, y: 0.68, w, h: 0.04 },
        };
        let edge = 610. / 960.;
        // Readings of the same page on 2026-12-27, a tight box and a wider one.
        assert_eq!(ends_at(&[part("11", 0.575, 0.0193)], edge, 110), None);
        let whole = part("20,311,500", 0.5281, 0.1078);
        assert_eq!(ends_at(&[whole.clone()], edge, 110), Some(20_311_500));
        assert_eq!(crate::commands::automation::level_experience(110), 20_311_500);
        let label = part("升级剩余", 0.463, 0.044);
        assert_eq!(ends_at(&[label, whole.clone()], edge, 110), Some(20_311_500));
        // More than the level has, halves, and a cut-off end.
        assert_eq!(ends_at(&[whole], edge, 50), None);
        let halves = [part("6,797,", 0.539, 0.0594), part("7,400", 0.584, 0.0515)];
        assert_eq!(ends_at(&halves, edge, 110), None);
        assert_eq!(ends_at(&[part("20,311,", 0.5281, 0.1078)], edge, 110), None);
    }

    #[test]
    fn inconsistent_readings_cannot_silently_lower_a_servants_level() {
        assert_eq!(checked_level_pair(Some((60, 110)), Some("109/110")), None);
        assert_eq!(
            checked_level_pair(Some((109, 110)), Some("109/110")),
            Some((109, 110))
        );
        assert_eq!(checked_level_pair(Some((1, 25)), None), Some((1, 25)));
        assert_eq!(checked_level_pair(None, Some("90/90")), Some((90, 90)));
        assert_eq!(checked_level_pair(None, Some("112")), None);
    }

    #[test]
    fn a_stroke_of_the_label_is_not_part_of_a_low_level() {
        use super::{level_beside_label, OcrFragment};
        let part = |text: &str, sure: f64, x: f64, w: f64| -> OcrFragment {
            serde_json::from_value(serde_json::json!({"text":text, "ocrConfidence":sure,
                "region":{"x":x, "y":0.631, "w":w, "h":0.056}}))
            .unwrap()
        };
        let read = |parts: &[OcrFragment]| level_beside_label(parts, 656. / 1920.);
        // Live stream, 等级 1/25.
        let one = || part("1", 1.0, 0.367, 0.026);
        let stroke = || part("3", 0.92, 0.342, 0.009);
        assert_eq!(read(&[one(), stroke()]), Some(1));
        assert_eq!(read(&[stroke(), one()]), Some(1));
        assert_eq!(read(&[part("90", 1.0, 0.345, 0.048)]), Some(90));
        // Two full digits read apart stay unreadable.
        assert_eq!(read(&[part("9", 1.0, 0.345, 0.024), part("0", 1.0, 0.369, 0.024)]), None);
        assert_eq!(read(&[stroke(), one(), one()]), None);
    }
}

#[cfg(test)]
pub(super) fn scripted_bond_frames(frames: Vec<serde_json::Value>) -> SidecarClient {
    use serde_json::json;
    let mut frames = frames.into_iter();
    let mut page = json!(null);
    SidecarClient::scripted(move |req| {
        Ok(match req["cmd"].as_str().unwrap() {
            "detect" => {
                page = frames.next().expect("unexpected extra observation");
                json!({"screen":page["screen"],"score":0.99})
            }
            "ocr_region" => {
                assert_eq!(req["minScore"], 0.0);
                assert_eq!(req["region"]["w"], 1.0);
                if let Some(ms) = page["delay"].as_u64() {
                    std::thread::sleep(Duration::from_millis(ms));
                }
                json!({"fragments":page.get("rows").cloned().unwrap_or(json!([]))})
            }
            "find_element_by_name" => {
                let key = req["element"].as_str().unwrap();
                // Capture fixtures only include controls marked found by the real matcher.
                let score = page[key].as_f64().unwrap_or(0.);
                let found = if page.get("expect").is_some() {
                    page.get(key).is_some()
                } else {
                    score >= 0.90
                };
                json!({"found":found,"score":score,"x":0.502,"y":0.779})
            }
            "read_region_luma" => {
                json!({"ok":true,"meanLuma":70.,"meanSaturation":1.,"meanValue":1.})
            }
            _ => panic!("unexpected bond request {req}"),
        })
    })
}

// CN captures, full-screen PP-OCRv6 at minScore=0 plus the actual matched
// controls. The checked-in subset omits player names and unrelated text.
#[cfg(test)]
pub(super) fn bond_navigation_captures() -> std::collections::BTreeMap<String, serde_json::Value> {
    serde_json::from_slice(
        &std::fs::read("tests/fixtures/cn_bond/terminal_navigation.json").unwrap(),
    )
    .unwrap()
}

#[cfg(test)]
pub(super) fn dangerous_menu_frames() -> Vec<serde_json::Value> {
    use serde_json::json;
    vec![
        json!({"screen":"APRecovery","terminalMenu":0.9084}),
        // PP-OCRv6, friend_point_summon/home_limited.png.
        json!({"screen":"Unknown","terminalMenu":1.0,"rows":[
            {"text":"灵基召唤","ocrConfidence":0.99795,"region":{"x":0.81406,"y":0.0,"w":0.18516,"h":0.1}},
            {"text":"友情点召唤","ocrConfidence":0.99,"region":{"x":0.32,"y":0.49,"w":0.25,"h":0.04}}
        ]}),
    ]
}

#[cfg(test)]
mod entry_tests {
    use super::*;
    use std::cell::Cell;

    // Run against real leases, advancing only the connector's monotonic clock.
    fn simulate_menu_wait(
        coordinator: &DeviceOperationCoordinator,
        cancel: Option<&AtomicBool>,
        attempts: &mut Vec<u64>,
        mut on_wait: impl FnMut(u64),
    ) -> Result<DeviceOperationLease, String> {
        let ms = Cell::new(0);
        reserve_menu_navigation_with(
            cancel,
            || {
                attempts.push(ms.get());
                coordinator.reserve_typed(DeviceOperation::NavigateMenus)
            },
            || Duration::from_millis(ms.get()),
            |delay| {
                assert!(delay > Duration::ZERO && delay <= Duration::from_millis(25));
                ms.set(ms.get() + delay.as_millis() as u64);
                on_wait(ms.get());
            },
        )
    }

    #[test]
    fn linked_menu_retries_a_transient_menu_lease_only() {
        let coordinator = DeviceOperationCoordinator::default();
        let mut lease = Some(coordinator.reserve(DeviceOperation::NavigateMenus).unwrap());
        let mut attempts = vec![];
        assert!(simulate_menu_wait(&coordinator, None, &mut attempts, |_| panic!()).is_err());
        assert_eq!(attempts, [0]);
        attempts.clear();
        let cancel = AtomicBool::new(false);
        let next = simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |ms| {
            if ms >= 400 {
                drop(lease.take());
            }
        })
        .unwrap();
        assert_eq!(attempts, [0, 200, 400]);
        assert!(coordinator.require_idle().is_err());
        drop(next);
        assert!(coordinator.require_idle().is_ok());
    }

    #[test]
    fn linked_menu_stops_retrying_a_persistent_menu_conflict_after_four_seconds() {
        let coordinator = DeviceOperationCoordinator::default();
        let _lease = coordinator.reserve(DeviceOperation::NavigateMenus).unwrap();
        let cancel = AtomicBool::new(false);
        let mut attempts = vec![];
        let mut elapsed = 0;
        let error = simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |ms| {
            elapsed = ms;
        })
        .unwrap_err();
        assert_eq!(error, "正在浏览游戏菜单，请稍后重试");
        assert_eq!(elapsed, 4000);
        assert_eq!(attempts, (0..4000).step_by(200).collect::<Vec<_>>());
    }

    #[test]
    fn linked_menu_does_not_wait_for_battles_capture_maintenance_or_cancellation() {
        use crate::device_operation::AutomationKind;
        let coordinator = DeviceOperationCoordinator::default();
        let cancel = AtomicBool::new(false);
        for operation in [
            DeviceOperation::Automation(AutomationKind::Battle),
            DeviceOperation::StartPacketCapture,
            DeviceOperation::UpdateApplication,
            DeviceOperation::ResetAdbConnection,
        ] {
            let _lease = coordinator.reserve(operation).unwrap();
            let expected = coordinator
                .reserve(DeviceOperation::NavigateMenus)
                .unwrap_err();
            let mut attempts = vec![];
            let result =
                simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |_| panic!());
            assert_eq!(result.unwrap_err(), expected);
            assert_eq!(attempts, [0]);
        }
        cancel.store(true, Ordering::Release);
        let mut attempts = vec![];
        let result = simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |_| panic!());
        assert_eq!(result.unwrap_err(), "操作已停止");
        assert!(attempts.is_empty());
    }

    #[test]
    fn linked_menu_cancellation_interrupts_an_active_wait() {
        let coordinator = DeviceOperationCoordinator::default();
        let _lease = coordinator.reserve(DeviceOperation::NavigateMenus).unwrap();
        let cancel = AtomicBool::new(false);
        let mut attempts = vec![];
        let result = simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |ms| {
            assert!(ms <= 50);
            if ms == 50 {
                cancel.store(true, Ordering::Release);
            }
        });
        assert_eq!(result.unwrap_err(), "操作已停止");
        assert_eq!(attempts, [0]);
    }

    #[test]
    fn menu_wait_rejects_device_switch_round_trip_or_server_change_before_connecting() {
        for (server, serial, revision) in [
            (Server::Cn, "B", 8),
            (Server::Cn, "A", 9),
            (Server::Jp, "A", 7),
            (Server::Cn, "A", 7),
        ] {
            let coordinator = DeviceOperationCoordinator::default();
            let mut lease = Some(coordinator.reserve(DeviceOperation::NavigateMenus).unwrap());
            let cancel = AtomicBool::new(false);
            let selected = Cell::new((Server::Cn, "A", 7));
            let mut attempts = vec![];
            let result = MenuSelection::reserve(
                || {
                    let (server, serial, revision) = selected.get();
                    MenuSelection {
                        server,
                        serial: Some(serial.into()),
                        revision,
                    }
                },
                || {
                    simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |ms| {
                        if ms == 100 && revision != 7 {
                            selected.set((Server::Cn, "B", 8));
                        }
                        if ms == 300 {
                            selected.set((server, serial, revision));
                        }
                        if ms == 400 {
                            drop(lease.take());
                        }
                    })
                },
            );
            assert_eq!(attempts, [0, 200, 400]);
            assert_eq!(coordinator.game_generation(), 2);
            if (server, serial, revision) == (Server::Cn, "A", 7) {
                let (_, owned) = result.unwrap();
                assert!(coordinator.require_idle().is_err());
                drop(owned);
            } else {
                assert_eq!(
                    result.unwrap_err(),
                    "游戏区服或设备已变化，请重新核对后继续"
                );
            }
            coordinator.require_idle().unwrap();
        }
    }

    #[test]
    fn bond_list_fallback_requires_both_real_instructions_and_an_undimmed_header() {
        let line = |text: &str, cx: f64, cy: f64| crate::screen::OcrFragment {
            text: text.into(),
            ocr_confidence: 0.999,
            region: super::super::cn_nav::rect(cx - 0.125, cy - 0.016, 0.25, 0.032),
        };
        let mut rows = [
            line("请选择需要进行牵绊等级上限开放的从者", 0.2641, 0.0449),
            line("执行开放时需要同时拥有上限开放所需道具", 0.2706, 0.0781),
        ];
        assert!(verified_bond_selector_header(&rows, 179.));
        assert!(!verified_bond_selector_header(&rows, 95.));
        assert!(!verified_bond_selector_header(&rows[..1], 179.));
        rows[1].region.y = 0.5;
        assert!(!verified_bond_selector_header(&rows, 179.));
    }

    #[test]
    fn dangerous_foregrounds_never_produce_a_bond_navigation_input() {
        use serde_json::json;
        let terminal = json!({"screen":"Unknown","terminalTitle":1.0,"terminalMenu":1.0});
        let mut threats = dangerous_menu_frames();
        for word in ["召唤", "商店", "复活", "购买", "行动力回复", "使用圣晶石"] {
            threats.push(json!({"screen":"Unknown","terminalTitle":1.0,"terminalMenu":1.0,
                "rows":[{"text":word,"ocrConfidence":0.4,"region":{"x":0.25,"y":0.32,"w":0.5,"h":0.1}}]}));
        }
        for threat in threats {
            for sequence in [vec![threat.clone()], vec![terminal.clone(), threat]] {
                let mut cv = scripted_bond_frames(sequence);
                let result = navigation_observation(Destination::Bond, false, |fresh| {
                    assert!(fresh);
                    Ok((
                        (1920, 1080),
                        read_page(&mut cv, Path::new("menu.png"), Destination::Bond)?,
                    ))
                });
                assert!(result.is_err());
            }
        }
        let mut cv = scripted_bond_frames(vec![terminal.clone(), terminal]);
        let (_, input) = navigation_observation(Destination::Bond, false, |_| {
            Ok((
                (1920, 1080),
                read_page(&mut cv, Path::new("menu.png"), Destination::Bond)?,
            ))
        })
        .unwrap();
        assert!(matches!(input, Some((Page::Terminal, _))));
    }

    #[test]
    fn a_raid_map_leads_to_the_enhancement_menu_like_the_terminal() {
        use serde_json::json;
        // 2026-12-24 20:03: both frames come from the page a raid returns to. Its
        // AP timer beside 行动力 was taken for a refill dialog.
        let frames: serde_json::Value =
            serde_json::from_str(include_str!("fixtures/activity/raid-map-menu.json")).unwrap();
        let page = |rows: &serde_json::Value, key: &str| {
            let mut page = json!({"screen":"Unknown","rows":rows});
            page[key] = json!(1.);
            page
        };
        let map = page(&frames["map"], "terminalMenu");
        let menu = page(&frames["menu"], "terminalEnhance");
        let read = |frame: &serde_json::Value| {
            let mut cv = scripted_bond_frames(vec![frame.clone()]);
            read_page(&mut cv, Path::new("menu.png"), Destination::Bond)
        };
        assert!(matches!(read(&map), Ok(Some((Page::Terminal, _)))));
        assert!(matches!(read(&menu), Ok(Some((Page::TerminalMenu, _)))));
        // The same page never lends its trust to a dialog in front of it.
        for text in ["行动力回复", "黄金果实", "是否消耗圣晶石", "召唤", "取消"] {
            for frame in [&map, &menu] {
                let mut covered = frame.clone();
                covered["rows"].as_array_mut().unwrap().push(json!({"text":text,
                    "ocrConfidence":0.99,"region":{"x":0.4,"y":0.4,"w":0.2,"h":0.06}}));
                let error = read(&covered).err().unwrap_or_else(|| panic!("{text}"));
                assert!(error.contains("识别到「"), "{error}");
            }
        }
        // Without the chapter title, a 关闭 button proves nothing.
        let mut other = map.clone();
        other["rows"]
            .as_array_mut()
            .unwrap()
            .retain(|r| !r["text"].as_str().unwrap().contains("迦勒底亚斯"));
        assert!(!matches!(read(&other), Ok(Some(_))));
    }

    #[test]
    fn real_bond_terminal_navigation_rechecks_the_foreground() {
        for (name, frame) in bond_navigation_captures() {
            let mut cv = scripted_bond_frames(vec![frame.clone(), frame.clone()]);
            let result = navigation_observation(Destination::Bond, false, |fresh| {
                assert!(fresh);
                Ok((
                    (1920, 1080),
                    read_page(&mut cv, Path::new("menu.png"), Destination::Bond)?,
                ))
            });
            match frame["expect"].as_str().unwrap() {
                "home" => assert!(
                    matches!(result, Ok((_, Some((Page::Terminal, _))))),
                    "{name}"
                ),
                "menu" => assert!(
                    matches!(result, Ok((_, Some((Page::TerminalMenu, _))))),
                    "{name}"
                ),
                "reject" => assert!(result.is_err(), "{name}"),
                _ => panic!("unexpected capture {name}"),
            }
        }
    }

    #[test]
    fn terminal_promotion_cannot_authorize_a_summon_or_recovery_overlay() {
        use serde_json::json;
        let captures = bond_navigation_captures();
        let banner = &captures["fp_terminal-1920"];
        for overlay in [
            "召唤×11次",
            "圣晶石召唤",
            "友情点召唤",
            "商店",
            "行动力恢复",
            "消耗圣晶石",
        ] {
            let mut next = banner.clone();
            next["rows"]
                .as_array_mut()
                .unwrap()
                .push(json!({"text":overlay,
                "ocrConfidence":0.4,"region":{"x":0.28,"y":0.33,"w":0.24,"h":0.1}}));
            let mut cv = scripted_bond_frames(vec![banner.clone(), next]);
            let result = navigation_observation(Destination::Bond, false, |_| {
                Ok((
                    (1920, 1080),
                    read_page(&mut cv, Path::new("menu.png"), Destination::Bond)?,
                ))
            });
            assert!(result.is_err(), "{overlay}");
        }
        for missing in ["迦勒底之门", "为止"] {
            let mut partial = banner.clone();
            partial["rows"]
                .as_array_mut()
                .unwrap()
                .retain(|r| !r["text"].as_str().unwrap().contains(missing));
            let mut cv = scripted_bond_frames(vec![partial]);
            assert!(read_page(&mut cv, Path::new("menu.png"), Destination::Bond).is_err());
        }
    }

    #[test]
    fn hud_exceptions_do_not_hide_foreground_prompts_or_shifted_labels() {
        use serde_json::json;
        for (key, text, x, y) in [
            ("terminalMenu", "完全回复剩余01:02:03", 0.15, 0.35),
            ("terminalMenu", "完全回复剩余01:02:03？", 0.15, 0.96),
            ("terminalMenu", "行动力回复", 0.15, 0.96),
            ("terminalMenu", "魔力棱镜兑换限定", 0.681, 0.172),
            ("terminalMenu", "召唤", 0.48, 0.87),
            ("terminalEnhance", "召唤×10次", 0.48, 0.87),
            ("terminalEnhance", "召唤", 0.48, 0.72),
            ("terminalEnhance", "商店", 0.32, 0.87),
            ("terminalEnhance", "关闭", 0.48, 0.75),
            ("terminalEnhance", "购买", 0.61, 0.87),
            ("terminalEnhance", "消耗圣晶石", 0.61, 0.87),
            ("terminalEnhance", "消耗苹果", 0.61, 0.87),
        ] {
            let mut cv = scripted_bond_frames(vec![
                json!({"screen":"Unknown","terminalTitle":1.,key:1.,
                "rows":[{"text":text,"ocrConfidence":0.99,"region":{"x":x,"y":y,"w":0.04,"h":0.04}}]}),
            ]);
            assert!(
                !matches!(
                    read_page(&mut cv, Path::new("menu.png"), Destination::Bond),
                    Ok(Some(_))
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn neither_menu_control_alone_authorizes_bond_navigation() {
        use serde_json::json;
        for key in ["terminalMenu", "terminalEnhance"] {
            assert!(page(&[("Enhancement", key)], Destination::Bond).is_none());
        }
        for (x, accepted) in [(0.04, true), (0.45, false)] {
            let mut cv = scripted_bond_frames(vec![json!({"screen":"Unknown","terminalMenu":1.,
                "rows":[{"text":"通知","ocrConfidence":0.99,"region":{"x":x,"y":0.04,"w":0.045,"h":0.04}}]})]);
            assert_eq!(
                read_page(&mut cv, Path::new("terminal.png"), Destination::Bond)
                    .unwrap()
                    .is_some(),
                accepted
            );
        }
    }

    fn page(keys: &[(&str, &str)], target: Destination) -> Option<Page> {
        resolve_page(target, false, &mut |screen, key| {
            Ok(keys
                .contains(&(screen, key))
                .then_some(Point::new(0.1, 0.05)))
        })
        .unwrap()
        .map(|(page, _)| page)
    }
    #[test]
    fn dream_entry_returns_from_selected_servant_then_reaches_bond_list() {
        let main = [
            ("ServantEnhancement", "detect"),
            ("ServantEnhancement", "variants.main.detect"),
            ("ServantEnhancement", "backToEnhancementMenu"),
        ];
        assert!(page(&main, Destination::Bond) == Some(Page::ReturnFromServant));
        assert!(page(&main, Destination::Servant) == Some(Page::Arrived));
        let select = [
            ("ServantEnhancement", "detect"),
            ("ServantEnhancement", "variants.servantSelect.detect"),
            ("ServantEnhancement", "closeTargetList"),
        ];
        assert!(page(&select, Destination::Bond) == Some(Page::CloseServantList));
        assert!(Page::CloseServantList < Page::ReturnFromServant);
        assert!(Page::ReturnFromServant < Page::EnhancementMenu);
        let menu = [
            ("Enhancement", "synthesisMenuTitle"),
            ("ServantEnhancement", "closeTargetList"),
            ("Enhancement", "terminalMenu"),
            ("Enhancement", "bondEntry"),
        ];
        assert!(page(&menu, Destination::Bond) == Some(Page::EnhancementMenu));
        assert!(
            page(
                &[("Enhancement", "bondTitle"), ("Enhancement", "bondSelect")],
                Destination::Bond
            ) == Some(Page::Arrived)
        );
    }
    #[test]
    fn pellets_are_reached_from_the_terminal_the_menu_and_the_servant_page() {
        let to = Destination::CraftEssence;
        let terminal = [("Enhancement", "terminalTitle"), ("Enhancement", "terminalMenu")];
        assert!(page(&terminal, to) == Some(Page::Terminal));
        let open = [("Enhancement", "terminalTitle"), ("Enhancement", "terminalEnhance")];
        assert!(page(&open, to) == Some(Page::TerminalMenu));
        // The bottom menu is there on the summon page too.
        assert!(page(&terminal[1..], to).is_none());
        let menu = [
            ("Enhancement", "synthesisMenuTitle"),
            ("ServantEnhancement", "closeTargetList"),
            ("Enhancement", "terminalMenu"),
            ("Enhancement", "servantEntry"),
            ("Enhancement", "craftEssenceEntry"),
        ];
        assert!(page(&menu, to) == Some(Page::EnhancementMenu));
        assert!(page(&menu[..4], to) == Some(Page::ScrollToBond));
        assert!(page(&menu[..3], to) == Some(Page::ScrollToStart));
        let servant = [
            ("ServantEnhancement", "detect"),
            ("ServantEnhancement", "variants.main.detect"),
            ("ServantEnhancement", "backToEnhancementMenu"),
        ];
        assert!(page(&servant, to) == Some(Page::ReturnFromServant));
    }

    #[test]
    fn a_pellet_task_is_taken_up_where_it_stands() {
        const SCREEN: &str = "CraftEssenceEnhancement";
        let to = Destination::CraftEssence;
        let main = [
            (SCREEN, "icon_enhancement_result"),
            (SCREEN, "element_enhancement_ce_stripe"),
        ];
        assert!(page(&main, to) == Some(Page::Arrived));
        // The servant page has the same icon.
        assert!(page(&main[..1], to).is_none());
        for key in CRAFT_ESSENCE_PAGES {
            assert!(page(&[(SCREEN, key)], to) == Some(Page::Arrived), "{key}");
        }
    }

    #[test]
    fn dream_entry_does_not_tap_a_back_button_on_an_unidentified_page() {
        assert!(page(
            &[("ServantEnhancement", "backToEnhancementMenu")],
            Destination::Bond
        )
        .is_none());
    }
}
