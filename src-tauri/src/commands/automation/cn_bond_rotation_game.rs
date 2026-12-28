//! CN six-column formation selector. Uses the existing OCR and portrait matcher;
//! never enters a quest, spends an item or opens the Dream Lantern screen.
use crate::screen::look::{none_if_absent, watch_page, Look, Patience, Steady, PAGE};
use super::*;
use crate::adb::Adb;
use crate::commands::automation::cn_enhancement_entry::{
    card_size_tiles, party_page_signature,
    scan::{settled_page, use_large_cards, CARD_SIZE_BUTTON},
    BondPage,
};
use crate::commands::catalog::load_enhancement_target;
use crate::commands::runtime::{resolve_ce_assets_dir, resolve_servant_assets_dir};
use crate::runner::{build_team_check_targets, is_grand_seat, RunConfig};
use crate::screen::{NormRect, OcrFragment, Point, Screen, SidecarClient};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) enum RotationScope {
    All,
    Slots(BTreeSet<String>),
}

pub(crate) struct RotationCheck {
    pub record: Option<RotationRecord>,
    pub scope: RotationScope,
    pub excluded: BTreeSet<String>,
    /// Servants this task has already swapped out for a full bond. They are
    /// looked for last: finding one costs time and it cannot come back in.
    pub retired: BTreeSet<u32>,
}

impl RotationCheck {
    pub(crate) fn slots<'a>(
        &'a self,
        project: &'a Project,
    ) -> impl Iterator<Item = (usize, &'a crate::models::ProjectSlot)> {
        project
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| self.includes(&slot.id))
    }

    fn includes(&self, slot: &str) -> bool {
        !self.excluded.contains(slot)
            && match &self.scope {
                RotationScope::All => true,
                RotationScope::Slots(ids) => ids.contains(slot),
            }
    }
}

pub(crate) struct RotationOutcome {
    pub project: Project,
    pub replacements: Vec<RotationPlan>,
}
#[derive(Clone)]
pub(super) struct Card {
    point: Point,
    region: NormRect,
    pub(super) bond: BondGauge,
    pub(super) selected: bool,
    in_team: bool,
    /// As printed, `16+12` for a servant that brings its own essence.
    pub(super) cost: Option<u32>,
}
fn rect(x: f64, y: f64, w: f64, h: f64) -> NormRect {
    NormRect { x, y, w, h }
}
fn compact(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}
pub(super) fn parse_gauge(s: &str) -> Option<BondGauge> {
    let text = compact(s);
    // `牵绊等级10/10` on a small card is read as `拿绊等级10/10` every time. The
    // first character says nothing the rest of the label does not.
    let (before, rest) = text.split_once("绊等级")?;
    if before.chars().count() > 1 {
        return None;
    }
    let (a, b) = rest.split_once('/')?;
    let gauge = BondGauge {
        level: a.parse().ok()?,
        cap: b.parse().ok()?,
    };
    gauge.at_cap().ok()?;
    Some(gauge)
}
fn png_size(path: &Path) -> Result<(u32, u32), String> {
    let r = png::Decoder::new(std::fs::File::open(path).map_err(|e| e.to_string())?)
        .read_info()
        .map_err(|e| e.to_string())?;
    Ok(r.info().size())
}
fn contains(r: NormRect, p: Point) -> bool {
    p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h
}
fn center(r: NormRect) -> Point {
    Point::new(r.x + r.w / 2., r.y + r.h / 2.)
}
#[cfg(test)]
pub(super) fn cards(rows: &[OcrFragment]) -> Vec<Card> {
    cards_above(rows, 0.94)
}
fn cards_above(rows: &[OcrFragment], gauge_confidence: f64) -> Vec<Card> {
    rows.iter()
        .filter(|r| r.ocr_confidence >= gauge_confidence)
        .filter_map(|row| {
            let bond = parse_gauge(&row.text)?;
            let p = center(row.region);
            let col = ((p.x - 0.155) / 0.1465).round();
            if !(0.0..=5.0).contains(&col) {
                return None;
            }
            let region = rect(0.074 + col * 0.1465, p.y - 0.0305, 0.128, 0.249);
            if region.y < 0.24 || region.y + region.h > 0.995 {
                return None;
            }
            let labelled = |text: &str| {
                rows.iter().any(|r| {
                    r.ocr_confidence >= 0.93
                        && compact(&r.text) == text
                        && contains(region, center(r.region))
                })
            };
            let mut printed: Vec<_> = rows
                .iter()
                .filter(|r| r.ocr_confidence >= 0.9 && contains(region, center(r.region)))
                .filter(|r| (0.12..0.19).contains(&(center(r.region).y - region.y)))
                .map(|r| (r.region.x, compact(&r.text)))
                .filter(|(_, t)| {
                    t.starts_with('消') || t.chars().all(|c| c.is_ascii_digit() || c == '+')
                })
                .collect();
            printed.sort_by(|a, b| a.0.total_cmp(&b.0));
            let printed: String = printed.into_iter().map(|(_, t)| t).collect();
            Some(Card {
                cost: printed
                    .trim_start_matches(|c: char| !c.is_ascii_digit())
                    .split('+')
                    .map(|part| part.parse::<u32>().ok())
                    .sum(),
                point: Point::new(region.x + region.w / 2., region.y + 0.12),
                region,
                bond,
                selected: labelled("卸除"),
                in_team: labelled("编队"),
            })
        })
        .collect()
}

/// Compact RGB grid for unchanged servants, support and all six CE strips.
/// Stored in the journal so an interrupted replacement can be read back safely.
fn signatures(path: &Path) -> Result<Vec<Vec<u8>>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut decoder = png::Decoder::new(bytes.as_slice());
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut data = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut data).map_err(|e| e.to_string())?;
    let channels = match info.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        _ => return Err("编队截图颜色格式不可用".into()),
    };
    let mut result = Vec::new();
    for ce in [false, true] {
        for slot in 0..6 {
            let x = if slot < 3 {
                0.030 + slot as f64 * 0.157
            } else {
                0.512 + (slot - 3) as f64 * 0.157
            };
            let (top, height) = if ce { (0.620, 0.082) } else { (0.315, 0.16) };
            let mut sample = Vec::new();
            for iy in 0..12 {
                for ix in 0..12 {
                    let px = ((x + 0.025 + (ix as f64 + 0.5) / 12. * 0.095) * info.width as f64)
                        as usize;
                    let py =
                        ((top + (iy as f64 + 0.5) / 12. * height) * info.height as f64) as usize;
                    let offset = (py * info.width as usize + px) * channels;
                    sample.extend_from_slice(
                        data.get(offset..offset + 3).ok_or("编队截图尺寸不完整")?,
                    );
                }
            }
            result.push(sample);
        }
    }
    Ok(result)
}
fn close_signature(a: &[u8], b: &[u8]) -> bool {
    a.len() == 432
        && b.len() == 432
        && a.iter()
            .zip(b)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>()
            <= a.len() as u64 * 13
}
pub(super) fn unchanged(before: &[Vec<u8>], after: &[Vec<u8>], skip: &[usize]) -> bool {
    before.len() == 12
        && after.len() == 12
        && (0..12)
            .filter(|i| !skip.contains(i))
            .all(|i| close_signature(&before[i], &after[i]))
}

/// Essence strips that change by themselves: a grand seat shows its three in
/// turn, and so may any support. Neither is touched by a swap.
pub(super) fn cycling_strips(project: &Project) -> Vec<usize> {
    (0..project.slots.len().min(6))
        .filter(|&i| project.slots[i].kind == "support" || is_grand_seat(project, i))
        .map(|i| 6 + i)
        .collect()
}

/// Left edge of a card on the party page.
fn card_left(index: usize) -> f64 {
    if index < 3 {
        0.030 + index as f64 * 0.157
    } else {
        0.512 + (index - 3) as f64 * 0.157
    }
}

/// `总消耗 115/117` beside the start button, and `消耗值 3+12` at the foot of the
/// card. All cards are read as one band, a narrow box cuts into the line above.
pub(super) fn seat_cost(
    total: &[OcrFragment],
    band: &[OcrFragment],
    index: usize,
) -> Option<SeatCost> {
    let only = |texts: Vec<String>| match texts.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    };
    let clear = |rows: &[OcrFragment], keep: &dyn Fn(&OcrFragment, &str) -> bool| {
        rows.iter()
            .filter(|r| r.ocr_confidence >= 0.9)
            .map(|r| (r, compact(&r.text)))
            .filter(|(r, text)| keep(r, text))
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
    };
    let total = only(clear(total, &|_, text| text.contains('/')))?;
    let (used, limit) = total.split_once('/')?;
    let left = card_left(index);
    let cost = only(clear(band, &|r, text| {
        let x = center(r.region).x;
        (left + 0.05..left + 0.157).contains(&x)
            && text.len() <= 5
            && text.starts_with(|c: char| c.is_ascii_digit())
            && text.chars().all(|c| c.is_ascii_digit() || c == '+')
    }))?;
    let parse = |s: &str| s.parse::<u32>().ok();
    let (servant, essence) = match cost.split_once('+') {
        Some((servant, essence)) => (parse(servant)?, parse(essence)?),
        None => (parse(&cost)?, 0),
    };
    Some(SeatCost {
        servant,
        essence,
        spare: parse(limit)?.checked_sub(parse(used)?)?,
    })
}

// Before opening a selector the initial TeamConfirm frame can still be
// loading support art or CE strips not covered by the project's templates.
// Only this pre-action baseline may settle. A journal or a post-edit check
// must always compare against the original baseline.
fn settled_baseline(previous: &mut Vec<Vec<u8>>, frame: Vec<Vec<u8>>, skip: &[usize]) -> bool {
    let stable = unchanged(previous, &frame, skip);
    *previous = frame;
    stable
}

pub(super) fn has_title(rows: &[OcrFragment], title: &str) -> bool {
    rows.iter()
        .filter(|r| r.ocr_confidence >= 0.85)
        .map(|r| compact(&r.text))
        .collect::<String>()
        .contains(title)
}

/// `第 5 位的从者应为「芦屋道满」`, for each seat that differs.
fn differing_seats(issues: &[crate::runner::TeamCheckIssue]) -> String {
    let seats: Vec<_> = issues
        .iter()
        .map(|issue| {
            let part = match issue.kind {
                crate::runner::TeamCheckKind::CraftEssence => "礼装",
                _ => "从者",
            };
            let seat = issue.slot_index.map_or(String::new(), |i| format!("第 {} 位的", i + 1));
            format!("{seat}{part}应为「{}」", issue.expected_name)
        })
        .collect();
    seats.join("，")
}

/// `ready` takes its own frames. An error of it ends the wait. See `screen::look`.
fn wait_for_page(
    mut ready: impl FnMut() -> Result<bool, String>,
    timeout_message: &str,
) -> Result<(), String> {
    // The time decides here. Many callers read the whole party in one look.
    let patience = Patience { looks: 2, ..PAGE };
    watch_page(patience, |_| Ok(Look::when(ready()?, (), timeout_message)))
}

struct Native<'a> {
    app: &'a crate::ProfileApp,
    project: &'a Project,
    cv: &'a mut SidecarClient,
    device: &'a Adb,
    cancel: &'a dyn Fn() -> Result<(), String>,
    frame: PathBuf,
    before: Vec<Vec<u8>>,
    chapter_clear: bool,
    /// The seat whose selector is open, with nothing tapped in it so far.
    open: Option<usize>,
    /// What the open selector has shown up to now.
    list: Option<SeenList>,
    faces: BTreeMap<u32, Vec<PathBuf>>,
}
impl Native<'_> {
    fn refresh(&mut self) -> Result<(), String> {
        (self.cancel)()?;
        let cancel = crate::device_operation::OperationCancellation::default();
        crate::commands::automation::cn_nav::capture_fresh_frame(self.cv, self.device, &self.frame, &cancel)
    }
    fn rows(&mut self, area: NormRect) -> Result<Vec<OcrFragment>, String> {
        self.cv
            .ocr_region(Some(&self.frame), area)
            .map(|r| r.fragments)
            .map_err(|e| e.to_string())
    }
    fn text(&mut self, area: NormRect) -> Result<String, String> {
        Ok(self
            .rows(area)?
            .iter()
            .filter(|r| r.ocr_confidence >= 0.9)
            .map(|r| compact(&r.text))
            .collect())
    }
    fn tap(&mut self, p: Point) -> Result<(), String> {
        (self.cancel)()?;
        let size =
            super::super::input_size_for_taps(self.device.screen_size(), png_size(&self.frame)?);
        let (x, y) = p.to_physical(size.0, size.1);
        let (dx, dy) = crate::touch::jitter_offset();
        self.device.tap(
            (x as i64 + dx as i64).clamp(0, size.0.saturating_sub(1) as i64) as u32,
            (y as i64 + dy as i64).clamp(0, size.1.saturating_sub(1) as i64) as u32,
        )?;
        for _ in 0..8 {
            (self.cancel)()?;
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }
    fn title(&mut self, title: &str) -> Result<bool, String> {
        // A lower box misses `队伍编制` on the edit page.
        Ok(has_title(&self.rows(rect(0.74, 0., 0.26, 0.20))?, title))
    }
    fn wait_for_selector(&mut self) -> Result<(), String> {
        wait_for_page(
            || {
                self.refresh()?;
                self.title("从者选择")
            },
            "未识别到从者选择页，已停止轮换",
        )
    }
    fn wait_for_team_page(&mut self, confirm_only: bool, message: &str) -> Result<(), String> {
        wait_for_page(
            || {
                self.refresh()?;
                if confirm_only {
                    self.team_confirm()
                } else {
                    self.team_page()
                }
            },
            message,
        )
    }
    fn require_selector(&mut self) -> Result<(), String> {
        if self.title("从者选择")? {
            Ok(())
        } else {
            Err("未识别到从者选择页，已停止轮换".into())
        }
    }
    fn team_confirm(&mut self) -> Result<bool, String> {
        Ok(self
            .cv
            .detect(Some(&self.frame))
            .map_err(|e| e.to_string())?
            == Screen::TeamConfirm)
    }
    fn team_page(&mut self) -> Result<bool, String> {
        Ok(self.team_confirm()? || self.title("队伍编制")?)
    }
    fn verify_project(&mut self, project: &Project) -> Result<(), String> {
        self.verify_project_within(project, Duration::from_secs(8))
    }
    /// The page can fade or slide in after the support is chosen. On 2026-12-27
    /// 20:43 one such frame was not known as the team page, the looking ended there
    /// and the right party was reported as four wrong seats.
    fn verify_project_within(
        &mut self,
        project: &Project,
        patience: Duration,
    ) -> Result<(), String> {
        if !self.team_page()? {
            return Err("请停在队伍确认页核对轮换结果".into());
        }
        let servants = resolve_servant_assets_dir(self.app).ok_or("缺少从者图片，无法核对编队")?;
        let ces = resolve_ce_assets_dir(self.app);
        let plan = build_team_check_targets(
            project,
            Some(&servants),
            ces.as_deref(),
            crate::Server::Cn,
        )?;
        let chapter_clear = self.chapter_clear;
        let differs = |seats: &str| {
            if chapter_clear {
                format!("游戏内编队与所选队伍不一致，无法自动换人。{seats}。请核对从者和礼装后重新核对并继续")
            } else {
                format!("游戏编队与任务的从者／礼装不一致，未继续出击。{seats}")
            }
        };
        let looks = Patience {
            time: patience,
            looks: 3,
            pause: Duration::from_millis(180),
        };
        let mut reason = "请停在队伍确认页核对轮换结果".to_owned();
        watch_page(looks, |number| {
            // Only a frame of the team page can say anything about the party.
            if number > 0 {
                self.refresh()?;
                if !self.team_page()? {
                    return Ok(Look::NotYet(reason.clone()));
                }
            }
            let (issues, _) = self
                .cv
                .verify_team_slots(&self.frame, &plan.formation)
                .map_err(|e| e.to_string())?;
            reason = differs(&differing_seats(&issues));
            Ok(Look::when(issues.is_empty(), (), &reason))
        })
    }
    fn capture_baseline(&mut self) -> Result<(), String> {
        self.refresh()?;
        self.verify_project(self.project)?;
        let cycling = cycling_strips(self.project);
        let mut previous = if self.team_confirm()? {
            signatures(&self.frame)?
        } else {
            Vec::new()
        };
        wait_for_page(
            || {
                self.refresh()?;
                if !self.team_confirm()? {
                    previous.clear();
                    return Ok(false);
                }
                self.verify_project(self.project)?;
                if !self.team_confirm()? {
                    previous.clear();
                    return Ok(false);
                }
                Ok(settled_baseline(&mut previous, signatures(&self.frame)?, &cycling))
            },
            "队伍确认页的编队或礼装尚未稳定，请核对后重试",
        )?;
        self.before = previous;
        Ok(())
    }

    /// Parts of the picture that say nothing about an unwanted change.
    fn moving(&self, plan: Option<&RotationPlan>) -> Vec<usize> {
        let mut skip = cycling_strips(self.project);
        if let Some(plan) = plan {
            let slot = plan.slot_index as usize;
            skip.push(slot);
            if plan.drop_essence {
                skip.push(6 + slot);
            }
        }
        skip
    }

    fn seat_cost(&mut self, index: usize) -> Option<SeatCost> {
        let total = self.rows(rect(0.70, 0.88, 0.15, 0.12)).ok()?;
        let band = self.rows(rect(0.02, 0.80, 0.96, 0.06)).ok()?;
        seat_cost(&total, &band, index)
    }

    /// A fading page can hide the numbers for a moment.
    fn read_seat_cost(&mut self, index: usize) -> Result<Option<SeatCost>, String> {
        // The numbers may be missing for good. That is an answer as well.
        none_if_absent(watch_page(PAGE, |number| {
            if number > 0 {
                self.refresh()?;
            }
            Ok(self.seat_cost(index).map_or(Look::NotYet(String::new()), Look::Seen))
        }))
    }

    fn verify_returned_team(
        &mut self,
        expected: &Project,
        plan: Option<&RotationPlan>,
        message: &str,
    ) -> Result<(), String> {
        let skip = self.moving(plan);
        wait_for_page(
            || {
                self.refresh()?;
                if !self.team_confirm()? {
                    return Ok(false);
                }
                self.verify_project(expected)?;
                Ok(
                    self.team_confirm()?
                        && unchanged(&self.before, &signatures(&self.frame)?, &skip),
                )
            },
            message,
        )
    }

    /// The page fades in after the selector closes, and faces are known before the
    /// picture is as bright as the recorded one. On 2026-12-27 a single look stopped
    /// a run although nothing had changed.
    fn wait_until_unchanged(
        &mut self,
        plan: Option<&RotationPlan>,
        message: &str,
    ) -> Result<(), String> {
        let skip = self.moving(plan);
        wait_for_page(
            || {
                let same = unchanged(&self.before, &signatures(&self.frame)?, &skip);
                if !same {
                    self.refresh()?;
                }
                Ok(same)
            },
            message,
        )
    }

    /// Empties the essence of one seat inside the unsaved edit. The page prints
    /// the party cost, which proves that the tap took off exactly this one.
    fn remove_essence(&mut self, index: usize) -> Result<(), String> {
        const TOTAL: (f64, f64, f64, f64) = (0.17, 0.13, 0.18, 0.09);
        let seat = self
            .read_seat_cost(index)?
            .filter(|s| s.essence > 0)
            .ok_or("未能读清要卸下的礼装，未改动编队")?;
        self.tap(Point::new(card_left(index) + 0.074, 0.66))?;
        wait_for_page(
            || {
                self.refresh()?;
                self.title("礼装选择")
            },
            "未识别到概念礼装选择页，未改动编队",
        )?;
        let used = |game: &mut Self| -> Result<Option<u32>, String> {
            let (x, y, w, h) = TOTAL;
            let text = game.text(rect(x, y, w, h))?;
            Ok(text.split_once('/').and_then(|(used, _)| used.parse().ok()))
        };
        let expected = used(self)?
            .and_then(|used| used.checked_sub(seat.essence))
            .ok_or("未能读清总消耗，未改动编队")?;
        let hits: Vec<_> = self
            .rows(rect(0.06, 0.50, 0.90, 0.50))?
            .into_iter()
            .filter(|r| r.ocr_confidence >= 0.93 && compact(&r.text) == "卸除")
            .collect();
        let [remove] = hits.as_slice() else {
            return Err("未找到当前礼装的「卸除」按钮，未改动编队".into());
        };
        self.tap(center(remove.region))?;
        wait_for_page(
            || {
                self.refresh()?;
                Ok(self.title("礼装选择")? && used(self)? == Some(expected))
            },
            "卸下礼装后总消耗不符，编队尚未保存，请在游戏里取消编制",
        )?;
        if !self.text(rect(0.80, 0.35, 0.17, 0.14))?.contains('定') {
            return Err("未识别到礼装页的「决定」，编队尚未保存，请在游戏里取消编制".into());
        }
        self.tap(Point::new(0.885, 0.423))?;
        self.wait_for_team_page(false, "卸下礼装后未回到编队，编队尚未保存，请在游戏里核对")
    }

    fn open_slot(&mut self, index: usize) -> Result<(), String> {
        if !self.team_page()? {
            return Err("打开候补前页面已变化".into());
        }
        let x = if index < 3 {
            0.104 + index as f64 * 0.157
        } else {
            0.586 + (index - 3) as f64 * 0.157
        };
        self.tap(Point::new(x, 0.40))?;
        self.wait_for_selector()?;
        if !self
            .text(rect(0.81, 0.13, 0.14, 0.095))?
            .contains("牵绊等级顺序")
        {
            self.tap(Point::new(0.878, 0.18))?;
            self.refresh()?;
            let rows = self.rows(rect(0.15, 0.20, 0.70, 0.40))?;
            let hits: Vec<_> = rows
                .iter()
                .filter(|r| r.ocr_confidence >= 0.94 && compact(&r.text) == "牵绊等级顺序")
                .collect();
            if hits.len() != 1 {
                return Err("未能找到牵绊等级排序，请核对从者列表".into());
            }
            self.tap(center(hits[0].region))?;
            self.refresh()?;
            if !self.text(rect(0.35, 0.04, 0.3, 0.09))?.contains("筛选设定") {
                return Err("排序设定页面已变化".into());
            }
            self.tap(Point::new(0.667, 0.883))?;
            self.wait_for_selector()?;
        }
        // `cards` reads the six columns of the largest size only.
        use_large_cards(
            self,
            |game| {
                game.refresh()?;
                game.require_selector()?;
                card_size_tiles(&game.frame)
            },
            |game| {
                game.tap(CARD_SIZE_BUTTON)?;
                game.refresh()
            },
            || std::thread::sleep(Duration::from_millis(200)),
        )?;
        self.require_selector()?;
        if matches!(card_size_tiles(&self.frame)?, Some(3 | 4)) {
            return Err("未能切换到大图，请在游戏的从者选择页点左下角按钮切到最大卡片后重试".into());
        }
        self.open = Some(index);
        self.list = None;
        Ok(())
    }
    fn faces(&mut self, id: u32) -> Result<Vec<PathBuf>, String> {
        if let Some(faces) = self.faces.get(&id) {
            return Ok(faces.clone());
        }
        let data = servants_data()?;
        let key = &data
            .iter()
            .find(|s| s.id == id)
            .ok_or("候补从者不在资料目录中")?
            .variant_key;
        let faces = load_enhancement_target(self.app, key)?.face_template_paths;
        self.faces.insert(id, faces.clone());
        Ok(faces)
    }
    /// Whether the portrait is anywhere on this page. It takes a tenth of the time
    /// that reading the page does, so only a page with the right face is read.
    fn shows(&mut self, frame: &Path, id: u32) -> Result<bool, String> {
        let size = card_face_size(frame)?;
        for face in self.faces(id)? {
            let found = self
                .cv
                .find_region_with_template_crop_full(
                    Some(frame),
                    &face,
                    rect(0.06, 0.24, 0.88, 0.755),
                    CARD_FACE,
                    Some((size, size)),
                    0.93,
                )
                .map_err(|e| e.to_string())?;
            if found.found {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn matches_above(
        &mut self,
        frame: &Path,
        id: u32,
        only_selected: bool,
        gauge_confidence: f64,
        face_score: f64,
    ) -> Result<Vec<Card>, String> {
        let rows = self
            .cv
            .ocr_region(Some(frame), rect(0.06, 0.24, 0.88, 0.755))
            .map_err(|e| e.to_string())?
            .fragments;
        let faces = self.faces(id)?;
        let size = card_face_size(frame)?;
        let mut hits = Vec::new();
        for card in cards_above(&rows, gauge_confidence)
            .into_iter()
            .filter(|c| !only_selected || c.selected)
        {
            for face in &faces {
                let found = self
                    .cv
                    .find_region_with_template_crop_full(
                        Some(frame),
                        face,
                        card.region,
                        CARD_FACE,
                        Some((size, size)),
                        face_score,
                    )
                    .map_err(|e| e.to_string())?;
                if found.found {
                    hits.push(card);
                    break;
                }
            }
        }
        Ok(hits)
    }
    fn swipe(&mut self, down: bool) -> Result<(), String> {
        (self.cancel)()?;
        let (w, h) =
            super::super::input_size_for_taps(self.device.screen_size(), png_size(&self.frame)?);
        // As much overlap as the Dream Lantern list, whose page check this uses.
        let (from, to) = if down { (0.78, 0.36) } else { (0.36, 0.78) };
        let point = |y: f64| (w * 9 / 10, (h as f64 * y).round().clamp(0.0, h.saturating_sub(1) as f64) as u32);
        crate::touch::swipe_settled_with_cv(&self.device, self.cv, (w, h), point(from), point(to), 360, 220)?;
        std::thread::sleep(Duration::from_millis(160));
        Ok(())
    }
    fn page(&mut self) -> Result<BondPage, String> {
        settled_page(
            || {
                self.refresh()?;
                party_page_signature(&self.frame)
            },
            || std::thread::sleep(Duration::from_millis(90)),
        )
    }
    /// Swipes once. A list that moved is still the list. Otherwise something may
    /// cover it, so the title is read before the next swipe.
    fn turn(&mut self, down: bool, last: &BondPage) -> Result<BondPage, String> {
        self.swipe(down)?;
        let page = self.page()?;
        if !page.has_thumb() || !last.moved(&page, down) {
            self.require_selector()?;
        }
        Ok(page)
    }
    fn keep_page(&mut self, list: &mut SeenList, page: &BondPage) -> Result<(), String> {
        let dir = self.frame.parent().ok_or("缺少临时截图目录")?;
        let kept = dir.join(format!("list-{}.png", list.pages.len()));
        std::fs::copy(&self.frame, &kept).map_err(|e| e.to_string())?;
        list.pages.push((kept, page.rail()));
        Ok(())
    }
    /// The servant's card as the list showed it, and where that was. Pages seen for
    /// an earlier candidate are looked through first, so the list is walked once
    /// however many are wanted.
    fn seen_card(
        &mut self,
        id: u32,
        selected: bool,
    ) -> Result<Option<(Card, Option<usize>)>, String> {
        let mut list = match self.list.take() {
            Some(list) => list,
            None => {
                let page = self.page()?;
                self.require_selector()?;
                // The own card is at its full bond, so whoever still earns stands
                // below it in the usual order.
                let down = !self.text(rect(0.95, 0.12, 0.05, 0.05))?.contains('升');
                let mut list = SeenList {
                    walk: ListWalk::new(page.clone(), down),
                    pages: Vec::new(),
                };
                self.keep_page(&mut list, &page)?;
                list
            }
        };
        let found = self.seen_in(&mut list, id, selected);
        self.list = Some(list);
        found
    }
    fn seen_in(
        &mut self,
        list: &mut SeenList,
        id: u32,
        selected: bool,
    ) -> Result<Option<(Card, Option<usize>)>, String> {
        let (mut next, mut unread) = (0, false);
        // The kept pages say nothing about what the game shows by now.
        let mut live = false;
        loop {
            while let Some((frame, rail)) = list.pages.get(next).cloned() {
                next += 1;
                if !self.shows(&frame, id)? {
                    continue;
                }
                // A page can end in the middle of a card. The next one shows it whole.
                match self.one_card(&frame, id, selected)? {
                    Some(card) => return Ok(Some((card, rail))),
                    // A copy that is not in this seat was read well enough.
                    None => unread = !selected,
                }
            }
            if !std::mem::replace(&mut live, true) {
                self.refresh()?;
                self.require_selector()?;
            }
            match list.walk.next(&mut |down, last| self.turn(down, last))? {
                Some(page) => self.keep_page(list, &page)?,
                None if unread => {
                    return Err("候补的头像找到了，但没能读清羁绊等级，未更换".into())
                }
                None => return Ok(None),
            }
        }
    }
    fn one_card(
        &mut self,
        frame: &Path,
        id: u32,
        selected: bool,
    ) -> Result<Option<Card>, String> {
        let mut hits = self.matches_above(frame, id, selected, 0.94, 0.93)?;
        if hits.len() > 1 {
            return Err("同一从者存在多个可选实例，请先整理候补或筛选列表".into());
        }
        Ok(hits.pop())
    }
    /// Swipes back to where the servant was seen and reads the live card.
    fn bring_up(&mut self, id: u32) -> Result<Option<Card>, String> {
        let Some((_, target)) = self.seen_card(id, false)? else {
            return Ok(None);
        };
        let mut page = self.page()?;
        self.require_selector()?;
        let mut down = page.rail().zip(target).is_none_or(|(at, target)| target >= at);
        let mut end = ListEnd::at(page.clone());
        let mut turned = false;
        for _ in 0..2 * MAX_PAGES {
            let frame = self.frame.clone();
            if self.shows(&frame, id)? {
                self.require_selector()?;
                if let Some(card) = self.one_card(&frame, id, false)? {
                    return Ok(Some(card));
                }
            }
            let passed = page
                .rail()
                .zip(target)
                .is_some_and(|(at, target)| if down { at > target } else { at < target });
            let ended = passed || {
                let next = self.turn(down, &page)?;
                page = next.clone();
                end.reached(next, down)?
            };
            if ended {
                if turned {
                    break;
                }
                (turned, down) = (true, !down);
                end = ListEnd::at(page.clone());
            }
        }
        Ok(None)
    }
    /// Opening a seat centers its own card, the only one with `卸除`. The party
    /// picture has already named the servant, so a softer reading is enough when
    /// two frames in a row agree on the bond. Clear cards were read on 2026-12-27
    /// at 0.946 of 0.94 and 0.942 of 0.93, too close to search the whole list for.
    fn active_card(&mut self, id: u32) -> Result<Option<Card>, String> {
        const OWN_CARD: Patience = Patience {
            time: Duration::from_secs(2),
            looks: 8,
            pause: Duration::from_millis(250),
        };
        let mut steady = Steady::default();
        none_if_absent(watch_page(OWN_CARD, |number| {
            if number > 0 {
                self.refresh()?;
            }
            self.require_selector()?;
            let frame = self.frame.clone();
            let mut hits = self.matches_above(&frame, id, true, 0.80, 0.85)?;
            Ok(match (hits.pop(), hits.is_empty()) {
                (Some(card), true) => steady.accept(card, |a: &Card, b| a.bond == b.bond, ""),
                _ => {
                    steady.forget();
                    Look::NotYet(String::new())
                }
            })
        }))
    }
    fn find_card(&mut self, id: u32, selected: bool) -> Result<Option<Card>, String> {
        if selected {
            if let Some(card) = self.active_card(id)? {
                return Ok(Some(card));
            }
        }
        Ok(self.seen_card(id, selected)?.map(|(card, _)| card))
    }
    fn close_selector(&mut self) -> Result<(), String> {
        self.require_selector()?;
        (self.open, self.list) = (None, None);
        self.tap(Point::new(0.07, 0.06))?;
        self.wait_for_team_page(false, "关闭候补列表后未回到编队")
    }
    fn finish_edit(&mut self) -> Result<(), String> {
        if self.team_confirm()? {
            return Ok(());
        }
        if !self.title("队伍编制")? || self.text(rect(0.84, 0.87, 0.15, 0.12))? != "决定" {
            return Err("未识别到安全的编队保存按钮，未继续出击".into());
        }
        self.tap(Point::new(0.91, 0.93))?;
        // The edit page also has a team title. Saving requires the confirmation screen.
        self.wait_for_team_page(true, "编队已保存，尚未回到任务确认页；请核对后续跑")
    }
}
/// 1000 large cards take about 120 swipes each way.
const MAX_PAGES: usize = 200;
/// The part of a portrait that no badge of a large card covers.
const CARD_FACE: NormRect = NormRect { x: 0.2, y: 0.28, w: 0.6, h: 0.34 };

fn card_face_size(frame: &Path) -> Result<u32, String> {
    Ok((png_size(frame)?.0 as f64 * 0.124).round() as u32)
}

struct SeenList {
    walk: ListWalk,
    /// Every page kept as a picture, with the start of its scroll bar.
    pages: Vec<(PathBuf, Option<usize>)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Leg {
    First,
    /// From one end back to the origin, over pages already seen.
    Back,
    Second,
    Done,
}

/// Walks a list from where it opened to one end, then from there past the
/// starting point to the other end. No page is handed out twice.
struct ListWalk {
    end: ListEnd,
    origin: Option<usize>,
    down: bool,
    leg: Leg,
    /// Swipes made in the present direction, over all calls.
    swipes: usize,
}
impl ListWalk {
    fn new(page: BondPage, down: bool) -> Self {
        Self {
            origin: page.rail(),
            end: ListEnd::at(page),
            down,
            leg: Leg::First,
            swipes: 0,
        }
    }
    fn next(
        &mut self,
        turn: &mut impl FnMut(bool, &BondPage) -> Result<BondPage, String>,
    ) -> Result<Option<BondPage>, String> {
        while self.leg != Leg::Done {
            if self.swipes >= MAX_PAGES {
                return Err("候补列表未完成核对，请检查筛选条件".into());
            }
            self.swipes += 1;
            let down = self.down == (self.leg == Leg::First);
            let page = turn(down, &self.end.last)?;
            if self.end.reached(page.clone(), down)? {
                self.leg = match self.leg {
                    Leg::First => Leg::Back,
                    _ => Leg::Done,
                };
                (self.end.still, self.swipes) = (0, 0);
                continue;
            }
            if self.leg == Leg::Back {
                let back = self.origin.zip(page.rail()).is_none_or(|(origin, at)| {
                    if down { at >= origin } else { at <= origin }
                });
                if !back {
                    continue;
                }
                self.leg = Leg::Second;
            }
            return Ok(Some(page));
        }
        Ok(None)
    }
}

struct ListEnd {
    last: BondPage,
    still: u8,
}
impl ListEnd {
    fn at(page: BondPage) -> Self {
        Self { last: page, still: 0 }
    }
    /// A swipe that turned nothing marks the end if the scroll bar agrees.
    /// Elsewhere it was lost: a candidate further on must not be passed over. A
    /// list too short for a scroll bar has to stand still twice.
    fn reached(&mut self, page: BondPage, down: bool) -> Result<bool, String> {
        let moved = self.last.moved(&page, down);
        self.last = page;
        self.still = if moved { 0 } else { self.still + 1 };
        if self.still == 0 || (self.still == 1 && !self.last.at_edge(down)) {
            return Ok(false);
        }
        if self.last.has_thumb() && !self.last.at_edge(down) {
            return Err("从者列表滑动未生效，未核对完候补，请查看游戏画面后重试".into());
        }
        Ok(true)
    }
}
impl RotationGame for Native<'_> {
    fn position(&mut self, plan: &RotationPlan) -> Result<RotationPosition, String> {
        self.refresh()?;
        // The party was proven before this selector opened, and nobody was tapped.
        if self.open == Some(plan.slot_index as usize) && self.title("从者选择")? {
            return Ok(RotationPosition::Original);
        }
        (self.open, self.list) = (None, None);
        if !self.team_page()? {
            return Ok(RotationPosition::Unknown);
        }
        let expected = apply_plan(self.project, plan)?;
        // One of the two parties does not match, so do not wait long for the first.
        if self
            .verify_project_within(&expected, Duration::from_secs(2))
            .is_ok()
        {
            return Ok(RotationPosition::Replaced);
        }
        if self.verify_project(self.project).is_ok()
            && self.wait_until_unchanged(None, "编队画面变化").is_ok()
        {
            return Ok(RotationPosition::Original);
        }
        Ok(RotationPosition::Unknown)
    }
    fn select(&mut self, plan: &RotationPlan) -> Result<(), String> {
        if plan.drop_essence {
            self.remove_essence(plan.slot_index as usize)?;
        }
        if self.open != Some(plan.slot_index as usize) {
            self.open_slot(plan.slot_index as usize)?;
            let source = self
                .find_card(plan.old_servant_id, true)?
                .ok_or("当前从者未能重新核对")?;
            if source.bond != plan.source_bond
                || !source.bond.needs_rotation(plan.target_bond_level)?
            {
                return Err("当前从者的羁绊状态已变化".into());
            }
        }
        let card = self
            .bring_up(plan.new_servant_id)?
            .ok_or("候补从者已不在可选列表")?;
        if card.bond != plan.candidate_bond
            || !card.bond.candidate_eligible(plan.target_bond_level)?
            || card.in_team || card.selected
            || plan.candidate_cost != card.cost.or_else(|| cn_servant_cost(plan.new_servant_id))
        {
            return Err("候补已变化或在队伍中，未更换".into());
        }
        (self.open, self.list) = (None, None);
        self.tap(card.point)?;
        // No second tap if the selector reports cost/filter problems.
        self.wait_for_team_page(false, "游戏未接受换人，请核对费用上限或候补条件")
    }
    fn verify(&mut self, plan: &RotationPlan) -> Result<(), String> {
        let expected = apply_plan(self.project, plan)?;
        self.refresh()?;
        self.verify_project(&expected)?;
        self.wait_until_unchanged(Some(plan), "非轮换位置或礼装发生变化，请核对全队后续跑")?;
        // Also covers the seats whose essences cannot be compared by picture.
        let seat = self.read_seat_cost(plan.slot_index as usize)?;
        if (plan.drop_essence && seat.is_none_or(|s| s.essence != 0))
            || (plan.spare_after.is_some() && seat.map(|s| s.spare) != plan.spare_after)
        {
            return Err("换人后的总消耗与计划不符，编队尚未保存，请在游戏里核对".into());
        }
        self.finish_edit()?;
        self.verify_returned_team(
            &expected,
            Some(plan),
            "保存后全队或礼装核对未通过",
        )
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Pick {
    pub id: u32,
    pub bond: BondGauge,
    pub ce: Option<u32>,
    /// The cost this choice relies on, printed or else from the catalog.
    pub cost: Option<u32>,
    pub drop_essence: bool,
}

/// `look` reads the card in the selector, or None if it cannot be used. The
/// printed cost counts an essence that the servant brings along, so the final
/// order is only known here. The second list is too dear.
pub(super) fn pick(
    seat: Option<SeatCost>,
    ids: impl Iterator<Item = (u32, Option<u32>)>,
    catalog: impl Fn(u32) -> Option<u32>,
    mut look: impl FnMut(u32) -> Result<Option<(BondGauge, Option<u32>)>, String>,
) -> Result<(Option<Pick>, Vec<u32>), String> {
    let fit = |cost: Option<u32>| match (seat, cost) {
        (Some(seat), Some(cost)) => seat.fit(cost),
        _ => CostFit::Unknown,
    };
    let mut best: Option<(CostFit, Pick)> = None;
    let mut over = Vec::new();
    for (id, ce) in ids {
        // A card never costs less than the catalog says. Do not search the list
        // for somebody who cannot do better.
        let listed = catalog(id);
        if listed.is_some() && best.as_ref().is_some_and(|(best, _)| fit(listed) >= *best) {
            continue;
        }
        let Some((bond, printed)) = look(id)? else {
            continue;
        };
        let cost = printed.or(listed);
        let fit = fit(cost);
        if fit == CostFit::Over {
            over.push(id);
            continue;
        }
        if best.as_ref().is_none_or(|(best, _)| fit < *best) {
            best = Some((
                fit,
                Pick {
                    id,
                    bond,
                    ce,
                    cost,
                    drop_essence: fit == CostFit::WithoutEssence,
                },
            ));
        }
        // The list comes sorted, so nobody after this one is preferred.
        if fit <= CostFit::Cheaper || seat.is_none() {
            break;
        }
    }
    Ok((best.map(|(_, pick)| pick), over))
}

/// Keeps the order, with the servants swapped out for a full bond at the end.
fn retired_last<'a>(
    mut ids: impl Iterator<Item = (u32, Option<u32>)> + 'a,
    retired: &'a BTreeSet<u32>,
) -> impl Iterator<Item = (u32, Option<u32>)> + 'a {
    let mut held = std::collections::VecDeque::new();
    std::iter::from_fn(move || {
        for next in ids.by_ref() {
            if !retired.contains(&next.0) {
                return Some(next);
            }
            held.push_back(next);
        }
        held.pop_front()
    })
}

pub(crate) fn rotate_on_team_confirm(
    app: &crate::ProfileApp,
    project: &Project,
    config: &RunConfig,
    cv: &mut SidecarClient,
    device: &Adb,
    cancel: &dyn Fn() -> Result<(), String>,
    check: &RotationCheck,
    current_slot: &mut Option<String>,
    persist: &mut dyn FnMut(&RotationRecord) -> Result<(), String>,
) -> Result<RotationOutcome, String> {
    let no_change = || RotationOutcome {
        project: project.clone(),
        replacements: Vec::new(),
    };
    let defaults = BondRotationSettings::default();
    let settings = if config.chapter_clear {
        project.bond_rotation.as_ref()
    } else {
        config.bond_rotation.as_ref()
    }
    .unwrap_or(&defaults);
    let policy = config.auto_dreamfire.as_ref();
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut native = Native {
        app,
        project,
        cv,
        device,
        cancel,
        frame: dir.path().join("rotation.png"),
        before: Vec::new(),
        chapter_clear: config.chapter_clear,
        open: None,
        list: None,
        faces: BTreeMap::new(),
    };
    if let Some(previous) = &check.record {
        *current_slot = Some(previous.plan.slot_id.clone());
        if previous.before_signatures.len() != 12 {
            return Err("上次换人缺少全队核对记录，请人工检查后重新开始任务".into());
        }
        let mut record = previous.clone();
        native.before = record.before_signatures.clone();
        // The confirmation page shows the saved party. If that is still the old
        // one, nothing was changed or the owner undid it. Choose afresh.
        let untouched = record.phase != RotationPhase::Verified
            && matches!(native.position(&record.plan)?, RotationPosition::Original)
            && native.team_confirm()?;
        if !untouched {
            execute_rotation(&mut native, &mut record, persist)?;
            return Ok(RotationOutcome {
                project: apply_plan(project, &record.plan)?,
                replacements: vec![record.plan],
            });
        }
    }
    // A receipt may describe an already completed swap. Inspect it before
    // applying the rules for new selections, including newly locked slots.
    let protected = protected_slots(app, project)?;
    validate_settings(project, settings, &protected)?;
    native.capture_baseline()?;
    let occupied: BTreeSet<_> = project
        .slots
        .iter()
        .filter(|s| s.kind == "servant")
        .filter_map(|s| s.servant_id)
        .collect();
    for (index, slot) in check.slots(project) {
        let selection =
            |gauge| selection_for_slot(project, index, settings, policy, &protected, gauge);
        if selection(None)?.is_none() {
            continue;
        }
        *current_slot = Some(slot.id.clone());
        let old = slot.servant_id.ok_or("轮换槽位尚未配置")?;
        let live = native.read_seat_cost(index)?;
        let seat = live.or_else(|| SeatCost::of(old));
        native.open_slot(index)?;
        let source = native
            .find_card(old, true)?
            .ok_or("未能核对当前槽位从者及羁绊上限")?;
        let choice = match selection(Some(&source.bond)) {
            Ok(Some(choice)) => choice,
            other => {
                native.close_selector()?;
                other?;
                continue;
            }
        };
        let successor = matches!(choice, Selection::Successor(_));
        let target = if successor {
            Some(15)
        } else {
            settings.target_bond_level
        };
        let mut automatic = if choice == Selection::Autofill {
            match crate::commands::projects::autofill::rotation_choices(
                app, project, index, settings,
            ) {
                Ok(choices) => Some(choices),
                Err(e) => {
                    native.close_selector()?;
                    return Err(e);
                }
            }
        } else {
            None
        };
        // A fixed essence stays. Then only the party's spare cost counts.
        let seat = seat.map(|mut seat| {
            if keeps_essence(settings, &slot.id) {
                seat.essence = 0;
            }
            seat
        });
        let (listed, mut too_dear) = by_cost(
            seat,
            match choice {
                Selection::Listed(ids) | Selection::Successor(ids) => ids,
                Selection::Autofill => vec![],
            },
            cn_servant_cost,
        );
        let mut listed = listed.into_iter();
        let mut seen = BTreeSet::new();
        let next = || loop {
            let next = match &mut automatic {
                Some(choices) => choices.next(),
                None => listed.next().map(|id| (id, None)),
            }?;
            if !occupied.contains(&next.0) && seen.insert(next.0) {
                return Some(next);
            }
        };
        let next = retired_last(std::iter::from_fn(next), &check.retired);
        let (selected, over) = pick(seat, next, cn_servant_cost, |id| {
            (native.cancel)()?;
            let card = native.find_card(id, false)?;
            Ok(match card {
                Some(card)
                    if !card.selected
                        && !card.in_team
                        && card.bond.candidate_eligible(target)? =>
                {
                    Some((card.bond, card.cost))
                }
                _ => None,
            })
        })?;
        too_dear.extend(over);
        let planned = (|| -> Result<RotationPlan, String> {
            let Pick {
                id,
                bond,
                ce,
                cost: card_cost,
                drop_essence,
            } = selected.ok_or_else(|| {
                format!(
                    "{} 号位{}",
                    index + 1,
                    if !too_dear.is_empty() {
                        "没有 Cost 放得下的候补，卸下本位礼装也会超出。请加一名 Cost 更低的候补"
                    } else if successor {
                        "没有可接替的未满 15 绊候补，请核对列表与当前羁绊上限"
                    } else {
                        "没有符合目标且可继续积累羁绊的候补，请核对持有、Cost 与羁绊"
                    }
                )
            })?;
            // The live selector resolves one seat per transaction. Keep the
            // ordinary planner's slot, occupancy and command checks on every path.
            let one_seat = BondRotationSettings {
                enabled: true,
                target_bond_level: target,
                slots: vec![crate::models::BondRotationSlot {
                    slot_id: slot.id.clone(),
                    candidates: vec![id],
                }],
                ..Default::default()
            };
            let gauges = BTreeMap::from([(old, source.bond), (id, bond)]);
            let mut plan = plan_rotations(project, &one_seat, &protected, &gauges)?
                .into_iter()
                .next()
                .ok_or("当前槽位已无需轮换")?;
            apply_plan(project, &plan)?;
            if automatic.is_some() || successor {
                let suggestion = ce
                    .map(|id| {
                        format!(
                            "建议手动核对并改用「{}」",
                            crate::commands::projects::autofill::rotation_ce_name(id)
                        )
                    })
                    .unwrap_or_else(|| "请核对原礼装".into());
                plan.equipment_advice = Some(format!(
                    "{} 号位仅换从者，保留礼装。{suggestion}",
                    index + 1
                ));
            }
            plan.candidate_cost = card_cost;
            // An essence that comes along may replace the one in the seat.
            plan.spare_after = live
                .zip(card_cost.filter(|_| card_cost == cn_servant_cost(id)))
                .and_then(|(seat, cost)| {
                    (seat.spare + seat.servant + if drop_essence { seat.essence } else { 0 })
                        .checked_sub(cost)
                });
            if drop_essence {
                plan.drop_essence = true;
                plan.equipment_advice = Some(format!(
                    "{} 号位为腾出 Cost 已卸下礼装，再换上候补",
                    index + 1
                ));
            }
            Ok(plan)
        })();
        let plan = match planned {
            Ok(plan) => plan,
            Err(error) => {
                native.close_selector()?;
                return Err(error);
            }
        };
        // The essence comes off on the team page. Otherwise the list stays open
        // and the chosen card is tapped right there.
        if plan.drop_essence {
            native.close_selector()?;
        }
        let mut record = RotationRecord {
            plan: plan.clone(),
            phase: RotationPhase::Planned,
            before_signatures: native.before.clone(),
        };
        persist(&record)?;
        execute_rotation(&mut native, &mut record, persist)?;
        return Ok(RotationOutcome {
            project: apply_plan(project, &plan)?,
            replacements: vec![plan],
        });
    }
    *current_slot = None;
    // Opening and closing a selector must leave a stable confirmation page.
    native.verify_project(project)?;
    native.wait_until_unchanged(None, "读取羁绊后编队画面变化，请核对再继续")?;
    native.finish_edit()?;
    native.verify_returned_team(project, None, "返回任务页后编队或礼装变化，已停止")?;
    Ok(no_change())
}

#[test]
fn selector_waits_through_blank_transition_frames() {
    let mut frames = 0;
    wait_for_page(
        || {
            frames += 1;
            let rows = if frames == 3 {
                vec![OcrFragment {
                    text: "从者选择".into(),
                    ocr_confidence: 0.85,
                    region: rect(0.80, 0.02, 0.16, 0.08),
                }]
            } else {
                vec![]
            };
            Ok(has_title(&rows, "从者选择"))
        },
        "selector timed out",
    )
    .unwrap();
    assert_eq!(frames, 3);
}

#[test]
fn team_confirm_waits_for_support_and_ce_art_but_never_rebases_after_edit() {
    let loaded = vec![vec![140; 432]; 12];
    let mut loading = loaded.clone();
    loading[2].fill(20);
    loading[8].fill(0);
    let mut previous = Vec::new();
    assert!(!settled_baseline(&mut previous, loading.clone(), &[]));
    assert!(!settled_baseline(&mut previous, loaded.clone(), &[]));
    assert!(settled_baseline(&mut previous, loaded.clone(), &[]));
    let baseline = previous;
    let mut frames = [loading, loaded.clone()].into_iter();
    wait_for_page(
        || Ok(unchanged(&baseline, &frames.next().unwrap(), &[])),
        "未恢复",
    )
    .unwrap();
    for index in 0..12 {
        let mut changed = loaded.clone();
        changed[index].fill(10);
        assert!(!unchanged(&baseline, &changed, &[]));
        assert_eq!(unchanged(&baseline, &changed, &[3]), index == 3);
    }
}

#[test]
fn protected_front_support_and_empty_back_do_not_open_any_rotation_selector() {
    let project: Project = serde_json::from_value(serde_json::json!({
        "id":"rotation-confirm", "name":"test",
        "slots":[
            {"id":"slot-0","type":"servant","servantId":426},
            {"id":"slot-1","type":"servant","servantId":450},
            {"id":"slot-2","type":"support","craftEssenceId":910},
            {"id":"slot-3","type":"servant"},
            {"id":"slot-4","type":"servant"},
            {"id":"slot-5","type":"servant"}
        ],
        "bondRotation":{"autoFill":true,"enabled":true,"targetBondLevel":9},
        "autoDreamfire":{"enabled":true,"whitelistServantIds":[426,450]}
    }))
    .unwrap();
    let check = RotationCheck {
        record: None,
        scope: RotationScope::All,
        excluded: BTreeSet::new(),
        retired: BTreeSet::new(),
    };
    let protected = BTreeSet::from(["slot-0".to_owned(), "slot-1".to_owned()]);
    let settings = project.bond_rotation.as_ref().unwrap();
    assert_eq!(check.slots(&project).count(), 6);
    for (index, _) in check.slots(&project) {
        assert!(selection_for_slot(
            &project,
            index,
            settings,
            project.auto_dreamfire.as_ref(),
            &protected,
            None,
        )
        .unwrap()
        .is_none());
    }
}

#[cfg(test)]
#[path = "cn_bond_rotation_game_tests.rs"]
mod tests;
