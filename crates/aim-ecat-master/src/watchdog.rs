//! Communication watchdog & automatic zero-torque e-stop safety layer.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Current watchdog status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchdogState {
    Healthy,
    Tripped,
}

impl WatchdogState {
    #[inline]
    pub fn is_tripped(self) -> bool {
        matches!(self, Self::Tripped)
    }
}

/// Lock-free heartbeat watchdog for master <-> controller liveness monitoring.
///
/// Stores the last kick timestamp as monotonic nanoseconds relative to `origin`
/// in an `AtomicU64`, preventing priority inversion between the real-time
/// EtherCAT cyclic thread and higher-level control threads.
pub struct Watchdog {
    origin: Instant,
    timeout_ns: u64,
    last_kick_ns: AtomicU64,
}

impl Watchdog {
    pub fn new(timeout: Duration) -> Self {
        let timeout_ns = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX);
        Self {
            origin: Instant::now(),
            timeout_ns,
            last_kick_ns: AtomicU64::new(0),
        }
    }

    #[inline]
    fn to_rel_ns(&self, now: Instant) -> u64 {
        u64::try_from(now.saturating_duration_since(self.origin).as_nanos()).unwrap_or(u64::MAX)
    }

    /// Refresh the watchdog timer (called when valid control commands arrive).
    #[inline]
    pub fn kick(&self, now: Instant) {
        let ns = self.to_rel_ns(now);
        self.last_kick_ns.fetch_max(ns, Ordering::Release);
    }

    /// Check whether the watchdog has timed out.
    #[inline]
    pub fn check(&self, now: Instant) -> WatchdogState {
        let now_ns = self.to_rel_ns(now);
        let last_ns = self.last_kick_ns.load(Ordering::Acquire);
        if now_ns.saturating_sub(last_ns) > self.timeout_ns {
            WatchdogState::Tripped
        } else {
            WatchdogState::Healthy
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_trips_after_timeout() {
        let wd = Watchdog::new(Duration::from_millis(10));
        let t0 = Instant::now();
        wd.kick(t0);
        assert_eq!(
            wd.check(t0 + Duration::from_millis(5)),
            WatchdogState::Healthy
        );
        assert_eq!(
            wd.check(t0 + Duration::from_millis(15)),
            WatchdogState::Tripped
        );
    }
}
