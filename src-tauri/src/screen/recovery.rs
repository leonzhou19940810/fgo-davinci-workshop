//! Pure bounded sidecar recovery budget and transport error classification.
//!
//! Keeps automatic restart limits deterministic and testable without spawning
//! real Python processes.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(crate) const DEFAULT_MAX_RESTARTS: usize = 3;
pub(crate) const DEFAULT_RECOVERY_WINDOW: Duration = Duration::from_secs(600);
pub(crate) const CONSECUTIVE_TIMEOUT_UNHEALTHY_THRESHOLD: u32 = 2;

/// Profile-managed bounded restart budget for automatic CV sidecar recovery.
#[derive(Debug, Default)]
pub(crate) struct SidecarRecoveryState(pub Mutex<SidecarRecoveryBudget>);

/// Sliding-window circuit breaker bounding automatic CV sidecar restarts
/// (default: at most 3 restarts within any 10-minute window).
#[derive(Debug, Clone)]
pub(crate) struct SidecarRecoveryBudget {
    max_restarts: usize,
    window: Duration,
    restarts: VecDeque<Instant>,
}

impl Default for SidecarRecoveryBudget {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_RESTARTS, DEFAULT_RECOVERY_WINDOW)
    }
}

impl SidecarRecoveryBudget {
    pub(crate) fn new(max_restarts: usize, window: Duration) -> Self {
        Self {
            max_restarts,
            window,
            restarts: VecDeque::new(),
        }
    }

    fn prune(&mut self, now: Instant) {
        while let Some(&oldest) = self.restarts.front() {
            if now.saturating_duration_since(oldest) >= self.window {
                self.restarts.pop_front();
            } else {
                break;
            }
        }
    }

    /// Record a sidecar auto-restart attempt at `now`.
    /// Returns `Ok(attempt_number)` (`1..=max_restarts`) or `Err` once the
    /// sliding-window budget is exhausted.
    pub(crate) fn try_record_restart(&mut self, now: Instant) -> Result<usize, String> {
        self.prune(now);
        if self.restarts.len() >= self.max_restarts {
            return Err(format!(
                "CV 进程在 {} 分钟内已连续自愈重启 {} 次，已熔断停止，请检查模拟器连接或 CV 运行时",
                (self.window.as_secs() / 60).max(1),
                self.max_restarts
            ));
        }
        self.restarts.push_back(now);
        Ok(self.restarts.len())
    }

    #[cfg(test)]
    pub(crate) fn used_in_window(&mut self, now: Instant) -> usize {
        self.prune(now);
        self.restarts.len()
    }
}

/// Transport-layer failures that permanently poison the sidecar pipe/process
/// and require discarding/restarting the sidecar immediately.
pub(crate) fn is_fatal_transport_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("failed to write to sidecar")
        || lower.contains("already stopped")
        || lower.contains("disconnected")
        || lower.contains("missing 'id'")
        || lower.contains("invalid json from sidecar")
        || lower.contains("broken pipe")
}

/// Timeout failures that may be transient once, but poison the client when
/// observed consecutively (`>= CONSECUTIVE_TIMEOUT_UNHEALTHY_THRESHOLD`).
pub(crate) fn is_timeout_transport_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("timeout") && !lower.contains("disconnected")
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn recovery_budget_allows_three_restarts_then_trips_and_recovers_after_window() {
        let base = Instant::now();
        let mut budget = SidecarRecoveryBudget::default();
        assert_eq!(budget.try_record_restart(base), Ok(1));
        assert_eq!(budget.try_record_restart(base + Duration::from_secs(60)), Ok(2));
        assert_eq!(budget.try_record_restart(base + Duration::from_secs(120)), Ok(3));
        let tripped = budget.try_record_restart(base + Duration::from_secs(180));
        assert!(tripped.is_err());
        assert!(tripped.unwrap_err().contains("熔断"));

        // After the 10-minute window expires for the oldest restart, 1 slot opens.
        assert_eq!(
            budget.try_record_restart(base + Duration::from_secs(600)),
            Ok(3)
        );
        assert!(budget.try_record_restart(base + Duration::from_secs(601)).is_err());
    }

    #[test]
    fn transport_error_classifiers_separate_fatal_from_single_timeout() {
        assert!(is_fatal_transport_error("failed to write to sidecar: Broken pipe"));
        assert!(is_fatal_transport_error("sidecar process already stopped"));
        assert!(is_fatal_transport_error("sidecar response timeout: channel disconnected"));
        assert!(!is_timeout_transport_error("sidecar response timeout: channel disconnected"));
        assert!(is_timeout_transport_error("sidecar response timeout (waiting for id=42)"));
        assert!(!is_fatal_transport_error("sidecar response timeout (waiting for id=42)"));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        /// P8: Across any monotonic sequence of restart deltas, the sliding-window
        /// recovery budget NEVER exceeds `max_restarts` active entries inside `window`.
        #[test]
        fn prop_p8_sidecar_recovery_budget_never_exceeds_window_limit(
            max_restarts in 1usize..=5usize,
            window_secs in 10u64..=600u64,
            deltas in prop::collection::vec(0u64..=300u64, 1..=25),
        ) {
            let mut now = Instant::now();
            let mut budget = SidecarRecoveryBudget::new(max_restarts, Duration::from_secs(window_secs));
            for delta in deltas {
                now += Duration::from_secs(delta);
                let _ = budget.try_record_restart(now);
                prop_assert!(budget.used_in_window(now) <= max_restarts);
            }
        }
    }
}
