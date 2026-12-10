//! Communication watchdog & automatic zero-torque e-stop safety layer.

use std::sync::Mutex;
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

/// Thread-safe heartbeat watchdog for master <-> controller liveness monitoring.
pub struct Watchdog {
    timeout: Duration,
    last_kick: Mutex<Instant>,
}

impl Watchdog {
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            last_kick: Mutex::new(Instant::now()),
        }
    }

    /// Refresh the watchdog timer (called when valid control commands arrive).
    pub fn kick(&self, now: Instant) {
        if let Ok(mut guard) = self.last_kick.lock() {
            *guard = now;
        }
    }

    /// Check whether the watchdog has timed out.
    pub fn check(&self, now: Instant) -> WatchdogState {
        match self.last_kick.lock() {
            Ok(guard) => {
                if now.saturating_duration_since(*guard) > self.timeout {
                    WatchdogState::Tripped
                } else {
                    WatchdogState::Healthy
                }
            }
            Err(_) => WatchdogState::Tripped,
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
        assert_eq!(wd.check(t0 + Duration::from_millis(5)), WatchdogState::Healthy);
        assert_eq!(wd.check(t0 + Duration::from_millis(15)), WatchdogState::Tripped);
    }
}
