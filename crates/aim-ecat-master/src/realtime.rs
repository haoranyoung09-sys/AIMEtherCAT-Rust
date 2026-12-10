//! Real-time thread configuration (Linux CPU pinning, `SCHED_FIFO`) and jitter statistics.

use std::time::Duration;

use tracing::info;

/// Real-time scheduling configuration for the EtherCAT master thread.
#[derive(Debug, Clone, Copy)]
pub struct RtConfig {
    /// CPU core index to pin the master thread to (`None` = no pinning).
    pub cpu_core: Option<usize>,
    /// `SCHED_FIFO` real-time priority (1..=99 on Linux).
    pub fifo_priority: Option<i32>,
    /// Lock process memory (`mlockall`) to avoid page faults.
    pub lock_memory: bool,
}

impl Default for RtConfig {
    fn default() -> Self {
        Self {
            cpu_core: Some(2),
            fifo_priority: Some(80),
            lock_memory: true,
        }
    }
}

impl RtConfig {
    /// Apply real-time thread attributes on the current thread.
    ///
    /// On non-Linux hosts (e.g., Windows/macOS development machines), this logs
    /// a notice and succeeds as a no-op so host simulation works seamlessly.
    pub fn apply_current_thread(&self) {
        #[cfg(target_os = "linux")]
        {
            info!(
                cpu_core = ?self.cpu_core,
                fifo_priority = ?self.fifo_priority,
                lock_memory = self.lock_memory,
                "Applying Linux RT scheduling (hook libc sched_setscheduler / sched_setaffinity here)"
            );
        }
        #[cfg(not(target_os = "linux"))]
        {
            info!(
                cpu_core = ?self.cpu_core,
                fifo_priority = ?self.fifo_priority,
                "Non-Linux host detected; skipping SCHED_FIFO / CPU pinning"
            );
        }
    }
}

/// Cycle execution time and jitter tracker.
#[derive(Debug, Clone)]
pub struct JitterStats {
    target_period: Duration,
    samples: u64,
    min_exec: Duration,
    max_exec: Duration,
    total_exec_ns: u128,
    overruns: u64,
}

impl JitterStats {
    pub fn new(target_period: Duration) -> Self {
        Self {
            target_period,
            samples: 0,
            min_exec: Duration::MAX,
            max_exec: Duration::ZERO,
            total_exec_ns: 0,
            overruns: 0,
        }
    }

    pub fn record(&mut self, exec_time: Duration) {
        self.samples += 1;
        if exec_time < self.min_exec {
            self.min_exec = exec_time;
        }
        if exec_time > self.max_exec {
            self.max_exec = exec_time;
        }
        self.total_exec_ns += exec_time.as_nanos();
        if exec_time > self.target_period {
            self.overruns += 1;
        }
    }

    pub fn samples(&self) -> u64 {
        self.samples
    }

    pub fn overruns(&self) -> u64 {
        self.overruns
    }

    pub fn max_exec(&self) -> Duration {
        self.max_exec
    }

    pub fn avg_exec(&self) -> Duration {
        if self.samples == 0 {
            Duration::ZERO
        } else {
            Duration::from_nanos((self.total_exec_ns / self.samples as u128) as u64)
        }
    }
}
