//! One reading of the CN terminal: AP, storm pods and master level, bound to the
//! device it was read from. The scheduler and the chapter workflow both plan with it.
use super::cn_enhancement_entry::with_cn_menu_linked;
use crate::commands::settings::AdbDeviceSettings;
use crate::screen::TerminalHudReading;
use crate::sync_util::MutexExt;
use serde::{Deserialize, Serialize};
use std::sync::{atomic::AtomicBool, Arc, Mutex};

pub(crate) const SECONDS_PER_AP: i64 = 300;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TerminalHudSnapshot {
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub selection_revision: Option<u64>,
    pub captured_at: i64,
    pub on_terminal: bool,
    pub ap_current: Option<u32>,
    pub ap_max: Option<u32>,
    pub storm_pods: Option<u32>,
    pub storm_pods_max: Option<u32>,
    #[serde(default)]
    pub storm_pods_slot_state: crate::screen::StormPodsSlotState,
    pub master_level: Option<u32>,
    pub master_level_cap: Option<u32>,
    pub estimated_ap_full_at: Option<i64>,
    pub evidence: String,
}

impl TerminalHudSnapshot {
    pub(crate) fn matches_device(&self, serial: Option<&str>, revision: u64) -> bool {
        serial.is_some_and(|s| !s.is_empty() && self.serial.as_deref() == Some(s))
            && self.selection_revision == Some(revision)
    }

    pub(crate) fn from_reading(
        reading: TerminalHudReading,
        now_ts: i64,
        serial: String,
        selection_revision: u64,
    ) -> Self {
        let estimated_ap_full_at = match (reading.ap_current, reading.ap_max) {
            (Some(cur), Some(cap)) if cur < cap => {
                Some(now_ts + i64::from(cap - cur) * SECONDS_PER_AP)
            }
            (Some(_), Some(_)) => Some(now_ts),
            _ => None,
        };
        Self {
            serial: Some(serial),
            selection_revision: Some(selection_revision),
            captured_at: now_ts,
            on_terminal: reading.on_terminal,
            ap_current: reading.ap_current,
            ap_max: reading.ap_max,
            storm_pods: reading.storm_pods,
            storm_pods_max: reading.storm_pods_max,
            storm_pods_slot_state: reading.storm_pods_slot_state,
            master_level: reading.master_level,
            master_level_cap: reading.master_level_cap,
            estimated_ap_full_at,
            evidence: reading.evidence,
        }
    }
}

/// The device chosen now, and a number that changes with every new choice.
pub(crate) fn selected_device(app: &crate::ProfileApp) -> (Option<String>, u64) {
    let settings = app.state::<Mutex<AdbDeviceSettings>>();
    let settings = settings.lock_or_recover();
    (
        settings.selected_adb_serial.clone(),
        settings.selection_revision,
    )
}

pub(crate) async fn read_live_terminal_hud(
    app: crate::ProfileApp,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<TerminalHudSnapshot, String> {
    crate::commands::adb::resolve_effective_adb_serial(&app).await;
    let (selected, revision) = selected_device(&app);
    let reader = app.clone();
    let (reading, serial) = with_cn_menu_linked(
        app.clone(),
        cancel,
        move |cv, frame, device, op_cancel| {
            use crate::commands::settings::storm_pods::{observe, PodEvidence};
            op_cancel.check()?;
            let serial = device.serial().ok_or("无法核实终端设备")?;
            if selected.as_deref() != Some(serial) {
                return Err("设备已切换，请重新读取终端体力".into());
            }
            let hud = cv.read_cn_terminal_hud(frame).map_err(|e| e.to_string())?;
            if let Some(evidence) = PodEvidence::from_hud(&hud) {
                observe(&reader, serial, evidence);
            }
            Ok((hud, serial.to_owned()))
        },
    )
    .await?;
    if selected_device(&app) != (Some(serial.clone()), revision) {
        return Err("设备已切换，请重新读取终端体力".into());
    }
    Ok(TerminalHudSnapshot::from_reading(
        reading,
        chrono::Utc::now().timestamp(),
        serial,
        revision,
    ))
}
