//! Recorded CN activity entrances. Resource-bearing ingress is sent at most once.
use super::cn_enhancement_entry::with_cn_menu_linked;
use super::adb;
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
    Confirm(Point),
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
    travel(app, q, false, None).await
}
#[tauri::command]
pub(crate) async fn enter_cn_activity_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
    expected_ap: u32,
    expected_storm_pods: u32,
) -> Result<String, String> {
    let mut q = activity_quest_for(&app, &cache, quest_id).await?;
    q.ap = expected_ap;
    q.storm_pods = expected_storm_pods;
    let result = travel(app.clone(), q.clone(), true, None).await?;
    Ok(result.message)
}
pub(crate) async fn return_to_activity(
    app: crate::ProfileApp,
    quest_id: u32,
    expected_ap: u32,
    expected_storm_pods: u32,
) -> Result<String, String> {
    let cache = tauri::Manager::state::<QuestGuideCache>(app.global());
    enter_cn_activity_quest(
        app.clone(),
        cache,
        quest_id,
        expected_ap,
        expected_storm_pods,
    )
    .await
}

pub(crate) async fn return_to_activity_controlled(
    app: crate::ProfileApp,
    quest_id: u32,
    expected_ap: u32,
    expected_storm_pods: u32,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    let cache = tauri::Manager::state::<QuestGuideCache>(app.global());
    let mut q = activity_quest_for(&app, &cache, quest_id).await?;
    q.ap = expected_ap;
    q.storm_pods = expected_storm_pods;
    Ok(travel(app, q, true, Some(cancel)).await?.message)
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
mod routing;
mod runtime;
use runtime::*;

pub(super) use readings::quantity;
pub(super) const CONFIRM_AREA: NormRect = NormRect {
    x: 0.18,
    y: 0.10,
    w: 0.64,
    h: 0.78,
};

pub(super) use runtime::has_pending_ingress;
pub(super) use runtime::travel_in_battle_session;
pub(super) use runtime::VerifiedConfirm;
