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
use crate::commands::automation::cn_enhancement_entry::with_cn_menu_linked;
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
fn preview_read(
    cv: &mut SidecarClient,
    frame: &Path,
    name: &str,
    allowed_ids: &[u32],
) -> Result<BondQuote, String> {
    require_preview(cv, frame)?;
    let read_name: String = rows(cv, frame, rect(55, 466, 253, 485))?
        .iter()
        .filter(|r| r.ocr_confidence >= 0.90)
        .map(|r| r.text.as_str())
        .collect();
    if !matched_name(&read_name, name, allowed_ids) {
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

fn settle(
    app: crate::ProfileApp,
    external: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Result<(), String> {
    tauri::async_runtime::block_on(with_cn_menu_linked(
        app,
        external,
        |cv, frame, device, cancel| {
            let end = Instant::now() + Duration::from_secs(35);
            while Instant::now() < end {
                refresh(cv, frame, device, cancel)?;
                if cv
                    .find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?
                    .found
                    || cv
                        .find_element_by_name(Some(frame), "Enhancement", "bondTitle")?
                        .found
                {
                    return Ok(());
                }
                let point = match cv.detect(Some(frame))? {
                    Screen::BattleResultBond => crate::runner::BATTLE_RESULT_BOND_NEXT,
                    Screen::BattleResultExp => crate::runner::BATTLE_RESULT_EXP_NEXT,
                    Screen::BattleResultLoot => crate::runner::BATTLE_RESULT_LOOT_NEXT,
                    Screen::BattleResultFriendRequest => crate::runner::BATTLE_RESULT_FRIEND_SKIP,
                    Screen::BattleResultContinue => crate::runner::BATTLE_RESULT_CONTINUE_STOP,
                    _ => {
                        cancel.wait(Duration::from_millis(400));
                        continue;
                    }
                };
                tap(device, frame, cancel, point)?;
                cancel.wait(Duration::from_millis(650));
            }
            Err("未能从满绊结算返回菜单，请检查游戏画面".into())
        },
    ))
}
