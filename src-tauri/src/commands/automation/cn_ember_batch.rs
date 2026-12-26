//! Prepare a batch using the game's own EXP preview. Spending is a separate command.
use super::*;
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
        let end = Instant::now() + Duration::from_secs(timeout);
        loop {
            self.refresh()?;
            if let Some(point) = self.find(element)? {
                return Ok(point);
            }
            if Instant::now() >= end {
                return Err(format!("未能核对游戏画面（{element}），请查看蓝叠"));
            }
            self.cancel.wait(Duration::from_millis(240));
        }
    }

    pub(super) fn tap(&self, p: Point) -> Result<(), String> {
        // A page is drawn a moment before it takes input.
        self.cancel.wait(Duration::from_millis(200));
        self.cancel.check()?;
        crate::touch::tap_humanized_with_cv(self.device, self.cv, self.size, p)
    }

    pub(super) fn tap_element(&mut self, key: &str) -> Result<(), String> {
        let p = self
            .find(key)?
            .ok_or_else(|| format!("未识别按钮（{key}）"))?;
        self.tap(p)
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
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.cancel.wait(Duration::from_millis(220));
            self.refresh()?;
            if self.find("materialGrid")?.is_none() {
                return Err("素材选择页已关闭，请核对蓝叠".into());
            }
            let count = self.count()?;
            if count == before + 1 {
                if let Some(exp) = number_in(self.cv, self.frame, rect(851, 306, 947, 338))? {
                    if exp > previous_exp {
                        return Ok(exp);
                    }
                }
            } else if count != before {
                return Err("已选素材数发生变化，请核对蓝叠".into());
            }
            if Instant::now() >= deadline {
                return Err("点选后未能核对素材数及新增经验，请查看蓝叠".into());
            }
        }
    }

    pub(super) fn cards(&mut self, area: &str) -> Result<EmberCardView, String> {
        Ok(self.cv.find_ember_materials(self.frame, area)?)
    }
}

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

fn verify_tray(menu: &mut Menu, batch: &EmberBatch) -> Result<Vec<Vec<u8>>, String> {
    let target = selected_level(menu.cv, menu.frame)?;
    let view = menu.cards("tray")?;
    if (target.current, target.cap, target.remaining)
        != (batch.current, batch.cap, Some(batch.remaining))
        || !same_portrait(&view.portrait, &batch.portrait)
        || !matches_batch(&view, &batch.stars, true)
        || menu.number(rect(548, 469, 661, 502))? != batch.qp
    {
        return Err("强化对象、素材或 QP 已变化，请重新准备本批".into());
    }
    Ok(view.cards.into_iter().map(|c| c.badge).collect())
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
fn inventory_tier(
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
        let level = selected_level(m.cv, frame)?;
        if goal <= level.current || goal > level.cap {
            return Err(format!(
                "请选择高于 {} 且不超过当前上限 {} 的等级",
                level.current, level.cap
            ));
        }
        let remaining = level.remaining.ok_or("请先核对从者的距升级 EXP")?;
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
        let tray = m.cards("tray")?;
        if tray.empty != Some(20) {
            return Err("强化栏已有素材，请先处理当前选择".into());
        }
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
        if !same_portrait(&tray.portrait, &m.cards("tray")?.portrait)
            || m.find("targetSelected")?.is_none()
        {
            return Err("所选从者已变化，请重试".into());
        }
        m.tap_element("emptyMaterial")?;
        m.wait("materialGrid", 6)?;
        if m.count()? != 0 {
            return Err("素材选择页已有勾选，请先核对".into());
        }
        let servant = m.servant_name()?;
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
        if !same_name(&m.servant_name()?, &servant)
            || m.number(rect(853, 331, 948, 361))? != remaining
        {
            return Err("强化对象或经验已变化，请核对蓝叠".into());
        }
        let qp = m.number(rect(853, 245, 947, 274))?;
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
    apply_verified_batch(app, batch, stopped, None).await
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
        let mut held = None;
        for i in 0..2 {
            if i == 1 {
                cancel.check()?;
                menu.refresh()?;
            }
            let badges = verify_tray(&mut menu, &batch)?;
            if !same_badges(&batch.badges, &badges) {
                return Err("强化素材已变化，请重新核对".into());
            }
            let balance = menu
                .number(rect(516, 503, 663, 534))
                .map_err(|_| QP_UNREADABLE)?;
            if held.is_some_and(|value| value != balance) {
                return Err(QP_UNREADABLE.into());
            }
            check_balance(balance, batch.qp, reserve)?;
            held = Some(balance);
        }
        held.ok_or_else(|| QP_UNREADABLE.into())
    })
    .await
}

/// A persisted inventory intent must match this very device and balance at
/// the last tray check. The ordinary standalone enhancement keeps its adapter.
pub(crate) async fn apply_verified_batch(
    app: crate::ProfileApp,
    batch: EmberBatch,
    stopped: std::sync::Arc<AtomicBool>,
    inventory: Option<(String, u64)>,
) -> Result<String, String> {
    with_cn_menu_linked(
        app,
        Some(stopped.clone()),
        move |cv, frame, device, cancel| {
            let mut m = Menu::new(cv, frame, device, cancel)?;
            if let Some((serial, held)) = inventory {
                if device.serial() != Some(&serial) || m.number(rect(516, 503, 663, 534))? != held {
                    return Err("设备或 QP 余额已变化，未提交强化".into());
                }
            }
            let badges = verify_tray(&mut m, &batch)?;
            if !same_badges(&batch.badges, &badges) {
                return Err("种火的职阶或顺序已变化，请重新选取".into());
            }
            m.tap_element("startSynthesis")?;
            m.wait("synthesisQuestion", 6)?;
            let cost = m.find("synthesisCost")?.ok_or("未找到强化所需 QP")?;
            let price = m.number(NormRect {
                x: cost.x + 0.08,
                y: cost.y - 0.034,
                w: 0.15,
                h: 0.068,
            })?;
            if price != batch.qp || !matches_batch(&m.cards("confirmation")?, &batch.stars, false) {
                return Err("最终确认页中的素材或 QP 与预览不符，请手动核对".into());
            }
            m.refresh()?;
            if m.find("synthesisQuestion")?.is_none()
                || !matches_batch(&m.cards("confirmation")?, &batch.stars, false)
            {
                return Err("确认页已变化，请在游戏内核对".into());
            }
            if stopped.load(std::sync::atomic::Ordering::SeqCst) {
                return Err("强化已停止".into());
            }
            m.tap_element("approveSynthesis")?;
            m.wait("synthesisResult", 45)
                .map_err(|_| "已发送一次强化确认，未读到结果，请直接查看游戏".to_owned())?;
            Ok(format!(
                "已在游戏结果页确认「{}」本批强化完成",
                batch.servant
            ))
        },
    )
    .await
}

/// Return from the confirmed result and read actual level/EXP, including great success.
pub(crate) async fn read_cn_ember_after_batch(
    app: crate::ProfileApp,
    previous: EmberTarget,
    goal: u32,
    stop: std::sync::Arc<AtomicBool>,
) -> Result<EmberTarget, String> {
    let expected = previous.clone();
    let stopping = stop.clone();
    let next = with_cn_menu(app.clone(), move |cv, frame, device, cancel| {
        let mut m = Menu::new(cv, frame, device, cancel)?;
        // A batch that was spent is still read after a stop, but nothing is tapped then.
        let stopped = || stop.load(std::sync::atomic::Ordering::SeqCst);
        if m.find("synthesisResult")?.is_some() {
            if stopped() {
                return Err("已停止，本批强化的结果请在游戏里核对".into());
            }
            m.tap_element("synthesisResult")?;
            m.wait("variants.main.detect", 25)?;
        }
        m.clear_autofill(stopped)?;
        let level = selected_level(m.cv, frame)?;
        let view = m.cards("tray")?;
        if (view.empty != Some(20) && !stopped()) || !same_portrait(&view.portrait, &expected.portrait) {
            return Err("强化后对象或素材栏未能核对，请查看游戏结果".into());
        }
        let mut next = expected;
        next.current = level.current;
        next.cap = level.cap;
        next.remaining = if level.current >= level.cap {
            0
        } else {
            level.remaining.ok_or("强化后距升级经验未识别")?
        };
        next.hp = number_in(m.cv, frame, rect(170, 498, 260, 528))?;
        next.attack = number_in(m.cv, frame, rect(490, 391, 606, 418))?;
        Ok(next)
    })
    .await?;
    let stopped = || stopping.load(std::sync::atomic::Ordering::SeqCst);
    if stopped() || next.current >= goal || next.current >= next.cap {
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
        || captured.current != next.current
        || captured.remaining != next.remaining
        || !same_portrait(&captured.portrait, &previous.portrait)
    {
        return Err("强化后的对象已变化，停止后续投喂".into());
    }
    Ok(captured)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::EmberCard;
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
