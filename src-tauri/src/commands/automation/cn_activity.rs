//! Recorded CN activity entrances. Resource-bearing ingress is sent at most once.
use super::cn_enhancement_entry::with_cn_menu_linked;
use super::adb;
use super::cn_activity_start;
use crate::commands::quest_guide::{activity_quest_for, ActivityQuest, QuestGuideCache};
use crate::device_operation::OperationCancellation;
use crate::screen::{NormRect, OcrFragment, Point, Screen, SidecarClient};
use crate::storage::{open_lock_file, read_json_or_default, write_json_atomic};
use serde::{Deserialize, Serialize};
use std::sync::{atomic::AtomicBool, Arc};
use std::{
    path::Path,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActivityPreview {
    pub quest_id: u32,
    pub title: String,
    pub war: String,
    pub ap: u32,
    pub storm_pods: u32,
    pub confirmation_required: bool,
    pub message: String,
    #[serde(skip)]
    pub(super) servant_box_full: bool,
    #[serde(skip)]
    pub(super) held_storm_pods: Option<u32>,
    #[serde(skip)]
    pub(super) confirm_point: Option<Point>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Sent {
    Row,
    Confirmation,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    quest_id: u32,
    serial: String,
    sent: Sent,
    #[serde(default)]
    ap: Option<u32>,
    #[serde(default)]
    storm_pods: Option<u32>,
}

pub(super) struct View {
    pub(super) rows: Vec<OcrFragment>,
    support: bool,
    terminal: bool,
    grand: bool,
    back: Option<Point>,
    leave: Option<Point>,
    down: Option<Point>,
    up: Option<Point>,
}
#[derive(Debug)]
enum Action {
    Tap(Point),
    Scroll(bool),
    EnterRow(Point),
    Confirm(Point, u32),
    Quote(ActivityPreview),
    Arrived,
    Wait,
}
#[derive(Default)]
struct RouteState {
    sent: Option<Sent>,
    clicked: Option<String>,
    unchanged: u32,
    unrecognized: u32,
    cost_read_retries: u32,
    scrolls: u32,
    upward: bool,
    grand_arrow_waits: u8,
    seen: Vec<String>,
    just_scrolled: bool,
    pending_scroll_target_y: Option<f64>,
}

#[tauri::command]
pub(crate) async fn prepare_cn_activity_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
) -> Result<ActivityPreview, String> {
    let q = activity_quest_for(&app, &cache, quest_id).await?;
    travel(app, q, false, None, false).await
}
#[tauri::command]
pub(crate) async fn enter_cn_activity_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
    expected_ap: u32,
    expected_storm_pods: u32,
) -> Result<String, String> {
    let q = activity_quest_for(&app, &cache, quest_id)
        .await?
        .with_entry_cost(expected_ap, expected_storm_pods)?;
    let result = travel(app.clone(), q.clone(), true, None, false).await?;
    Ok(result.message)
}
pub(crate) async fn return_to_activity(
    app: crate::ProfileApp,
    quest_id: u32,
    expected_ap: u32,
    expected_storm_pods: u32,
    refill_follows: bool,
) -> Result<String, String> {
    let cache = tauri::Manager::state::<QuestGuideCache>(app.global());
    let q = activity_quest_for(&app, &cache, quest_id)
        .await?
        .with_entry_cost(expected_ap, expected_storm_pods)?;
    Ok(travel(app, q, true, None, refill_follows).await?.message)
}

pub(crate) async fn return_to_activity_controlled(
    app: crate::ProfileApp,
    quest_id: u32,
    expected_ap: u32,
    expected_storm_pods: u32,
    cancel: Arc<AtomicBool>,
    refill_follows: bool,
) -> Result<String, String> {
    let cache = tauri::Manager::state::<QuestGuideCache>(app.global());
    let q = activity_quest_for(&app, &cache, quest_id)
        .await?
        .with_entry_cost(expected_ap, expected_storm_pods)?;
    Ok(travel(app, q, true, Some(cancel), refill_follows).await?.message)
}

fn pending_quest_for_device(prior: Option<&Receipt>, serial: Option<&str>) -> Option<u32> {
    prior
        .filter(|r| !r.serial.is_empty() && Some(r.serial.as_str()) == serial)
        .map(|r| r.quest_id)
}

fn receipt_path(app: &crate::ProfileApp) -> std::path::PathBuf {
    crate::paths::profile_data_dir(app).join("workflows/activity-entry.json")
}

pub(crate) fn pending_scheduled_quest(app: &crate::ProfileApp) -> Result<Option<u32>, String> {
    use crate::sync_util::MutexExt;
    let settings = app.state::<std::sync::Mutex<crate::commands::settings::AdbDeviceSettings>>();
    let serial = settings.lock_or_recover().selected_adb_serial.clone();
    pending_quest_on(app, serial.as_deref())
}

/// The selection may be empty while a run connects to the only device by itself.
/// Once connected, ask for that device.
pub(super) fn pending_quest_on(
    app: &crate::ProfileApp,
    serial: Option<&str>,
) -> Result<Option<u32>, String> {
    let prior: Option<Receipt> = read_json_or_default(&receipt_path(app), "活动入场回执")?;
    Ok(pending_quest_for_device(prior.as_ref(), serial))
}

fn check_scheduled_entry_mode(
    prior: Option<&Receipt>,
    quest_id: u32,
    recover: bool,
) -> Result<(), String> {
    // Recheck under the receipt lock. Losing a receipt between dispatch and
    // execution must never turn a result-only check into a fresh submission.
    match (prior, recover) {
        (Some(r), true) if r.quest_id == quest_id => Ok(()),
        (None, false) => Ok(()),
        _ => Err("活动入场回执已变化，未提交新的入场操作".into()),
    }
}

/// A scheduled first entry has a cost ceiling, unlike a return to a previously
/// quoted quest. Keep the preview and confirmation in one cancellable menu lease.
pub(crate) async fn enter_scheduled_activity(
    app: crate::ProfileApp,
    quest: ActivityQuest,
    cancel: Arc<AtomicBool>,
    recover: bool,
) -> Result<ActivityPreview, String> {
    let (path, lock, prior) = open_entry(&app)?;
    check_scheduled_entry_mode(prior.as_ref(), quest.quest_id, recover)?;
    if quest.kind == "raid" && prior.is_none() {
        locate_raid(app.clone(), &quest, Some(cancel.clone())).await?;
    }
    with_cn_menu_linked(app.clone(), Some(cancel), move |cv, frame, device, op| {
        let _lock = lock;
        let session = ScheduledEntry {
            frame,
            path: &path,
            prior,
        };
        let entry = cn_activity_start::enter(
            &app,
            quest,
            false,
            cv,
            device,
            cn_activity_start::EntrySession::Scheduler(session),
            op,
        )?;
        match entry {
            cn_activity_start::EntryResult::Arrived(quote) => Ok(quote),
            cn_activity_start::EntryResult::Restock(_) => Err("调度不允许补购风暴罐".into()),
            cn_activity_start::EntryResult::InventoryFull(_) => {
                Err(crate::runner::inventory_full::PAUSED.into())
            }
        }
    })
    .await
}

pub(super) struct ScheduledEntry<'a> {
    frame: &'a Path,
    path: &'a Path,
    prior: Option<Receipt>,
}

impl ScheduledEntry<'_> {
    pub(super) fn travel(
        &mut self,
        app: &crate::ProfileApp,
        quest: ActivityQuest,
        enter: bool,
        cv: &mut SidecarClient,
        device: &adb::Adb,
        cancel: &OperationCancellation,
        fast_confirm: Option<VerifiedConfirm>,
    ) -> Result<ActivityPreview, String> {
        // The receipt lock spans both calls. A prior submission only checks
        // arrival, so a second call can follow a preview only.
        let prior = self.prior.take();
        let size = fast_confirm.and_then(|_| {
            device
                .cached_screen_size()
                .or_else(|| super::cn_nav::input_size_for_frame(device, self.frame).ok())
        });
        drive_travel(
            app,
            quest,
            enter,
            self.path,
            prior,
            cv,
            Some(self.frame),
            device,
            cancel,
            size,
            fast_confirm,
        )
    }
}

pub(crate) fn discard_pending_ingress(app: &crate::ProfileApp) -> Result<(), String> {
    let (path, _lock, receipt) = open_entry(app)?;
    clear_ingress_receipt(&path, receipt)
}

fn clear_ingress_receipt(path: &Path, receipt: Option<Receipt>) -> Result<(), String> {
    if receipt.is_some() {
        write_json_atomic(path, &Option::<Receipt>::None, "活动入场回执")?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;

mod readings;
use readings::*;
pub(crate) use readings::{raid_list, raid_map_chrome, RaidList};
pub(crate) const RAID_DEPLETED: &str =
    "目标柱子战关卡已消失或已击退（未找到原追忆战或检测到决断战），已安全停止，请切换下一棵空想树";
mod routing;
mod runtime;
use runtime::*;

pub(super) use readings::quantity;

pub(super) fn is_grand_page(rows: &[OcrFragment]) -> bool {
    unique(rows, "冠位戴冠战", area(0.72, 0., 0.28, 0.12)).is_some()
        || grand_difficulty_list(rows)
}

pub(super) const CONFIRM_AREA: NormRect = NormRect {
    x: 0.18,
    y: 0.10,
    w: 0.64,
    h: 0.78,
};

pub(super) use runtime::has_pending_ingress;
pub(super) use runtime::locate_raid_in_battle_session;
pub(super) use runtime::travel_in_battle_session;
pub(super) use runtime::VerifiedConfirm;

#[cfg(test)]
#[test]
fn scheduler_receipt_is_device_bound_and_disappearance_never_authorizes_submission() {
    let prior: Receipt = serde_json::from_str(
        r#"{"questId":700,"serial":"device-a","sent":"Confirmation","ap":20,"stormPods":0}"#,
    )
    .unwrap();
    assert_eq!(
        pending_quest_for_device(Some(&prior), Some("device-a")),
        Some(700)
    );
    assert_eq!(
        pending_quest_for_device(Some(&prior), Some("device-b")),
        None
    );
    assert_eq!(pending_quest_for_device(Some(&prior), None), None);
    assert!(check_scheduled_entry_mode(Some(&prior), 700, true).is_ok());
    assert!(check_scheduled_entry_mode(Some(&prior), 701, true).is_err());
    assert!(check_scheduled_entry_mode(None, 700, true).is_err());
    assert!(check_scheduled_entry_mode(Some(&prior), 700, false).is_err());
    assert!(check_scheduled_entry_mode(None, 700, false).is_ok());
}
