//! CN six-column formation selector. Uses the existing OCR and portrait matcher;
//! never enters a quest, spends an item or opens the Dream Lantern screen.
use super::*;
use crate::adb::Adb;
use crate::commands::automation::cn_enhancement_entry::{
    card_size_tiles, party_page_signature,
    scan::{settled_page, use_large_cards, CARD_SIZE_BUTTON},
    BondPage,
};
use crate::commands::catalog::load_enhancement_target;
use crate::commands::runtime::{resolve_ce_assets_dir, resolve_servant_assets_dir};
use crate::runner::{build_team_check_targets, RunConfig};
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
}
fn rect(x: f64, y: f64, w: f64, h: f64) -> NormRect {
    NormRect { x, y, w, h }
}
fn compact(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}
pub(super) fn parse_gauge(s: &str) -> Option<BondGauge> {
    let text = compact(s);
    let rest = text
        .strip_prefix("牵绊等级")
        .or_else(|| text.strip_prefix("羁绊等级"))?;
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
pub(super) fn cards(rows: &[OcrFragment]) -> Vec<Card> {
    rows.iter()
        .filter(|r| r.ocr_confidence >= 0.94)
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
            Some(Card {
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
pub(super) fn unchanged(before: &[Vec<u8>], after: &[Vec<u8>], slot: usize) -> bool {
    before.len() == 12
        && after.len() == 12
        && (0..12)
            .filter(|i| *i != slot)
            .all(|i| close_signature(&before[i], &after[i]))
}

// Before opening a selector the initial TeamConfirm frame can still be
// loading support art or CE strips not covered by the project's templates.
// Only this pre-action baseline may settle. A journal or a post-edit check
// must always compare against the original baseline.
fn settled_baseline(previous: &mut Vec<Vec<u8>>, frame: Vec<Vec<u8>>) -> bool {
    let stable = unchanged(previous, &frame, usize::MAX);
    *previous = frame;
    stable
}

fn has_title(rows: &[OcrFragment], title: &str) -> bool {
    rows.iter()
        .filter(|r| r.ocr_confidence >= 0.85)
        .map(|r| compact(&r.text))
        .collect::<String>()
        .contains(title)
}

fn wait_for_page(
    mut ready: impl FnMut() -> Result<bool, String>,
    timeout_message: &str,
) -> Result<(), String> {
    let deadline = std::time::Instant::now() + Duration::from_millis(4500);
    loop {
        if ready()? {
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Err(timeout_message.into());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(300)));
    }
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
        Ok(has_title(&self.rows(rect(0.74, 0., 0.26, 0.14))?, title))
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
        for attempt in 0..12 {
            let (issues, _) = self
                .cv
                .verify_team_slots(&self.frame, &plan.formation)
                .map_err(|e| e.to_string())?;
            if issues.is_empty() {
                return Ok(());
            }
            if attempt < 11 {
                (self.cancel)()?;
                std::thread::sleep(Duration::from_millis(180));
                self.refresh()?;
                if !self.team_page()? {
                    break;
                }
            }
        }
        if self.chapter_clear {
            return Err(
                "游戏内编队与所选队伍不一致，无法自动换人。请核对从者和礼装后重新核对并继续".into(),
            );
        }
        Err("游戏编队与任务的从者／礼装不一致，未继续出击".into())
    }
    fn capture_baseline(&mut self) -> Result<(), String> {
        self.refresh()?;
        self.verify_project(self.project)?;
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
                Ok(settled_baseline(&mut previous, signatures(&self.frame)?))
            },
            "队伍确认页的编队或礼装尚未稳定，请核对后重试",
        )?;
        self.before = previous;
        Ok(())
    }

    fn verify_returned_team(
        &mut self,
        expected: &Project,
        slot: usize,
        message: &str,
    ) -> Result<(), String> {
        wait_for_page(
            || {
                self.refresh()?;
                if !self.team_confirm()? {
                    return Ok(false);
                }
                self.verify_project(expected)?;
                Ok(
                    self.team_confirm()?
                        && unchanged(&self.before, &signatures(&self.frame)?, slot),
                )
            },
            message,
        )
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
        Ok(())
    }
    fn faces(&self, id: u32) -> Result<Vec<PathBuf>, String> {
        let data = servants_data()?;
        let key = &data
            .iter()
            .find(|s| s.id == id)
            .ok_or("候补从者不在资料目录中")?
            .variant_key;
        Ok(load_enhancement_target(self.app, key)?.face_template_paths)
    }
    fn matches(&mut self, id: u32, only_selected: bool) -> Result<Vec<Card>, String> {
        self.require_selector()?;
        let rows = self.rows(rect(0.06, 0.24, 0.88, 0.755))?;
        let faces = self.faces(id)?;
        let width = png::Decoder::new(std::fs::File::open(&self.frame).map_err(|e| e.to_string())?)
            .read_info()
            .map_err(|e| e.to_string())?
            .info()
            .width;
        let size = (width as f64 * 0.124).round() as u32;
        let mut hits = Vec::new();
        for card in cards(&rows)
            .into_iter()
            .filter(|c| !only_selected || c.selected)
        {
            for face in &faces {
                let found = self
                    .cv
                    .find_region_with_template_crop_full(
                        Some(&self.frame),
                        face,
                        card.region,
                        rect(0.2, 0.28, 0.6, 0.34),
                        Some((size, size)),
                        0.93,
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
        self.require_selector()?;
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
    /// Swipes once and reports whether that end of the list was reached.
    fn turn(&mut self, list: &mut ListEnd, down: bool) -> Result<bool, String> {
        self.swipe(down)?;
        let page = self.page()?;
        list.reached(page, down)
    }
    fn top(&mut self) -> Result<(), String> {
        let mut list = ListEnd::at(self.page()?);
        for _ in 0..MAX_PAGES {
            if self.turn(&mut list, false)? {
                return self.require_selector();
            }
        }
        Err("从者列表未到达顶端，请核对筛选设置".into())
    }
    fn find_card(&mut self, id: u32, selected: bool) -> Result<Option<Card>, String> {
        // The active card is automatically centered when opening this slot.
        let hits = self.matches(id, selected)?;
        if hits.len() > 1 {
            return Err("同一从者存在多个可选实例，请先整理候补或筛选列表".into());
        }
        if let Some(c) = hits.into_iter().next() {
            return Ok(Some(c));
        }
        self.top()?;
        let mut list = ListEnd::at(self.page()?);
        for _ in 0..MAX_PAGES {
            let hits = self.matches(id, selected)?;
            if hits.len() > 1 {
                return Err("同一从者存在多个可选实例，未擅自选择".into());
            }
            if let Some(c) = hits.into_iter().next() {
                return Ok(Some(c));
            }
            if self.turn(&mut list, true)? {
                return Ok(None);
            }
        }
        Err("候补列表未完成核对，请检查筛选条件".into())
    }
    fn close_selector(&mut self) -> Result<(), String> {
        self.require_selector()?;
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
        if !self.team_page()? {
            return Ok(RotationPosition::Unknown);
        }
        let expected = apply_plan(self.project, plan)?;
        if self.verify_project(&expected).is_ok() {
            return Ok(RotationPosition::Replaced);
        }
        if self.verify_project(self.project).is_ok()
            && unchanged(&self.before, &signatures(&self.frame)?, usize::MAX)
        {
            return Ok(RotationPosition::Original);
        }
        Ok(RotationPosition::Unknown)
    }
    fn select(&mut self, plan: &RotationPlan) -> Result<(), String> {
        self.open_slot(plan.slot_index as usize)?;
        let source = self
            .find_card(plan.old_servant_id, true)?
            .ok_or("当前从者未能重新核对")?;
        if source.bond != plan.source_bond || !source.bond.needs_rotation(plan.target_bond_level)? {
            return Err("当前从者的羁绊状态已变化".into());
        }
        let card = self
            .find_card(plan.new_servant_id, false)?
            .ok_or("候补从者已不在可选列表")?;
        if card.bond != plan.candidate_bond
            || !card.bond.candidate_eligible(plan.target_bond_level)?
            || card.in_team || card.selected
        {
            return Err("候补已变化或在队伍中，未更换".into());
        }
        self.tap(card.point)?;
        // No second tap if the selector reports cost/filter problems.
        self.wait_for_team_page(false, "游戏未接受换人，请核对费用上限或候补条件")
    }
    fn verify(&mut self, plan: &RotationPlan) -> Result<(), String> {
        let expected = apply_plan(self.project, plan)?;
        self.refresh()?;
        self.verify_project(&expected)?;
        if !unchanged(
            &self.before,
            &signatures(&self.frame)?,
            plan.slot_index as usize,
        ) {
            return Err("非轮换位置或礼装发生变化，请核对全队后续跑".into());
        }
        self.finish_edit()?;
        self.verify_returned_team(
            &expected,
            plan.slot_index as usize,
            "保存后全队或礼装核对未通过",
        )
    }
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
    };
    if let Some(previous) = &check.record {
        *current_slot = Some(previous.plan.slot_id.clone());
        if previous.before_signatures.len() != 12 {
            return Err("上次换人缺少全队核对记录，请人工检查后重新开始任务".into());
        }
        let mut record = previous.clone();
        native.before = record.before_signatures.clone();
        execute_rotation(&mut native, &mut record, persist)?;
        return Ok(RotationOutcome {
            project: apply_plan(project, &record.plan)?,
            replacements: vec![record.plan],
        });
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
        let mut listed = match choice {
            Selection::Listed(ids) | Selection::Successor(ids) => ids,
            Selection::Autofill => vec![],
        }
        .into_iter();
        let mut seen = BTreeSet::new();
        let mut selected = None;
        loop {
            (native.cancel)()?;
            let next = match &mut automatic {
                Some(choices) => choices.next(),
                None => listed.next().map(|id| (id, None)),
            };
            let Some((id, ce)) = next else { break };
            if occupied.contains(&id) || !seen.insert(id) {
                continue;
            }
            if let Some(card) = native.find_card(id, false)? {
                if !card.selected && !card.in_team && card.bond.candidate_eligible(target)? {
                    selected = Some((id, card.bond, ce));
                    break;
                }
            }
        }
        native.close_selector()?;
        let (id, bond, ce) = selected.ok_or_else(|| {
            format!(
                "{} 号位{}",
                index + 1,
                if successor {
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
    if !unchanged(&native.before, &signatures(&native.frame)?, usize::MAX) {
        return Err("读取羁绊后编队画面变化，请核对再继续".into());
    }
    native.finish_edit()?;
    native.verify_returned_team(project, usize::MAX, "返回任务页后编队或礼装变化，已停止")?;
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
    assert!(!settled_baseline(&mut previous, loading.clone()));
    assert!(!settled_baseline(&mut previous, loaded.clone()));
    assert!(settled_baseline(&mut previous, loaded.clone()));
    let baseline = previous;
    let mut frames = [loading, loaded.clone()].into_iter();
    wait_for_page(
        || Ok(unchanged(&baseline, &frames.next().unwrap(), usize::MAX)),
        "未恢复",
    )
    .unwrap();
    for index in 0..12 {
        let mut changed = loaded.clone();
        changed[index].fill(10);
        assert!(!unchanged(&baseline, &changed, usize::MAX));
        assert_eq!(unchanged(&baseline, &changed, 3), index == 3);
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
