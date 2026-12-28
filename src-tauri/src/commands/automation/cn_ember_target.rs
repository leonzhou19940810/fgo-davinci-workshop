//! Capture a selected servant before farming and restore that same visible instance.
use crate::screen::look::{watch_page, Look, Patience, Steady, PAGE};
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

/// Counts the cards that look like the recorded one while the list is turned.
#[derive(Default)]
struct ListAudit {
    count: usize,
    last: Option<Point>,
}
impl ListAudit {
    /// `shift` is how far the page has moved up since the last one, on 540 lines.
    fn observe(&mut self, hits: &[Point], shift: usize) -> Result<(), String> {
        if hits.len() > 1 {
            return Err("存在多个相同卡片候选，请核对目标从者后重试".into());
        }
        let hit = hits.first().copied();
        if let Some(point) = hit {
            let same = self.last.is_some_and(|last| {
                let expected = last.y - shift as f64 / 540.;
                (point.x - last.x).abs() < 0.06 && (point.y - expected).abs() < 0.03
            });
            if !same {
                self.count += 1;
            }
            if self.count > 1 {
                return Err("列表中存在多个相同卡片候选，无法自动确定原来的从者".into());
            }
        }
        self.last = hit;
        Ok(())
    }
}

const CARD: (f64, f64) = (128. / 960., 136. / 540.);
/// No two cards are closer than this, in any card size.
const APART: (f64, f64) = (60. / 960., 60. / 540.);

/// Up to two places where `find` sees the card. The picture is higher than the
/// row pitch of smaller cards, so only its middle is kept free of a second hit.
fn separate_hits(
    area: crate::screen::NormRect,
    mut find: impl FnMut(crate::screen::NormRect) -> Result<Option<Point>, String>,
) -> Result<Vec<Point>, String> {
    let ((w, h), (dx, dy)) = (CARD, APART);
    let mut regions = vec![area];
    let mut hits: Vec<Point> = Vec::new();
    while let Some(r) = regions.pop() {
        if r.w + 1e-6 < w || r.h + 1e-6 < h {
            continue;
        }
        let Some(hit) = find(r)? else {
            continue;
        };
        hits.push(hit);
        if hits.len() > 1 {
            break;
        }
        let (right, bottom) = (r.x + r.w, r.y + r.h);
        let mut add = |x0: f64, y0: f64, x1: f64, y1: f64| {
            let (x0, y0) = (x0.max(r.x), y0.max(r.y));
            regions.push(crate::screen::NormRect {
                x: x0,
                y: y0,
                w: x1.min(right) - x0,
                h: y1.min(bottom) - y0,
            });
        };
        let (left_of, right_of) = (hit.x - dx + w / 2., hit.x + dx - w / 2.);
        add(r.x, r.y, left_of, bottom);
        add(right_of, r.y, right, bottom);
        let (from, to) = (hit.x - dx - w / 2., hit.x + dx + w / 2.);
        add(from, r.y, to, hit.y - dy + h / 2.);
        add(from, hit.y + dy - h / 2., to, bottom);
    }
    Ok(hits)
}

fn candidates(
    cv: &mut SidecarClient,
    frame: &Path,
    template: &Path,
    size: (u32, u32),
) -> Result<Vec<Point>, String> {
    let pixels = (
        (CARD.0 * size.0 as f64).round() as u32,
        (CARD.1 * size.1 as f64).round() as u32,
    );
    separate_hits(rect(49, 132, 746, 530), |region| {
        Ok(cv
            .find_masked_region(frame, template, region, pixels, 0.95)?
            .map(|hit| Point::new(hit.x, hit.y)))
    })
}

pub(super) fn label(cv: &mut SidecarClient, frame: &Path, text: &str) -> Result<Option<Point>, String> {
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

/// Whether a label printed on a card belongs to the card with this centre.
fn on_card(mark: Point, card: Point) -> bool {
    (mark.x - card.x).abs() < 0.04 && (0. ..0.13).contains(&(mark.y - card.y))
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
    // Two equal readings are needed, so a slow computer gets a few looks more.
    let patience = Patience { looks: 11, ..PAGE };
    let mut steady = Steady::default();
    watch_page(patience, |_| {
        cancel.check()?;
        crate::commands::automation::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
        Ok(settled_reading(&mut steady, read_target(cv, frame)))
    })
}

/// Two equal readings in a row. An unreadable page keeps its own reason.
fn settled_reading(
    steady: &mut Steady<TargetReading>,
    reading: Result<TargetReading, String>,
) -> Look<TargetReading> {
    match reading {
        Ok(now) => steady.accept(now, TargetReading::same, "从者强化页一直在变化，请稍后重试"),
        Err(reason) => {
            steady.forget();
            Look::NotYet(reason)
        }
    }
}

/// Portraits are matched and recorded on large cards. Reports whether the size changed.
pub(super) fn show_large_cards(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    page: &str,
) -> Result<bool, String> {
    use crate::commands::automation::cn_nav;
    let mut changed = false;
    scan::use_large_cards(
        cv,
        |cv| {
            cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
            if !cv
                .find_element_by_name(Some(frame), "ServantEnhancement", page)?
                .found
            {
                return Err("列表已变化，请重新选择。".into());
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
        return Err("未能切换到大图，请在游戏的列表页点左下角按钮切到最大卡片后重试。".into());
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
    let servant = m.settled(|m| m.servant_name())?;
    m.follow("closeTargetList", "variants.main.detect")?;
    m.follow("targetSelected", "variants.servantSelect.detect")?;
    if show_large_cards(cv, frame, device, cancel, "variants.servantSelect.detect")? {
        // Changing the size scrolls the list. Opening it again shows the selected card.
        let mut m = Menu::new(cv, frame, device, cancel)?;
        m.follow("closeTargetList", "variants.main.detect")?;
        m.follow("targetSelected", "variants.servantSelect.detect")?;
    }
    let selected = Menu::new(cv, frame, device, cancel)?.settled(|m| {
        m.labelled("卸除")?
            .ok_or_else(|| "未识别所选从者标记，请在列表显示所选从者后重试".into())
    })?;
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

fn matches_record(now: &TargetReading, target: &EmberTarget) -> bool {
    same_portrait(&now.portrait, &target.portrait)
        && (now.level.current, now.level.cap, now.level.remaining)
            == (target.current, target.cap, Some(target.remaining))
        && Some(now.hp) == target.hp
        && Some(now.attack) == target.attack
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
    let page = |cv: &mut SidecarClient| {
        // Past either end the list springs back. Until 2026-12-27 such a page was
        // compared too early, so the top never seemed to be reached.
        let page = scan::settled_page(
            || {
                crate::commands::automation::cn_nav::capture_fresh_frame(cv, device, frame, cancel)?;
                list_page_signature(frame)
            },
            || cancel.wait(Duration::from_millis(90)),
        )?;
        if Menu::new(cv, frame, device, cancel)?
            .find("variants.servantSelect.detect")?
            .is_none()
        {
            return Err("从者列表已变化".into());
        }
        Ok::<_, String>(page)
    };
    let bytes = std::fs::read(frame).map_err(|e| e.to_string())?;
    let size = png::Decoder::new(bytes.as_slice())
        .read_info()
        .map_err(|e| e.to_string())?
        .info()
        .size();
    let stuck = |_| "从者列表未能翻页，请重试。".to_owned();

    // Two copies fed alike have equal numbers throughout, so nothing on the
    // enhancement page tells them apart. Only one such card may be in the list.
    let mut list = scan::BondScan::default();
    let mut audit = ListAudit::default();
    let mut complete = false;
    let mut selected = false;
    for _ in 0..400 {
        let now = page(cv)?;
        let shift = list.previous.as_ref().map_or(0, |p| p.shift_to(&now));
        let down = list.going_down;
        if list.arrive(now).map_err(stuck)? {
            complete = true;
            break;
        }
        if list.going_down {
            let hits = candidates(cv, frame, template, size)?;
            audit.observe(&hits, if down { shift } else { 0 })?;
            if let Some(point) = hits.first() {
                selected |= label(cv, frame, "卸除")?.is_some_and(|mark| on_card(mark, *point));
            }
        }
        scan::swipe_page(cv, frame, device, cancel, list.going_down)?;
    }
    if !complete {
        return Err("从者列表过长，未能核对完".into());
    }
    if audit.count == 0 {
        return Ok(None);
    }
    let accept = |cv: &mut SidecarClient| {
        let mut m = Menu::new(cv, frame, device, cancel)?;
        m.wait("variants.main.detect", 6)?;
        m.clear_autofill(|| false)?;
        let now = settled_target(cv, frame, device, cancel)?;
        if !matches_record(&now, target) {
            return Err("候选从者的卡面、等级、经验、生命或攻击与原对象不符，请核对".into());
        }
        Ok::<_, String>(Some(now.level))
    };
    if selected {
        // It is the servant already on the page. Tapping it would take it out.
        Menu::new(cv, frame, device, cancel)?.follow("closeTargetList", "variants.main.detect")?;
        return accept(cv);
    }

    // Back up from the end to the one card that was counted.
    let mut list = scan::BondScan::default();
    for _ in 0..400 {
        let now = page(cv)?;
        let ended = list.arrive(now).map_err(stuck)?;
        let hits = candidates(cv, frame, template, size)?;
        if hits.len() > 1 {
            return Err("存在多个相同卡片候选，请核对目标从者后重试".into());
        }
        if let Some(point) = hits.first() {
            Menu::new(cv, frame, device, cancel)?.tap(*point)?;
            return accept(cv);
        }
        if ended {
            return Ok(None);
        }
        scan::swipe_page(cv, frame, device, cancel, list.going_down)?;
    }
    Err("从者列表过长，未能核对完".into())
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
            m.clear_own_autofill()?;
            m.tap_element("targetSelected")?;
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
    fn a_card_is_counted_once_while_the_list_turns_and_a_copy_is_noticed() {
        // Rows of large cards are 151 lines apart, pages move by 227.
        let page = |tops: &[f64], step: f64| -> Vec<Point> {
            tops.iter()
                .map(|top| top - step * 227.)
                .filter(|top| (132. ..=394.).contains(top))
                .map(|top| Point::new(0.3, (top + 68.) / 540.))
                .collect()
        };
        for row in 0..12 {
            let top = 140. + f64::from(row) * 151.;
            let mut audit = ListAudit::default();
            for step in 0..9 {
                let shift = if step == 0 { 0 } else { 227 };
                audit.observe(&page(&[top], f64::from(step)), shift).unwrap();
            }
            assert_eq!(audit.count, 1, "row {row}");
            for other in 0..12 {
                if other == row {
                    continue;
                }
                let twin = 140. + f64::from(other) * 151.;
                let mut audit = ListAudit::default();
                let noticed = (0..9).any(|step| {
                    let shift = if step == 0 { 0 } else { 227 };
                    audit
                        .observe(&page(&[top.min(twin), top.max(twin)], f64::from(step)), shift)
                        .is_err()
                });
                assert!(noticed, "{row} and {other}");
            }
        }
        // A copy in another column, and a page that did not move at all.
        let mut audit = ListAudit::default();
        audit.observe(&[Point::new(0.3, 0.7)], 0).unwrap();
        audit.observe(&[Point::new(0.3, 0.7)], 0).unwrap();
        assert!(audit.observe(&[Point::new(0.45, 0.28)], 227).is_err());
    }

    #[test]
    fn two_equal_neighbours_are_noticed_in_every_card_size() {
        // Pitch of rows and columns on a 960 x 540 screen, for each card size.
        for (row, column) in [(151., 133.), (143., 133.), (122., 110.), (106., 90.)] {
            for (dx, dy) in [(0., row), (column, 0.), (column, row), (-column, row)] {
                for start in 0..240 {
                    let mut audit = ListAudit::default();
                    let mut noticed = false;
                    for step in 0..6 {
                        let y = 560. + f64::from(start) - f64::from(step) * 227.;
                        let cards = [(300., y), (300. + dx, y + dy)];
                        // The game shows the best match in the searched area.
                        let hits = separate_hits(rect(49, 132, 746, 530), |r| {
                            Ok(cards
                                .iter()
                                .map(|(x, y)| (x / 960., y / 540.))
                                .find(|(x, y)| {
                                    *x >= r.x - 1e-9
                                        && *y >= r.y - 1e-9
                                        && x + CARD.0 <= r.x + r.w + 1e-9
                                        && y + CARD.1 <= r.y + r.h + 1e-9
                                })
                                .map(|(x, y)| Point::new(x + CARD.0 / 2., y + CARD.1 / 2.)))
                        })
                        .unwrap();
                        let shift = if step == 0 { 0 } else { 227 };
                        noticed |= audit.observe(&hits, shift).is_err();
                        if noticed {
                            break;
                        }
                    }
                    assert!(noticed, "{row} {dx} {dy} from {start}");
                }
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
        let mut steady = Steady::default();
        let pages = [
            Err("请先清空强化素材栏再记录从者".into()),
            Ok(reading(11468, 0)),
            Ok(reading(11468, 120)),
            Ok(reading(11468, 121)),
        ];
        let looks: Vec<_> = pages.map(|page| settled_reading(&mut steady, page)).into();
        assert!(matches!(&looks[0], Look::NotYet(why) if why.contains("清空强化素材栏")));
        assert!(matches!(&looks[1], Look::NotYet(_)) && matches!(&looks[2], Look::NotYet(_)));
        assert!(matches!(&looks[3], Look::Seen(r) if (r.hp, r.portrait[0]) == (11468, 121)));
    }

    #[test]
    fn the_removal_label_marks_only_its_own_card() {
        let card = Point::new(0.431, 0.72);
        assert!(on_card(Point::new(0.43, 0.80), card));
        // The neighbours, and the card in the row below.
        for mark in [(0.577, 0.80), (0.285, 0.80), (0.431, 0.52), (0.431, 1.08)] {
            assert!(!on_card(Point::new(mark.0, mark.1), card), "{mark:?}");
        }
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
#[derive(Clone)]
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

    /// Where the scroll bar's thumb starts. None for a list without one.
    pub(crate) fn rail(&self) -> Option<usize> {
        self.thumb.map(|(start, _)| start)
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
