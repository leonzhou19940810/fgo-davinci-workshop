//! Evidence belongs to the device that produced the frame, within its profile.
use super::{save_adb_device_settings, AdbDeviceSettings};
use crate::screen::{StormPodsSlotState, TerminalHudReading};
use crate::sync_util::MutexExt;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PodUnlock {
    #[default]
    Unknown,
    Locked,
    Unlocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PodSource {
    TerminalHud,
    TeamConfirm,
    TeamConfirmNonRotating,
    ManualConfirmed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PodEvidence {
    pub state: PodUnlock,
    pub source: Option<PodSource>,
}

impl PodEvidence {
    pub(crate) fn new(state: PodUnlock, source: PodSource) -> Self {
        Self {
            state,
            source: Some(source),
        }
    }

    pub(crate) fn verified_locked(self) -> bool {
        self.state == PodUnlock::Locked
            && matches!(
                self.source,
                Some(PodSource::ManualConfirmed | PodSource::TerminalHud)
            )
    }

    pub(crate) fn from_hud(hud: &TerminalHudReading) -> Option<Self> {
        if !hud.on_terminal {
            return None;
        }
        let state = match (hud.storm_pods, hud.storm_pods_slot_state) {
            (Some(_), _) | (_, StormPodsSlotState::Present) => PodUnlock::Unlocked,
            (_, StormPodsSlotState::Absent) => PodUnlock::Locked,
            _ => return None,
        };
        Some(Self::new(state, PodSource::TerminalHud))
    }
}

impl AdbDeviceSettings {
    pub(crate) fn pod_evidence(&self, serial: &str) -> PodEvidence {
        self.storm_pods.get(serial).copied().unwrap_or_default()
    }

    fn update_pod(&mut self, serial: &str, next: PodEvidence) -> bool {
        let old = self.pod_evidence(serial);
        if old == next
            || (next.source == Some(PodSource::TeamConfirmNonRotating)
                && old.state != PodUnlock::Unknown)
        {
            return false;
        }
        if next.state == PodUnlock::Unknown {
            self.storm_pods.remove(serial);
        } else {
            self.storm_pods.insert(serial.to_string(), next);
        }
        true
    }
}

#[derive(Serialize)]
pub(crate) struct DevicePodStatus {
    serial: String,
    #[serde(flatten)]
    evidence: PodEvidence,
}

fn save(
    app: &crate::ProfileApp,
    serial: &str,
    evidence: PodEvidence,
    manual: bool,
) -> Result<DevicePodStatus, String> {
    let state = app.state::<Mutex<AdbDeviceSettings>>();
    let mut current = state.lock_or_recover();
    save_evidence(
        &mut current,
        serial,
        evidence,
        manual,
        |next| save_adb_device_settings(app, next),
        || {
            let _ = app.emit("storm-pod-status-changed", ());
        },
    )
}

fn save_evidence(
    current: &mut AdbDeviceSettings,
    serial: &str,
    evidence: PodEvidence,
    manual: bool,
    persist: impl FnOnce(&AdbDeviceSettings) -> Result<(), String>,
    notify: impl FnOnce(),
) -> Result<DevicePodStatus, String> {
    if manual && current.selected_adb_serial.as_deref() != Some(serial) {
        return Err("设备已切换，请重新核对风暴罐状态".into());
    }
    let mut next = current.clone();
    if next.update_pod(serial, evidence) {
        let saved = persist(&next);
        // A failed write cannot make an observed pod disappear for this session.
        if saved.is_ok() || (!manual && evidence.state == PodUnlock::Unlocked) {
            *current = next;
            notify();
        }
        saved?;
    }
    Ok(DevicePodStatus {
        serial: serial.to_string(),
        evidence: current.pod_evidence(serial),
    })
}

pub(crate) fn observe(app: &crate::ProfileApp, serial: &str, evidence: PodEvidence) {
    if let Err(err) = save(app, serial, evidence, false) {
        eprintln!("[storm-pods] 保存识别结果失败：{err}");
    }
}

#[tauri::command]
pub(crate) fn get_storm_pod_status(
    state: crate::ProfileState<Mutex<AdbDeviceSettings>>,
) -> Result<Option<DevicePodStatus>, String> {
    let state = state.lock_or_recover();
    Ok(state
        .selected_adb_serial
        .as_ref()
        .map(|serial| DevicePodStatus {
            serial: serial.clone(),
            evidence: state.pod_evidence(serial),
        }))
}

#[tauri::command]
pub(crate) fn confirm_storm_pod_locked(
    app: crate::ProfileApp,
    serial: String,
    locked: bool,
) -> Result<DevicePodStatus, String> {
    let evidence = if locked {
        PodEvidence::new(PodUnlock::Locked, PodSource::ManualConfirmed)
    } else {
        PodEvidence::default()
    };
    save(&app, &serial, evidence, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_write_reports_the_error_but_revokes_and_notifies_a_live_unlock() {
        let mut current = AdbDeviceSettings::default();
        current.selected_adb_serial = Some("a".into());
        let locked = PodEvidence::new(PodUnlock::Locked, PodSource::ManualConfirmed);
        let live = PodEvidence::new(PodUnlock::Unlocked, PodSource::TeamConfirm);
        current.update_pod("a", locked);
        current.update_pod("b", locked);
        let mut events = 0;
        for (evidence, manual) in [(live, false), (locked, true)] {
            let result = save_evidence(
                &mut current,
                "a",
                evidence,
                manual,
                |next| {
                    assert_eq!(next.pod_evidence("a"), evidence);
                    Err("disk full".into())
                },
                || events += 1,
            );
            assert_eq!(result.err().as_deref(), Some("disk full"));
            assert_eq!(current.pod_evidence("a"), live);
            assert!(!current.pod_evidence("a").verified_locked());
            assert!(current.pod_evidence("b").verified_locked());
            assert_eq!(events, 1);
        }
    }

    #[test]
    fn only_manual_and_terminal_locks_are_verified_for_the_same_serial() {
        let mut settings = AdbDeviceSettings::default();
        for source in [PodSource::ManualConfirmed, PodSource::TerminalHud] {
            settings.update_pod("a", PodEvidence::new(PodUnlock::Locked, source));
            assert!(settings.pod_evidence("a").verified_locked());
            assert!(!settings.pod_evidence("b").verified_locked());
            for state in [PodUnlock::Unknown, PodUnlock::Unlocked] {
                assert!(!PodEvidence::new(state, source).verified_locked());
            }
            settings.update_pod(
                "a",
                PodEvidence::new(PodUnlock::Unlocked, PodSource::TeamConfirm),
            );
            assert!(!settings.pod_evidence("a").verified_locked());
        }
        for source in [
            None,
            Some(PodSource::TeamConfirmNonRotating),
            Some(PodSource::TeamConfirm),
        ] {
            assert!(!PodEvidence {
                state: PodUnlock::Locked,
                source
            }
            .verified_locked());
        }
    }

    #[test]
    fn device_facts_round_trip_and_positive_observations_revoke_locks() {
        let mut state = AdbDeviceSettings::default();
        let manual = PodEvidence::new(PodUnlock::Locked, PodSource::ManualConfirmed);
        let quiet = PodEvidence::new(PodUnlock::Locked, PodSource::TeamConfirmNonRotating);
        assert!(state.update_pod("a", manual));
        assert!(state.update_pod("b", quiet));
        let value = serde_json::to_value(&state).unwrap();
        let mut state = super::super::adb_device_settings_from_value(&value);
        assert_eq!(state.pod_evidence("a"), manual);
        assert_eq!(state.pod_evidence("b"), quiet);
        assert_eq!(state.pod_evidence("c"), PodEvidence::default());
        let mut hud: TerminalHudReading =
            serde_json::from_str(r#"{"onTerminal":true,"evidence":""}"#).unwrap();
        assert_eq!(PodEvidence::from_hud(&hud), None);
        hud.storm_pods_slot_state = StormPodsSlotState::Absent;
        assert_eq!(
            PodEvidence::from_hud(&hud).unwrap().state,
            PodUnlock::Locked
        );
        hud.storm_pods = Some(0);
        assert!(state.update_pod("a", PodEvidence::from_hud(&hud).unwrap()));
        assert!(!state.update_pod("a", quiet));
        assert_eq!(state.pod_evidence("a").state, PodUnlock::Unlocked);
        assert!(state.update_pod(
            "b",
            PodEvidence::new(PodUnlock::Unlocked, PodSource::TeamConfirm)
        ));
        assert!(state.update_pod("b", PodEvidence::default()));
        assert_eq!(state.pod_evidence("b"), PodEvidence::default());
    }
}
