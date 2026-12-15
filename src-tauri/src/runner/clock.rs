//! Only this adapter can use the host's monotonic clock or block the worker.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> Instant;
    fn sleep(&self, duration: Duration);

    fn elapsed(&self, since: Instant) -> Duration {
        self.now().saturating_duration_since(since)
    }
}

#[derive(Default)]
pub(crate) struct SystemClock(pub Arc<AtomicBool>);

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn sleep(&self, duration: Duration) {
        let start = self.now();
        while !self.0.load(Ordering::Relaxed) {
            let remaining = duration.saturating_sub(self.elapsed(start));
            if remaining.is_zero() {
                break;
            }
            std::thread::sleep(remaining.min(Duration::from_millis(50)));
        }
    }
}

/// Each simulation has its own timeline. Parallel runs never share time.
#[cfg(test)]
pub(crate) struct VirtualClock {
    origin: Instant,
    offset: std::sync::Mutex<Duration>,
}

#[cfg(test)]
impl Default for VirtualClock {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
            offset: std::sync::Mutex::default(),
        }
    }
}

#[cfg(test)]
impl Clock for VirtualClock {
    fn now(&self) -> Instant {
        self.origin + *self.offset.lock().unwrap()
    }
    fn sleep(&self, duration: Duration) {
        *self.offset.lock().unwrap() += duration;
    }
}
