//! Prepare a batch using the game's own EXP preview. Spending is a separate command.
use super::*;
use crate::screen::look::{none_if_absent, watch_page, Look, Patience, Steady, PAGE};
use crate::screen::{EmberCardView, NormRect, OcrFragment};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmberBatch {
    pub(crate) servant: String,
    pub(crate) current: u32,
    pub(crate) cap: u32,
    pub(crate) remaining: u64,
    pub(crate) goal: u32,
    pub(crate) experience: u64,
    pub(crate) qp: u64,
    pub(crate) stars: Vec<u8>,
    pub(crate) portrait: Vec<u8>,
    pub(crate) badges: Vec<Vec<u8>>,
}

pub(super) struct Menu<'a> {
    cv: &'a mut SidecarClient,
    frame: &'a Path,
    device: &'a adb::Adb,
    cancel: &'a OperationCancellation,
    size: (u32, u32),
}

impl<'a> Menu<'a> {
    pub(super) fn new(
        cv: &'a mut SidecarClient,
        frame: &'a Path,
        device: &'a adb::Adb,
        cancel: &'a OperationCancellation,
    ) -> Result<Self, String> {
        let f = std::fs::File::open(frame).map_err(|e| e.to_string())?;
        let size = png::Decoder::new(std::io::BufReader::new(f))
            .read_info()
            .map_err(|e| e.to_string())?
            .info()
            .size();
        Ok(Self {
            cv,
            frame,
            device,
            cancel,
            size: input_size_for_taps(device.screen_size(), size),
        })
    }

    pub(super) fn refresh(&mut self) -> Result<(), String> {
        crate::commands::automation::cn_nav::capture_fresh_frame(
            self.cv,
            self.device,
            self.frame,
            self.cancel,
        )
    }

    pub(super) fn find(&mut self, element: &str) -> Result<Option<Point>, String> {
        let m = self
            .cv
            .find_element_by_name(Some(self.frame), "ServantEnhancement", element)?;
        Ok(m.found.then_some(Point::new(m.x, m.y)))
    }

    pub(super) fn wait(&mut self, element: &str, timeout: u64) -> Result<Point, String> {
        let patience = Patience {
            time: Duration::from_secs(timeout),
            looks: 1,
            pause: Duration::from_millis(240),
        };
        watch_page(patience, |_| {
            self.refresh()?;
            Ok(Look::from_reading(self.find(element)?.ok_or_else(|| {
                format!("未能核对游戏画面（{element}），请查看蓝叠")
            })))
        })
    }

    pub(super) fn tap(&self, p: Point) -> Result<(), String> {
        self.tap_marking(p, || ())
    }

    /// `sending` runs right before the touch, after the last chance to cancel it.
    pub(super) fn tap_marking(&self, p: Point, sending: impl FnOnce()) -> Result<(), String> {
        // A page is drawn a moment before it takes input.
        self.cancel.wait(Duration::from_millis(200));
        self.cancel.check()?;
        sending();
        crate::touch::tap_humanized_with_cv(self.device, self.cv, self.size, p)
    }

    /// Buttons pulse. On 2026-12-27 「强化」 went between 0.80 and 0.98, so one look
    /// at a dark moment does not mean that it is missing.
    pub(super) fn tap_element(&mut self, key: &str) -> Result<(), String> {
        let p = self.pulsing(key)?;
        self.tap(p)
    }

    fn pulsing(&mut self, key: &str) -> Result<Point, String> {
        if let Some(p) = self.find(key)? {
            return Ok(p);
        }
        self.wait(key, 4).map_err(|_| format!("未识别按钮（{key}）"))
    }

    /// Taps a button that leads to another page, again if the tap was lost.
    pub(super) fn follow(&mut self, button: &str, page: &str) -> Result<(), String> {
        press_until(
            self,
            |m| m.tap_element(button),
            |m| m.wait(page, 2).is_ok(),
            |m| {
                // Judge by a new frame: a failed capture also ends the wait.
                m.refresh()?;
                Ok(m.find(button)?.is_some())
            },
        )?;
        self.wait(page, 6).map(|_| ())
    }

    /// Empties the tray only of what the game has put there. A choice of the player's
    /// own stays, and is reported.
    pub(super) fn clear_own_autofill(&mut self) -> Result<(), String> {
        self.settled(|m| {
            let label: String = m.ocr(AUTOFILL)?.iter().map(|f| f.text.trim()).collect();
            if m.cards("tray")?.empty == Some(20) || label.to_uppercase().contains("配置ON") {
                return Ok(());
            }
            Err("强化栏已有素材，请先核对当前选择".into())
        })?;
        self.clear_autofill(|| false)
    }

    /// With 自动配置 switched on, the game itself fills the slots whenever a servant is
    /// chosen or strengthened. Call this only right after that. Nothing is spent.
    pub(super) fn clear_autofill(&mut self, stopped: impl Fn() -> bool) -> Result<(), String> {
        for _ in 0..8 {
            match self.cards("tray")?.empty {
                Some(20) => return Ok(()),
                _ if stopped() => return Ok(()),
                Some(_) if self.find("targetSelected")?.is_some() => self.tap(CLEAR_MATERIALS)?,
                _ => {}
            }
            self.cancel.wait(Duration::from_millis(500));
            self.refresh()?;
        }
        Err("游戏自动填入的素材未能清除，请在强化页点「清除」后重试".into())
    }

    pub(super) fn text(&mut self, region: NormRect) -> Result<String, String> {
        let result = self.cv.ocr_region(Some(self.frame), region)?;
        match result.fragments.as_slice() {
            [f] if f.ocr_confidence >= 0.90 => Ok(f.text.trim().to_owned()),
            _ => Err("游戏文字未能辨认，请核对画面后重试".into()),
        }
    }

    /// The enhancement page itself. The result page shows 强化结果 as well, but no title.
    fn on_page(&mut self) -> Result<bool, String> {
        Ok(self.find("detect")?.is_some() && self.find("variants.main.detect")?.is_some())
    }

    /// Waits until the confirmed animation has begun. The dialog closes onto the page
    /// before that, and one frame without the title can be a misreading.
    pub(super) fn animation_begins(
        &mut self,
        timeout: u64,
        mut on_page: impl FnMut(&mut Self) -> Result<bool, String>,
    ) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(timeout);
        let mut away = 0;
        while away < 2 {
            if Instant::now() >= end {
                return Err("未读到强化结果".into());
            }
            self.wait_a_moment(120)?;
            self.refresh()?;
            away = if on_page(self)? { 0 } else { away + 1 };
        }
        Ok(())
    }

    /// A few quick taps, which skip the animation and close the result behind it. The
    /// spot is empty on both, and on the page that follows.
    pub(super) fn tap_through(&self, stopped: impl Fn() -> bool) -> Result<(), String> {
        for _ in 0..4 {
            self.cancel.check()?;
            if stopped() {
                return Ok(());
            }
            crate::touch::tap_humanized_with_cv(self.device, self.cv, self.size, RESULT_PROMPT)?;
            self.cancel.wait(Duration::from_millis(130));
        }
        Ok(())
    }

    /// Taps until the enhancement page is back. A great success beyond the cap first
    /// shows what it did not need, and gives it back.
    fn leave_result(&mut self, stopped: impl Fn() -> bool) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            self.refresh()?;
            if self.on_page()? {
                return Ok(());
            }
            if stopped() {
                return Err("已停止，本批强化的结果请在游戏里核对".into());
            }
            if Instant::now() >= end {
                return Err("未能离开强化结果页，请查看蓝叠".into());
            }
            if unused_notice(&self.ocr(UNUSED_NOTICE)?) && self.shows(UNUSED_CLOSE, "关闭")? {
                self.tap(Point::new(0.5, 0.782))?;
            } else {
                self.tap_through(&stopped)?;
            }
        }
    }

    pub(super) fn ocr(&mut self, region: NormRect) -> Result<Vec<OcrFragment>, String> {
        Ok(self.cv.ocr_region(Some(self.frame), region)?.fragments)
    }

    pub(super) fn level(&mut self) -> Result<SelectedServantLevel, String> {
        selected_level(self.cv, self.frame)
    }

    pub(super) fn wait_a_moment(&self, ms: u64) -> Result<(), String> {
        self.cancel.wait(Duration::from_millis(ms));
        self.cancel.check()
    }

    /// Reads until it succeeds. `read` must not tap. See `screen::look`.
    pub(super) fn settled<T>(
        &mut self,
        mut read: impl FnMut(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        watch_page(PAGE, |number| {
            self.look_again(number)?;
            Ok(Look::from_reading(read(self)))
        })
    }

    /// Reads until the page matches in full. None if it was readable to the end but
    /// never matched, so that the caller can say what was expected.
    pub(super) fn matching<T>(
        &mut self,
        mut read: impl FnMut(&mut Self) -> Result<Option<T>, String>,
    ) -> Result<Option<T>, String> {
        let mut readable = false;
        let seen = watch_page(PAGE, |number| {
            self.look_again(number)?;
            let look = read(self);
            readable = matches!(look, Ok(None));
            Ok(Look::from_reading(look.and_then(|seen| {
                seen.ok_or_else(String::new)
            })))
        });
        if readable {
            return none_if_absent(seen);
        }
        seen.map(Some)
    }

    /// `matching` on a page where the game may fill the tray by itself, sometimes only
    /// after the page was read. Clearing it taps, so that is done between the looks.
    pub(super) fn matching_cleared<T>(
        &mut self,
        stopped: impl Fn() -> bool + Copy,
        mut read: impl FnMut(&mut Self) -> Result<Option<T>, String>,
    ) -> Result<Option<T>, String> {
        clear_between(
            self,
            |m| {
                m.cancel.check()?;
                m.refresh()?;
                m.clear_autofill(stopped)
            },
            // Cards can still come in after the clearing. Then clear once more.
            |m| {
                m.matching(|m| match m.cards("tray")?.empty {
                    Some(20) => read(m),
                    _ if stopped() => read(m),
                    _ => Ok(None),
                })
            },
        )
    }

    /// The first look takes the frame at hand, every later one a new frame.
    fn look_again(&mut self, number: u32) -> Result<(), String> {
        if number == 0 {
            return Ok(());
        }
        self.cancel.check()?;
        self.refresh()
    }

    /// Whether this area shows the label. Used before every tap in a dialog.
    pub(super) fn shows(&mut self, region: NormRect, label: &str) -> Result<bool, String> {
        let rows = self.cv.ocr_region(Some(self.frame), region)?;
        Ok(rows
            .fragments
            .iter()
            .any(|f| f.ocr_confidence >= 0.90 && f.text.trim() == label))
    }

    /// The name beside the material grid. A class suffix, as in `卫宫〔Assassin〕`,
    /// is often read as a fragment of its own. The wider area reads some names better,
    /// as 列奥尼达一世 on 2026-12-26, but also takes in more of the page.
    pub(super) fn servant_name(&mut self) -> Result<String, String> {
        for area in [rect(816, 204, 945, 239), rect(807, 195, 959, 248)] {
            let rows = self.cv.ocr_region(Some(self.frame), area)?;
            if let Some(name) = one_line(area, rows.fragments) {
                return Ok(name);
            }
        }
        Err("未能读出素材页右侧的从者名字，请核对画面后重试".into())
    }

    pub(super) fn labelled(&mut self, text: &str) -> Result<Option<Point>, String> {
        super::target::label(self.cv, self.frame, text)
    }

    pub(super) fn maybe_number(&mut self, region: NormRect) -> Result<Option<u64>, String> {
        number_in(self.cv, self.frame, region)
    }

    /// The EXP to the next level on the page where embers are picked.
    fn remaining(&mut self, level: u32) -> Result<u64, String> {
        remaining_in(
            self.cv,
            self.frame,
            [rect(840, 326, 952, 366), rect(780, 326, 952, 366)],
            947. / 960.,
            level,
        )?
        .ok_or_else(|| "未能核对素材页的升级剩余经验".into())
    }

    pub(super) fn number(&mut self, region: NormRect) -> Result<u64, String> {
        number_in(self.cv, self.frame, region)?.ok_or_else(|| "未能核对游戏中的数量".into())
    }

    fn count(&mut self) -> Result<usize, String> {
        let s = self.text(rect(414, 76, 497, 119))?;
        s.strip_suffix("/20")
            .and_then(|v| v.trim().parse().ok())
            .filter(|n| *n <= 20)
            .ok_or_else(|| "未识别已选素材数量".into())
    }

    fn wait_selected(&mut self, before: usize, previous_exp: u64) -> Result<u64, String> {
        const PICKED: Patience = Patience {
            time: Duration::from_secs(5),
            looks: 1,
            pause: Duration::from_millis(220),
        };
        self.cancel.wait(PICKED.pause);
        watch_page(PICKED, |_| {
            self.refresh()?;
            if self.find("materialGrid")?.is_none() {
                return Err("素材选择页已关闭，请核对蓝叠".into());
            }
            let count = self.count()?;
            if count != before && count != before + 1 {
                return Err("已选素材数发生变化，请核对蓝叠".into());
            }
            let mut exp = None;
            if count == before + 1 {
                exp = number_in(self.cv, self.frame, rect(851, 306, 947, 338))?;
            }
            Ok(Look::from_reading(exp.filter(|&exp| exp > previous_exp).ok_or_else(|| {
                "点选后未能核对素材数及新增经验，请查看蓝叠".into()
            })))
        })
    }

    pub(super) fn cards(&mut self, area: &str) -> Result<EmberCardView, String> {
        Ok(self.cv.find_ember_materials(self.frame, area)?)
    }
}

const UNUSED_NOTICE: NormRect = NormRect { x: 0.2, y: 0.13, w: 0.6, h: 0.14 };
const UNUSED_CLOSE: NormRect = NormRect { x: 0.42, y: 0.735, w: 0.16, h: 0.095 };

/// `由于大成功或极大成功导致经验值溢出，以下QP与素材并未使用。`
fn unused_notice(rows: &[OcrFragment]) -> bool {
    let text: String = rows
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.trim())
        .collect();
    text.contains("经验值溢出") && text.contains("并未使用")
}

const HELD_QP: NormRect = NormRect { x: 516. / 960., y: 503. / 540., w: 147. / 960., h: 31. / 540. };
const TRAY_PRICE: NormRect = NormRect { x: 548. / 960., y: 469. / 540., w: 113. / 960., h: 33. / 540. };
/// 自动配置ON above 推荐选择.
const AUTOFILL: NormRect = NormRect { x: 0.80, y: 0.18, w: 0.10, h: 0.07 };
/// 请点击游戏界面 on the result, and an empty spot everywhere else on the way.
const RESULT_PROMPT: Point = Point::new(0.498, 0.936);

const CLEAR_MATERIALS: Point = Point::new(1843. / 1920., 250. / 1080.);

/// Repeats a press only while its button is still showing, at most three times.
fn press_until<C>(
    game: &mut C,
    mut press: impl FnMut(&mut C) -> Result<(), String>,
    mut arrived: impl FnMut(&mut C) -> bool,
    mut still_there: impl FnMut(&mut C) -> Result<bool, String>,
) -> Result<(), String> {
    for _ in 0..3 {
        press(game)?;
        if arrived(game) || !still_there(game)? {
            break;
        }
    }
    Ok(())
}

/// The dot in a name like `巴沙洛缪·罗伯茨` is not read every time.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    let letters = |name: &str| -> String {
        name.chars().filter(|c| !matches!(c, '·' | '・' | '•' | '.' | ' ')).collect()
    };
    letters(a) == letters(b)
}

/// Joins the fragments on the area's middle line from left to right. None if one
/// is uncertain or two overlap, as then they are not parts of a single line.
fn one_line(area: NormRect, mut parts: Vec<OcrFragment>) -> Option<String> {
    let middle = area.y + area.h / 2.;
    parts.retain(|f| (f.region.y + f.region.h / 2. - middle).abs() < 0.016);
    parts.sort_by(|a, b| a.region.x.total_cmp(&b.region.x));
    let apart = |w: &[OcrFragment]| {
        let (a, b) = (w[0].region, w[1].region);
        b.x + b.w / 2. > a.x + a.w && a.x + a.w / 2. < b.x
    };
    let sure = parts.iter().all(|f| f.ocr_confidence >= 0.90);
    (sure && parts.windows(2).all(apart))
        .then(|| parts.iter().map(|f| f.text.trim()).collect::<String>().replace('奧', "奥"))
        .filter(|name| !name.is_empty())
}

pub(super) fn rect(x: u32, y: u32, r: u32, b: u32) -> NormRect {
    NormRect {
        x: x as f64 / 960.,
        y: y as f64 / 540.,
        w: (r - x) as f64 / 960.,
        h: (b - y) as f64 / 540.,
    }
}

pub(super) fn same_portrait(first: &[u8], second: &[u8]) -> bool {
    first.len() == 360
        && second.len() == 360
        && first
            .iter()
            .zip(second)
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .sum::<u32>()
            <= 360 * 4
}

fn same_badges(first: &[Vec<u8>], second: &[Vec<u8>]) -> bool {
    !first.is_empty()
        && first.len() == second.len()
        && first.iter().zip(second).all(|(a, b)| {
            a.len() == 144
                && b.len() == 144
                && a.iter()
                    .zip(b)
                    .map(|(p, q)| u32::from(p.abs_diff(*q)))
                    .sum::<u32>()
                    <= 144 * 8
        })
}

fn matches_batch(view: &EmberCardView, expected: &[u8], tray: bool) -> bool {
    let mut actual: Vec<_> = view.cards.iter().map(|c| c.stars).collect();
    actual.sort_unstable();
    !expected.is_empty()
        && expected.len() <= 20
        && actual == expected
        && (!tray || view.empty == Some(20 - expected.len()))
}

/// `look` says None while something is left to clear. Three rounds are enough for a
/// tray that the game fills once more, and end a page that never becomes right.
fn clear_between<C, T>(
    game: &mut C,
    mut clear: impl FnMut(&mut C) -> Result<(), String>,
    mut look: impl FnMut(&mut C) -> Result<Option<T>, String>,
) -> Result<Option<T>, String> {
    let mut last = Ok(None);
    for _ in 0..3 {
        last = clear(game).and_then(|()| look(game));
        if matches!(last, Ok(Some(_))) {
            break;
        }
    }
    last
}

/// The badges once two readings in a row agree. On 2026-12-27 they were recorded
/// while the page was still fading in, and the same cards then passed for others.
fn steady(last: &mut Steady<Vec<Vec<u8>>>, now: Vec<Vec<u8>>) -> Option<Vec<Vec<u8>>> {
    match last.accept(now, |a, b| same_badges(a, b), "") {
        Look::Seen(badges) => Some(badges),
        Look::NotYet(_) => None,
    }
}

fn verify_tray(menu: &mut Menu, batch: &EmberBatch) -> Result<Vec<Vec<u8>>, String> {
    let mut last = Steady::default();
    menu.matching(|menu| {
        let seen = tray_of(menu, batch);
        proven_badges(&mut last, &batch.badges, seen)
    })?
    .ok_or_else(|| "强化对象、素材或 QP 已变化，请重新准备本批".into())
}

fn proven_badges(
    last: &mut Steady<Vec<Vec<u8>>>,
    recorded: &[Vec<u8>],
    seen: Result<Option<Vec<Vec<u8>>>, String>,
) -> Result<Option<Vec<Vec<u8>>>, String> {
    match seen {
        // Once recorded, a single look that agrees with the record is enough.
        Ok(Some(badges)) if !recorded.is_empty() => {
            Ok(same_badges(recorded, &badges).then_some(badges))
        }
        Ok(Some(badges)) => Ok(steady(last, badges)),
        // Two equal readings count only with nothing unreadable between them.
        other => {
            last.forget();
            other
        }
    }
}

/// The badges in the tray if servant, cards and price are those of the batch.
fn tray_of(menu: &mut Menu, batch: &EmberBatch) -> Result<Option<Vec<Vec<u8>>>, String> {
    let target = selected_level(menu.cv, menu.frame)?;
    let view = menu.cards("tray")?;
    let same = (target.current, target.cap, target.remaining)
        == (batch.current, batch.cap, Some(batch.remaining))
        && same_portrait(&view.portrait, &batch.portrait)
        && matches_batch(&view, &batch.stars, true)
        && menu.number(TRAY_PRICE)? == batch.qp;
    Ok(same.then(|| view.cards.into_iter().map(|c| c.badge).collect()))
}

const RECOMMEND: NormRect = NormRect { x: 0.80, y: 0.21, w: 0.10, h: 0.055 };
const RECOMMEND_TITLE: NormRect = NormRect { x: 0.40, y: 0.06, w: 0.20, h: 0.09 };
const RECOMMEND_CLOSE: NormRect = NormRect { x: 0.24, y: 0.82, w: 0.21, h: 0.12 };
const RECOMMEND_RUN: NormRect = NormRect { x: 0.55, y: 0.82, w: 0.21, h: 0.12 };
const FIRST_MATERIAL: Point = Point::new(650. / 1920., 350. / 1080.);

struct Recommended<'a> {
    level: &'a SelectedServantLevel,
    remaining: u64,
    goal: u32,
    need: u64,
    tier: u8,
    max_cards: usize,
    portrait: &'a [u8],
}

/// The game's own choice serves only if it is what the search would have taken:
/// embers of one allowed star count, and no card more than the goal needs.
fn usable_choice(view: &EmberCardView, tier: u8, max_cards: usize) -> bool {
    let count = view.cards.len();
    (1..=max_cards.clamp(1, 20)).contains(&count)
        && view.empty == Some(20 - count)
        && view.cards.iter().all(|c| c.stars == tier)
}
/// Whether one card less would do. Cards of the servant's class give a fifth more
/// than others. In a mixed batch the smallest one counts.
fn overshoots(experience: u64, cards: usize, need: u64, tier: u8) -> bool {
    let base = 3u64.pow(u32::from(tier) - 1) * 1000;
    let each = experience / cards.max(1) as u64;
    let alike = experience % cards.max(1) as u64 == 0
        && [base, base * 6 / 5, base * 2, base * 12 / 5].contains(&each);
    let smallest = if alike { each } else { base };
    experience.saturating_sub(smallest) >= need
}

/// Takes the embers through 推荐选择 instead of paging through the whole inventory.
/// The player's filters in that dialog stay as they are. None leaves an empty tray
/// for the search by hand. Nothing is spent.
fn recommended_batch(m: &mut Menu, wanted: &Recommended) -> Result<Option<EmberBatch>, String> {
    let offered = m.settled(|m| {
        let shown = m.shows(RECOMMEND, "推荐选择")?;
        shown.then_some(()).ok_or_else(|| "未识别「推荐选择」".into())
    });
    if offered.is_err() {
        m.cancel.check()?;
        return Ok(None);
    }
    let centre = |r: NormRect| Point::new(r.x + r.w / 2., r.y + r.h / 2.);
    m.tap(centre(RECOMMEND))?;
    let mut opened = false;
    for _ in 0..12 {
        m.cancel.wait(Duration::from_millis(250));
        m.refresh()?;
        if m.shows(RECOMMEND_TITLE, "推荐素材选择")? && m.shows(RECOMMEND_RUN, "执行")? {
            opened = true;
            break;
        }
    }
    if !opened {
        // Still on the page, or on something that must not be tapped through.
        m.wait("variants.main.detect", 2)?;
        return Ok(None);
    }
    m.tap(centre(RECOMMEND_RUN))?;
    let mut view = None;
    for _ in 0..16 {
        m.cancel.wait(Duration::from_millis(250));
        m.refresh()?;
        if m.shows(RECOMMEND_TITLE, "推荐素材选择")? || m.find("variants.main.detect")?.is_none() {
            continue;
        }
        let now = m.cards("tray")?;
        // The cards fade in. Take them once two readings agree.
        let count = now.cards.len();
        if count > 0
            && now.empty == Some(20 - count)
            && view.as_ref().is_some_and(|v: &EmberCardView| v.cards.len() == count)
        {
            view = Some(now);
            break;
        }
        view = Some(now);
    }
    // The filters may match nothing, and the dialog then stays open.
    if m.shows(RECOMMEND_TITLE, "推荐素材选择")? {
        if !m.shows(RECOMMEND_CLOSE, "关闭")? {
            return Err("推荐素材选择未能关闭，请在游戏里核对".into());
        }
        m.tap(centre(RECOMMEND_CLOSE))?;
        m.wait("variants.main.detect", 6)?;
    }
    let Some(view) = view.filter(|v| {
        usable_choice(v, wanted.tier, wanted.max_cards) && same_portrait(&v.portrait, wanted.portrait)
    }) else {
        m.clear_autofill(|| false)?;
        return Ok(None);
    };
    let count = view.cards.len();
    m.tap(FIRST_MATERIAL)?;
    m.wait("materialGrid", 6)?;
    let (servant, experience, qp) = m.settled(|m| {
        if m.count()? != count {
            return Err("素材选择页的数量与强化栏不符，请核对".into());
        }
        if m.remaining(wanted.level.current)? != wanted.remaining {
            return Err("强化对象或经验已变化，请核对蓝叠".into());
        }
        Ok((
            m.servant_name()?,
            m.number(rect(851, 306, 947, 338))?,
            m.number(rect(853, 245, 947, 274))?,
        ))
    })?;
    m.follow("materialDone", "variants.main.detect")?;
    if overshoots(experience, count, wanted.need, wanted.tier) {
        m.clear_autofill(|| false)?;
        return Ok(None);
    }
    let mut batch = EmberBatch {
        servant,
        current: wanted.level.current,
        cap: wanted.level.cap,
        remaining: wanted.remaining,
        goal: wanted.goal,
        experience,
        qp,
        stars: vec![wanted.tier; count],
        portrait: wanted.portrait.to_vec(),
        badges: Vec::new(),
    };
    batch.badges = verify_tray(m, &batch)?;
    Ok(Some(batch))
}

#[tauri::command]
pub(crate) async fn prepare_cn_ember_batch(
    app: crate::ProfileApp,
    goal: u32,
) -> Result<EmberBatch, String> {
    prepare_cn_ember_batch_limited(app, goal, 20)
        .await?
        .ok_or_else(|| "库存中没有四、五星种火，请先补充".into())
}

pub(crate) async fn prepare_cn_ember_batch_limited(
    app: crate::ProfileApp,
    goal: u32,
    max_cards: usize,
) -> Result<Option<EmberBatch>, String> {
    prepare_batch(app, goal, max_cards, None).await
}

#[derive(Clone)]
pub(crate) struct InventorySelection {
    pub serial: String,
    pub preserve_five_star: bool,
    pub cancelled: std::sync::Arc<AtomicBool>,
}

// Check every class, not just the visible page. A five-star card is eligible
// only when every four-star cell has been read and accounted for.
pub(super) fn inventory_tier(
    rows: &[[Option<u32>; 5]; 8],
    preserve_five_star: bool,
) -> Result<Option<(u8, u64)>, String> {
    let count = |column: usize| {
        rows.iter()
            .try_fold(0u64, |sum, row| row[column].map(|v| sum + u64::from(v)))
    };
    let four = count(1).ok_or("四星种火库存未能核实，不会改用五星")?;
    if four != 0 {
        return Ok(Some((4, four)));
    }
    if preserve_five_star {
        return Ok(None);
    }
    let five = count(0).ok_or("五星种火库存未能核实")?;
    Ok((five != 0).then_some((5, five)))
}

pub(crate) async fn prepare_inventory_batch(
    app: crate::ProfileApp,
    goal: u32,
    policy: InventorySelection,
) -> Result<Option<EmberBatch>, String> {
    prepare_batch(app, goal, 20, Some(policy)).await
}

async fn prepare_batch(
    app: crate::ProfileApp,
    goal: u32,
    max_cards: usize,
    policy: Option<InventorySelection>,
) -> Result<Option<EmberBatch>, String> {
    let app_for_stock = app.clone();
    let stop = policy.as_ref().map(|p| p.cancelled.clone());
    with_cn_menu_linked(app, stop, move |cv, frame, device, cancel| {
        if policy
            .as_ref()
            .is_some_and(|p| device.serial() != Some(&p.serial))
        {
            return Err("强化设备已变化，请重新核对".into());
        }
        let mut m = Menu::new(cv, frame, device, cancel)?;
        let (level, remaining, tray) = m.settled(|m| {
            let level = selected_level(m.cv, frame)?;
            // At its cap a servant has nothing left, which the check below reports.
            let remaining = level.remaining.ok_or("请先核对从者的距升级 EXP")?;
            let tray = m.cards("tray")?;
            if tray.empty != Some(20) {
                return Err("强化栏已有素材，请先处理当前选择".into());
            }
            Ok((level, remaining, tray))
        })?;
        if goal <= level.current || goal > level.cap {
            return Err(format!(
                "请选择高于 {} 且不超过当前上限 {} 的等级",
                level.current, level.cap
            ));
        }
        let need = super::super::plan_cn_embers(
            level.current,
            goal,
            Some(remaining),
            5,
            true,
            0,
            None,
            None,
        )?
        .experience;
        let stock = read_stock(&app_for_stock, m.cv, frame, device, cancel)?;
        let (tier, available) = if let Some(p) = &policy {
            let Some((tier, count)) = inventory_tier(&stock.rows, p.preserve_five_star)? else {
                return Ok(None);
            };
            (Some(tier), Some(count))
        } else {
            (
                None,
                stock
                    .rows
                    .iter()
                    .flat_map(|row| row[..2].iter().copied())
                    .try_fold(0u64, |acc, n| n.map(|v| acc + u64::from(v))),
            )
        };
        let eligible = |card: &crate::screen::EmberCard| {
            !card.selected
                && matches!(card.stars, 4 | 5)
                && tier.is_none_or(|rarity| card.stars == rarity)
        };
        if available == Some(0) {
            return Ok(None);
        }
        m.refresh()?;
        m.settled(|m| {
            if !same_portrait(&tray.portrait, &m.cards("tray")?.portrait)
                || m.find("targetSelected")?.is_none()
            {
                return Err("所选从者已变化，请重试".into());
            }
            Ok(())
        })?;
        if let Some(tier) = tier {
            let wanted = Recommended {
                level: &level,
                remaining,
                goal,
                need,
                tier,
                max_cards,
                portrait: &tray.portrait,
            };
            if let Some(batch) = recommended_batch(&mut m, &wanted)? {
                return Ok(Some(batch));
            }
        }
        m.tap_element("emptyMaterial")?;
        m.wait("materialGrid", 6)?;
        m.settled(|m| match m.count()? {
            0 => Ok(()),
            _ => Err("素材选择页已有勾选，请先核对".into()),
        })?;
        // Only large cards are recognized. Changing the size returns to the top.
        super::target::show_large_cards(m.cv, frame, device, cancel, "materialGrid")?;
        m.refresh()?;
        let servant = m.settled(|m| m.servant_name())?;
        let mut stars = Vec::new();
        let mut xp = 0;
        let mut last_scroll = None;
        loop {
            m.refresh()?;
            if m.find("materialGrid")?.is_none() || m.count()? != stars.len() {
                return Err("游戏页面或素材数已变化，请核对选择".into());
            }
            if xp >= need
                || stars.len() == max_cards.clamp(1, 20)
                || available == Some(stars.len() as u64)
            {
                break;
            }
            let mut view = m.cards("list")?;
            while !view.cards.iter().any(eligible) {
                if view.scroll.is_none() || view.scroll == last_scroll {
                    break;
                }
                last_scroll = view.scroll;
                m.cancel.check()?;
                crate::touch::swipe_settled_with_cv(
                    m.device,
                    m.cv,
                    m.size,
                    Point::new(0.45, 0.83).to_physical(m.size.0, m.size.1),
                    Point::new(0.45, 0.43).to_physical(m.size.0, m.size.1),
                    380,
                    220,
                )?;
                m.cancel.wait(Duration::from_millis(470));
                m.refresh()?;
                if m.find("materialGrid")?.is_none() || m.count()? != stars.len() {
                    return Err("翻页后未识别到原来的素材选择页".into());
                }
                view = m.cards("list")?;
            }
            let Some(card) = view
                .cards
                .iter()
                .filter(|c| eligible(c))
                .max_by_key(|c| c.stars)
            else {
                break;
            };
            m.tap(card.point)?;
            xp = m.wait_selected(stars.len(), xp)?;
            stars.push(card.stars);
        }
        if stars.is_empty() {
            return Err(match tier {
                Some(4) => "有四星种火但列表未能核对，请检查筛选和锁定状态，未使用五星",
                Some(5) => "有五星种火但列表未能核对，请检查筛选和锁定状态",
                _ => "当前筛选中没有识别到可用的四、五星种火",
            }
            .into());
        }
        let qp = m.settled(|m| {
            if !same_name(&m.servant_name()?, &servant) || m.remaining(level.current)? != remaining
            {
                return Err("强化对象或经验已变化，请核对蓝叠".into());
            }
            m.number(rect(853, 245, 947, 274))
        })?;
        stars.sort_unstable();
        let mut batch = EmberBatch {
            servant,
            current: level.current,
            cap: level.cap,
            remaining,
            goal,
            experience: xp,
            qp,
            stars,
            portrait: tray.portrait,
            badges: Vec::new(),
        };
        m.tap_element("materialDone")?;
        m.wait("variants.main.detect", 6)?;
        batch.badges = verify_tray(&mut m, &batch)?;
        Ok(Some(batch))
    })
    .await
}

#[tauri::command]
pub(crate) async fn apply_cn_ember_batch(
    app: crate::ProfileApp,
    batch: EmberBatch,
) -> Result<String, String> {
    apply_cn_ember_batch_cancellable(
        app,
        batch,
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    )
    .await
}

pub(crate) async fn apply_cn_ember_batch_cancellable(
    app: crate::ProfileApp,
    batch: EmberBatch,
    stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<String, String> {
    apply_verified_batch(app, batch, stopped, None, Default::default()).await
}

const QP_UNREADABLE: &str = "未能核实当前持有的 QP，未提交强化";

pub(crate) fn check_balance(held: u64, price: u64, reserve: u64) -> Result<(), String> {
    if price == 0 || !held.checked_sub(price).is_some_and(|left| left >= reserve) {
        return Err(format!(
            "本批需要 {price} QP，持有 {held} QP，无法保留 {reserve} QP，已暂停强化"
        ));
    }
    Ok(())
}

/// The same servant and cards as in the batch that has been read, by their pictures.
/// Nothing is tapped in between, so the numbers are not read again.
fn unchanged(menu: &mut Menu, batch: &EmberBatch) -> Result<(), String> {
    menu.settled(|menu| {
        let view = menu.cards("tray")?;
        let same = menu.on_page()?
            && same_portrait(&view.portrait, &batch.portrait)
            && matches_batch(&view, &batch.stars, true)
            && same_badges(
                &batch.badges,
                &view.cards.into_iter().map(|c| c.badge).collect::<Vec<_>>(),
            );
        same.then_some(())
            .ok_or_else(|| "强化对象或素材已变化，请重新准备本批".into())
    })
}

pub(crate) async fn verify_inventory_balance(
    app: crate::ProfileApp,
    batch: EmberBatch,
    serial: String,
    reserve: u64,
    stopped: std::sync::Arc<AtomicBool>,
) -> Result<u64, String> {
    with_cn_menu_linked(app, Some(stopped), move |cv, frame, device, cancel| {
        if device.serial() != Some(&serial) {
            return Err("强化设备已变化".into());
        }
        let mut menu = Menu::new(cv, frame, device, cancel)?;
        unchanged(&mut menu, &batch)?;
        let held = menu
            .settled(|m| m.number(HELD_QP))
            .map_err(|_| QP_UNREADABLE)?;
        check_balance(held, batch.qp, reserve)?;
        Ok(held)
    })
    .await
}

/// A persisted inventory intent must match this very device and balance at
/// the last tray check. The ordinary standalone enhancement keeps its adapter.
/// `sent` is set right before the tap that spends the batch.
pub(crate) async fn apply_verified_batch(
    app: crate::ProfileApp,
    batch: EmberBatch,
    stopped: std::sync::Arc<AtomicBool>,
    serial: Option<String>,
    sent: std::sync::Arc<AtomicBool>,
) -> Result<String, String> {
    with_cn_menu_linked(
        app,
        Some(stopped.clone()),
        move |cv, frame, device, cancel| {
            let mut m = Menu::new(cv, frame, device, cancel)?;
            let settles = serial.is_none();
            if let Some(serial) = serial {
                if device.serial() != Some(&serial) {
                    return Err("设备已变化，未提交强化".into());
                }
                unchanged(&mut m, &batch)?;
            } else {
                // The player has looked at this batch, for any length of time.
                verify_tray(&mut m, &batch)?;
            }
            m.tap_element("startSynthesis")?;
            m.wait("synthesisQuestion", 6)?;
            // The dialog fades in as well. Both the price and the cards must match.
            m.matching(|m| {
                let Some(cost) = m.find("synthesisCost")? else {
                    return Ok(None);
                };
                let price = m.number(NormRect {
                    x: cost.x + 0.08,
                    y: cost.y - 0.034,
                    w: 0.17,
                    h: 0.068,
            })?;
                    let same = price == batch.qp
                        && matches_batch(&m.cards("confirmation")?, &batch.stars, false);
                    Ok(same.then_some(()))
                })?
            .ok_or("最终确认页中的素材或 QP 与预览不符，请手动核对")?;
            m.refresh()?;
            m.settled(|m| {
                if m.find("synthesisQuestion")?.is_none()
                    || !matches_batch(&m.cards("confirmation")?, &batch.stars, false)
                {
                    return Err("确认页已变化，请在游戏内核对".into());
                }
                Ok(())
            })?;
            if stopped.load(std::sync::atomic::Ordering::SeqCst) {
                return Err("强化已停止".into());
            }
            let approve = m.pulsing("approveSynthesis")?;
            m.tap_marking(approve, || sent.store(true, std::sync::atomic::Ordering::SeqCst))?;
            let unread = "已发送一次强化确认，未读到结果，请直接查看游戏";
            m.animation_begins(45, |m| Ok(m.find("detect")?.is_some()))
                .map_err(|_| unread)?;
            // A task with a receipt reads the result by itself. Everyone else is told
            // that the batch is done, so the page has to be back first.
            if settles {
                m.leave_result(|| stopped.load(std::sync::atomic::Ordering::SeqCst))
                    .map_err(|_| unread)?;
            }
            Ok(format!(
                "已在游戏结果页确认「{}」本批强化完成",
                batch.servant
            ))
        },
    )
    .await
}

/// The servant after a batch, and what the batch took if the caller asked for it.
pub(crate) struct EmberReadback {
    pub(crate) target: EmberTarget,
    pub(crate) spent: Option<(u64, u64)>,
    pub(crate) ready: Option<ReadyBatch>,
}

/// The next batch, which 自动配置 has already put into the tray.
#[derive(Clone)]
pub(crate) struct ReadyBatch {
    pub(crate) batch: EmberBatch,
    pub(crate) held: u64,
}

/// What the game has filled in may be used if it is of the star count that the stock
/// allowed for the last batch, costs the same for each card, and has none too many.
/// `need` is the EXP to the goal. Anything else is left to a full selection.
fn follows(sent: &EmberBatch, cards: &EmberCardView, price: u64, need: u64) -> Option<u64> {
    let count = cards.cards.len();
    let tier = *sent.stars.first()?;
    let badges: Vec<_> = cards.cards.iter().map(|c| &c.badge).collect();
    if !usable_choice(cards, tier, 20) || price != sent.qp / sent.stars.len() as u64 * count as u64 {
        return None;
    }
    let base = 3u64.pow(u32::from(tier) - 1) * 1000;
    let first = sent.badges.first()?;
    let like_first = |badge: &Vec<u8>| {
        same_badges(std::slice::from_ref(first), std::slice::from_ref(badge))
    };
    // Cards of one class are worth the same as those of the last batch.
    let each = sent.experience / sent.stars.len() as u64;
    let alike = sent.badges.iter().all(like_first) && badges.iter().all(|b| like_first(b));
    let known = alike && each >= base;
    // At most: the servant's class during an event with double EXP.
    let most = if known { each } else { base * 12 / 5 };
    ((count as u64 - 1) * most < need).then_some(if known { each * count as u64 } else { 1 })
}

/// What a batch should cost, to compare with the balance afterwards.
#[derive(Clone, Copy)]
pub(crate) struct Payment {
    pub(crate) held: u64,
    pub(crate) cards: u64,
    pub(crate) qp: u64,
}

impl Payment {
    /// Cards and QP by the balance. Only a servant that has reached its cap gives
    /// unused embers back. Any other difference was misread.
    pub(crate) fn spent(&self, held_after: u64, at_cap: bool) -> Option<(u64, u64)> {
        let each = self.qp / self.cards.max(1);
        let qp = self.held.checked_sub(held_after)?;
        if qp == self.qp {
            return Some((self.cards, qp));
        }
        (at_cap && each > 0 && qp > 0 && qp < self.qp && qp % each == 0).then(|| (qp / each, qp))
    }
}

/// Return from the confirmed result and read actual level/EXP, including great success.
pub(crate) async fn read_cn_ember_after_batch(
    app: crate::ProfileApp,
    previous: EmberTarget,
    goal: u32,
    paid: Option<(Payment, EmberBatch)>,
    stop: std::sync::Arc<AtomicBool>,
) -> Result<EmberReadback, String> {
    let expected = previous.clone();
    let stopping = stop.clone();
    let next = with_cn_menu(app.clone(), move |cv, frame, device, cancel| {
        let mut m = Menu::new(cv, frame, device, cancel)?;
        // A batch that was spent is still read after a stop, but nothing is tapped then.
        let stopped = || stop.load(std::sync::atomic::Ordering::SeqCst);
        // The prompt blinks, so one reading without it does not mean the page is gone.
        m.leave_result(stopped)?;
        // 自动配置 fills the tray by itself. Its cards fade in with the page.
        let mut filled = None;
        if paid.is_some() {
            let mut last = Steady::default();
            for _ in 0..10 {
                m.cancel.wait(Duration::from_millis(150));
                m.refresh()?;
                let view = m.cards("tray")?;
                let badges: Vec<_> = view.cards.iter().map(|c| c.badge.clone()).collect();
                if badges.is_empty() {
                    last.forget();
                } else if let Some(badges) = steady(&mut last, badges) {
                    filled = Some(badges);
                    break;
                }
            }
        }
        let read = |m: &mut Menu| {
            let level = selected_level(m.cv, frame)?;
            let view = m.cards("tray")?;
            if !same_portrait(&view.portrait, &expected.portrait) {
                return Ok(None);
            }
            let remaining = if level.current >= level.cap {
                Some(0)
            } else {
                level.remaining
            };
            let hp = number_in(m.cv, frame, rect(170, 498, 260, 528))?;
            let attack = number_in(m.cv, frame, rect(490, 391, 606, 418))?;
            let (Some(remaining), Some(_), Some(_)) = (remaining, hp, attack) else {
                return Ok(None);
            };
            let mut next = expected.clone();
            next.current = level.current;
            next.cap = level.cap;
            next.remaining = remaining;
            next.hp = hp;
            next.attack = attack;
            let mut read = EmberReadback {
                target: next,
                spent: None,
                ready: None,
            };
            let Some((payment, sent)) = &paid else {
                return Ok(Some(read));
            };
            let next = &read.target;
            let Some(held) = m.maybe_number(HELD_QP)? else {
                return Ok(None);
            };
            read.spent = payment.spent(held, next.current >= next.cap);
            if read.spent.is_none() {
                return Ok(None);
            }
            // A new level changes the price and the card in the list.
            let same_level = (next.current, next.cap) == (expected.current, expected.cap);
            let badges = view.cards.iter().map(|c| c.badge.clone()).collect::<Vec<_>>();
            let steady = filled.as_ref().is_some_and(|f| same_badges(f, &badges));
            if same_level && steady && next.current < goal && !stopped() {
                let need = super::super::plan_cn_embers(
                    next.current, goal, Some(next.remaining), 5, true, 0, None, None,
                )?
                .experience;
                let price = m.maybe_number(TRAY_PRICE)?.unwrap_or(0);
                if let Some(experience) = follows(sent, &view, price, need) {
                    read.ready = Some(ReadyBatch {
                        batch: EmberBatch {
                            remaining: next.remaining,
                            goal,
                            experience,
                            qp: price,
                            stars: vec![sent.stars[0]; badges.len()],
                            badges,
                            ..sent.clone()
                        },
                        held,
                    });
                }
            }
            Ok(Some(read))
        };
        let next = match filled {
            Some(_) => m.matching(read)?,
            None => m.matching_cleared(stopped, read)?,
        }
        .ok_or("强化后的从者、素材栏或 QP 未能核对，请查看游戏结果")?;
        if next.ready.is_none() && !stopped() {
            m.clear_autofill(stopped)?;
        }
        Ok(next)
    })
    .await?;
    let stopped = || stopping.load(std::sync::atomic::Ordering::SeqCst);
    let (now, spent) = (&next.target, next.spent);
    // The recorded card shows the level, so it stays right until that changes.
    if next.ready.is_some() || stopped() || now.current >= goal || now.current >= now.cap {
        return Ok(next);
    }
    // Level text and stats are part of the identity used when returning from
    // another farming round, so renew them after this verified enhancement.
    let captured = match super::target::capture_linked(app, Some(stopping.clone())).await {
        // The batch itself has been verified above.
        Err(_) if stopped() => return Ok(next),
        result => result?,
    };
    if !same_name(&captured.servant, &previous.servant)
        || captured.serial != previous.serial
        || captured.current != now.current
        || captured.remaining != now.remaining
        || !same_portrait(&captured.portrait, &previous.portrait)
    {
        return Err("强化后的对象已变化，停止后续投喂".into());
    }
    Ok(EmberReadback {
        target: captured,
        spent,
        ready: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::EmberCard;
    #[test]
    fn a_batch_from_the_game_is_used_only_if_it_is_what_would_be_chosen() {
        let tray = |stars: &[u8], light: u8| -> EmberCardView {
            serde_json::from_value(serde_json::json!({
                "cards": stars.iter().map(|s| serde_json::json!({"point": {"x": 0.4, "y": 0.4},
                    "stars": s, "selected": false, "badge": vec![light; 144]})).collect::<Vec<_>>(),
                "empty": 20 - stars.len(), "portrait": Vec::<u8>::new()}))
            .unwrap()
        };
        let sent = EmberBatch {
            servant: "埃列什基伽勒".into(),
            current: 112,
            cap: 114,
            remaining: 12_535_500,
            goal: 114,
            experience: 1_944_000,
            qp: 411_600,
            stars: vec![5; 20],
            portrait: vec![],
            badges: vec![vec![90; 144]; 20],
        };
        let full = [5u8; 20];
        assert_eq!(follows(&sent, &tray(&full, 90), 411_600, 10_591_500), Some(1_944_000));
        // Three cards, as at the end of the stock.
        assert_eq!(follows(&sent, &tray(&[5; 3], 90), 61_740, 10_591_500), Some(291_600));
        // Another price, another star count, or mixed stars.
        assert_eq!(follows(&sent, &tray(&full, 90), 408_000, 10_591_500), None);
        assert_eq!(follows(&sent, &tray(&[4; 20], 90), 411_600, 10_591_500), None);
        assert_eq!(follows(&sent, &tray(&[4, 5], 90), 41_160, 10_591_500), None);
        assert_eq!(follows(&sent, &tray(&[], 90), 0, 10_591_500), None);
        // 19 cards would do: 19 * 97,200 = 1,846,800.
        assert_eq!(follows(&sent, &tray(&full, 90), 411_600, 1_846_800), None);
        assert!(follows(&sent, &tray(&full, 90), 411_600, 1_846_801).is_some());
        // Cards of other classes are worth an unknown amount, so near the goal they
        // are chosen by hand. That stays so for the batches after them.
        assert_eq!(follows(&sent, &tray(&full, 200), 411_600, 1_900_000), None);
        assert_eq!(follows(&sent, &tray(&full, 200), 411_600, 10_591_500), Some(1));
        let unknown = EmberBatch { experience: 1, ..sent };
        assert_eq!(follows(&unknown, &tray(&full, 90), 411_600, 1_900_000), None);
    }

    #[test]
    fn badges_are_recorded_only_after_the_page_has_faded_in() {
        let page = |light: u8| vec![vec![light; 144]; 20];
        let mut last = Steady::default();
        let mut seen = [40, 90, 150, 200, 203].map(page).into_iter();
        let badges = seen.find_map(|now| steady(&mut last, now)).unwrap();
        assert_eq!(badges, page(203));
        // Other cards are still noticed.
        assert!(!same_badges(&badges, &page(150)));
        assert!(steady(&mut Steady::default(), page(200)).is_none());
    }

    #[test]
    fn a_tray_filled_after_the_clearing_is_cleared_once_more() {
        // Cards per round that the game puts in between the clearing and the look.
        let run = |late: [u32; 3], clear_fails: bool| {
            let (mut tray, mut round) = (4, 0);
            let seen = clear_between(
                &mut (&mut tray, &mut round),
                |(tray, round)| {
                    **round += 1;
                    if clear_fails && **round == 1 {
                        return Err("未能清除".into());
                    }
                    **tray = 0;
                    Ok(())
                },
                |(tray, round)| {
                    **tray += late[**round - 1];
                    Ok((**tray == 0).then_some(**round))
                },
            );
            (seen, round)
        };
        assert_eq!(run([0, 0, 0], false), (Ok(Some(1)), 1));
        assert_eq!(run([5, 0, 0], false), (Ok(Some(2)), 2));
        assert_eq!(run([0, 0, 0], true), (Ok(Some(2)), 2));
        // It never reports a page that is not clear, and it ends.
        assert_eq!(run([5, 5, 5], false), (Ok(None), 3));
    }

    #[test]
    fn an_unreadable_tray_between_two_equal_ones_proves_nothing() {
        let page = || Ok(Some(vec![vec![200u8; 144]; 20]));
        for between in [Ok(None), Err("未能读清 QP".to_owned())] {
            let mut last = Steady::default();
            assert_eq!(proven_badges(&mut last, &[], page()), Ok(None));
            assert_eq!(proven_badges(&mut last, &[], between.clone()), between);
            assert_eq!(proven_badges(&mut last, &[], page()), Ok(None));
            assert!(proven_badges(&mut last, &[], page()).unwrap().is_some());
        }
        // Against the record one look is enough, and other cards never pass.
        let recorded = page().unwrap().unwrap();
        assert!(proven_badges(&mut Steady::default(), &recorded, page()).unwrap().is_some());
        let other = Ok(Some(vec![vec![90u8; 144]; 20]));
        assert_eq!(proven_badges(&mut Steady::default(), &recorded, other), Ok(None));
    }

    #[test]
    fn the_cost_of_a_batch_is_taken_from_the_balance() {
        let paid = Payment {
            held: 6_992_002_000,
            cards: 20,
            qp: 400_800,
        };
        let after = |qp: u64, at_cap| paid.spent(paid.held - qp, at_cap);
        assert_eq!(after(400_800, false), Some((20, 400_800)));
        assert_eq!(after(400_800, true), Some((20, 400_800)));
        // 2026-12-27 12:04: five embers and 100,200 QP came back at the cap.
        assert_eq!(after(300_600, true), Some((15, 300_600)));
        // Nothing comes back below the cap, so half the price was misread.
        assert_eq!(after(200_400, false), None);
        for wrong in [0, 10_020, 420_840] {
            assert_eq!(after(wrong, true), None, "{wrong}");
        }
        assert_eq!(paid.spent(paid.held + 1, true), None);
    }

    #[test]
    fn the_notice_about_unused_embers_is_recognized() {
        let row = |text: &str, sure: f64| -> OcrFragment {
            serde_json::from_value(serde_json::json!({"text": text, "ocrConfidence": sure,
                "region": {"x": 0.4, "y": 0.2, "w": 0.2, "h": 0.05}}))
            .unwrap()
        };
        // Read on 2026-12-27 12:04, five cards and 100,200 QP.
        let notice = [
            row("由于大成功或极大成功导致经验值溢出，", 1.0),
            row("以下QP与素材并未使用。", 0.94),
        ];
        assert!(unused_notice(&notice));
        assert!(!unused_notice(&notice[..1]));
        assert!(!unused_notice(&[row("是否进行强化合成？", 1.0)]));
    }

    #[test]
    fn the_games_choice_is_taken_only_if_it_matches_the_policy() {
        let view = |stars: &[u8], empty| EmberCardView {
            cards: stars
                .iter()
                .map(|&stars| EmberCard {
                    point: Point::new(0.5, 0.3),
                    stars,
                    selected: false,
                    badge: vec![88; 144],
                })
                .collect(),
            empty: Some(empty),
            portrait: vec![],
            scroll: None,
        };
        assert!(usable_choice(&view(&[5; 20], 0), 5, 20));
        assert!(usable_choice(&view(&[4; 3], 17), 4, 20));
        // Kept 5 stars, mixed cards, other materials, none, and over the limit.
        assert!(!usable_choice(&view(&[5; 20], 0), 4, 20));
        assert!(!usable_choice(&view(&[4, 5], 18), 4, 20));
        assert!(!usable_choice(&view(&[5; 18], 0), 5, 20));
        assert!(!usable_choice(&view(&[], 20), 5, 20));
        assert!(!usable_choice(&view(&[5; 20], 0), 5, 10));
        // On screen on 2026-12-27: 20 cards for 1,944,000.
        assert!(!overshoots(1_944_000, 20, 8_741_400, 5));
        assert!(!overshoots(1_944_000, 20, 1_900_000, 5));
        assert!(overshoots(1_944_000, 20, 1_846_800, 5), "19 cards are enough");
        // Lv.1 to Lv.18: the card of the own class alone is enough.
        assert!(overshoots(97_200 + 81_000, 2, 96_900, 5));
        assert!(!overshoots(97_200 + 81_000, 2, 97_300, 5));
    }

    #[test]
    fn inventory_priority_is_global_and_does_not_change_manual_batch_selection() {
        let mut stock = [[Some(0); 5]; 8];
        stock[0][0] = Some(55);
        stock[6][1] = Some(1);
        stock[3][4] = Some(100);
        assert_eq!(inventory_tier(&stock, false).unwrap(), Some((4, 1)));
        assert_eq!(inventory_tier(&stock, true).unwrap(), Some((4, 1)));
        stock[6][1] = None;
        assert!(inventory_tier(&stock, false).is_err());
        stock[6][1] = Some(0);
        assert_eq!(inventory_tier(&stock, false).unwrap(), Some((5, 55)));
        assert_eq!(inventory_tier(&stock, true).unwrap(), None);
        stock[0][0] = Some(0);
        assert_eq!(inventory_tier(&stock, false).unwrap(), None);
        assert!(check_balance(5_000_001, 1, 5_000_000).is_ok());
        assert!(check_balance(5_000_000, 1, 5_000_000).is_err());
        assert!(check_balance(10, 11, 0).is_err());
        assert!(check_balance(u64::MAX, 0, 0).is_err());
    }
    #[test]
    fn a_lost_tap_is_repeated_only_while_its_button_is_showing() {
        // (taps that get lost, whether the button stays visible) -> presses
        for (lost, showing, presses) in [(0, true, 1), (1, true, 2), (9, true, 3), (9, false, 1)] {
            let mut pressed = 0;
            press_until(
                &mut pressed,
                |n| Ok(*n += 1),
                |n| *n > lost,
                |_| Ok(showing),
            )
            .unwrap();
            assert_eq!(pressed, presses, "{lost} {showing}");
        }
        assert!(press_until(&mut (), |_| Err("操作已取消".into()), |_| true, |_| Ok(true)).is_err());
    }
    #[test]
    fn a_class_suffix_read_on_its_own_still_belongs_to_the_name() {
        let part = |text: &str, x: f64, y: f64, w: f64, sure: f64| -> OcrFragment {
            serde_json::from_value(serde_json::json!({"text":text, "ocrConfidence":sure,
                "region":{"x":x, "y":y, "w":w, "h":0.034}}))
            .unwrap()
        };
        let area = rect(816, 204, 945, 239);
        let name = |parts: Vec<OcrFragment>| one_line(area, parts);
        // As read from a report of 2026-12-26, with an emulator's key label below.
        let suffix = || part("[Assassin]", 0.879, 0.391, 0.099, 0.98);
        let key = || part("R", 0.928, 0.420, 0.009, 0.99);
        let first = |sure| part("卫宫", 0.853, 0.394, 0.032, sure);
        assert_eq!(name(vec![suffix(), key(), first(1.)]).unwrap(), "卫宫[Assassin]");
        assert_eq!(name(vec![part("玛修·基列莱特", 0.86, 0.394, 0.1, 0.99)]).unwrap(), "玛修·基列莱特");
        assert_eq!(name(vec![suffix(), first(0.7)]), None);
        assert_eq!(name(vec![suffix(), part("卫宫[Assassin]", 0.853, 0.394, 0.12, 0.99)]), None);
        assert_eq!(name(vec![part("列奧尼达一世", 0.849, 0.393, 0.092, 0.97)]).unwrap(), "列奥尼达一世");
        assert!(same_name("巴沙洛缪罗伯茨", "巴沙洛缪·罗伯茨"));
        assert!(!same_name("卫宫", "卫宫[Assassin]"));
        assert_eq!(name(vec![key()]), None);
        assert_eq!(name(vec![]), None);
    }
    #[test]
    fn unknown_or_swapped_materials_cannot_be_approved() {
        let p = Point::new(0.5, 0.3);
        let mut view = EmberCardView {
            cards: vec![EmberCard {
                point: p,
                stars: 5,
                selected: true,
                badge: vec![88; 144],
            }],
            empty: Some(19),
            portrait: vec![],
            scroll: None,
        };
        assert!(matches_batch(&view, &[5], true));
        assert!(!matches_batch(&view, &[4], true));
        view.empty = Some(18);
        assert!(!matches_batch(&view, &[5], true));
        assert!(!same_badges(&[vec![30; 144]], &[vec![210; 144]]));
        assert!(!same_portrait(&[0; 360], &[200; 360]));
        assert!(!same_portrait(&[], &[]));
    }
}
