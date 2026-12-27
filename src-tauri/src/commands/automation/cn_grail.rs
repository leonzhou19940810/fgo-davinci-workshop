//! 圣杯转临 of the servant that stands at its cap on the enhancement page. The page
//! links there and back, so the servant stays selected. Reading an offer spends
//! nothing. `use_cn_grail` sends exactly the offer that was read.
//!
//! Every page and text here was recorded on 2026-12-27, Lv.110/110 to 110/112.
use super::batch::{same_name, same_portrait, settled_match, Menu};
use super::*;
use crate::screen::NormRect;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GrailStep {
    pub(crate) level: u32,
    pub(crate) next_cap: u32,
    pub(crate) grails_held: u64,
    pub(crate) coins: u64,
    pub(crate) coins_held: u64,
    pub(crate) qp: u64,
    pub(crate) qp_held: u64,
}

pub(crate) enum GrailOffer {
    Ready(GrailStep),
    /// This servant cannot go on. The rest of the queue can.
    Blocked(String),
}

pub(crate) enum GrailUse {
    Raised(EmberTarget),
    /// Nothing was confirmed in the game, so there is no result to look for.
    NotSent(String),
}

const fn area(x: f64, y: f64, w: f64, h: f64) -> NormRect {
    NormRect { x, y, w, h }
}
const TO_GRAIL: NormRect = area(0.73, 0.73, 0.18, 0.09);
const BACK_TO_ENHANCE: NormRect = area(0.71, 0.35, 0.22, 0.09);
const START: NormRect = area(0.83, 0.88, 0.12, 0.10);
const TITLE: NormRect = area(0.78, 0., 0.22, 0.12);
const NAME: NormRect = area(0.0475, 0.8578, 0.215, 0.0422);
const LEVEL_NOW: NormRect = area(0.30, 0.27, 0.17, 0.11);
const LEVEL_NEXT: NormRect = area(0.65, 0.26, 0.18, 0.13);
const PAGE: Quote = Quote {
    grail: area(0.305, 0.74, 0.13, 0.09),
    coins: area(0.445, 0.74, 0.13, 0.09),
    price: area(0.585, 0.875, 0.12, 0.055),
    held: area(0.55, 0.935, 0.145, 0.06),
};
const DIALOG: Quote = Quote {
    grail: area(0.37, 0.46, 0.13, 0.09),
    coins: area(0.51, 0.46, 0.13, 0.09),
    price: area(0.53, 0.585, 0.12, 0.045),
    held: area(0.53, 0.62, 0.12, 0.045),
};
const QUESTION: NormRect = area(0.36, 0.69, 0.28, 0.08);
const NO: NormRect = area(0.29, 0.775, 0.12, 0.075);
const YES: NormRect = area(0.60, 0.775, 0.12, 0.075);
// The servant's own numbers stay readable behind the dialog.
const ATTACK: NormRect = area(0.03, 0.92, 0.095, 0.055);
const HP: NormRect = area(0.178, 0.92, 0.085, 0.055);
const NAME_BESIDE_DIALOG: NormRect = area(0.04, 0.8578, 0.095, 0.0422);

struct Quote {
    grail: NormRect,
    coins: NormRect,
    price: NormRect,
    held: NormRect,
}

fn centre(r: NormRect) -> Point {
    Point::new(r.x + r.w / 2., r.y + r.h / 2.)
}

/// Two characters on a button. Alone they are read with 0.76 to 0.84, and at times
/// in their traditional form, as on the pages of 2026-12-27.
fn reads_as(rows: &[OcrFragment], names: [&str; 2]) -> bool {
    rows.iter()
        .any(|f| f.ocr_confidence >= 0.70 && names.contains(&f.text.trim()))
}

/// `等级110/112` → (110, 112). Marks beside it are read as fragments of their own.
fn level_pair(rows: &[OcrFragment]) -> Option<(u32, u32)> {
    let mut found = rows
        .iter()
        .filter(|f| f.ocr_confidence >= 0.92)
        .filter_map(|f| {
            let (left, right) = f.text.trim().trim_start_matches("等级").split_once('/')?;
            Some((left.trim().parse().ok()?, right.trim().parse().ok()?))
        });
    let pair: (u32, u32) = found.next()?;
    (found.next().is_none() && pair.0 <= pair.1 && pair.1 <= 120).then_some(pair)
}

/// `所需 30 / 持有 350` of one item. None if it is unclear, Some(None) if the
/// place is empty, as for the coins below level 100.
fn item(rows: &[OcrFragment]) -> Option<Option<(u64, u64)>> {
    let labelled = |text: &str| rows.iter().any(|f| f.text.trim() == text);
    if !labelled("所需") && !labelled("持有") {
        let digits = rows
            .iter()
            .any(|f| f.text.chars().any(|c| c.is_ascii_digit()));
        return (!digits).then_some(None);
    }
    let mut numbers: Vec<_> = rows
        .iter()
        .filter(|f| f.ocr_confidence >= 0.90)
        .filter_map(|f| {
            let value: u64 = f.text.trim().replace([',', '，'], "").parse().ok()?;
            Some((f.region.y + f.region.h / 2., value))
        })
        .collect();
    numbers.sort_by(|a, b| a.0.total_cmp(&b.0));
    match numbers.as_slice() {
        [(above, need), (below, held)] if below - above > 0.015 && *need > 0 => {
            Some(Some((*need, *held)))
        }
        _ => None,
    }
}

/// Whether the account can pay and keeps its reserve.
fn check_offer(step: &GrailStep, reserve: u64) -> Result<(), String> {
    if step.grails_held == 0 {
        return Err("圣杯不够".into());
    }
    if step.coins_held < step.coins {
        return Err(format!(
            "从者币不够（需要 {}，持有 {}）",
            step.coins, step.coins_held
        ));
    }
    if step.qp_held.checked_sub(step.qp).is_none_or(|left| left < reserve) {
        return Err(format!("用圣杯需要 {} QP，会低于保留的 QP", step.qp));
    }
    Ok(())
}

impl Menu<'_> {
    fn rows(&mut self, region: NormRect) -> Result<Vec<OcrFragment>, String> {
        Ok(self.ocr(region)?)
    }

    fn quote(&mut self, at: &Quote) -> Result<Option<(u64, Option<(u64, u64)>, u64, u64)>, String> {
        let Some(Some((1, grails))) = item(&self.rows(at.grail)?) else {
            return Ok(None);
        };
        let Some(coins) = item(&self.rows(at.coins)?) else {
            return Ok(None);
        };
        let price = self.maybe_number(at.price)?;
        let held = self.maybe_number(at.held)?;
        Ok(price.zip(held).map(|(qp, held)| (grails, coins, qp, held)))
    }

    /// The page with a servant that can be raised. None while it fades in.
    fn grail_page(&mut self, name: &str, cap: u32) -> Result<Option<GrailStep>, String> {
        if !self.shows(TITLE, "圣杯转临")? {
            return Ok(None);
        }
        let shown: String = self
            .rows(NAME)?
            .iter()
            .filter(|f| f.ocr_confidence >= 0.90)
            .map(|f| f.text.trim())
            .collect();
        let now = level_pair(&self.rows(LEVEL_NOW)?);
        let next = level_pair(&self.rows(LEVEL_NEXT)?);
        let (Some((level, at)), Some((same, next_cap))) = (now, next) else {
            return Ok(None);
        };
        if !same_name(&shown, name)
            || level != cap
            || at != cap
            || same != level
            || next_cap != super::super::next_grail_cap(cap)
        {
            return Ok(None);
        }
        let Some((grails_held, coins, qp, qp_held)) = self.quote(&PAGE)? else {
            return Ok(None);
        };
        let (coins, coins_held) = coins.unwrap_or_default();
        if coins != super::super::grail_coins(cap) || qp == 0 {
            return Ok(None);
        }
        Ok(Some(GrailStep {
            level,
            next_cap,
            grails_held,
            coins,
            coins_held,
            qp,
            qp_held,
        }))
    }

    fn is_servant(&mut self, target: &EmberTarget) -> Result<bool, String> {
        let attack = self.maybe_number(ATTACK)?;
        let hp = self.maybe_number(HP)?;
        Ok(attack.is_some() && hp.is_some() && (hp, attack) == (target.hp, target.attack))
    }

    /// The dialog covers the level and all but the first characters of the name. A
    /// short name is hidden as a whole. The coins are the servant's own.
    fn name_begins(&mut self, target: &EmberTarget) -> Result<bool, String> {
        let rows = self.rows(NAME_BESIDE_DIALOG)?;
        let shown = rows
            .iter()
            .filter(|f| f.ocr_confidence >= 0.90)
            .min_by(|a, b| a.region.x.total_cmp(&b.region.x))
            .and_then(|f| f.text.trim().chars().next());
        Ok(shown.is_none_or(|first| target.servant.starts_with(first)))
    }

    fn pause(&mut self) -> Result<(), String> {
        self.wait_a_moment(300)?;
        self.refresh()
    }
}

/// Opens the page and reads its price. A servant that cannot be raised leaves the
/// game on the enhancement menu, from where the queue goes on.
pub(crate) async fn offer_cn_grail(
    app: crate::ProfileApp,
    target: EmberTarget,
    reserve: u64,
    stop: Arc<AtomicBool>,
) -> Result<GrailOffer, String> {
    with_cn_menu_linked(app, Some(stop), move |cv, frame, device, cancel| {
        if device.serial() != Some(target.serial.as_str()) {
            return Err("强化设备已变化，请重新核对".into());
        }
        let mut m = Menu::new(cv, frame, device, cancel)?;
        let ready = settled_match(
            &mut m,
            |m| {
                let level = m.level()?;
                Ok(((level.current, level.cap) == (target.current, target.cap)
                    && same_portrait(&m.cards("tray")?.portrait, &target.portrait)
                    && m.shows(TO_GRAIL, "前往圣杯转临")?)
                .then_some(()))
            },
            Menu::pause,
        )?;
        if ready.is_none() {
            return Ok(GrailOffer::Blocked(
                "强化页没有「前往圣杯转临」，可能还没完成最终再临，或不能使用圣杯".into(),
            ));
        }
        m.tap(centre(TO_GRAIL))?;
        m.pause()?;
        let step = settled_match(
            &mut m,
            |m| m.grail_page(&target.servant, target.cap),
            Menu::pause,
        )?
        .ok_or("圣杯转临页未能读清，未使用圣杯，请在游戏里核对")?;
        if let Err(reason) = check_offer(&step, reserve) {
            // The next servant is looked for from the enhancement page.
            if !m.shows(BACK_TO_ENHANCE, "前往强化从者")? {
                return Err(format!("{reason}。未能返回强化页，请在游戏里返回后重试"));
            }
            m.tap(centre(BACK_TO_ENHANCE))?;
            m.wait("variants.main.detect", 12)?;
            return Ok(GrailOffer::Blocked(reason));
        }
        Ok(GrailOffer::Ready(step))
    })
    .await
}

/// Uses one grail and returns to the enhancement page. The caller has saved a
/// receipt. After the confirmation any error leaves the result to be checked.
pub(crate) async fn use_cn_grail(
    app: crate::ProfileApp,
    target: EmberTarget,
    step: GrailStep,
    stop: Arc<AtomicBool>,
) -> Result<GrailUse, String> {
    let sent = Arc::new(AtomicBool::new(false));
    match send_grail(app, target, step, stop, sent.clone()).await {
        Ok(next) => Ok(GrailUse::Raised(next)),
        Err(reason) if !sent.load(SeqCst) => Ok(GrailUse::NotSent(reason)),
        Err(reason) => Err(reason),
    }
}

/// `sent` is set right before the tap that spends the grail.
async fn send_grail(
    app: crate::ProfileApp,
    target: EmberTarget,
    step: GrailStep,
    stop: Arc<AtomicBool>,
    sent: Arc<AtomicBool>,
) -> Result<EmberTarget, String> {
    let (wanted, servant) = (step.clone(), target.clone());
    let halt = stop.clone();
    with_cn_menu_linked(app.clone(), Some(stop.clone()), move |cv, frame, device, cancel| {
        if device.serial() != Some(servant.serial.as_str()) {
            return Err("强化设备已变化，未使用圣杯".into());
        }
        let mut m = Menu::new(cv, frame, device, cancel)?;
        settled_match(
            &mut m,
            |m| {
                Ok((m.grail_page(&servant.servant, wanted.level)?.as_ref() == Some(&wanted)
                    && m.is_servant(&servant)?
                    && reads_as(&m.rows(START)?, ["强化", "強化"]))
                .then_some(()))
            },
            Menu::pause,
        )?
        .ok_or("圣杯转临页已变化，未使用圣杯，请重新开始")?;
        m.tap(centre(START))?;
        m.pause()?;
        let asked = settled_match(
            &mut m,
            |m| {
                let question: String =
                    m.rows(QUESTION)?.iter().map(|f| f.text.trim()).collect();
                if !question.contains("是否进行") || !question.contains("圣杯转临") {
                    return Ok(None);
                }
                let price = m.quote(&DIALOG)?.map(|(grails, coins, qp, held)| {
                    let (coins, coins_held) = coins.unwrap_or_default();
                    (grails, coins, coins_held, qp, held)
                });
                let yes = reads_as(&m.rows(YES)?, ["决定", "決定"]);
                let same = price
                    == Some((
                        wanted.grails_held,
                        wanted.coins,
                        wanted.coins_held,
                        wanted.qp,
                        wanted.qp_held,
                    ));
                Ok((same && yes && m.is_servant(&servant)? && m.name_begins(&servant)? && m.shows(NO, "取消")?).then_some(()))
            },
            Menu::pause,
        )?;
        if asked.is_none() {
            return Err("圣杯转临的确认框与预览不符，未使用圣杯，请在游戏里取消".into());
        }
        if halt.load(SeqCst) {
            return Err("已停止，未使用圣杯，请在游戏里取消确认框".into());
        }
        m.tap_marking(centre(YES), || sent.store(true, SeqCst))?;
        let unread = "已使用 1 个圣杯，但未读到结果，请直接查看游戏";
        m.animation_begins(60, |m| m.shows(TITLE, "圣杯转临"))
            .map_err(|_| unread)?;
        // Back to the page, which now shows the raised cap and the way to feed on.
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            if m.shows(TITLE, "圣杯转临")?
                && level_pair(&m.rows(LEVEL_NOW)?) == Some((wanted.level, wanted.next_cap))
                && m.shows(BACK_TO_ENHANCE, "前往强化从者")?
            {
                break;
            }
            if Instant::now() >= end {
                return Err(unread.into());
            }
            if !m.shows(TITLE, "圣杯转临")? {
                m.tap_through(|| false)?;
            }
            m.pause()?;
        }
        m.tap(centre(BACK_TO_ENHANCE))?;
        m.wait("variants.main.detect", 12)?;
        m.wait_a_moment(600)?;
        m.refresh()?;
        settled_match(
            &mut m,
            |m| {
                m.clear_autofill(|| false)?;
                let level = m.level()?;
                Ok(((level.current, level.cap) == (wanted.level, wanted.next_cap)
                    && level.remaining.is_some())
                .then_some(()))
            },
            Menu::pause,
        )?
        .ok_or(unread)?;
        Ok(())
    })
    .await?;
    // The card itself changes with the cap, so record it again.
    let next = super::target::capture_linked(app, Some(stop)).await?;
    if !same_name(&next.servant, &target.servant)
        || next.serial != target.serial
        || (next.current, next.cap) != (step.level, step.next_cap)
        || (next.hp, next.attack) != (target.hp, target.attack)
    {
        return Err("已使用 1 个圣杯，但从者未能核对，请直接查看游戏".into());
    }
    Ok(next)
}

/// Whether any ember is left that the queue may use. A grail is not worth it without.
pub(crate) async fn has_usable_embers(
    app: crate::ProfileApp,
    preserve_five_star: bool,
    stop: Arc<AtomicBool>,
) -> Result<bool, String> {
    let for_stock = app.clone();
    with_cn_menu_linked(app, Some(stop), move |cv, frame, device, cancel| {
        let stock = read_stock(&for_stock, cv, frame, device, cancel)?;
        Ok(super::batch::inventory_tier(&stock.rows, preserve_five_star)?.is_some())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(text: &str, sure: f64, y: f64) -> OcrFragment {
        OcrFragment {
            text: text.into(),
            ocr_confidence: sure,
            region: NormRect { x: 0.4, y, w: 0.05, h: 0.03 },
        }
    }

    #[test]
    fn levels_are_read_beside_the_moving_marks() {
        // Readings of 2026-12-27.
        let read = [row("等级110/112", 1.0, 0.3), row("↓↓", 0.54, 0.3)];
        assert_eq!(level_pair(&read), Some((110, 112)));
        assert_eq!(level_pair(&[row("等级100/100", 1.0, 0.3)]), Some((100, 100)));
        for wrong in [
            vec![],
            vec![row("等级110/112", 0.8, 0.3)],
            vec![row("等级112/110", 1.0, 0.3)],
            vec![row("等级110/1112", 1.0, 0.3)],
            vec![row("110/112", 1.0, 0.3), row("110/114", 1.0, 0.3)],
            vec![row("通过强", 1.0, 0.3), row("提升从者", 1.0, 0.3)],
        ] {
            assert_eq!(level_pair(&wrong), None);
        }
    }

    #[test]
    fn buttons_are_known_in_both_scripts() {
        let start = ["强化", "強化"];
        assert!(reads_as(&[row("強化", 0.76, 0.9)], start));
        assert!(reads_as(&[row("决定", 0.84, 0.8)], ["决定", "決定"]));
        assert!(!reads_as(&[row("强化", 0.5, 0.9)], start));
        assert!(!reads_as(&[row("请点击「强化」按钮", 1.0, 0.9)], start));
        assert!(!reads_as(&[], start));
    }

    #[test]
    fn an_item_needs_both_numbers_in_their_order() {
        let both = |need: &str, held: &str| {
            vec![
                row("所需", 1.0, 0.75),
                row(need, 1.0, 0.75),
                row("持有", 1.0, 0.785),
                row(held, 1.0, 0.785),
            ]
        };
        assert_eq!(item(&both("30", "350")), Some(Some((30, 350))));
        let mut turned = both("1", "83");
        turned.reverse();
        assert_eq!(item(&turned), Some(Some((1, 83))));
        // A single 1 is easily missed. That is not a free grail.
        let mut missing = both("1", "83");
        missing.remove(1);
        assert_eq!(item(&missing), None);
        assert_eq!(item(&both("0", "83")), None);
        assert_eq!(item(&[]), Some(None), "no coins below level 100");
        assert_eq!(item(&[row("30", 1.0, 0.75)]), None);
    }

    #[test]
    fn an_offer_needs_grails_coins_and_the_reserve() {
        let step = GrailStep {
            level: 110,
            next_cap: 112,
            grails_held: 83,
            coins: 30,
            coins_held: 350,
            qp: 15_000_000,
            qp_held: 6_991_701_331,
        };
        assert!(check_offer(&step, 5_000_000).is_ok());
        assert!(check_offer(&step, 6_976_701_331).is_ok());
        assert!(check_offer(&step, 6_976_701_332).is_err());
        let with = |change: fn(&mut GrailStep)| {
            let mut other = step.clone();
            change(&mut other);
            check_offer(&other, 0).unwrap_err()
        };
        assert!(with(|s| s.grails_held = 0).contains("圣杯不够"));
        assert!(with(|s| s.coins_held = 29).contains("从者币不够"));
        assert!(with(|s| s.qp_held = 14_999_999).contains("QP"));
    }
}
