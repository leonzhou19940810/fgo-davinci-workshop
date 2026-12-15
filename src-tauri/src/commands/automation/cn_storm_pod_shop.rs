//! CN mana-prism shop adapter. The caller owns the durable spending journal.
//!
//! Reads and quantity changes are reversible. `confirm_once_with` sends at most
//! one exchange input; a successful send is not proof of a successful purchase.
mod readings;
#[cfg(test)]
mod tests;

use self::readings::{
    activity_cancel, all_visible_sold_out, area, canonical, dialog_from_focused_readings,
    exit_shop_action, inside, is_dialog, list_owned_bounds, number, purchase_observed,
    purchase_success_close, quote_from_numbers, unique, validate_purchase, ExitShopAction,
    CONFIDENCE, DIALOG_QUANTITY_BOUNDS, DIALOG_TOTAL_COST_BOUNDS,
};
use super::{adb, input_size_for_taps};
use crate::device_operation::OperationCancellation;
use crate::screen::{NormRect, OcrFragment, Point, Screen, SidecarClient};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{Duration, Instant};

const CAPACITY: u32 = 9;
pub(super) const SHOP_LIST_SCROLL_LIMIT: u32 = 64;
pub(super) const SHOP_REACH_TIMEOUT_SECS: u64 = 180;
/// Right-side shop strip covering "达·芬奇工房" and the item list while skipping
/// Da Vinci's illustration and wallet on repeated list-scroll frames.
pub(super) const SHOP_LIST_OCR_BOUNDS: NormRect = NormRect {
    x: 0.54,
    y: 0.0,
    w: 0.46,
    h: 0.86,
};
/// Bottom-left Mana Prism balance pill starts strictly below the quantity
/// dialog's white bottom border (`y ≈ 0.901`), avoiding border bleed into flat
/// top-bar digits like `7`, while staying tall enough for 720p detection.
pub(super) const MANA_PRISM_BALANCE_BOUNDS: NormRect = NormRect {
    x: 0.215,
    y: 0.904,
    w: 0.105,
    h: 0.065,
};

/// Controlled drag parameters (~1.4 cards, slower speed) so Android fling
/// inertia cannot skip a single-card item across the [0.13, 0.69] window.
pub(super) fn list_scroll_gesture(upward: bool) -> (f64, f64, u32) {
    if upward {
        (0.34, 0.74, 650)
    } else {
        (0.74, 0.34, 650)
    }
}

/// Gentle upward nudge when 风暴罐 is already visible near the bottom
/// (`y > 0.69`), centering it into `[0.13, 0.69]` without flinging it past top.
pub(super) fn center_product_gesture() -> (f64, f64, u32) {
    (0.72, 0.48, 600)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShopQuote {
    pub owned: u32,
    pub capacity: u32,
    pub remaining: u32,
    pub unit_cost: u32,
    pub mana_prisms: u64,
    pub max_quantity: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PurchaseQuote {
    pub shop: ShopQuote,
    pub quantity: u32,
    pub total_cost: u64,
}

#[derive(Debug)]
pub(crate) enum SubmitFailure {
    BeforeSend(String),
    AfterSend(String),
}

fn ocr(cv: &mut SidecarClient, frame: &Path, bounds: NormRect) -> Result<Vec<OcrFragment>, String> {
    cv.ocr_region(Some(frame), bounds)
        .map(|r| r.fragments)
        .map_err(|e| e.to_string())
}
fn read_number(
    cv: &mut SidecarClient,
    frame: &Path,
    bounds: NormRect,
    label: &str,
) -> Result<u64, String> {
    number(&ocr(cv, frame, bounds)?, bounds)
        .ok_or_else(|| format!("未能核对{label}，请查看商店页面"))
}
fn refresh(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<(), String> {
    super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)
}
fn resolve_input_size(frame: &Path, device: &adb::Adb) -> Result<(u32, u32), String> {
    let bytes = std::fs::read(frame).map_err(|e| e.to_string())?;
    let size = png::Decoder::new(bytes.as_slice())
        .read_info()
        .map_err(|e| e.to_string())?
        .info()
        .size();
    Ok(input_size_for_taps(device.screen_size(), size))
}
fn physical_with_size((w, h): (u32, u32), point: Point) -> (u32, u32) {
    let (x, y) = point.to_physical(w, h);
    let (dx, dy) = crate::touch::jitter_offset();
    (
        (x as i64 + dx as i64).clamp(0, w.saturating_sub(1) as i64) as u32,
        (y as i64 + dy as i64).clamp(0, h.saturating_sub(1) as i64) as u32,
    )
}
fn physical(frame: &Path, device: &adb::Adb, point: Point) -> Result<(u32, u32), String> {
    Ok(physical_with_size(resolve_input_size(frame, device)?, point))
}
fn tap(
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    point: Point,
) -> Result<(), String> {
    let (x, y) = physical(frame, device, point)?;
    cancel.check()?;
    device.tap(x, y)
}
fn drag_vertical(
    cv: &SidecarClient,
    size: (u32, u32),
    device: &adb::Adb,
    cancel: &OperationCancellation,
    from_y: f64,
    to_y: f64,
    duration_ms: u32,
) -> Result<(), String> {
    let from = physical_with_size(size, Point::new(0.76, from_y));
    let to = physical_with_size(size, Point::new(0.76, to_y));
    cancel.check()?;
    crate::touch::swipe_settled_with_cv(device, cv, size, from, to, duration_ms.min(500), 240)
}
fn pause(cancel: &OperationCancellation) -> Result<(), String> {
    cancel.wait(Duration::from_millis(380));
    cancel.check()
}
fn scroll_pause(cancel: &OperationCancellation) -> Result<(), String> {
    cancel.wait(Duration::from_millis(280));
    cancel.check()
}
fn read_dialog(cv: &mut SidecarClient, frame: &Path) -> Result<PurchaseQuote, String> {
    let body = ocr(cv, frame, area(0.16, 0.1, 0.68, 0.81))?;
    if !is_dialog(&body) {
        return Err("请核对魔力棱镜交换风暴罐的数量预览".into());
    }
    let owned = read_number(cv, frame, area(0.32, 0.31, 0.05, 0.06), "风暴罐持有量")?;
    let remaining = read_number(cv, frame, area(0.535, 0.3, 0.065, 0.06), "风暴罐剩余次数")?;
    let unit_cost = read_number(cv, frame, area(0.7, 0.3, 0.055, 0.06), "风暴罐单价")?;
    let max_quantity = read_number(cv, frame, area(0.765, 0.425, 0.04, 0.06), "最大可交换数量")?;
    let mana_prisms = read_number(cv, frame, MANA_PRISM_BALANCE_BOUNDS, "魔力棱镜余额")?;
    let quantity_rows = ocr(cv, frame, DIALOG_QUANTITY_BOUNDS)?;
    let total_cost_rows = ocr(cv, frame, DIALOG_TOTAL_COST_BOUNDS)?;
    dialog_from_focused_readings(
        &body,
        &quantity_rows,
        &total_cost_rows,
        owned,
        remaining,
        unit_cost,
        max_quantity,
        mana_prisms,
    )
}
fn read_list(
    cv: &mut SidecarClient,
    frame: &Path,
    rows: &[OcrFragment],
) -> Result<ShopQuote, String> {
    if unique(rows, "达芬奇工房", area(0.7, 0., 0.3, 0.12)).is_none()
        || unique(rows, "所持数", area(0.02, 0.78, 0.15, 0.1)).is_none()
    {
        return Err("尚未识别风暴罐商店清单".into());
    }
    let title =
        unique(rows, "风暴罐", area(0.55, 0.13, 0.36, 0.72)).ok_or("商店清单未显示风暴罐")?;
    if title.y > 0.69 {
        return Err("风暴罐条目未完整显示".into());
    }
    // Do not infer currency from the item name or a remembered menu route.
    // This tiny template contains only the mana-prism icon, no account data.
    let temp = tempfile::Builder::new()
        .suffix(".png")
        .tempfile()
        .map_err(|e| e.to_string())?;
    std::fs::write(
        temp.path(),
        include_bytes!("../../../resources/servers/cn/templates/Shop/manaPrism.png"),
    )
    .map_err(|e| e.to_string())?;
    let bytes = std::fs::read(frame).map_err(|e| e.to_string())?;
    let size = png::Decoder::new(bytes.as_slice())
        .read_info()
        .map_err(|e| e.to_string())?
        .info()
        .size();
    let template_size = (
        (62. * size.0 as f64 / 1920.).round() as u32,
        (62. * size.1 as f64 / 1080.).round() as u32,
    );
    if !cv
        .find_region_with_template_size(
            Some(frame),
            temp.path(),
            area(0.13, 0.86, 0.06, 0.09),
            0.94,
            template_size,
        )
        .map_err(|e| e.to_string())?
        .found
    {
        return Err("未能核对商店使用的魔力棱镜，请勿确认交换".into());
    }
    let owned = read_number(cv, frame, list_owned_bounds(title.y), "风暴罐持有量")?;
    let remaining = read_number(
        cv,
        frame,
        area(0.73, title.y + 0.134, 0.065, 0.055),
        "风暴罐剩余次数",
    )?;
    let unit_cost = read_number(
        cv,
        frame,
        area(0.91, title.y + 0.134, 0.04, 0.055),
        "风暴罐单价",
    )?;
    let mana_prisms = read_number(cv, frame, MANA_PRISM_BALANCE_BOUNDS, "魔力棱镜余额")?;
    quote_from_numbers(owned, remaining, unit_cost, mana_prisms)
}
/// Navigate only recognised menu surfaces; never select a quest or start battle.
fn reach_product(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(SHOP_REACH_TIMEOUT_SECS);
    let mut scrolls = 0;
    let mut upward = false;
    let mut previous = String::new();
    let mut repeats = 0;
    let mut unknown = 0;
    let mut in_shop_list = false;
    let mut cached_size: Option<(u32, u32)> = None;
    while Instant::now() < deadline {
        refresh(cv, frame, device, cancel)?;
        let size = match cached_size {
            Some(size) => size,
            None => {
                let resolved = resolve_input_size(frame, device)?;
                cached_size = Some(resolved);
                resolved
            }
        };
        let mut rows = if in_shop_list {
            let strip = ocr(cv, frame, SHOP_LIST_OCR_BOUNDS)?;
            let still_shop = unique(&strip, "达芬奇工房", area(0.7, 0., 0.3, 0.12)).is_some();
            let back_at_menu = unique(&strip, "魔力棱镜交换", area(0.55, 0.12, 0.42, 0.7)).is_some();
            if still_shop && !back_at_menu {
                strip
            } else {
                in_shop_list = false;
                ocr(cv, frame, area(0., 0., 1., 1.))?
            }
        } else {
            ocr(cv, frame, area(0., 0., 1., 1.))?
        };
        if !in_shop_list && is_dialog(&rows) {
            return Ok(());
        }
        if !in_shop_list
            && unique(&rows, "任务开始", area(0.5, 0.65, 0.3, 0.2)).is_some()
            && unique(&rows, "取消", area(0.24, 0.70, 0.22, 0.16)).is_none()
        {
            rows.extend(ocr(cv, frame, area(0.24, 0.70, 0.22, 0.16))?);
        }
        if !in_shop_list {
            if let Some(point) = activity_cancel(&rows)? {
                let (x, y) = physical_with_size(size, point);
                cancel.check()?;
                device.tap(x, y)?;
                pause(cancel)?;
                continue;
            }
        }
        let shop = unique(&rows, "达芬奇工房", area(0.7, 0., 0.3, 0.12)).is_some();
        let menu = (!in_shop_list)
            .then(|| unique(&rows, "商店", area(0.55, 0.7, 0.14, 0.25)))
            .flatten();
        let open_menu = (!in_shop_list)
            .then(|| unique(&rows, "菜单", area(0.84, 0.8, 0.16, 0.2)))
            .flatten();
        let mana = unique(&rows, "魔力棱镜交换", area(0.55, 0.12, 0.42, 0.7));
        let product = unique(&rows, "风暴罐", area(0.55, 0.13, 0.36, 0.72));
        let wallet = in_shop_list || unique(&rows, "所持数", area(0.02, 0.78, 0.15, 0.1)).is_some();
        let point = if let Some(menu) = menu {
            Some(menu)
        } else if shop && mana.is_some() {
            in_shop_list = false;
            mana
        } else if shop && wallet {
            in_shop_list = true;
            if let Some(product) = product {
                if product.y <= 0.69 {
                    return Ok(());
                }
                let (from_y, to_y, duration_ms) = center_product_gesture();
                drag_vertical(cv, size, device, cancel, from_y, to_y, duration_ms)?;
                scroll_pause(cancel)?;
                continue;
            } else {
                let key = rows
                    .iter()
                    .filter(|r| {
                        r.ocr_confidence >= CONFIDENCE && inside(r, area(0.54, 0.13, 0.42, 0.72))
                    })
                    .map(|r| canonical(&r.text))
                    .collect::<Vec<_>>()
                    .join("|");
                if key == previous {
                    repeats += 1
                } else {
                    repeats = 0
                };
                previous = key;
                if !upward && all_visible_sold_out(&rows) {
                    upward = true;
                    scrolls = 0;
                    repeats = 0;
                    previous.clear();
                } else if repeats >= 2 || scrolls >= SHOP_LIST_SCROLL_LIMIT {
                    if upward {
                        return Err("魔力棱镜商店未找到可交换的风暴罐".into());
                    }
                    upward = true;
                    scrolls = 0;
                    repeats = 0;
                }
                let (from_y, to_y, duration_ms) = list_scroll_gesture(upward);
                drag_vertical(cv, size, device, cancel, from_y, to_y, duration_ms)?;
                scrolls += 1;
                scroll_pause(cancel)?;
                continue;
            }
        } else if matches!(
            cv.detect(Some(frame)).map_err(|e| e.to_string())?,
            Screen::TeamConfirm | Screen::SupportSelect
        ) {
            unique(&rows, "返回", area(0., 0., 0.14, 0.12))
        } else {
            open_menu
        };
        if let Some(p) = point {
            unknown = 0;
            let (x, y) = physical_with_size(size, p);
            cancel.check()?;
            device.tap(x, y)?;
            pause(cancel)?;
        } else {
            unknown += 1;
            if unknown >= 10 {
                return Err("未能识别商店导航页面，请返回终端或魔力棱镜商店后重试".into());
            }
            pause(cancel)?;
        }
    }
    Err("寻找风暴罐商店超时，请查看游戏画面".into())
}

pub(crate) fn read_quote_with(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<ShopQuote, String> {
    reach_product(cv, frame, device, cancel)?;
    super::cn_nav::observe_file_with_recovery(
        app,
        cv,
        device,
        cancel,
        frame,
        false,
        |cv, frame, _| {
            let rows = ocr(cv, frame, area(0., 0., 1., 1.))?;
            if is_dialog(&rows) {
                read_dialog(cv, frame).map(|p| p.shop)
            } else {
                read_list(cv, frame, &rows)
            }
        },
    )
}
pub(crate) fn prepare_purchase_with(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    quantity: u32,
) -> Result<PurchaseQuote, String> {
    let shop = read_quote_with(app, cv, frame, device, cancel)?;
    if quantity == 0 || quantity > shop.max_quantity {
        return Err("本次购买数量超过商店可交换数量".into());
    }
    let rows = ocr(cv, frame, area(0., 0., 1., 1.))?;
    if !is_dialog(&rows) {
        let product =
            unique(&rows, "风暴罐", area(0.55, 0.13, 0.36, 0.72)).ok_or("未能核对风暴罐商品")?;
        tap(frame, device, cancel, product)?;
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            pause(cancel)?;
            refresh(cv, frame, device, cancel)?;
            if is_dialog(&ocr(cv, frame, area(0.16, 0.1, 0.68, 0.81))?) {
                break;
            }
            if Instant::now() >= deadline {
                return Err("风暴罐数量预览未打开".into());
            }
        }
    }
    let initial = read_dialog(cv, frame)?;
    if initial.shop != shop {
        return Err("进入数量预览后商店数据变化，请重新核对".into());
    }
    if quantity == 0 || quantity > initial.shop.max_quantity {
        return Err("本次购买数量超过商店可交换数量".into());
    }
    let mut current = initial;
    for _ in 0..CAPACITY {
        cancel.check()?;
        if current.quantity == quantity {
            return Ok(current);
        }
        let next = current.quantity as i64 + if current.quantity < quantity { 1 } else { -1 };
        let point = if current.quantity < quantity {
            Point::new(0.708, 0.457)
        } else {
            Point::new(0.287, 0.457)
        };
        tap(frame, device, cancel, point)?;
        pause(cancel)?;
        refresh(cv, frame, device, cancel)?;
        let fresh = read_dialog(cv, frame)?;
        if fresh.shop != current.shop || i64::from(fresh.quantity) != next {
            return Err("数量调整后商店数据发生变化或未能读回，请重新核对".into());
        }
        current = fresh;
    }
    Err("未能设置风暴罐交换数量".into())
}
pub(crate) fn confirm_once_with(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    quote: &PurchaseQuote,
) -> Result<(), SubmitFailure> {
    let verify = || validate_purchase(quote);
    verify().map_err(SubmitFailure::BeforeSend)?;
    // Only the pre-send read-only verification may trigger bounded CV recovery;
    // the exchange tap and durable journal remain strictly outside retry.
    let (actual, point, size) = super::cn_nav::observe_with_recovery(
        app,
        cv,
        device,
        cancel,
        frame,
        true,
        |cv, frame, size| {
            let actual = read_dialog(cv, frame)?;
            if &actual != quote {
                return Err("交换对象、数量或余额已变化".into());
            }
            let point = unique(
                &ocr(cv, frame, area(0.53, 0.76, 0.2, 0.14))?,
                "交换",
                area(0.53, 0.76, 0.2, 0.14),
            )
            .ok_or("未能核对交换确认按钮")?;
            Ok((actual, point, size))
        },
    )
    .map_err(SubmitFailure::BeforeSend)?;
    cancel.check().map_err(SubmitFailure::BeforeSend)?;
    // ADB may report an error after the input reached Android. Never classify
    // this failure as safe to replay; the caller must preserve Submitted.
    submit_verified_once(quote, &actual, || {
        crate::touch::tap_humanized_with_cv(device, cv, size, point)
    })
}
fn submit_verified_once(
    quote: &PurchaseQuote,
    actual: &PurchaseQuote,
    send: impl FnOnce() -> Result<(), String>,
) -> Result<(), SubmitFailure> {
    validate_purchase(quote).map_err(SubmitFailure::BeforeSend)?;
    if actual != quote {
        return Err(SubmitFailure::BeforeSend("交换预览已经变化".into()));
    }
    send().map_err(SubmitFailure::AfterSend)
}

enum VerifyObs {
    SuccessClose((u32, u32), Point),
    Quote(Option<ShopQuote>),
}

// No partial observation (rows, file handle or frame path) may escape the
// snapshot. The stream can advance immediately when the observer returns.
fn purchase_snapshot<C>(
    cv: &mut C,
    frame: &Path,
    size: (u32, u32),
    receipt: &PurchaseQuote,
    text: impl FnOnce(&mut C, &Path) -> Result<Vec<OcrFragment>, String>,
    dialog: impl FnOnce(&mut C, &Path) -> Result<PurchaseQuote, String>,
    list: impl FnOnce(&mut C, &Path, &[OcrFragment]) -> Result<ShopQuote, String>,
) -> Result<VerifyObs, String> {
    let rows = text(cv, frame)?;
    if let Some(close) = purchase_success_close(&rows, receipt) {
        return Ok(VerifyObs::SuccessClose(size, close));
    }
    if is_dialog(&rows) {
        return Ok(VerifyObs::Quote(Some(dialog(cv, frame)?.shop)));
    }
    Ok(VerifyObs::Quote(list(cv, frame, &rows).ok()))
}

pub(crate) fn verify_purchase_with(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    receipt: &PurchaseQuote,
) -> Result<bool, String> {
    // Only dismiss the observed success notice for this exact receipt. An
    // unknown dialog remains untouched; this verification never submits.
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut dismissed_success = false;
    while Instant::now() < deadline {
        let obs = super::cn_nav::observe_file_with_recovery(
            app,
            cv,
            device,
            cancel,
            frame,
            true,
            |cv, frame, size| {
                purchase_snapshot(
                    cv,
                    frame,
                    size,
                    receipt,
                    |cv, frame| ocr(cv, frame, area(0., 0., 1., 1.)),
                    read_dialog,
                    read_list,
                )
            },
        )?;
        match obs {
            VerifyObs::SuccessClose(size, close) => {
                if !dismissed_success {
                    cancel.check()?;
                    crate::touch::tap_humanized_with_cv(device, cv, size, close)?;
                    dismissed_success = true;
                }
                pause(cancel)?;
                continue;
            }
            VerifyObs::Quote(current) => {
                if current.is_some_and(|q| purchase_observed(receipt, &q)) {
                    return Ok(true);
                }
                pause(cancel)?;
            }
        }
    }
    Ok(false)
}
pub(crate) fn exit_to_terminal_with(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<(), String> {
    let mut cached_size: Option<(u32, u32)> = None;
    for _ in 0..16 {
        refresh(cv, frame, device, cancel)?;
        let rows = ocr(cv, frame, area(0., 0., 1., 1.))?;
        let terminal_title = unique(&rows, "菜单", area(0.84, 0.8, 0.16, 0.2)).is_some()
            && unique(&rows, "达芬奇工房", area(0.7, 0., 0.3, 0.12)).is_none()
            && cv
                .find_element_by_name(Some(frame), "Enhancement", "terminalTitle")
                .map_err(|e| e.to_string())?
                .found;
        match exit_shop_action(&rows, terminal_title) {
            ExitShopAction::Arrived => return Ok(()),
            ExitShopAction::Tap(p) => {
                let size = match cached_size {
                    Some(size) => size,
                    None => {
                        let resolved = resolve_input_size(frame, device)?;
                        cached_size = Some(resolved);
                        resolved
                    }
                };
                let (x, y) = physical_with_size(size, p);
                cancel.check()?;
                device.tap(x, y)?;
                pause(cancel)?;
            }
            ExitShopAction::Wait => pause(cancel)?,
        }
    }
    Err("尚未返回终端，请核对当前商店页面".into())
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum StockDecision {
    ReadAgain,
    Ready,
    Restock,
    Insufficient,
}

pub(crate) fn stock_decision(owned: Option<u32>, required: u32) -> StockDecision {
    match (owned, required) {
        (_, 0) => StockDecision::Ready,
        (None, _) => StockDecision::ReadAgain,
        (Some(0), _) => StockDecision::Restock,
        (Some(owned), required) if owned >= required => StockDecision::Ready,
        (Some(_), _) => StockDecision::Insufficient,
    }
}
/// Unknown/hidden controls remain unknown, never an inferred zero inventory.
pub(crate) fn read_storm_count(
    cv: &mut SidecarClient,
    frame: Option<&Path>,
    repeat: bool,
) -> Result<Option<u32>, String> {
    cv.read_storm_stock(frame, repeat)
        .map_err(|e| e.to_string())
}
