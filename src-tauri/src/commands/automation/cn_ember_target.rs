//! Capture a selected servant before farming and restore that same visible instance.
use crate::sync_util::MutexExt;
use super::{
    batch::{rect, same_portrait, Menu},
    *,
};

pub(crate) use crate::models::EmberTarget;

#[path = "cn_ember_picker.rs"]
mod picker;
pub(crate) use picker::*;

impl EmberTarget {
    pub(crate) fn matches_batch(&self, batch: &EmberBatch) -> bool {
        batch::same_name(&self.servant, &batch.servant)
            && self.current == batch.current
            && self.cap == batch.cap
            && self.remaining == batch.remaining
            && same_portrait(&self.portrait, &batch.portrait)
    }
}

struct Pixels {
    width: usize,
    height: usize,
    channels: usize,
    data: Vec<u8>,
}
impl Pixels {
    fn read(frame: &Path) -> Result<Self, String> {
        let mut reader = png::Decoder::new(std::io::BufReader::new(
            std::fs::File::open(frame).map_err(|e| e.to_string())?,
        ))
        .read_info()
        .map_err(|e| e.to_string())?;
        let mut data = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut data).map_err(|e| e.to_string())?;
        let channels = match (info.color_type, info.bit_depth) {
            (png::ColorType::Rgb, png::BitDepth::Eight) => 3,
            (png::ColorType::Rgba, png::BitDepth::Eight) => 4,
            _ => return Err("截图颜色格式不支持".into()),
        };
        Ok(Self {
            width: info.width as usize,
            height: info.height as usize,
            channels,
            data,
        })
    }
    fn rgb(&self, x: usize, y: usize) -> &[u8] {
        let start = (y * self.width + x) * self.channels;
        &self.data[start..start + 3]
    }
    fn signature(&self) -> PageSignature {
        let mut values = Vec::with_capacity(70 * 38 * 3);
        for row in 0..38 {
            for col in 0..70 {
                let x = ((50. + col as f64 * 10.) / 960. * self.width as f64) as usize;
                let y = ((140. + row as f64 * 10.) / 540. * self.height as f64) as usize;
                values.extend_from_slice(self.rgb(x, y));
            }
        }
        let mut scroll = Vec::new();
        for row in 145..535 {
            let white = (755..764)
                .filter(|col| {
                    let x = (*col as f64 / 960. * self.width as f64) as usize;
                    let y = (row as f64 / 540. * self.height as f64) as usize;
                    self.rgb(x, y).iter().all(|v| *v > 217)
                })
                .count();
            if white >= 6 {
                scroll.push(row);
            }
        }
        PageSignature {
            pixels: values,
            scroll: scroll.first().zip(scroll.last()).map(|(a, b)| (*a, *b)),
        }
    }
}
#[derive(Default)]
pub(crate) struct PageSignature {
    pixels: Vec<u8>,
    scroll: Option<(usize, usize)>,
}
pub(crate) fn same_list_page(first: &PageSignature, second: &PageSignature) -> bool {
    first.scroll == second.scroll && same_page(&first.pixels, &second.pixels)
}
fn same_page(first: &[u8], second: &[u8]) -> bool {
    !first.is_empty()
        && first.len() == second.len()
        && first
            .iter()
            .zip(second)
            .map(|(a, b)| a.abs_diff(*b) as usize)
            .sum::<usize>()
            <= first.len() * 3
}
fn crop_thumbnail(frame: &Path, point: Point) -> Result<Vec<u8>, String> {
    let image = Pixels::read(frame)?;
    let left = (point.x - 68. / 960.) * image.width as f64;
    let top = (point.y - 114. / 540.) * image.height as f64;
    let width = (128. / 960. * image.width as f64).round() as usize;
    let height = (136. / 540. * image.height as f64).round() as usize;
    if !left.is_finite() || !top.is_finite() || left < 0. || top < 132. / 540. * image.height as f64
    {
        return Err("请将已选从者卡片完整显示后重试".into());
    }
    let (x, y) = (left.round() as usize, top.round() as usize);
    if x + width > image.width || y + height > image.height {
        return Err("所选从者未完整显示".into());
    }
    let mut pixels = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        for col in 0..width {
            pixels.extend_from_slice(image.rgb(x + col, y + row));
            // Ignore the temporary selected/party ribbon. The upper portrait, frame,
            // level and class emblem remain part of the template.
            pixels.push(if row * 136 / height >= 96 { 0 } else { 255 });
        }
    }
    let mut output = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut output, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .map_err(|e| e.to_string())?
            .write_image_data(&pixels)
            .map_err(|e| e.to_string())?;
    }
    Ok(output)
}

#[derive(Default)]
pub(crate) struct CandidateTrack {
    pub(crate) count: usize,
    last: Option<Point>,
}
impl CandidateTrack {
    pub(crate) fn observe(&mut self, hits: &[Point]) -> Result<(), String> {
        if hits.len() > 1 {
            return Err("存在多个相同卡片候选，请核对目标从者后重试".into());
        }
        if let Some(point) = hits.first().copied() {
            // A downward scan moves one card upward through successive frames.
            // A newly entering card starts lower or in a different column.
            if self
                .last
                .is_none_or(|last| (point.x - last.x).abs() > 0.06 || point.y > last.y + 0.012)
            {
                self.count += 1;
            }
            if self.count > 1 {
                return Err("列表中存在多个相同卡片候选，无法自动确定原来的从者".into());
            }
            self.last = Some(point);
        } else {
            self.last = None;
        }
        Ok(())
    }
}

fn candidates(
    cv: &mut SidecarClient,
    frame: &Path,
    template: &Path,
    size: (u32, u32),
) -> Result<Vec<Point>, String> {
    let (tw, th) = (128. / 960., 136. / 540.);
    let mut regions = vec![rect(49, 132, 746, 530)];
    let mut hits = Vec::new();
    while let Some(region) = regions.pop() {
        if region.w + 1e-6 < tw || region.h + 1e-6 < th {
            continue;
        }
        let Some(hit) = cv.find_masked_region(
            frame,
            template,
            region,
            (
                (tw * size.0 as f64).round() as u32,
                (th * size.1 as f64).round() as u32,
            ),
            0.95,
        )?
        else {
            continue;
        };
        hits.push(Point::new(hit.x, hit.y));
        if hits.len() > 1 {
            break;
        }
        let left = hit.x - tw / 2.;
        let right = hit.x + tw / 2.;
        let top = hit.y - th / 2.;
        let bottom = hit.y + th / 2.;
        regions.extend([
            crate::screen::NormRect {
                x: region.x,
                y: region.y,
                w: left - region.x,
                h: region.h,
            },
            crate::screen::NormRect {
                x: right,
                y: region.y,
                w: region.x + region.w - right,
                h: region.h,
            },
            crate::screen::NormRect {
                x: left,
                y: region.y,
                w: tw,
                h: top - region.y,
            },
            crate::screen::NormRect {
                x: left,
                y: bottom,
                w: tw,
                h: region.y + region.h - bottom,
            },
        ]);
    }
    Ok(hits)
}

fn label(cv: &mut SidecarClient, frame: &Path, text: &str) -> Result<Option<Point>, String> {
    let rows = cv.ocr_region(Some(frame), rect(49, 132, 745, 530))?;
    let mut hits = rows
        .fragments
        .iter()
        .filter(|f| f.text.trim() == text && f.ocr_confidence >= 0.90);
    let Some(f) = hits.next() else {
        return Ok(None);
    };
    if hits.next().is_some() {
        return Err("画面出现多个相同从者标记，请核对".into());
    }
    Ok(Some(Point::new(
        f.region.x + f.region.w / 2.,
        f.region.y + f.region.h / 2.,
    )))
}

struct TargetReading {
    level: SelectedServantLevel,
    portrait: Vec<u8>,
    hp: u64,
    attack: u64,
}

impl TargetReading {
    fn same(&self, other: &Self) -> bool {
        (self.level.current, self.level.cap, self.level.remaining, self.hp, self.attack)
            == (other.level.current, other.level.cap, other.level.remaining, other.hp, other.attack)
            && same_portrait(&self.portrait, &other.portrait)
    }
}

fn read_target(cv: &mut SidecarClient, frame: &Path) -> Result<TargetReading, String> {
    let level = selected_level(cv, frame)?;
    let view = cv.find_ember_materials(frame, "tray")?;
    if view.empty != Some(20) {
        return Err("请先在游戏里点「清除」，清空强化素材栏再记录从者".into());
    }
    let shades = view.portrait.iter().min().zip(view.portrait.iter().max());
    if shades.is_none_or(|(dark, light)| light - dark < 16) {
        return Err("从者立绘还没有显示，请稍后重试".into());
    }
    let hp = number_in(cv, frame, rect(170, 498, 260, 528))?.ok_or("未读到目标生命值")?;
    let attack = number_in(cv, frame, rect(490, 391, 606, 418))?.ok_or("未读到目标攻击力")?;
    Ok(TargetReading {
        level,
        portrait: view.portrait,
        hp,
        attack,
    })
}

/// Right after a choice the page shows its label while the portrait and the material
/// slots are still loading. Only two equal readings in a row count.
fn settled_target(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<TargetReading, String> {
    settled_reading(
        || {
            crate::commands::automation::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
            Ok(read_target(cv, frame))
        },
        || cancel.wait(Duration::from_millis(300)),
    )
}

/// The outer error of `read` ends the attempt, the inner one is an unreadable page.
fn settled_reading(
    mut read: impl FnMut() -> Result<Result<TargetReading, String>, String>,
    mut wait: impl FnMut(),
) -> Result<TargetReading, String> {
    let mut last = read()?;
    for _ in 0..10 {
        wait();
        let next = read()?;
        if let (Ok(a), Ok(b)) = (&last, &next) {
            if a.same(b) {
                return next;
            }
        }
        last = next;
    }
    Err(last.err().unwrap_or_else(|| "从者强化页一直在变化，请稍后重试".into()))
}

/// Portraits are matched and recorded on large cards. Reports whether the size changed.
fn show_large_cards(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<bool, String> {
    use crate::commands::automation::cn_nav;
    let mut changed = false;
    scan::use_large_cards(
        cv,
        |cv| {
            cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
            if !cv
                .find_element_by_name(
                    Some(frame),
                    "ServantEnhancement",
                    "variants.servantSelect.detect",
                )?
                .found
            {
                return Err("从者列表已变化，请重新选择。".into());
            }
            card_size_tiles(frame)
        },
        |cv| {
            let size = cn_nav::input_size_for_frame(device, frame)?;
            cancel.check()?;
            crate::touch::tap_humanized_with_cv(device, cv, size, scan::CARD_SIZE_BUTTON)?;
            changed = true;
            cn_nav::refresh_after_input(cv, device, frame, cancel, Duration::from_millis(900))
        },
        || cancel.wait(Duration::from_millis(200)),
    )?;
    // Faces on smaller cards can fall short of the match threshold.
    if matches!(card_size_tiles(frame)?, Some(3 | 4)) {
        return Err("未能切换到大图，请在游戏的从者列表点左下角按钮切到最大卡片后重试。".into());
    }
    Ok(changed)
}

fn capture_target(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    reading: TargetReading,
) -> Result<EmberTarget, String> {
    let TargetReading {
        level,
        portrait,
        hp,
        attack,
    } = reading;
    let mut m = Menu::new(cv, frame, device, cancel)?;
    m.tap_element("emptyMaterial")?;
    m.wait("materialGrid", 6)?;
    let servant = m.servant_name()?;
    m.follow("closeTargetList", "variants.main.detect")?;
    m.follow("targetSelected", "variants.servantSelect.detect")?;
    if show_large_cards(cv, frame, device, cancel)? {
        // Changing the size scrolls the list. Opening it again shows the selected card.
        let mut m = Menu::new(cv, frame, device, cancel)?;
        m.follow("closeTargetList", "variants.main.detect")?;
        m.follow("targetSelected", "variants.servantSelect.detect")?;
    }
    let selected =
        label(cv, frame, "卸除")?.ok_or("未识别所选从者标记，请在列表显示所选从者后重试")?;
    let thumbnail = crop_thumbnail(frame, selected)?;
    let mut m = Menu::new(cv, frame, device, cancel)?;
    m.follow("closeTargetList", "variants.main.detect")?;
    Ok(EmberTarget {
        serial: device.serial().ok_or("设备未连接")?.to_owned(),
        servant,
        current: level.current,
        cap: level.cap,
        remaining: level.remaining.ok_or("距升级经验未识别")?,
        portrait,
        thumbnail,
        hp: Some(hp),
        attack: Some(attack),
    })
}

#[tauri::command]
pub(crate) async fn capture_cn_ember_target(app: crate::ProfileApp) -> Result<EmberTarget, String> {
    capture_linked(app, None).await
}

pub(super) async fn capture_linked(
    app: crate::ProfileApp,
    stop: Option<std::sync::Arc<AtomicBool>>,
) -> Result<EmberTarget, String> {
    with_cn_menu_linked(app, stop, |cv, frame, device, cancel| {
        let reading = settled_target(cv, frame, device, cancel)?;
        capture_target(cv, frame, device, cancel, reading)
    })
    .await
}

/// A copy that comes into full view must meet the first one still in view, or
/// `CandidateTrack` would take both for one card. Smaller cards stand closer than the
/// recorded picture is high, so one of two neighbours stays hidden for longer.
fn swipe_reach(tiles: Option<usize>) -> f64 {
    if tiles == Some(2) {
        0.23
    } else {
        0.14
    }
}

/// Looks through the list in its present card size. None if the card is not there.
fn select_recorded(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    target: &EmberTarget,
    template: &Path,
) -> Result<Option<SelectedServantLevel>, String> {
    let bytes = std::fs::read(frame).map_err(|e| e.to_string())?;
    let size = png::Decoder::new(bytes.as_slice())
        .read_info()
        .map_err(|e| e.to_string())?
        .info()
        .size();
    let input = input_size_for_taps(device.screen_size(), size);
    // Reach the top first. Then audit every visible candidate before selecting.
    let mut previous = PageSignature::default();
    let mut phase = 0;
    let mut track = CandidateTrack::default();
    for _ in 0..1600 {
        crate::commands::automation::cn_nav::capture_frame(cv, device, frame, cancel)?;
        if Menu::new(cv, frame, device, cancel)?
            .find("variants.servantSelect.detect")?
            .is_none()
        {
            return Err("从者列表已变化".into());
        }
        let state = Pixels::read(frame)?.signature();
        let stopped = same_list_page(&state, &previous);
        if stopped {
            if phase == 0 {
                phase = 1;
                previous = PageSignature::default();
                continue;
            }
            if phase == 1 {
                if track.count == 0 {
                    break;
                }
                phase = 2;
                previous = PageSignature::default();
                continue;
            }
            break;
        }
        let hits = if phase == 0 {
            vec![]
        } else {
            candidates(cv, frame, template, size)?
        };
        if phase == 1 {
            track.observe(&hits)?;
        }
        if phase == 2 {
            if hits.len() > 1 {
                return Err("目标候选已变化，请重新核对".into());
            }
            if let Some(point) = hits.first() {
                Menu::new(cv, frame, device, cancel)?.tap(*point)?;
                let mut m = Menu::new(cv, frame, device, cancel)?;
                m.wait("variants.main.detect", 6)?;
                m.clear_autofill(|| false)?;
                let now = settled_target(cv, frame, device, cancel)?;
                let level = now.level;
                if !same_portrait(&now.portrait, &target.portrait)
                    || (level.current, level.cap, level.remaining)
                        != (target.current, target.cap, Some(target.remaining))
                    || Some(now.hp) != target.hp
                    || Some(now.attack) != target.attack
                {
                    return Err(
                        "候选从者的卡面、等级、经验、生命或攻击与原对象不符，请核对".into()
                    );
                }
                return Ok(Some(level));
            }
        }
        previous = state;
        let reach = swipe_reach(card_size_tiles(frame)?);
        let top = Point::new(0.45, 0.5 - reach / 2.).to_physical(input.0, input.1);
        let bottom = Point::new(0.45, 0.5 + reach / 2.).to_physical(input.0, input.1);
        let (from, to) = if phase == 1 {
            (bottom, top)
        } else {
            (top, bottom)
        };
        cancel.check()?;
        crate::touch::swipe_settled_with_cv(device, cv, input, from, to, 450, 240)?;
        cancel.wait(Duration::from_millis(450));
    }
    Ok(None)
}

pub(crate) async fn restore_cn_ember_target(
    app: crate::ProfileApp,
    target: EmberTarget,
    stop: std::sync::Arc<AtomicBool>,
) -> Result<SelectedServantLevel, String> {
    let selected = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone();
    if selected.as_deref() != Some(target.serial.as_str()) {
        return Err("请连接补刷前的同一设备".into());
    }
    open_cn_enhancement_page(app.clone(), Destination::Servant, Some(stop.clone())).await?;
    with_cn_menu_linked(app, Some(stop), move |cv, frame, device, cancel| {
        if device.serial() != Some(target.serial.as_str()) {
            return Err("补刷前后的设备不一致".into());
        }
        if target.hp.is_none() || target.attack.is_none() {
            return Err("请重新记录目标从者的生命和攻击力后启动补刷".into());
        }
        let mut m = Menu::new(cv, frame, device, cancel)?;
        if m.find("targetSelected")?.is_some() {
            if cv.find_ember_materials(frame, "tray")?.empty != Some(20) {
                return Err("强化栏已有素材，请先核对当前选择".into());
            }
            Menu::new(cv, frame, device, cancel)?.tap_element("targetSelected")?;
        } else if m.find("variants.servantSelect.detect")?.is_none() {
            m.tap(Point::new(0.15, 0.53))?;
        }
        Menu::new(cv, frame, device, cancel)?.wait("variants.servantSelect.detect", 6)?;
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let template = temp.path().join("target.png");
        // The recorded card fits only the card size it was recorded in. New records
        // use large cards, older ones whatever the list showed at the time.
        std::fs::write(&template, &target.thumbnail).map_err(|e| e.to_string())?;
        for _ in 0..3 {
            if let Some(level) = select_recorded(cv, frame, device, cancel, &target, &template)? {
                return Ok(level);
            }
            if card_size_tiles(frame)?.is_none() {
                break;
            }
            Menu::new(cv, frame, device, cancel)?.tap(scan::CARD_SIZE_BUTTON)?;
            cancel.wait(Duration::from_millis(900));
        }
        Err(format!(
            "当前筛选中未找到「{}」，请显示该从者后重试",
            target.servant
        ))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identical_card_on_a_later_page_is_ambiguous() {
        let mut tracker = CandidateTrack::default();
        tracker.observe(&[Point::new(0.3, 0.7)]).unwrap();
        tracker.observe(&[Point::new(0.3, 0.55)]).unwrap();
        tracker.observe(&[Point::new(0.3, 0.4)]).unwrap();
        assert_eq!(tracker.count, 1);
        assert!(tracker.observe(&[Point::new(0.3, 0.7)]).is_err());
        assert!(CandidateTrack::default()
            .observe(&[Point::new(0.3, 0.4), Point::new(0.45, 0.4)])
            .is_err());
        let mut across_gap = CandidateTrack::default();
        across_gap.observe(&[Point::new(0.3, 0.6)]).unwrap();
        across_gap.observe(&[]).unwrap();
        assert!(across_gap.observe(&[Point::new(0.3, 0.6)]).is_err());
    }
    #[test]
    fn two_equal_neighbours_are_noticed_in_every_card_size() {
        // Row pitch in pixels of a 540 pixel screen, and the button's tiles.
        for (pitch, tiles) in [(143., Some(2)), (122., Some(3)), (106., Some(4)), (106., None)] {
            for start in 0..124 {
                let mut track = CandidateTrack::default();
                let mut noticed = false;
                for step in 0..12 {
                    let top = 540. + start as f64 - step as f64 * swipe_reach(tiles) * 540.;
                    // `candidates` finds a card only in full view and apart from others.
                    let mut hits: Vec<Point> = vec![];
                    for y in [top, top + pitch] {
                        let clear = hits.last().is_none_or(|p| y - (p.y * 540. - 68.) >= 136.);
                        if y >= 132. && y + 136. <= 530. && clear {
                            hits.push(Point::new(0.3, (y + 68.) / 540.));
                        }
                    }
                    noticed |= track.observe(&hits).is_err();
                }
                assert!(noticed, "{tiles:?} from {start}");
            }
        }
    }

    #[test]
    fn a_page_that_is_still_loading_is_read_again() {
        let reading = |hp: u64, portrait: u8| TargetReading {
            level: SelectedServantLevel {
                current: 80,
                cap: 90,
                remaining: Some(5),
                name: None,
                ember_class: None,
            },
            portrait: vec![portrait; 360],
            hp,
            attack: 9328,
        };
        // 2026-12-26: the slots were not readable, then the portrait was still black.
        let mut pages = vec![
            Err("请先清空强化素材栏再记录从者".into()),
            Ok(reading(11468, 0)),
            Ok(reading(11468, 120)),
            Ok(reading(11468, 121)),
        ]
        .into_iter();
        let settled = settled_reading(|| Ok(pages.next().unwrap()), || {}).unwrap();
        assert_eq!((settled.hp, settled.portrait[0]), (11468, 121));
        let filled = settled_reading(|| Ok(Err("素材栏已有素材".into())), || {});
        assert_eq!(filled.err().unwrap(), "素材栏已有素材");
        assert!(settled_reading(|| Err("操作已取消".into()), || {}).is_err());
    }

    #[test]
    fn equal_level_text_does_not_make_different_portrait_pages_equal() {
        assert!(same_page(&[80; 100], &[81; 100]));
        let mut other = vec![80; 100];
        other[20..50].fill(200);
        assert!(!same_page(&[80; 100], &other));
        assert!(!same_page(&[], &[]));
        assert!(!same_list_page(
            &PageSignature {
                pixels: vec![80; 100],
                scroll: Some((145, 160))
            },
            &PageSignature {
                pixels: vec![80; 100],
                scroll: Some((146, 161))
            }
        ));
    }
    #[test]
    fn dreamfire_pages_tell_blinking_labels_from_a_real_move() {
        // `noise` changes that many of 1000 samples by the full counted amount.
        let page = |offset: usize, noise: usize, thumb: (usize, usize)| BondPage {
            lines: (0..390)
                .map(|y| {
                    std::array::from_fn(|x| {
                        let at = (y + offset) * 97 + x * 31;
                        let value = (at * 7919 ^ (at >> 5) * 3571) % 200;
                        let hit = (y * 53 + x * 17) % 1000 < noise;
                        (value + if hit { 40 } else { 0 }) as u8
                    })
                })
                .collect(),
            thumb: Some(thumb),
        };
        let rest = page(0, 0, (157, 194));
        // 新! and 编队 in another phase, over the former limit of 300.
        let blinking = page(0, 150, (157, 194));
        assert!((400..700).contains(&rest.error(&blinking, 0)));
        assert!(!rest.moved(&blinking, true));
        assert!(!rest.moved(&blinking, false));
        // The rail's highlight can cut the thumb short.
        assert!(!rest.moved(&page(0, 0, (157, 177)), true));
        // A real page turn whose score was over the former limit of 1150.
        let turned = page(198, 340, (169, 206));
        assert!((1150..1500).contains(&rest.error(&turned, 198)));
        assert!(rest.moved(&turned, true));
        assert!(turned.moved(&rest, false));
        // A page without any overlap has moved too, as has a rail under equal cards.
        assert!(rest.moved(&page(5000, 0, (169, 206)), true));
        assert!(rest.moved(&page(0, 0, (169, 206)), true));
    }

    #[test]
    fn the_card_size_button_is_told_apart_by_its_tiles() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("frame.png");
        // Real crops of the lower left corner, 100 x 130 at (0, 950).
        let read = |crop: Option<&[u8]>| {
            let mut screen = vec![40u8; 1920 * 1080 * 3];
            if let Some(crop) = crop {
                let mut reader = png::Decoder::new(crop).read_info().unwrap();
                let mut icon = vec![0; reader.output_buffer_size()];
                let info = reader.next_frame(&mut icon).unwrap();
                assert_eq!((info.width, info.height), (100, 130));
                for y in 0..130 {
                    let at = (950 + y) * 1920 * 3;
                    screen[at..at + 300].copy_from_slice(&icon[y * 300..(y + 1) * 300]);
                }
            }
            let mut png = png::Encoder::new(std::fs::File::create(&path).unwrap(), 1920, 1080);
            png.set_color(png::ColorType::Rgb);
            png.set_depth(png::BitDepth::Eight);
            png.write_header().unwrap().write_image_data(&screen).unwrap();
            card_size_tiles(&path).unwrap()
        };
        let crop = |bytes: &'static [u8]| Some(bytes);
        assert_eq!(read(crop(include_bytes!("fixtures/dreamfire/card-size-large.png"))), Some(2));
        assert_eq!(read(crop(include_bytes!("fixtures/dreamfire/card-size-medium.png"))), Some(3));
        assert_eq!(read(crop(include_bytes!("fixtures/dreamfire/card-size-small.png"))), Some(4));
        assert_eq!(read(None), None);
    }

    #[test]
    fn thumbnail_has_bounded_crop_and_masks_the_selected_ribbon() {
        let temp = tempfile::tempdir().unwrap();
        let frame = temp.path().join("frame.png");
        let file = std::fs::File::create(&frame).unwrap();
        let mut encoder = png::Encoder::new(file, 960, 540);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&vec![90; 960 * 540 * 3])
            .unwrap();
        assert!(crop_thumbnail(&frame, Point::new(0.01, 0.2)).is_err());
        let bytes = crop_thumbnail(&frame, Point::new(117. / 960., 410. / 540.)).unwrap();
        let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
        let mut image = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut image).unwrap();
        assert_eq!((info.width, info.height), (128, 136));
        assert_eq!(image[3], 255);
        assert_eq!(image[(100 * 128 + 50) * 4 + 3], 0);
    }
}

// Dreamfire advances more than one small card per swipe. Direction alone
// cannot distinguish a second copy entering the same column from overlap.
// Measure translation on the portraits, independently of the scrollbar.
const SAMPLES: usize = 42;
pub(crate) struct BondPage {
    lines: Vec<[u8; SAMPLES]>,
    thumb: Option<(usize, usize)>,
}

pub(crate) fn list_page_signature(frame: &Path) -> Result<BondPage, String> {
    page_beside_rail(frame, 755)
}

/// The formation page has no side panel, so its scroll bar is further right.
pub(crate) fn party_page_signature(frame: &Path) -> Result<BondPage, String> {
    page_beside_rail(frame, 925)
}

fn page_beside_rail(frame: &Path, rail: usize) -> Result<BondPage, String> {
    let image = Pixels::read(frame)?;
    let rgb = |x: usize, y: usize| image.rgb(x * image.width / 960, y * image.height / 540);
    let lines = (140..530)
        .map(|y| {
            std::array::from_fn(|i| {
                let c = rgb(63 + i * 16, y);
                ((c[0] as u16 + 2 * c[1] as u16 + c[2] as u16) / 4) as u8
            })
        })
        .collect();
    let mut thumb = None;
    let mut start = 145;
    // Ignore isolated highlights. Use the longest contiguous white run
    // inside the rail, not the first and last white pixels on the screen.
    for y in 145..535 {
        if (rail..rail + 9)
            .filter(|&x| rgb(x, y).iter().all(|v| *v > 217))
            .count()
            < 6
        {
            start = y + 1;
        } else if y >= start + 8 && thumb.is_none_or(|(a, b)| y - start > b - a) {
            thumb = Some((start, y));
        }
    }
    Ok(BondPage { lines, thumb })
}

impl BondPage {
    pub(crate) fn at_edge(&self, bottom: bool) -> bool {
        self.thumb
            .is_some_and(|(a, b)| if bottom { b >= 508 } else { a <= 160 })
    }

    pub(crate) fn has_thumb(&self) -> bool {
        self.thumb.is_some()
    }

    /// Whether the list stands still. Blinking card labels stay well below the
    /// limit, while a list moved by a single pixel is far above it.
    pub(crate) fn same_position(&self, next: &Self) -> bool {
        self.error(next, 0) <= 300
            && self
                .thumb
                .zip(next.thumb)
                .is_none_or(|((a, b), (c, d))| a.abs_diff(c) <= 1 && b.abs_diff(d) <= 1)
    }

    fn error(&self, next: &Self, offset: usize) -> usize {
        let mut sum = 0usize;
        let mut samples = 0;
        for (a, b) in self.lines[offset..].iter().zip(&next.lines).step_by(6) {
            for (x, y) in a.iter().zip(b) {
                // Blinking 新! labels and small particle effects must not
                // outweigh the static card artwork across the grid.
                sum += x.abs_diff(*y).min(36) as usize;
            }
            samples += SAMPLES;
        }
        sum * 100 / samples
    }

    pub(super) fn shift_to(&self, next: &Self) -> usize {
        (0..=260).min_by_key(|&dy| self.error(next, dy)).unwrap()
    }

    /// Whether a swipe turned the page.
    ///
    /// Measured on 2026-12-24 and 2026-12-25 over a whole list in all sizes: the
    /// true shift scored 643 to 1490 and any other at least 1858. Two resting
    /// views of the same page differ by up to 565, since 新! and 编队 blink on most
    /// cards. Standing still is therefore just the shift 0, compared with all others.
    pub(crate) fn moved(&self, next: &Self, down: bool) -> bool {
        let (above, below) = if down { (self, next) } else { (next, self) };
        let best = above.shift_to(below);
        // The rail's highlight can hide the thumb's lower end, never its start.
        let rail_moved = self
            .thumb
            .zip(next.thumb)
            .is_some_and(|((a, _), (b, _))| a.abs_diff(b) > 1);
        best != 0 || rail_moved
    }
}

/// Tiles in one row of the card size button: 2 for large cards, 3 or 4 for the
/// smaller ones. None if the button is covered or looks different.
pub(crate) fn card_size_tiles(frame: &Path) -> Result<Option<usize>, String> {
    let image = Pixels::read(frame)?;
    // The first tile row and column, on a 1920 x 1080 screen.
    let runs = |across: bool| {
        let mut widths = vec![0];
        let (from, to) = if across { (4, 86) } else { (974, 1056) };
        for at in from..to {
            let (x, y) = if across { (at, 989) } else { (17, at) };
            let c = image.rgb(x * image.width / 1920, y * image.height / 1080);
            if c[..3].iter().all(|v| *v > 170) {
                *widths.last_mut().unwrap() += 1;
            } else if *widths.last().unwrap() > 0 {
                widths.push(0);
            }
        }
        widths.retain(|w| *w > 0);
        widths
    };
    let (row, column) = (runs(true), runs(false));
    let tiles = row.len();
    let even = |w: &[i32]| w.iter().all(|w| (64 / tiles as i32 - 9..=64 / tiles as i32).contains(w));
    Ok(((2..=4).contains(&tiles) && column.len() == tiles && even(&row) && even(&column))
        .then_some(tiles))
}
