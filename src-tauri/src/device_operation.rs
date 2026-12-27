//! Profile ownership shared by device automation and maintenance.
//! Each operation holds a lease from acceptance until its worker exits.

use crate::sync_util::MutexExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use uuid::Uuid;

mod cancellation;
mod shared;
pub(crate) use cancellation::{CancellationLink, DeviceLeaseGuard, OperationCancellation};
use shared::{SharedDeviceLease, SharedDevices};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutomationKind {
    Battle,
    ServantEnhancement,
    CraftEssenceEnhancement,
    FriendPointSummon,
    LotteryDraw,
}

impl AutomationKind {
    fn label(self) -> &'static str {
        match self {
            Self::Battle => "战斗自动化",
            Self::ServantEnhancement => "从者强化自动化",
            Self::CraftEssenceEnhancement => "概念礼装强化自动化",
            Self::FriendPointSummon => "友情点抽取自动化",
            Self::LotteryDraw => "奖池抽取",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceOperation {
    Automation(AutomationKind),
    NavigateMenus,
    ResetResolution,
    MoveResources,
    ResetAdbConnection,
    InstallCaptureCertificate,
    ConfigurePacketCapture,
    StartPacketCapture,
    StopPacketCapture,
    UpdateApplication,
}

impl DeviceOperation {
    fn is_capture_setup(self) -> bool {
        matches!(
            self,
            Self::ConfigurePacketCapture
                | Self::StartPacketCapture
                | Self::InstallCaptureCertificate
        )
    }

    fn busy_message(self) -> String {
        match self {
            Self::Automation(kind) => format!("{}正在运行中，请先停止", kind.label()),
            Self::NavigateMenus => "正在浏览游戏菜单，请稍后重试".into(),
            Self::ResetResolution => "设备分辨率正在重置，请稍后重试".into(),
            Self::MoveResources => "正在迁移资源，请稍后重试".into(),
            Self::ResetAdbConnection => "ADB 连接正在重置，请稍后重试".into(),
            Self::InstallCaptureCertificate => "抓包证书正在安装，请稍后重试".into(),
            Self::ConfigurePacketCapture => "Reqable 正在配置，请稍后重试".into(),
            Self::StartPacketCapture => "抓包正在启动，请稍后重试".into(),
            Self::StopPacketCapture => "抓包正在停止，请稍后重试".into(),
            Self::UpdateApplication => "达·芬奇工房正在下载或安装更新，请稍后重试".into(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ReserveError {
    Busy(DeviceOperation),
    Closing,
    Capturing,
}

impl ReserveError {
    pub(crate) fn into_message(self) -> String {
        match self {
            Self::Busy(operation) => operation.busy_message(),
            Self::Closing => "当前账号窗口正在关闭".into(),
            Self::Capturing => "当前账号正在抓包，请先停止抓包".into(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct InterruptedCapture {
    pub(crate) operation: DeviceOperation,
    pub(crate) cancellation: OperationCancellation,
    _lease_guard: DeviceLeaseGuard,
}

#[derive(Debug)]
struct ActiveOperation {
    operation: DeviceOperation,
    cancellation: OperationCancellation,
}

#[derive(Debug)]
struct Held {
    id: u64,
    operation: DeviceOperation,
    serial: String,
}

#[derive(Debug, Default)]
struct Ownership {
    active: Option<ActiveOperation>,
    held: Option<Held>,
    interrupted_capture: Option<InterruptedCapture>,
    stopping: bool,
    closing: bool,
    capturing: bool,
}

// All windows invalidate old retreat authorizations, without sharing their
// device locks or cancellation flags. A new app process starts from zero.
#[derive(Clone, Debug, Default)]
pub(crate) struct GameOperationGeneration(Arc<AtomicU64>);

#[derive(Debug, Default)]
struct SharedOwnership {
    game_generation: OnceLock<GameOperationGeneration>,
    state: Mutex<Ownership>,
    changed: Condvar,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DeviceOperationCoordinator {
    shared: Arc<SharedOwnership>,
    devices: Option<SharedDevices>,
}

impl DeviceOperationCoordinator {
    pub(crate) fn for_profile(app_data: &Path, profile: Uuid) -> Self {
        Self {
            devices: Some(SharedDevices::new(app_data, profile)),
            ..Self::default()
        }
    }
    pub(crate) fn with_adb_path(mut self, path: std::path::PathBuf) -> Self {
        if let Some(devices) = &mut self.devices {
            devices.set_boot_probe(path, crate::adb::device_boot_id);
        }
        self
    }

    /// Test fixtures which explicitly model different physical devices. Tests
    /// without a probe still exercise the production unknown-identity barrier.
    #[cfg(test)]
    pub(crate) fn with_distinct_test_devices(mut self) -> Self {
        self.devices
            .as_mut()
            .unwrap()
            .set_boot_probe("fixture".into(), |_, serial| {
                use sha2::{Digest, Sha256};
                let digest = Sha256::digest(serial.as_bytes());
                Some(Uuid::from_slice(&digest[..16]).unwrap().to_string())
            });
        self
    }

    pub(crate) fn reserve_adb_restart(&self) -> Result<AdbRestartLease, String> {
        let local = self.reserve(DeviceOperation::ResetAdbConnection)?;
        let adb_server = self
            .devices
            .as_ref()
            .map(SharedDevices::reserve_adb_restart)
            .transpose()?;
        Ok(AdbRestartLease {
            _adb_server: adb_server,
            _local: local,
        })
    }

    pub(crate) fn reserve(
        &self,
        operation: DeviceOperation,
    ) -> Result<DeviceOperationLease, String> {
        self.reserve_typed(operation)
            .map_err(ReserveError::into_message)
    }

    pub(crate) fn reserve_typed(
        &self,
        operation: DeviceOperation,
    ) -> Result<DeviceOperationLease, ReserveError> {
        let mut state = self.shared.state.lock_or_recover();
        if state.closing {
            return Err(ReserveError::Closing);
        }
        if state.stopping {
            return Err(ReserveError::Busy(DeviceOperation::StopPacketCapture));
        }
        if let Some(current) = &state.active {
            return Err(ReserveError::Busy(current.operation));
        }
        if let Some(held) = &state.held {
            if current_hold() != Some(held.id) {
                return Err(ReserveError::Busy(held.operation));
            }
        }
        if state.capturing || state.interrupted_capture.is_some() {
            return Err(ReserveError::Capturing);
        }
        Ok(self.lease(&mut state, operation))
    }

    /// Keeps the device for a task made of several operations. Between them no
    /// other operation can start, in this window or in another one. Those of the
    /// task run inside `DeviceHold::run`.
    pub(crate) fn hold(
        &self,
        operation: DeviceOperation,
        serial: &str,
    ) -> Result<DeviceHold, String> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        // The short lease proves that nothing else is running.
        let _lease = self.reserve(operation)?;
        let device = self
            .devices
            .as_ref()
            .map(|devices| devices.reserve_device(serial))
            .transpose()?;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.shared.state.lock_or_recover().held = Some(Held {
            id,
            operation,
            serial: serial.into(),
        });
        Ok(DeviceHold {
            coordinator: self.clone(),
            id,
            _device: device,
        })
    }

    pub(crate) fn share_game_generation(&self, generation: &GameOperationGeneration) {
        self.shared.game_generation.get_or_init(|| generation.clone());
    }

    fn game_counter(&self) -> &AtomicU64 {
        &self.shared.game_generation.get_or_init(Default::default).0
    }

    pub(crate) fn game_generation(&self) -> u64 {
        self.game_counter().load(Ordering::Acquire)
    }

    fn lease(&self, state: &mut Ownership, operation: DeviceOperation) -> DeviceOperationLease {
        if matches!(operation, DeviceOperation::NavigateMenus | DeviceOperation::Automation(_)) {
            self.game_counter().fetch_add(1, Ordering::AcqRel);
        }
        let cancellation = match &state.held {
            Some(held) => OperationCancellation::on_held_device(&held.serial),
            None => OperationCancellation::with_devices(self.devices.clone()),
        };
        let lease_guard = cancellation.acquire_lease_guard();
        state.active = Some(ActiveOperation {
            operation,
            cancellation: cancellation.clone(),
        });
        DeviceOperationLease {
            coordinator: self.clone(),
            cancellation,
            lease_guard: Some(lease_guard),
        }
    }

    /// Signal a capture worker, wait for its cleanup, then take exclusive ownership
    /// without allowing another device operation to slip into the handoff.
    pub(crate) fn reserve_capture_stop(
        &self,
    ) -> Result<(DeviceOperationLease, Option<InterruptedCapture>), String> {
        let mut state = self.shared.state.lock_or_recover();
        if state.stopping {
            return Err(DeviceOperation::StopPacketCapture.busy_message());
        }
        let active_capture = match &state.active {
            Some(active) if active.operation.is_capture_setup() => Some(InterruptedCapture {
                operation: active.operation,
                cancellation: active.cancellation.clone(),
                _lease_guard: active.cancellation.acquire_lease_guard(),
            }),
            Some(active) => return Err(active.operation.busy_message()),
            None => None,
        };
        let interrupted = state.interrupted_capture.take().or(active_capture);
        state.stopping = true;
        if let Some(interrupted) = &interrupted {
            interrupted.cancellation.cancel();
        }
        state = self
            .shared
            .changed
            .wait_while(state, |state| state.active.is_some())
            .unwrap();
        state.stopping = false;
        let lease = self.lease(&mut state, DeviceOperation::StopPacketCapture);
        Ok((lease, interrupted))
    }

    /// Atomically retain `InterruptedCapture` (and its device lease guard)
    /// under the coordinator lock before signalling cancellation, so an early
    /// worker exit cannot drop the OS device lock before `reserve_capture_stop`
    /// runs.
    pub(crate) fn interrupt_capture_setup(&self, token: &OperationCancellation) {
        let mut state = self.shared.state.lock_or_recover();
        if let Some(active) = &state.active {
            if active.operation.is_capture_setup()
                && active.cancellation.same_operation(token)
                && !state.stopping
                && state.interrupted_capture.is_none()
            {
                let lease_guard = active.cancellation.acquire_lease_guard();
                state.interrupted_capture = Some(InterruptedCapture {
                    operation: active.operation,
                    cancellation: active.cancellation.clone(),
                    _lease_guard: lease_guard,
                });
            }
        }
        token.cancel();
    }

    pub(crate) fn require_idle(&self) -> Result<(), String> {
        let state = self.shared.state.lock_or_recover();
        if state.closing {
            return Err("当前账号窗口正在关闭".into());
        }
        if state.stopping {
            return Err(DeviceOperation::StopPacketCapture.busy_message());
        }
        match &state.active {
            Some(active) => Err(active.operation.busy_message()),
            None if state.capturing || state.interrupted_capture.is_some() => {
                Err("当前账号正在抓包，请先停止抓包".into())
            }
            None => match &state.held {
                Some(held) if current_hold() != Some(held.id) => Err(held.operation.busy_message()),
                _ => Ok(()),
            },
        }
    }

    pub(crate) fn begin_close(&self) -> bool {
        let mut state = self.shared.state.lock_or_recover();
        if state.closing {
            return false;
        }
        state.closing = true;
        if let Some(active) = &state.active {
            let operation = active.operation;
            let cancellation = active.cancellation.clone();
            if operation.is_capture_setup() && !state.stopping {
                // Keep the worker's device lease until the stop command takes over.
                let lease_guard = cancellation.acquire_lease_guard();
                state.interrupted_capture = Some(InterruptedCapture {
                    operation,
                    cancellation: cancellation.clone(),
                    _lease_guard: lease_guard,
                });
            }
            cancellation.cancel();
        }
        true
    }

    pub(crate) fn is_drained(&self) -> bool {
        let state = self.shared.state.lock_or_recover();
        state.active.is_none()
            && state.held.is_none()
            && state.interrupted_capture.is_none()
            && !state.stopping
            && !state.capturing
    }

    pub(crate) fn is_closing(&self) -> bool {
        self.shared.state.lock_or_recover().closing
    }

    pub(crate) fn capture_needs_stop(&self) -> bool {
        let state = self.shared.state.lock_or_recover();
        !state.stopping
            && !state
                .active
                .as_ref()
                .is_some_and(|active| active.operation == DeviceOperation::StopPacketCapture)
            && (state.capturing || state.interrupted_capture.is_some())
    }

    pub(crate) fn abort_close(&self) {
        self.shared.state.lock_or_recover().closing = false;
    }

    #[cfg(test)]
    fn active(&self) -> Option<DeviceOperation> {
        self.shared
            .state
            .lock()
            .unwrap()
            .active
            .as_ref()
            .map(|active| active.operation)
    }
}

tokio::task_local! {
    static HOLD: u64;
}

pub(crate) fn current_hold() -> Option<u64> {
    HOLD.try_with(|id| *id).ok()
}

/// Carries a hold into a blocking worker, which does not inherit it.
pub(crate) fn with_hold<T>(hold: Option<u64>, work: impl FnOnce() -> T) -> T {
    match hold {
        Some(id) => HOLD.sync_scope(id, work),
        None => work(),
    }
}

#[derive(Debug)]
pub(crate) struct DeviceHold {
    coordinator: DeviceOperationCoordinator,
    id: u64,
    _device: Option<SharedDeviceLease>,
}

impl DeviceHold {
    pub(crate) async fn run<F: std::future::Future>(&self, work: F) -> F::Output {
        HOLD.scope(self.id, work).await
    }
}

impl Drop for DeviceHold {
    fn drop(&mut self) {
        let mut state = self.coordinator.shared.state.lock_or_recover();
        if state.held.as_ref().is_some_and(|held| held.id == self.id) {
            state.held = None;
        }
    }
}

#[derive(Debug)]
pub(crate) struct DeviceOperationLease {
    coordinator: DeviceOperationCoordinator,
    cancellation: OperationCancellation,
    lease_guard: Option<DeviceLeaseGuard>,
}
pub(crate) struct AdbRestartLease {
    _adb_server: Option<std::fs::File>,
    _local: DeviceOperationLease,
}

impl DeviceOperationLease {
    pub(crate) fn cancellation(&self) -> OperationCancellation {
        self.cancellation.clone()
    }

    pub(crate) fn bind_device(&self, serial: &str) -> Result<(), String> {
        self.cancellation.bind_device(serial)
    }

    /// Retain device-lock ownership for a failed-stop retry path before this
    /// operation lease is dropped.
    pub(crate) fn retain_interrupted_capture(
        &self,
        operation: DeviceOperation,
    ) -> InterruptedCapture {
        let lease_guard = self.cancellation.acquire_lease_guard();
        InterruptedCapture {
            operation,
            cancellation: self.cancellation.clone(),
            _lease_guard: lease_guard,
        }
    }

    pub(crate) fn begin_capture_session(&self) -> Result<CaptureSessionLease, String> {
        let mut state = self.coordinator.shared.state.lock_or_recover();
        self.cancellation.check()?;
        let lease_guard = self.cancellation.acquire_lease_guard();
        state.capturing = true;
        Ok(CaptureSessionLease {
            _shared: Arc::new(CaptureSession {
                coordinator: self.coordinator.clone(),
                lease_guard: Some(lease_guard),
            }),
        })
    }
}

#[derive(Clone)]
pub(crate) struct CaptureSessionLease {
    _shared: Arc<CaptureSession>,
}

struct CaptureSession {
    coordinator: DeviceOperationCoordinator,
    lease_guard: Option<DeviceLeaseGuard>,
}

impl Drop for CaptureSession {
    fn drop(&mut self) {
        let mut state = self.coordinator.shared.state.lock_or_recover();
        drop(self.lease_guard.take());
        state.capturing = false;
    }
}

impl Drop for DeviceOperationLease {
    fn drop(&mut self) {
        let mut state = self.coordinator.shared.state.lock_or_recover();
        drop(self.lease_guard.take());
        if state
            .active
            .as_ref()
            .is_some_and(|active| active.cancellation.same_operation(&self.cancellation))
        {
            state.active = None;
            self.coordinator.shared.changed.notify_all();
        }
    }
}

#[cfg(test)]
mod cancellation_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hold_keeps_the_device_between_the_operations_of_one_task() {
        let coordinator = DeviceOperationCoordinator::default();
        let feeding = DeviceOperation::Automation(AutomationKind::ServantEnhancement);
        let battle = DeviceOperation::Automation(AutomationKind::Battle);
        {
            let _running = coordinator.reserve(battle).unwrap();
            assert!(coordinator.hold(feeding, "sim").unwrap_err().contains("战斗"));
        }
        let hold = coordinator.hold(feeding, "sim").unwrap();
        assert!(coordinator.hold(feeding, "sim").is_err());
        assert_eq!(
            coordinator.reserve_typed(battle).unwrap_err(),
            ReserveError::Busy(feeding)
        );
        assert!(coordinator.require_idle().unwrap_err().contains("从者强化"));
        assert!(!coordinator.is_drained());
        tauri::async_runtime::block_on(hold.run(async {
            for _ in 0..2 {
                let lease = coordinator.reserve(DeviceOperation::NavigateMenus).unwrap();
                assert!(coordinator.reserve(battle).is_err());
                drop(lease);
                coordinator.require_idle().unwrap();
            }
            // A blocking worker needs the hold handed over.
            let (inner, id) = (coordinator.clone(), current_hold());
            tauri::async_runtime::spawn_blocking(move || {
                assert!(inner.reserve(DeviceOperation::NavigateMenus).is_err());
                with_hold(id, || {
                    drop(inner.reserve(DeviceOperation::NavigateMenus).unwrap());
                });
            })
            .await
            .unwrap();
        }));
        assert!(coordinator.reserve(battle).is_err());
        drop(hold);
        assert!(coordinator.is_drained());
        assert!(coordinator.reserve(battle).is_ok());
    }

    #[test]
    fn a_hold_also_keeps_other_windows_off_the_same_device() {
        let root = tempfile::tempdir().unwrap();
        let window = || {
            DeviceOperationCoordinator::for_profile(root.path(), Uuid::new_v4())
                .with_distinct_test_devices()
        };
        let (first, second) = (window(), window());
        let feeding = DeviceOperation::Automation(AutomationKind::ServantEnhancement);
        let battle = DeviceOperation::Automation(AutomationKind::Battle);
        let hold = first.hold(feeding, "same").unwrap();
        let other = second.reserve(battle).unwrap();
        assert!(other.bind_device("same").is_err(), "between two batches");
        assert!(other.bind_device("free").is_ok());
        drop(other);
        assert!(second.hold(feeding, "same").is_err());
        tauri::async_runtime::block_on(hold.run(async {
            let lease = first.reserve(DeviceOperation::NavigateMenus).unwrap();
            lease.bind_device("same").unwrap();
            assert_eq!(lease.cancellation().device().as_deref(), Some("same"));
            assert!(lease.bind_device("free").is_err(), "never another device");
        }));
        drop(hold);
        let other = second.reserve(battle).unwrap();
        other.bind_device("same").unwrap();
        // A refused hold leaves nothing behind.
        assert!(first.hold(feeding, "same").is_err());
        first.require_idle().unwrap();
    }

    #[test]
    fn typed_reservation_reports_the_owner_and_preserves_immediate_public_errors() {
        let coordinator = DeviceOperationCoordinator::default();
        let request = DeviceOperation::NavigateMenus;
        let check = |expected: ReserveError, message: &str| {
            assert_eq!(coordinator.reserve_typed(request).unwrap_err(), expected);
            assert_eq!(coordinator.reserve(request).unwrap_err(), message);
        };
        {
            let _lease = coordinator.reserve(request).unwrap();
            check(ReserveError::Busy(request), "正在浏览游戏菜单，请稍后重试");
        }
        coordinator.shared.state.lock_or_recover().capturing = true;
        check(ReserveError::Capturing, "当前账号正在抓包，请先停止抓包");
        coordinator.shared.state.lock_or_recover().stopping = true;
        check(
            ReserveError::Busy(DeviceOperation::StopPacketCapture),
            "抓包正在停止，请稍后重试",
        );
        coordinator.shared.state.lock_or_recover().closing = true;
        check(ReserveError::Closing, "当前账号窗口正在关闭");
    }

    #[test]
    fn tcp_and_emulator_aliases_compete_for_one_boot_lease_across_profiles() {
        use uuid::Uuid;
        let root = tempfile::tempdir().unwrap();
        let profile = || {
            let mut owner = DeviceOperationCoordinator::for_profile(root.path(), Uuid::new_v4());
            owner
                .devices
                .as_mut()
                .unwrap()
                .set_boot_probe("fixture".into(), |_, serial| match serial {
                    "127.0.0.1:5555" | "emulator-5554" => {
                        Some("c63a9905-b9a5-4750-aa04-42c73939b5e2".into())
                    }
                    _ => None,
                });
            owner
        };
        let a = profile();
        let b = profile();
        let first = a.reserve(DeviceOperation::StartPacketCapture).unwrap();
        first.bind_device("127.0.0.1:5555").unwrap();
        let second = b.reserve(DeviceOperation::NavigateMenus).unwrap();
        assert!(second.bind_device("emulator-5554").is_err());
        assert_eq!(
            first.cancellation().device().as_deref(),
            Some("127.0.0.1:5555")
        );
        drop(first);
        second.bind_device("emulator-5554").unwrap();
        let reset = a.reserve(DeviceOperation::ResetAdbConnection).unwrap();
        assert!(reset.bind_device("127.0.0.1:5555").is_err());
    }

    #[test]
    fn another_window_invalidates_retreat_without_sharing_ownership() {
        let app_generation = GameOperationGeneration::default();
        let paused = DeviceOperationCoordinator::default();
        let other = DeviceOperationCoordinator::default();
        paused.share_game_generation(&app_generation);
        other.share_game_generation(&app_generation);
        for operation in [DeviceOperation::NavigateMenus, DeviceOperation::Automation(AutomationKind::Battle)] {
            let before = paused.game_generation();
            let lease = other.reserve(operation).unwrap();
            assert_ne!(paused.game_generation(), before);
            paused.require_idle().unwrap();
            drop(lease);
            assert_ne!(paused.game_generation(), before);
        }
    }

    #[test]
    fn separate_profiles_can_run_on_different_devices_and_busy_errors_name_the_owner() {
        let root = tempfile::tempdir().unwrap();
        let profiles =
            crate::profiles::Profiles::load(root.path(), "国服主号", crate::Server::Cn).unwrap();
        let first = DeviceOperationCoordinator::for_profile(
            root.path(),
            profiles.default_profile().unwrap().id,
        )
        .with_distinct_test_devices();
        let second = DeviceOperationCoordinator::for_profile(
            root.path(),
            profiles
                .create("国服小号".into(), crate::Server::Cn)
                .unwrap()
                .id,
        )
        .with_distinct_test_devices();
        let start = first.reserve(DeviceOperation::StartPacketCapture).unwrap();
        start.bind_device("device-a").unwrap();
        let session = start.begin_capture_session().unwrap();
        drop(start);

        let task = second
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .unwrap();
        assert!(task
            .bind_device("device-a")
            .unwrap_err()
            .contains("国服主号"));
        task.bind_device("device-b").unwrap();
        assert!(task
            .bind_device("device-a")
            .unwrap_err()
            .contains("设备发生变化"));
        drop(task);
        assert!(second.reserve_adb_restart().is_err());

        drop(session);
        let reset = second.reserve_adb_restart().unwrap();
        let retry = first.reserve(DeviceOperation::ResetResolution).unwrap();
        assert!(retry
            .bind_device("device-a")
            .unwrap_err()
            .contains("ADB 连接正在重置"));
        drop(reset);
        retry.bind_device("device-a").unwrap();
    }

    #[test]
    fn closing_one_profile_drains_its_tasks_without_stopping_another_profile() {
        let first = DeviceOperationCoordinator::default();
        let second = DeviceOperationCoordinator::default();
        let operation = DeviceOperation::Automation(AutomationKind::Battle);
        let first_run = first.reserve(operation).unwrap();
        let second_run = second.reserve(operation).unwrap();

        assert!(first.begin_close());
        assert!(!first.begin_close());
        assert!(first_run.cancellation().is_cancelled());
        assert!(!second_run.cancellation().is_cancelled());
        assert!(first.reserve(operation).is_err());
        assert!(!first.is_drained());
        drop(first_run);
        assert!(first.is_drained());
        assert!(!second.is_drained());
    }

    #[test]
    fn reservation_is_exclusive_and_released_on_drop() {
        let coordinator = DeviceOperationCoordinator::default();
        let lease = coordinator
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .unwrap();

        assert_eq!(
            coordinator.active(),
            Some(DeviceOperation::Automation(AutomationKind::Battle))
        );
        assert_eq!(
            coordinator
                .reserve(DeviceOperation::Automation(
                    AutomationKind::ServantEnhancement
                ))
                .unwrap_err(),
            "战斗自动化正在运行中，请先停止"
        );

        drop(lease);
        assert!(coordinator
            .reserve(DeviceOperation::Automation(
                AutomationKind::ServantEnhancement
            ))
            .is_ok());
    }

    #[test]
    fn capture_certificate_installation_excludes_other_device_operations() {
        let coordinator = DeviceOperationCoordinator::default();
        let lease = coordinator
            .reserve(DeviceOperation::InstallCaptureCertificate)
            .unwrap();
        assert!(coordinator
            .reserve(DeviceOperation::ResetResolution)
            .is_err());
        assert!(coordinator
            .reserve(DeviceOperation::InstallCaptureCertificate)
            .is_err());
        assert!(coordinator
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .is_err());
        drop(lease);
        assert!(coordinator.require_idle().is_ok());
    }

    #[test]
    fn packet_capture_configuration_excludes_automation_and_certificate_installation() {
        let coordinator = DeviceOperationCoordinator::default();
        let lease = coordinator
            .reserve(DeviceOperation::ConfigurePacketCapture)
            .unwrap();
        for operation in [
            DeviceOperation::InstallCaptureCertificate,
            DeviceOperation::ConfigurePacketCapture,
            DeviceOperation::StartPacketCapture,
            DeviceOperation::ResetResolution,
            DeviceOperation::Automation(AutomationKind::Battle),
        ] {
            assert_eq!(
                coordinator.reserve(operation).unwrap_err(),
                "Reqable 正在配置，请稍后重试"
            );
        }
        drop(lease);
        assert!(coordinator.require_idle().is_ok());
    }

    #[test]
    fn starting_capture_excludes_maintenance_and_automation_until_the_worker_finishes() {
        let coordinator = DeviceOperationCoordinator::default();
        let lease = coordinator
            .reserve(DeviceOperation::StartPacketCapture)
            .unwrap();
        for operation in [
            DeviceOperation::InstallCaptureCertificate,
            DeviceOperation::ConfigurePacketCapture,
            DeviceOperation::Automation(AutomationKind::Battle),
        ] {
            assert_eq!(
                coordinator.reserve(operation).unwrap_err(),
                "抓包正在启动，请稍后重试"
            );
        }
        drop(lease);
        assert!(coordinator.require_idle().is_ok());
    }

    #[test]
    fn resolution_reset_and_automation_cannot_run_together() {
        let coordinator = DeviceOperationCoordinator::default();
        let other_caller = coordinator.clone();
        let reset = coordinator
            .reserve(DeviceOperation::ResetResolution)
            .unwrap();
        assert_eq!(
            other_caller.require_idle().unwrap_err(),
            "设备分辨率正在重置，请稍后重试"
        );
        for kind in [
            AutomationKind::Battle,
            AutomationKind::ServantEnhancement,
            AutomationKind::CraftEssenceEnhancement,
            AutomationKind::FriendPointSummon,
        ] {
            assert_eq!(
                other_caller
                    .reserve(DeviceOperation::Automation(kind))
                    .unwrap_err(),
                "设备分辨率正在重置，请稍后重试"
            );
        }
        assert!(coordinator
            .reserve(DeviceOperation::ResetResolution)
            .is_err());
        drop(reset);
        assert!(other_caller.require_idle().is_ok());
        let battle = other_caller
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .unwrap();
        assert!(coordinator
            .reserve(DeviceOperation::ResetResolution)
            .is_err());
        drop(battle);
        assert!(coordinator
            .reserve(DeviceOperation::ResetResolution)
            .is_ok());
    }

    #[test]
    fn cloned_operation_cancellation_never_leaks_shared_device_lock_after_leases_drop() {
        let root = tempfile::tempdir().unwrap();
        let profiles =
            crate::profiles::Profiles::load(root.path(), "默认配置", crate::Server::Cn).unwrap();
        let coordinator = DeviceOperationCoordinator::for_profile(
            root.path(),
            profiles.default_profile().unwrap().id,
        );

        // Scenario 1: direct operation (e.g., ChaldeaSync cache hit or preflight exit)
        // leaves a cloned OperationCancellation token alive in UI state.
        let op = coordinator
            .reserve(DeviceOperation::StartPacketCapture)
            .unwrap();
        let leaked_token = op.cancellation();
        op.bind_device("127.0.0.1:5555").unwrap();
        drop(op);

        // Same profile must immediately be able to lock the same device again.
        assert!(coordinator.require_idle().is_ok());
        let follow_up = coordinator
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .unwrap();
        follow_up.bind_device("127.0.0.1:5555").unwrap();
        drop(follow_up);
        // Stale tokens (both already-bound and never-bound) cannot bind after
        // their operation lease ended.
        assert!(leaked_token.bind_device("127.0.0.1:5555").is_err());
        let stale_unbound = {
            let op2 = coordinator.reserve(DeviceOperation::NavigateMenus).unwrap();
            op2.cancellation()
        };
        assert!(stale_unbound.bind_device("127.0.0.1:5555").is_err());
        drop(leaked_token);

        // Scenario 2: capture session starts and ends while cloned token stays alive.
        let start = coordinator
            .reserve(DeviceOperation::StartPacketCapture)
            .unwrap();
        let kept_sync_token = start.cancellation();
        start.bind_device("127.0.0.1:5555").unwrap();
        let session = start.begin_capture_session().unwrap();
        drop(start);
        // While capture session is active, device stays locked and coordinator reports busy.
        assert!(coordinator.require_idle().is_err());
        drop(session);

        // Once CaptureSessionLease drops, device lock must be released even though
        // `kept_sync_token` is still alive.
        assert!(coordinator.require_idle().is_ok());
        assert!(kept_sync_token.bind_device("127.0.0.1:5555").is_err());
        let next = coordinator
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .unwrap();
        next.bind_device("127.0.0.1:5555").unwrap();
        drop(next);
        drop(kept_sync_token);
    }

    #[test]
    fn interrupt_capture_setup_preserves_device_lease_when_worker_exits_before_stop() {
        let root = tempfile::tempdir().unwrap();
        let profiles =
            crate::profiles::Profiles::load(root.path(), "默认配置", crate::Server::Cn).unwrap();
        let first = DeviceOperationCoordinator::for_profile(
            root.path(),
            profiles.default_profile().unwrap().id,
        )
        .with_distinct_test_devices();
        let second = DeviceOperationCoordinator::for_profile(
            root.path(),
            profiles
                .create("国服小号".into(), crate::Server::Cn)
                .unwrap()
                .id,
        )
        .with_distinct_test_devices();

        let worker = first.reserve(DeviceOperation::StartPacketCapture).unwrap();
        let token = worker.cancellation();
        worker.bind_device("127.0.0.1:5555").unwrap();

        // Cancel hands off InterruptedCapture atomically before signalling worker.
        first.interrupt_capture_setup(&token);
        assert!(token.is_cancelled());
        // Worker exits BEFORE stop_packet_capture calls reserve_capture_stop().
        drop(worker);

        // Same profile's scheduler/automation and peer profiles must both stay
        // blocked until stop_packet_capture takes over and clears the handoff.
        assert!(first.require_idle().is_err());
        assert!(first
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .is_err());
        let peer_attempt = second
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .unwrap();
        assert!(peer_attempt.bind_device("127.0.0.1:5555").is_err());
        drop(peer_attempt);

        let (stop_lease, interrupted) = first.reserve_capture_stop().unwrap();
        let interrupted = interrupted.expect("interrupted capture must survive early worker exit");
        assert_eq!(interrupted.operation, DeviceOperation::StartPacketCapture);
        assert_eq!(
            interrupted.cancellation.device().as_deref(),
            Some("127.0.0.1:5555")
        );
        drop(interrupted);
        drop(stop_lease);

        let peer_after = second
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .unwrap();
        peer_after.bind_device("127.0.0.1:5555").unwrap();
    }
}
