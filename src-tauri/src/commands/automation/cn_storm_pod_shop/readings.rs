//! Pure interpretation of CN storm-pod shop readings and purchase receipts.
//! No device input, I/O or durable purchase state belongs in this module.
use super::{PurchaseQuote, ShopQuote, CAPACITY};
use crate::screen::{NormRect, OcrFragment, Point};

pub(super) const CONFIDENCE: f64 = 0.88;
pub(super) const DIALOG_QUANTITY_BOUNDS: NormRect = NormRect {
    x: 0.65,
    y: 0.62,
    w: 0.095,
    h: 0.09,
};
pub(super) const DIALOG_TOTAL_COST_BOUNDS: NormRect = NormRect {
    x: 0.65,
    y: 0.52,
    w: 0.095,
    h: 0.08,
};

pub(super) fn area(x: f64, y: f64, w: f64, h: f64) -> NormRect {
    crate::commands::automation::cn_nav::rect(x, y, w, h)
}
pub(super) fn canonical(text: &str) -> String {
    crate::commands::automation::cn_nav::canonical_alnum(text)
}
pub(super) fn inside(row: &OcrFragment, bounds: NormRect) -> bool {
    let x = row.region.x + row.region.w / 2.;
    let y = row.region.y + row.region.h / 2.;
    x >= bounds.x && x <= bounds.x + bounds.w && y >= bounds.y && y <= bounds.y + bounds.h
}

/// FGO sorts all sold-out (`售罄`) Mana Prism entries strictly below active
/// items. When a list frame shows only sold-out rows and zero remaining-count
/// labels, scrolling further down can never reach an exchangeable Storm Pod.
pub(super) fn all_visible_sold_out(rows: &[OcrFragment]) -> bool {
    let stock_column = area(0.70, 0.13, 0.16, 0.72);
    let mut sold_out = 0u32;
    for row in rows {
        if row.ocr_confidence < CONFIDENCE || !inside(row, stock_column) {
            continue;
        }
        let text = canonical(&row.text);
        if text == "售罄" {
            sold_out += 1;
        } else if text.contains('次') || text.contains("不限") || text.contains("无限") {
            return false;
        }
    }
    sold_out >= 2
}

#[derive(Debug, PartialEq)]
pub(super) enum ExitShopAction {
    Tap(Point),
    Arrived,
    Wait,
}

/// Decide the next safe read-only navigation step while leaving Da Vinci's Shop
/// back to Terminal. Closing the shop can return to a sub-map/event page (e.g.
/// Grand Duel difficulty list or class selector) that shows bottom-right "菜单"
/// and top-left "返回" instead of Terminal's "通知"/title.
pub(super) fn exit_shop_action(rows: &[OcrFragment], terminal_title: bool) -> ExitShopAction {
    if is_dialog(rows) {
        if let Some(p) = unique(rows, "取消", area(0.26, 0.76, 0.2, 0.14)) {
            return ExitShopAction::Tap(p);
        }
    }
    if unique(rows, "达芬奇工房", area(0.7, 0., 0.3, 0.12)).is_some() {
        return unique(rows, "关闭", area(0., 0., 0.14, 0.12))
            .map_or(ExitShopAction::Wait, ExitShopAction::Tap);
    }
    if unique(rows, "菜单", area(0.84, 0.8, 0.16, 0.2)).is_some() {
        if terminal_title || unique(rows, "通知", area(0., 0., 0.14, 0.12)).is_some() {
            return ExitShopAction::Arrived;
        }
        if let Some(back) = unique(rows, "返回", area(0., 0., 0.14, 0.12)).or_else(|| {
            unique(rows, "迦勒底之门", area(0.70, 0., 0.30, 0.12))
                .and_then(|_| unique(rows, "关闭", area(0., 0., 0.14, 0.12)))
        }) {
            return ExitShopAction::Tap(back);
        }
    }
    ExitShopAction::Wait
}
pub(super) fn unique(rows: &[OcrFragment], text: &str, bounds: NormRect) -> Option<Point> {
    let expected = canonical(text);
    let mut matches = rows.iter().filter(|r| {
        r.ocr_confidence >= CONFIDENCE && inside(r, bounds) && canonical(&r.text) == expected
    });
    let row = matches.next()?;
    matches.next().is_none().then_some(Point::new(
        row.region.x + row.region.w / 2.,
        row.region.y + row.region.h / 2.,
    ))
}
pub(super) fn number_text(text: &str) -> Option<u64> {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, ',' | '，'))
        .collect();
    let cleaned = cleaned
        .strip_suffix('个')
        .or_else(|| cleaned.strip_suffix('次'))
        .unwrap_or(&cleaned);
    (!cleaned.is_empty() && cleaned.bytes().all(|c| c.is_ascii_digit()))
        .then(|| cleaned.parse().ok())
        .flatten()
}
pub(super) fn number(rows: &[OcrFragment], bounds: NormRect) -> Option<u64> {
    let mut values = rows
        .iter()
        .filter(|r| r.ocr_confidence >= 0.92 && inside(r, bounds))
        .filter_map(|r| number_text(&r.text));
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

pub(super) fn is_dialog(rows: &[OcrFragment]) -> bool {
    unique(rows, "风暴罐", area(0.36, 0.12, 0.18, 0.1)).is_some()
        && unique(rows, "取消", area(0.26, 0.76, 0.2, 0.14)).is_some()
        && unique(rows, "交换", area(0.53, 0.76, 0.2, 0.14)).is_some()
        && unique(rows, "魔力棱镜", area(0.29, 0.5, 0.16, 0.1)).is_some()
}
// The first replenishment may begin at the activity's cost preview. Only its
// explicit cancel button is allowed here; never press the mission-start button.
pub(super) fn activity_cancel(rows: &[OcrFragment]) -> Result<Option<Point>, String> {
    if unique(rows, "任务开始", area(0.5, 0.65, 0.3, 0.2)).is_none() {
        return Ok(None);
    }
    if unique(rows, "风暴罐消耗", area(0.4, 0.43, 0.3, 0.16)).is_none() {
        return Err("入场费用弹窗未能核对，未离开或进入关卡".into());
    }
    unique(rows, "取消", area(0.24, 0.70, 0.22, 0.16))
        .map(Some)
        .ok_or_else(|| "未能核对入场预览的取消按钮，已停止补购导航".into())
}
fn validate_quote(quote: &ShopQuote) -> Result<(), String> {
    if quote.capacity != CAPACITY || quote.owned > quote.capacity || quote.unit_cost == 0 {
        return Err("风暴罐持有量、上限或单价不一致".into());
    }
    let maximum = (quote.capacity - quote.owned)
        .min(quote.remaining)
        .min((quote.mana_prisms / u64::from(quote.unit_cost)).min(u64::from(u32::MAX)) as u32);
    if quote.max_quantity != maximum {
        return Err("商店可交换数量与持有量、余额或剩余次数不一致".into());
    }
    Ok(())
}
pub(super) fn validate_purchase(p: &PurchaseQuote) -> Result<(), String> {
    validate_quote(&p.shop)?;
    if p.quantity == 0
        || p.quantity > p.shop.max_quantity
        || u64::from(p.quantity) * u64::from(p.shop.unit_cost) != p.total_cost
        || p.total_cost > p.shop.mana_prisms
    {
        return Err("风暴罐交换数量或费用不一致".into());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dialog_from_focused_readings(
    body: &[OcrFragment],
    quantity_rows: &[OcrFragment],
    total_cost_rows: &[OcrFragment],
    owned: u64,
    remaining: u64,
    unit_cost: u64,
    max_quantity: u64,
    mana_prisms: u64,
) -> Result<PurchaseQuote, String> {
    if !is_dialog(body) {
        return Err("风暴罐交换预览或货币标签未识别".into());
    }
    let quantity = number(quantity_rows, DIALOG_QUANTITY_BOUNDS).ok_or("未能核对风暴罐交换数量")?;
    let total_cost =
        number(total_cost_rows, DIALOG_TOTAL_COST_BOUNDS).ok_or("未能核对魔力棱镜费用")?;
    let small = |n| u32::try_from(n).map_err(|_| "商店数字超出范围".to_string());
    let purchase = PurchaseQuote {
        shop: ShopQuote {
            owned: small(owned)?,
            capacity: CAPACITY,
            remaining: small(remaining)?,
            unit_cost: small(unit_cost)?,
            mana_prisms,
            max_quantity: small(max_quantity)?,
        },
        quantity: small(quantity)?,
        total_cost,
    };
    validate_purchase(&purchase)?;
    Ok(purchase)
}

#[cfg(test)]
pub(super) fn dialog_from_readings(
    body: &[OcrFragment],
    owned: u64,
    remaining: u64,
    unit_cost: u64,
    max_quantity: u64,
    mana_prisms: u64,
) -> Result<PurchaseQuote, String> {
    dialog_from_focused_readings(
        body,
        body,
        body,
        owned,
        remaining,
        unit_cost,
        max_quantity,
        mana_prisms,
    )
}

// The list remains readable when holding 9 pods or when the exchange stock is
// exhausted; opening the quantity dialog in those states is not reliable.
pub(super) fn list_owned_bounds(title_y: f64) -> NormRect {
    // The full-capacity row is dimmed. Keep padding around its outlined digit:
    // the former 0.034 × 0.05 crop produced no OCR box for an observed 9.
    // Read the number itself at the existing confidence threshold; the nearby
    // capacity notice is never evidence of an inventory count.
    area(0.53, title_y + 0.13, 0.045, 0.075)
}

pub(super) fn quote_from_numbers(
    owned: u64,
    remaining: u64,
    unit_cost: u64,
    mana_prisms: u64,
) -> Result<ShopQuote, String> {
    let small = |n| u32::try_from(n).map_err(|_| "商店数字超出范围".to_string());
    let (owned, remaining, unit_cost) = (small(owned)?, small(remaining)?, small(unit_cost)?);
    if owned > CAPACITY || unit_cost == 0 {
        return Err("商店数字不一致".into());
    }
    let max_quantity = (CAPACITY - owned)
        .min(remaining)
        .min((mana_prisms / u64::from(unit_cost)).min(u64::from(u32::MAX)) as u32);
    let quote = ShopQuote {
        owned,
        capacity: CAPACITY,
        remaining,
        unit_cost,
        mana_prisms,
        max_quantity,
    };
    validate_quote(&quote)?;
    Ok(quote)
}

pub(super) fn purchase_observed(before: &PurchaseQuote, after: &ShopQuote) -> bool {
    validate_purchase(before).is_ok()
        && validate_quote(after).is_ok()
        && after.capacity == before.shop.capacity
        && after.unit_cost == before.shop.unit_cost
        && before.shop.owned.checked_add(before.quantity) == Some(after.owned)
        && before.shop.remaining.checked_sub(before.quantity) == Some(after.remaining)
        && before.shop.mana_prisms.checked_sub(before.total_cost) == Some(after.mana_prisms)
}
pub(super) fn purchase_success_close(
    rows: &[OcrFragment],
    receipt: &PurchaseQuote,
) -> Option<Point> {
    validate_purchase(receipt).ok()?;
    let after = receipt.shop.owned.checked_add(receipt.quantity)?;
    unique(rows, "成功获得", area(0.39, 0.26, 0.23, 0.1))?;
    unique(rows, "追加至所持道具中", area(0.35, 0.43, 0.3, 0.09))?;
    let exact_line = |expected: &str, bounds| {
        let mut matches = rows.iter().filter(|row| {
            let normalized: String = row
                .text
                .chars()
                .filter_map(|c| match c {
                    '×' | 'X' => Some('x'),
                    c if c.is_alphanumeric() || c == '→' => Some(c),
                    _ => None,
                })
                .collect();
            row.ocr_confidence >= 0.92 && inside(row, bounds) && normalized == expected
        });
        matches.next().is_some() && matches.next().is_none()
    };
    if !exact_line(
        &format!("风暴罐x{}", receipt.quantity),
        area(0.34, 0.33, 0.32, 0.1),
    ) || !exact_line(
        &format!("所持{}个→{after}个", receipt.shop.owned),
        area(0.35, 0.51, 0.3, 0.1),
    ) {
        return None;
    }
    unique(rows, "关闭", area(0.39, 0.71, 0.23, 0.14))
}
