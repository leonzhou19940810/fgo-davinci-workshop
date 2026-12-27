use crate::sync_util::MutexExt;
use super::shared::{SharedDeviceLease, SharedDevices};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::Duration;

#[derive(Debug, Default)]
struct State {
    cancelled: bool,
    device: Option<String>,
    device_lease: Option<SharedDeviceLease>,
    lease_holders: usize,
}

#[derive(Debug, Default)]
struct Signal {
    state: Mutex<State>,
    cancelled_flag: AtomicBool,
    changed: Condvar,
    devices: Option<SharedDevices>,
}

/// RAII token for legitimate device-lock owners (`DeviceOperationLease`,
/// `CaptureSession`, and `InterruptedCapture`). Cloning `OperationCancellation`
/// for UI cancellation/status checks never extends the OS device lock.
#[derive(Debug)]
pub(crate) struct DeviceLeaseGuard(Arc<Signal>);

impl Drop for DeviceLeaseGuard {
    fn drop(&mut self) {
        let mut state = self.0.state.lock_or_recover();
        state.lease_holders = state.lease_holders.saturating_sub(1);
        if state.lease_holders == 0 {
            state.device_lease = None;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OperationCancellation(Arc<Signal>);

impl OperationCancellation {
    pub(super) fn with_devices(devices: Option<SharedDevices>) -> Self {
        Self(Arc::new(Signal {
            devices,
            ..Signal::default()
        }))
    }

    /// For one operation of a task that already holds this device, including the
    /// lock against other windows. It can use no other device.
    pub(super) fn on_held_device(serial: &str) -> Self {
        let signal = Signal::default();
        signal.state.lock_or_recover().device = Some(serial.into());
        Self(Arc::new(signal))
    }

    pub(super) fn acquire_lease_guard(&self) -> DeviceLeaseGuard {
        let mut state = self.0.state.lock_or_recover();
        state.lease_holders += 1;
        DeviceLeaseGuard(self.0.clone())
    }

    pub(crate) fn cancel(&self) {
        self.0.cancelled_flag.store(true, Ordering::Release);
        self.0.state.lock_or_recover().cancelled = true;
        self.0.changed.notify_all();
    }

    pub(crate) fn cancel_flag(&self) -> &AtomicBool {
        &self.0.cancelled_flag
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.0.state.lock_or_recover().cancelled
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if self.is_cancelled() {
            Err("操作已停止".into())
        } else {
            Ok(())
        }
    }

    pub(crate) fn bind_device(&self, serial: &str) -> Result<(), String> {
        let mut state = self.0.state.lock_or_recover();
        if state.cancelled {
            return Err("操作已停止".into());
        }
        if self.0.devices.is_some() && state.lease_holders == 0 {
            return Err("操作已结束，设备租约已释放".into());
        }
        if state
            .device
            .as_deref()
            .is_some_and(|previous| previous != serial)
        {
            return Err("操作设备发生变化，已取消后续操作".into());
        }
        if state.device.is_none() {
            state.device_lease = self
                .0
                .devices
                .as_ref()
                .map(|devices| devices.reserve_device(serial))
                .transpose()?;
            state.device = Some(serial.into());
        }
        Ok(())
    }

    pub(crate) fn device(&self) -> Option<String> {
        self.0.state.lock_or_recover().device.clone()
    }

    /// Interrupt polling waits immediately, but leave atomic device commands to finish safely.
    pub(crate) fn wait(&self, duration: Duration) {
        let state = self.0.state.lock_or_recover();
        let _ = self
            .0
            .changed
            .wait_timeout_while(state, duration, |state| !state.cancelled)
            .unwrap();
    }

    pub(super) fn same_operation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Forward one external task's stop flag only to the lease created for that task.
/// Dropping this guard cannot affect a later or independently started operation.
pub(crate) struct CancellationLink {
    done: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl CancellationLink {
    pub(crate) fn new(source: Option<Arc<AtomicBool>>, target: OperationCancellation) -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let worker = source.map(|source| {
            if source.load(Ordering::Acquire) {
                target.cancel();
            }
            let stopped = done.clone();
            std::thread::spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    if source.load(Ordering::Acquire) {
                        target.cancel();
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            })
        });
        Self { done, worker }
    }
}
impl Drop for CancellationLink {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
#[cfg(test)]
mod link_tests {
    use super::*;
    #[test]
    fn stopping_previous_task_does_not_cancel_an_unrelated_navigation() {
        let stop = Arc::new(AtomicBool::new(false));
        let old = OperationCancellation::default();
        let unrelated = OperationCancellation::default();
        let link = CancellationLink::new(Some(stop.clone()), old.clone());
        drop(link);
        stop.store(true, Ordering::Release);
        assert!(!old.is_cancelled());
        assert!(!unrelated.is_cancelled());
        let _active = CancellationLink::new(Some(stop), old.clone());
        assert!(old.is_cancelled());
        assert!(!unrelated.is_cancelled());
    }
}
