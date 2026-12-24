//! Distinguish the foreground quantity from inventory labels visible through
//! the CN confirmation overlay. A single tap can spend multiple copper fruit.
use super::*;
use crate::screen::OcrFragment;

/// The dialog is ours to read again: nothing in it contradicts the selected
/// item, but OCR lost part of the text. Never used for a conflicting quote.
pub(super) const UNREADABLE_QUOTE: &str = "回复确认框文字未认全，未点击决定";
const OVER_BUDGET: &str = "回复确认数量超过本次剩余额度，已暂停，未点击决定";
const CONFLICTING_QUOTE: &str = "回复确认框中的道具或数量不明确，已暂停，未点击决定";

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
            Some(rows) => cn_quantity(item, rows, remaining)?,
            None if remaining == Some(0) => return Err(OVER_BUDGET.into()),
            None => 1,
        };
        Ok(Self { item, quantity })
    }

    pub(super) fn record(self, usage: &mut BattleRunApRecoveryUsage) {
        for _ in 0..self.quantity {
            usage.increment(self.item);
        }
    }
}

fn cn_quantity(
    item: ApRecoveryItem,
    rows: &[OcrFragment],
    remaining: Option<u32>,
) -> Result<u8, &'static str> {
    let text: String = rows
        .iter()
        .filter(|row| row.ocr_confidence >= 0.75)
        .flat_map(|row| row.text.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    if text.contains("令咒") || text.contains("续关") {
        return Err(CONFLICTING_QUOTE);
    }
    // Two layouts. The fixed dialog states its cost at the top. The
    // adjustable dialog quotes the selected quantity below the slider.
    static COST: OnceLock<regex::Regex> = OnceLock::new();
    let pattern = COST.get_or_init(|| regex::Regex::new(
        r"消耗([0-9]+)个(圣晶石|黄金果实|白银果实|青铜果实|赤铜果实)|(圣晶石|黄金果实|白银果实|青铜果实|赤铜果实)的消耗数[:：]([0-9]+)个"
    ).expect("literal AP confirmation pattern"));
    // Any legible amount above the budget is final, even when the rest of the
    // quote is not. A later reading must not talk it down to one that fits.
    static AMOUNT: OnceLock<regex::Regex> = OnceLock::new();
    let amounts = AMOUNT.get_or_init(|| {
        regex::Regex::new(r"消耗(?:数[:：]?)?([0-9]+)").expect("literal amount pattern")
    });
    if remaining.is_some_and(|budget| {
        amounts
            .captures_iter(&text)
            .any(|c| c[1].parse::<u32>().map_or(true, |n| n > budget))
    }) {
        return Err(OVER_BUDGET);
    }
    let quotes: Vec<_> = pattern.captures_iter(&text).collect();
    if quotes.len() > 1 {
        return Err(CONFLICTING_QUOTE);
    }
    let expected = match item {
        ApRecoveryItem::Rainbow => "圣晶石",
        ApRecoveryItem::Gold => "黄金果实",
        ApRecoveryItem::Silver => "白银果实",
        ApRecoveryItem::Bronze => "青铜果实",
        ApRecoveryItem::Copper => "赤铜果实",
    };
    let fixed = matches!(item, ApRecoveryItem::Rainbow | ApRecoveryItem::Gold);
    let quantity = quotes.first().map(|quote| {
        let (name, count) = if fixed { (2, 1) } else { (3, 4) };
        let read = |group| quote.get(group).map(|m| m.as_str());
        read(name)
            .filter(|name| *name == expected)
            .and_then(|_| read(count)?.parse::<u8>().ok())
            .filter(|n| if fixed { *n == 1 } else { *n > 0 })
            .ok_or(CONFLICTING_QUOTE)
    });
    let question = format!("是否执行消耗{expected}来回复行动力");
    let complete = (text.contains("决定") || text.contains("決定"))
        && (text.contains("回复行动力") || text.contains("恢复行动力"))
        && text.contains("是否执行")
        && (fixed || text.contains(&question));
    match quantity.transpose()? {
        Some(quantity) if complete => Ok(quantity),
        // A clipped cost still leaves the question naming the item.
        _ if ["圣晶石", "黄金果实", "白银果实", "青铜果实", "赤铜果实"]
            .iter()
            .any(|name| *name != expected && text.contains(&format!("是否执行消耗{name}"))) =>
        {
            Err(CONFLICTING_QUOTE)
        }
        _ => Err(UNREADABLE_QUOTE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COPPER: &str = "赤铜果实的消耗数：4个，是否执行消耗赤铜果实来回复行动力？决定";

    fn read(item: ApRecoveryItem, text: &str) -> Result<u8, &'static str> {
        let row = OcrFragment {
            text: text.into(),
            region: NormRect {
                x: 0.3,
                y: 0.5,
                w: 0.4,
                h: 0.04,
            },
            ocr_confidence: 0.99,
        };
        cn_quantity(item, &[row], None)
    }

    #[test]
    fn losing_any_single_character_never_changes_the_quantity() {
        assert_eq!(read(ApRecoveryItem::Copper, COPPER), Ok(4));
        for lost in 0..COPPER.chars().count() {
            let text: String = COPPER
                .chars()
                .enumerate()
                .filter_map(|(i, c)| (i != lost).then_some(c))
                .collect();
            assert!(
                matches!(
                    read(ApRecoveryItem::Copper, &text),
                    Ok(4) | Err(UNREADABLE_QUOTE)
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn another_item_or_amount_is_a_conflict_not_a_misread() {
        for (item, text) in [
            (ApRecoveryItem::Silver, COPPER),
            (
                ApRecoveryItem::Silver,
                "是否执行消耗赤铜果实来回复行动力？决定",
            ),
            (
                ApRecoveryItem::Gold,
                "消耗2个黄金果实，回复行动力，是否执行？决定",
            ),
            (
                ApRecoveryItem::Gold,
                "消耗1个圣晶石，回复行动力，是否执行？决定",
            ),
            (ApRecoveryItem::Copper, "是否使用令咒续关"),
            (
                ApRecoveryItem::Copper,
                "赤铜果实的消耗数：0个，是否执行消耗赤铜果实来回复行动力？决定",
            ),
            (
                ApRecoveryItem::Copper,
                "赤铜果实的消耗数：4个，赤铜果实的消耗数：5个",
            ),
        ] {
            assert_eq!(read(item, text), Err(CONFLICTING_QUOTE), "{text}");
        }
    }

    #[test]
    fn an_over_budget_quantity_is_final_even_when_other_text_is_lost() {
        for text in [
            COPPER,
            COPPER.trim_end_matches("决定"),
            "赤铜果实的消耗数：4，是否执行消耗赤铜果实来回复行动力？决定",
            "赤铜果实的消耗数4",
        ] {
            let row = OcrFragment {
                text: text.into(),
                region: NormRect {
                    x: 0.3,
                    y: 0.5,
                    w: 0.4,
                    h: 0.04,
                },
                ocr_confidence: 0.99,
            };
            let quote = RecoverySpend::checked(ApRecoveryItem::Copper, Some(1), Some(&[row]));
            assert_eq!(quote.unwrap_err(), OVER_BUDGET, "{text}");
        }
    }
}
