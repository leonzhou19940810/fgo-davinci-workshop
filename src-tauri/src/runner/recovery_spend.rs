//! Distinguish the foreground quantity from inventory labels visible through
//! the CN confirmation overlay. A single tap can spend multiple copper fruit.
use super::*;
use crate::screen::OcrFragment;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RecoverySpend {
    pub(super) item: ApRecoveryItem,
    pub(super) quantity: u8,
}

impl RecoverySpend {
    pub(super) fn checked(
        item: ApRecoveryItem,
        remaining: Option<u32>,
        cn_rows: Option<&[OcrFragment]>,
    ) -> Result<Self, String> {
        let quantity = match cn_rows {
            Some(rows) => cn_quantity(item, rows)
                .ok_or("回复确认框中的道具或数量不明确，已暂停，未点击决定")?,
            None => 1,
        };
        if remaining.is_some_and(|n| u32::from(quantity) > n) {
            return Err("回复确认数量超过本次剩余额度，已暂停，未点击决定".into());
        }
        Ok(Self { item, quantity })
    }

    pub(super) fn record(self, usage: &mut BattleRunApRecoveryUsage) {
        for _ in 0..self.quantity {
            usage.increment(self.item);
        }
    }
}

fn cn_quantity(item: ApRecoveryItem, rows: &[OcrFragment]) -> Option<u8> {
    let text: String = rows
        .iter()
        .filter(|row| row.ocr_confidence >= 0.75)
        .flat_map(|row| row.text.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    if !(text.contains("决定") || text.contains("決定"))
        || !(text.contains("回复行动力") || text.contains("恢复行动力"))
        || !text.contains("是否执行")
        || text.contains("令咒")
    {
        return None;
    }
    // Two layouts. The fixed dialog states its cost at the top. The
    // adjustable dialog quotes the selected quantity below the slider.
    static COST: OnceLock<regex::Regex> = OnceLock::new();
    let pattern = COST.get_or_init(|| regex::Regex::new(
        r"消耗([0-9]+)个(圣晶石|黄金果实|白银果实|青铜果实|赤铜果实)|(圣晶石|黄金果实|白银果实|青铜果实|赤铜果实)的消耗数[:：]([0-9]+)个"
    ).expect("literal AP confirmation pattern"));
    let mut quotes = pattern.captures_iter(&text);
    let quote = quotes.next()?;
    if quotes.next().is_some() {
        return None;
    }
    let expected = match item {
        ApRecoveryItem::Rainbow => "圣晶石",
        ApRecoveryItem::Gold => "黄金果实",
        ApRecoveryItem::Silver => "白银果实",
        ApRecoveryItem::Bronze => "青铜果实",
        ApRecoveryItem::Copper => "赤铜果实",
    };
    if matches!(item, ApRecoveryItem::Rainbow | ApRecoveryItem::Gold) {
        if quote.get(2)?.as_str() != expected || quote.get(1)?.as_str() != "1" {
            return None;
        }
        return Some(1);
    }
    if quote.get(3)?.as_str() != expected
        || !text.contains(&format!("是否执行消耗{expected}来回复行动力"))
    {
        return None;
    }
    quote.get(4)?.as_str().parse::<u8>().ok().filter(|n| *n > 0)
}
