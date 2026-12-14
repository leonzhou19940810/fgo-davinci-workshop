//! Prepare a batch using the game's own EXP preview. Spending is a separate command.
use super::*;
use crate::screen::{EmberCardView, NormRect};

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
        self.cancel.check()?;
        let (x, y) = p.to_physical(self.size.0, self.size.1);
        self.device.tap(x, y)
    }

    pub(super) fn tap_element(&mut self, key: &str) -> Result<(), String> {
        let p = self
            .find(key)?
            .ok_or_else(|| format!("未识别按钮（{key}）"))?;
        self.tap(p)
    }

    pub(super) fn text(&mut self, region: NormRect) -> Result<String, String> {
        let result = self.cv.ocr_region(Some(self.frame), region)?;
        match result.fragments.as_slice() {
            [f] if f.ocr_confidence >= 0.90 => Ok(f.text.trim().to_owned()),
            _ => Err("游戏文字未能辨认，请核对画面后重试".into()),
        }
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
    let app_for_stock = app.clone();
    with_cn_menu(app, move |cv, frame, device, cancel| {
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
        let available = stock
            .rows
            .iter()
            .flat_map(|row| row[..2].iter().copied())
            .try_fold(0u64, |acc, n| n.map(|v| acc + u64::from(v)));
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
        let servant = m.text(rect(816, 204, 945, 239))?;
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
            while !view.cards.iter().any(|c| !c.selected) {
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
                .filter(|c| !c.selected)
                .max_by_key(|c| c.stars)
            else {
                break;
            };
            m.tap(card.point)?;
            xp = m.wait_selected(stars.len(), xp)?;
            stars.push(card.stars);
        }
        if stars.is_empty() {
            return Err("当前筛选中没有识别到可用的四、五星种火".into());
        }
        if m.text(rect(816, 204, 945, 239))? != servant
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
    with_cn_menu(app, move |cv, frame, device, cancel| {
        let mut m = Menu::new(cv, frame, device, cancel)?;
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
    })
    .await
}

/// Return from the confirmed result and read actual level/EXP, including great success.
pub(crate) async fn read_cn_ember_after_batch(
    app: crate::ProfileApp,
    previous: EmberTarget,
    goal: u32,
) -> Result<EmberTarget, String> {
    let expected = previous.clone();
    let next = with_cn_menu(app.clone(), move |cv, frame, device, cancel| {
        let mut m = Menu::new(cv, frame, device, cancel)?;
        if m.find("synthesisResult")?.is_some() {
            m.tap_element("synthesisResult")?;
            m.wait("variants.main.detect", 25)?;
        }
        let level = selected_level(m.cv, frame)?;
        let view = m.cards("tray")?;
        if view.empty != Some(20) || !same_portrait(&view.portrait, &expected.portrait) {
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
        Ok(next)
    })
    .await?;
    if next.current >= goal || next.current >= next.cap {
        return Ok(next);
    }
    // Level text and stats are part of the identity used when returning from
    // another farming round, so renew them after this verified enhancement.
    let captured = capture_cn_ember_target(app).await?;
    if captured.servant != previous.servant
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
