//! Device adapter for the durable bond continuation. Every tap follows a screen read.
use crate::sync_util::MutexExt;
#[path = "cn_bond_game/readings.rs"]
mod readings;
#[path = "cn_bond_game/runtime.rs"]
mod runtime;
#[cfg(test)]
#[path = "cn_bond_game/tests.rs"]
mod tests;

use self::readings::{
    has_text, matched_name, number_from_rows, pair_from_rows, rect, result_point,
};
use super::{BondQuote, BondRoute, BondWorkflow};
use crate::adb;
use crate::commands::automation::cn_enhancement_entry::{
    bond_foreground_danger, read_bond_frame, with_cn_menu_linked,
};
use crate::commands::automation::input_size_for_taps;
use crate::commands::settings::AdbDeviceSettings;
use crate::device_operation::OperationCancellation;
use crate::screen::{NormRect, OcrFragment, Point, Screen, SidecarClient};
use crate::server::Server;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(super) struct NativeBondGame {
    app: crate::ProfileApp,
    quote: Option<BondQuote>,
    route: Option<BondRoute>,
    ticket_id: String,
    completed_runs: u32,
    ember_workflow_id: Option<String>,
    owned_servants: Vec<u32>,
    /// A nameless result animation is attributable only while this adapter has
    /// just checked and sent the final confirmation for its bound preview.
    confirmed_submission: bool,
    automatic: Option<BondWorkflow>,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}
impl NativeBondGame {
    pub(super) fn new(
        app: crate::ProfileApp,
        ticket: &BondWorkflow,
        owned_servants: Vec<u32>,
        cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) -> Result<Self, String> {
        if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
            return Err("梦火续刷使用国服游戏页面".into());
        }
        if let Some(route) = ticket.route.as_ref() {
            if app
                .state::<Mutex<AdbDeviceSettings>>()
                .lock_or_recover()
                .selected_adb_serial
                .as_deref()
                != Some(route.serial.as_str())
            {
                return Err("当前设备与满绊任务不一致".into());
            }
        }
        Ok(Self {
            app,
            quote: ticket.quote.clone(),
            route: ticket.route.clone(),
            ticket_id: ticket.id.clone(),
            completed_runs: ticket.completed_runs,
            ember_workflow_id: ticket.ember_workflow_id.clone(),
            automatic: cancel.as_ref().map(|_| ticket.clone()),
            cancel,
            owned_servants,
            confirmed_submission: false,
        })
    }
}
fn refresh(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<(), String> {
    super::cn_nav::capture_fresh_frame(cv, device, frame, cancel)
}
fn rows(
    cv: &mut SidecarClient,
    frame: &Path,
    region: NormRect,
) -> Result<Vec<OcrFragment>, String> {
    Ok(cv.ocr_region(Some(frame), region)?.fragments)
}
fn number(cv: &mut SidecarClient, frame: &Path, region: NormRect) -> Result<u64, String> {
    let rows = rows(cv, frame, region)?;
    number_from_rows(&rows)
}
fn pair(cv: &mut SidecarClient, frame: &Path, region: NormRect) -> Result<(u32, u32), String> {
    let rows = rows(cv, frame, region)?;
    pair_from_rows(&rows)
}
fn read_result(
    cv: &mut SidecarClient,
    frame: &Path,
    quote: &BondQuote,
) -> Result<Option<Point>, String> {
    let title = rows(cv, frame, rect(390, 106, 842, 166))?;
    if !has_text(&title, "牵绊等级上限开放") {
        return Ok(None);
    }
    Ok(result_point(
        &title,
        &rows(cv, frame, rect(512, 260, 600, 308))?,
        &rows(cv, frame, rect(512, 390, 600, 438))?,
        &rows(cv, frame, rect(300, 450, 650, 540))?,
        quote,
    ))
}
fn tap(
    device: &adb::Adb,
    frame: &Path,
    cancel: &OperationCancellation,
    point: Point,
) -> Result<(), String> {
    tap_checked(device, frame, cancel, point, || Ok(()))
}

fn tap_checked(
    device: &adb::Adb,
    frame: &Path,
    cancel: &OperationCancellation,
    point: Point,
    before_send: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let bytes = std::fs::read(frame).map_err(|e| e.to_string())?;
    let size = png::Decoder::new(bytes.as_slice())
        .read_info()
        .map_err(|e| e.to_string())?
        .info()
        .size();
    let (w, h) = input_size_for_taps(device.screen_size(), size);
    let (x, y) = point.to_physical(w, h);
    cancel.check()?;
    before_send()?;
    device.tap(x, y)
}
fn require_preview(cv: &mut SidecarClient, frame: &Path) -> Result<(), String> {
    if !cv
        .find_element_by_name(Some(frame), "Enhancement", "bondTitle")?
        .found
        || !cv
            .find_element_by_name(Some(frame), "Enhancement", "bondReselect")?
            .found
    {
        return Err("请核对已选从者的牵绊上限开放页面".into());
    }
    Ok(())
}
/// The name under the card. `U－奥尔加玛丽` is read with 0.913 in the narrow box, so a
/// slightly blurred frame gave no name at all on 2026-12-27. The wider box is clearer
/// but also takes in the numbers beside it.
fn shows_name(
    cv: &mut SidecarClient,
    frame: &Path,
    name: &str,
    allowed_ids: &[u32],
) -> Result<bool, String> {
    for area in [rect(55, 466, 253, 485), rect(45, 463, 265, 488)] {
        if matched_name(&name_in(&rows(cv, frame, area)?), name, allowed_ids) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn name_in(rows: &[OcrFragment]) -> String {
    let written = |r: &&OcrFragment| r.text.chars().any(|c| !c.is_ascii_digit());
    rows.iter()
        .filter(|r| r.ocr_confidence >= 0.90)
        .filter(written)
        .map(|r| r.text.replace('奧', "奥"))
        .collect()
}

/// Reads the preview on new frames for a few seconds before giving up. The page fades
/// in, and a stream that has just started is blurred. The last error counts.
fn settled_preview(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    name: &str,
    allowed_ids: &[u32],
) -> Result<BondQuote, String> {
    let mut last = preview_read(cv, frame, name, allowed_ids);
    for _ in 0..8 {
        if last.is_ok() {
            break;
        }
        cancel.wait(Duration::from_millis(350));
        refresh(cv, frame, device, cancel)?;
        last = preview_read(cv, frame, name, allowed_ids);
    }
    last
}

/// The card of a bond essence has no title of its own. A tap the game ignored
/// leaves it there, and it must still be known for the next tap.
fn still_after_bond(screen: Screen, action: SettlementAction) -> bool {
    screen == Screen::BattleResultBond
        || matches!(action, SettlementAction::Upgrade | SettlementAction::Reward("牵绊礼装"))
}

/// Any text where the result page has its title or its prompt. That page may be read
/// only in part, and the tap that skips the animation would close it.
fn result_showing(cv: &mut SidecarClient, frame: &Path) -> Result<bool, String> {
    Ok(!rows(cv, frame, rect(390, 106, 842, 166))?.is_empty()
        || !rows(cv, frame, rect(300, 450, 650, 540))?.is_empty())
}

/// One tap skips the animation. A second one would close the result behind it, which
/// is the proof that the lantern was used, so taps are few and far apart.
#[derive(Default)]
struct AnimationSkip {
    away: u32,
    taps: u32,
    last: Option<Instant>,
}
impl AnimationSkip {
    /// `playing` is taken from a new frame that shows neither the page nor the result.
    fn due(&mut self, playing: bool, now: Instant) -> bool {
        self.away = if playing { self.away + 1 } else { 0 };
        let rested = self
            .last
            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(4));
        if self.away < 2 || self.taps >= 3 || !rested {
            return false;
        }
        self.taps += 1;
        self.last = Some(now);
        true
    }
}

fn preview_read(
    cv: &mut SidecarClient,
    frame: &Path,
    name: &str,
    allowed_ids: &[u32],
) -> Result<BondQuote, String> {
    require_preview(cv, frame)?;
    if !shows_name(cv, frame, name, allowed_ids)? {
        return Err("从者预览上的姓名与满绊对象不一致".into());
    }
    let (level, previous_cap) = pair(cv, frame, rect(329, 175, 421, 219))?;
    let (_, next_cap) = pair(cv, frame, rect(673, 175, 762, 219))?;
    let portrait = cv.find_ember_materials(frame, "tray")?.portrait;
    if portrait.len() != 360
        || portrait
            .iter()
            .copied()
            .max()
            .unwrap_or(0)
            .saturating_sub(portrait.iter().copied().min().unwrap_or(0))
            < 32
    {
        return Err("从者卡面尚未显示，请等待画面加载".into());
    }
    Ok(BondQuote {
        servant: name.into(),
        level,
        previous_cap,
        next_cap,
        lanterns: number(cv, frame, rect(392, 401, 415, 426))? as u32,
        owned_lanterns: number(cv, frame, rect(375, 417, 418, 447))? as u32,
        qp: number(cv, frame, rect(551, 472, 661, 501))?,
        owned_qp: number(cv, frame, rect(527, 503, 661, 532))?,
        portrait,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SettlementAction {
    Next,
    CloseRepeat,
    CloseFriendLimit,
    Upgrade,
    Reward(&'static str),
    CloseNewEssence,
}

fn settlement_action(
    screen: Screen,
    rows: &[OcrFragment],
    after_bond: bool,
) -> Option<(SettlementAction, Point)> {
    use self::readings::canonical;
    use crate::commands::automation::cn_nav::modal_registry;
    use crate::runner::*;
    if !matches!(
        screen,
        Screen::BattleResultBond
            | Screen::BattleResultExp
            | Screen::BattleResultLoot
            | Screen::BattleResultFriendRequest
            | Screen::BattleResultContinue
            | Screen::Unknown
            | Screen::Battle
    ) {
        return None;
    }
    let text: String = rows
        .iter()
        .map(|r| canonical(&r.text))
        .collect::<String>()
        .to_uppercase();
    if bond_foreground_danger(rows) || text.contains("上限开放") {
        return None;
    }
    let located = |label: &str, at: Point, dx: f64, dy: f64| {
        let mut hits = rows.iter().filter(|r| canonical(&r.text) == label);
        let row = hits.next()?;
        let p = Point::new(
            row.region.x + row.region.w / 2.,
            row.region.y + row.region.h / 2.,
        );
        (hits.next().is_none()
            && (0.92..=1.).contains(&row.ocr_confidence)
            && (p.x - at.x).abs() < dx
            && (p.y - at.y).abs() < dy)
            .then_some(p)
    };
    // The gauges behind the prompt can join it: a report of 2026-12-27 has
    // `一请点击游戏界面` on every frame of a bond level-up.
    let prompt = |at: Point, dy: f64| {
        const LABEL: &str = "请点击游戏界面";
        rows.iter()
            .map(|r| (r, canonical(&r.text)))
            .find(|(_, text)| {
                text.contains(LABEL) && text.chars().count() <= LABEL.chars().count() + 2
            })
            .and_then(|(_, text)| located(&text, at, 0.09, dy))
    };
    // A continuation modal takes precedence over the loot page beneath it.
    // The only permitted action is the left exit, never the repeat button.
    if screen == Screen::BattleResultContinue || text.contains("连续出击") {
        let close = located("关闭", BATTLE_RESULT_CONTINUE_STOP, 0.065, 0.06)?;
        if screen != Screen::BattleResultContinue {
            located("连续出击", BATTLE_RESULT_CONTINUE_REPEAT, 0.065, 0.06)?;
        }
        return Some((SettlementAction::CloseRepeat, close));
    }
    let upgrade = located("牵绊等级提升", Point::new(0.68, 0.21), 0.17, 0.10).is_some()
        && located("与从者的牵绊加深了", Point::new(0.64, 0.48), 0.14, 0.10).is_some();
    let title = |label: &str| located(label, Point::new(0.50, 0.24), 0.22, 0.20).is_some();
    let reward = [
        "获得牵绊礼装",
        "牵绊礼装获得",
        "牵绊等级提升奖励",
        "获得概念礼装",
        "获得圣晶石",
    ]
    .into_iter()
    .find(|s| title(s));
    if !upgrade
        && matches!(reward, Some("获得概念礼装" | "获得圣晶石"))
        && !after_bond
        && screen != Screen::BattleResultBond
        && located("战斗结果", Point::new(0.5, 0.075), 0.12, 0.06).is_none()
    {
        return None;
    }
    if upgrade || reward.is_some() {
        if modal_registry::contains_reward_receipt_danger(rows, &[]) {
            return None;
        }
        // Prefer the explicit central dismiss button. A full-screen animation
        // instead has the instruction at the bottom, never an arbitrary tap.
        let point = if text.contains("关闭") {
            located("关闭", Point::new(0.50, 0.80), 0.075, 0.10)
        } else {
            prompt(Point::new(0.50, 0.90), 0.075)
        }?;
        let action = if upgrade {
            SettlementAction::Upgrade
        } else {
            SettlementAction::Reward(reward?)
        };
        return Some((action, point));
    }
    // Bond 10 shows its Craft Essence as a full card without any title. One that is
    // new to the account then opens its own page, seen on 2026-12-27.
    if screen == Screen::Unknown && !modal_registry::contains_reward_receipt_danger(rows, &[]) {
        if let Some(close) = located("关闭", Point::new(0.035, 0.058), 0.03, 0.03) {
            return located("概念礼装", Point::new(0.942, 0.105), 0.05, 0.03)
                .map(|_| (SettlementAction::CloseNewEssence, close));
        }
        if after_bond && located("概念礼装", Point::new(0.50, 0.85), 0.06, 0.04).is_some() {
            return prompt(Point::new(0.50, 0.957), 0.04)
                .map(|point| (SettlementAction::Reward("牵绊礼装"), point));
        }
    }
    if text.contains("关闭") || text.contains("已达上限") {
        return None;
    }
    // These are direct result template matches. Unknown/Battle never inherit
    // the previous frame's click, even after a verified upgrade.
    match screen {
        Screen::BattleResultBond => Some(BATTLE_RESULT_BOND_NEXT),
        Screen::BattleResultExp => Some(BATTLE_RESULT_EXP_NEXT),
        Screen::BattleResultLoot => Some(BATTLE_RESULT_LOOT_NEXT),
        Screen::BattleResultFriendRequest => Some(BATTLE_RESULT_FRIEND_SKIP),
        _ => None,
    }
    .map(|point| (SettlementAction::Next, point))
}

const SETTLE_TIMEOUT: &str = "未能从满绊结算返回菜单，请检查游戏画面";

fn remaining(end: Instant) -> Result<Duration, String> {
    let left = end.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(SETTLE_TIMEOUT.into());
    }
    Ok(left)
}

#[derive(Debug, PartialEq)]
enum SettlementStep {
    Arrived,
    Wait,
    Tap(Screen, SettlementAction, Point),
}

fn settlement_step(
    cv: &mut SidecarClient,
    frame: &Path,
    after_bond: bool,
) -> Result<SettlementStep, String> {
    let view = read_bond_frame(cv, frame)?;
    if view.at_entry() {
        return Ok(SettlementStep::Arrived);
    }
    if view.screen == Screen::BattleResultFriendRequest {
        // Same pair of CN templates as runner/results/friend_request. Never
        // skip the underlying request while the foreground dialog is up.
        let probe = |cv: &mut SidecarClient, key| {
            cv.find_element_by_name(Some(frame), "BattleResultFriendRequest", key)
        };
        let limit = probe(cv, "friend_limit_reached")?.found;
        let close = probe(cv, "friend_limit_close")?;
        if limit || close.found {
            return Ok(if limit && close.found {
                SettlementStep::Tap(
                    view.screen,
                    SettlementAction::CloseFriendLimit,
                    Point::new(close.x, close.y),
                )
            } else {
                SettlementStep::Wait
            });
        }
    }
    Ok(
        match settlement_action(view.screen, &view.rows, after_bond) {
            Some((action, point)) => SettlementStep::Tap(view.screen, action, point),
            None => SettlementStep::Wait,
        },
    )
}

fn settlement_cycle(
    cv: &mut SidecarClient,
    frame: &Path,
    end: Instant,
    after_bond: bool,
    mut capture: impl FnMut(&mut SidecarClient) -> Result<(), String>,
    send: impl FnOnce(Point) -> Result<(), String>,
) -> Result<SettlementStep, String> {
    let mut observe = || {
        remaining(end)?;
        let result = cv.with_request_deadline(end, |cv| {
            capture(cv)?;
            remaining(end)?;
            settlement_step(cv, frame, after_bond)
        });
        remaining(end)?;
        result
    };
    let first = observe()?;
    let SettlementStep::Tap(screen, action, point) = first else {
        return Ok(first);
    };
    // Re-read all foreground evidence on a fresh capture. Even two safe
    // dialogs at the same coordinates must not authorize one another.
    let next = observe()?;
    if let SettlementStep::Tap(page, choice, current) = next {
        if page == screen
            && action == choice
            && (current.x - point.x).abs() < 0.015
            && (current.y - point.y).abs() < 0.015
        {
            remaining(end)?;
            send(current)?;
            return Ok(next);
        }
    }
    Ok(SettlementStep::Wait)
}

fn settle(
    app: crate::ProfileApp,
    external: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Result<(), String> {
    tauri::async_runtime::block_on(with_cn_menu_linked(
        app,
        external,
        |cv, frame, device, cancel| {
            use crate::commands::automation::cn_nav;
            use crate::screen::StreamFrameSaveOutcome;
            let end = Instant::now() + Duration::from_secs(35);
            let mut after_bond = false;
            loop {
                cancel.check()?;
                let step = settlement_cycle(
                    cv,
                    frame,
                    end,
                    after_bond,
                    |cv| {
                        cancel.check()?;
                        if cv.stream_matches_device(device.serial(), device.display_id()) {
                            let before = cv.stream_frame_id();
                            let wait = remaining(end)?.as_secs_f64().min(0.45);
                            let saved = cv.save_stream_frame_png_checked(frame, wait, true);
                            if matches!(saved, Ok(StreamFrameSaveOutcome::Saved { .. }))
                                && cv
                                    .stream_frame_id()
                                    .is_some_and(|id| id > before.unwrap_or(0))
                            {
                                return Ok(());
                            }
                            if !cv.is_healthy() {
                                return Err("满绊结算画面连接中断".into());
                            }
                        }
                        remaining(end)?;
                        cn_nav::capture_original_frame_until(
                            device,
                            frame,
                            cancel.cancel_flag(),
                            end,
                        )
                    },
                    |point| {
                        tap_checked(device, frame, cancel, point, || remaining(end).map(|_| ()))
                    },
                )?;
                let delay = match step {
                    SettlementStep::Arrived => return Ok(()),
                    SettlementStep::Wait => 400,
                    SettlementStep::Tap(screen, action, _) => {
                        after_bond = still_after_bond(screen, action);
                        650
                    }
                };
                cancel.wait(Duration::from_millis(delay).min(remaining(end)?));
            }
        },
    ))
}
