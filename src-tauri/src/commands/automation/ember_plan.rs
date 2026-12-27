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

/// Caps above the last ascension (Mooncell 圣杯转临). One grail for each step.
pub(crate) fn next_grail_cap(cap: u32) -> u32 {
    match cap {
        60 => 70,
        61..=89 => cap + 5,
        _ => cap + 2,
    }
}

/// From level 100 on each step also takes coins of that servant.
pub(crate) fn grail_coins(cap: u32) -> u64 {
    if cap >= 100 {
        30
    } else {
        0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GrailNeed {
    pub(crate) grails: u32,
    pub(crate) coins: u64,
    /// For 5 stars, or the highest rarity that has this cap. Others pay less.
    pub(crate) qp: u64,
}

/// At most this much, counting every step from the present cap to the goal.
pub(crate) fn grails_to_level(cap: u32, goal: u32) -> GrailNeed {
    let mut need = GrailNeed::default();
    let mut at = cap;
    while (60..goal.min(120)).contains(&at) {
        need.grails += 1;
        need.coins += grail_coins(at);
        need.qp += 10_000
            * match at {
                60 => 40,
                61..=69 => 60,
                70..=74 => 100,
                75..=79 => 200,
                80..=84 => 400,
                85..=89 => 500,
                90..=99 => 900 + u64::from((at - 90) / 2) * 100,
                _ => 1500,
            };
        at = next_grail_cap(at);
    }
    need
}

/// EXP from the start of this level to the next.
pub(crate) fn level_experience(level: u32) -> u64 {
    cumulative(level + 1) - cumulative(level)
}

/// Feeding servants to a level with embers of one star count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmberNeed {
    pub(crate) cards: u64,
    pub(crate) batches: u64,
    pub(crate) qp: u64,
}

/// QP for one ember at this level (Mooncell, same table as the EXP).
fn qp_per_ember(level: u32, stars: u32) -> u64 {
    let step = u64::from(level - 1);
    match stars {
        5 => 600 + 180 * step,
        4 => 400 + 120 * step,
        _ => unreachable!("only 4 and 5 stars are fed"),
    }
}

/// Embers of the same class or ALL, without great successes. The level, and
/// with it the price, is taken at the start of each batch of 20.
pub(crate) fn need_to_level(current: u32, goal: u32, remaining: u64, stars: u32) -> EmberNeed {
    let mut need = EmberNeed::default();
    if !(1..120).contains(&current) || !(current + 1..=120).contains(&goal) {
        return need;
    }
    let each = 3u64.pow(stars - 1) * 1200;
    let mut exp = cumulative(current + 1).saturating_sub(remaining);
    let mut level = current;
    while exp < cumulative(goal) {
        let cards = (cumulative(goal) - exp).div_ceil(each).min(20);
        need.cards += cards;
        need.batches += 1;
        need.qp += cards * qp_per_ember(level, stars);
        exp += cards * each;
        while level < goal && exp >= cumulative(level + 1) {
            level += 1;
        }
    }
    need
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
    fn grail_steps_follow_the_published_table() {
        let mut caps = vec![60];
        while *caps.last().unwrap() < 120 {
            caps.push(next_grail_cap(*caps.last().unwrap()));
        }
        assert_eq!(caps[..6], [60, 70, 75, 80, 85, 90]);
        assert_eq!((caps[6], caps.len()), (92, 21));
        assert_eq!(next_grail_cap(65), 70);
        // 5 stars from 90: 5 steps to 100 and 10 more to 120.
        let to_100 = grails_to_level(90, 100);
        assert_eq!((to_100.grails, to_100.coins, to_100.qp), (5, 0, 55_000_000));
        let all = grails_to_level(90, 120);
        assert_eq!((all.grails, all.coins, all.qp), (15, 300, 205_000_000));
        // The servant of 2026-12-27, whose first step cost 15,000,000.
        let one = grails_to_level(110, 111);
        assert_eq!((one.grails, one.coins, one.qp), (1, 30, 15_000_000));
        assert_eq!(grails_to_level(110, 110), GrailNeed::default());
        assert_eq!(grails_to_level(50, 120), GrailNeed::default(), "ascension first");
    }

    #[test]
    fn needs_to_a_level_follow_the_game_prices() {
        // On screen on 2026-12-27: level 109/110, 8,741,400 left, 20 cards
        // of 5 stars for 400,800 QP.
        let five = need_to_level(109, 110, 8_741_400, 5);
        assert_eq!((five.cards, five.batches), (90, 5));
        assert_eq!(five.qp, 90 * 20_040);
        let four = need_to_level(109, 110, 8_741_400, 4);
        assert_eq!((four.cards, four.batches), (270, 14));
        assert_eq!(four.qp, 270 * 13_360);
        // The price rises between batches, never within one.
        let low = need_to_level(1, 50, 100, 5);
        assert_eq!((low.cards, low.batches), (22, 2));
        assert!(low.qp > 22 * qp_per_ember(1, 5) && low.qp < 22 * qp_per_ember(50, 5));
        for (current, cap) in [(90, 90), (120, 120), (0, 10), (5, 121)] {
            assert_eq!(need_to_level(current, cap, 0, 5), EmberNeed::default());
        }
    }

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
