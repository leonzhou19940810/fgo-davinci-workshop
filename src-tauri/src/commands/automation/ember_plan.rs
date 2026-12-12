//! CN servant EXP (Mooncell, 游戏数据基础 / 从者经验) and ember yield (种火).
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmberPlan {
    pub(super) experience: u64,
    cards: u64,
    missing: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    stock_experience: Option<u64>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmberInventory {
    // Game order: seven standard classes, then ALL. Index 8 is an Extra target.
    target_class: usize,
    rows: [[Option<u32>; 5]; 8],
}

fn cumulative(level: u32) -> u64 {
    let n = u64::from(level);
    match level {
        1..=90 => (n - 1) * n * (n + 1) * 100 / 6,
        91..=99 => [
            12_567_000, 13_021_900, 13_532_000, 14_116_500, 14_795_000, 15_587_500, 16_514_400,
            17_596_500, 18_855_000,
        ][(level - 91) as usize],
        100..=120 => (n - 99) * 20_311_500,
        _ => unreachable!("validated level"),
    }
}

#[tauri::command]
pub(crate) fn plan_cn_embers(
    current: u32,
    target: u32,
    remaining: Option<u64>,
    rarity: u32,
    matched: bool,
    owned: u32,
    double_exp: Option<bool>,
    inventory: Option<EmberInventory>,
) -> Result<EmberPlan, String> {
    if !(1..=120).contains(&current) || !(current..=120).contains(&target) {
        return Err("目标等级须介于当前等级与 120 之间".into());
    }
    if !(1..=5).contains(&rarity) {
        return Err("请输入一至五星种火".into());
    }
    let experience = if current == target {
        0
    } else {
        let next = cumulative(current + 1) - cumulative(current);
        // The game displays zero at an ascension cap. Once unlocked, that
        // level starts at its floor; zero is not a free level-up.
        let left = remaining.filter(|&v| v != 0).unwrap_or(next);
        if left > next {
            return Err("距升级经验超过本级所需经验，请核对画面".into());
        }
        cumulative(target) - cumulative(current + 1) + left
    };
    let event = if double_exp == Some(true) { 2 } else { 1 };
    let yield_for =
        |stars, matching| 3u64.pow(stars - 1) * if matching { 1200 } else { 1000 } * event;
    let yield_per_card = yield_for(rarity, matched);
    let cards = experience.div_ceil(yield_per_card);
    let stock_experience = if let Some(stock) = inventory {
        if stock.target_class > 8 {
            return Err("请核对强化对象职阶".into());
        }
        let mut total = 0;
        for (class, row) in stock.rows.iter().enumerate() {
            for (column, count) in row.iter().enumerate() {
                let count = count.ok_or("部分库存未能识别，请重新读取或改用单一种火估算")?;
                total += u64::from(count)
                    * yield_for(5 - column as u32, class == 7 || class == stock.target_class);
            }
        }
        Some(total)
    } else {
        None
    };
    let missing = match stock_experience {
        Some(total) => experience.saturating_sub(total).div_ceil(yield_per_card),
        None => cards.saturating_sub(u64::from(owned)),
    };
    Ok(EmberPlan {
        experience,
        cards,
        missing,
        stock_experience,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plans_partial_levels_and_crosses_ascension_and_grail_boundaries() {
        let p = plan_cn_embers(1, 25, Some(100), 5, true, 1, None, None).unwrap();
        assert_eq!(
            plan_cn_embers(109, 110, Some(2_067_000), 5, true, 4, Some(true), None)
                .unwrap()
                .cards,
            11
        );
        assert_eq!((p.experience, p.cards, p.missing), (260_000, 3, 2));
        assert_eq!(
            plan_cn_embers(10, 11, Some(4321), 1, false, 5, None, None)
                .unwrap()
                .cards,
            5
        );
        assert_eq!(
            plan_cn_embers(90, 100, Some(0), 4, true, 0, None, None)
                .unwrap()
                .experience,
            8_163_000
        );
        assert_eq!(
            plan_cn_embers(100, 120, None, 5, true, 0, None, None)
                .unwrap()
                .experience,
            406_230_000
        );
        assert_eq!(
            plan_cn_embers(120, 120, Some(0), 5, true, 2, None, None)
                .unwrap()
                .cards,
            0
        );
        assert!(plan_cn_embers(1, 2, Some(101), 5, true, 0, None, None).is_err());
        assert!(plan_cn_embers(120, 121, None, 5, true, 0, None, None).is_err());
    }
    #[test]
    fn plans_mixed_inventory_and_rejects_unreadable_cells() {
        let mut rows = [[Some(0); 5]; 8];
        rows[5][1] = Some(2);
        rows[7][0] = Some(2);
        let plan = |rows| {
            plan_cn_embers(
                109,
                110,
                Some(2_067_000),
                5,
                true,
                0,
                Some(true),
                Some(EmberInventory {
                    target_class: 4,
                    rows,
                }),
            )
        };
        let p = plan(rows).unwrap();
        assert_eq!((p.stock_experience, p.missing), (Some(496_800), 9));
        rows[7][0] = None;
        assert!(plan(rows).is_err());
    }
}
