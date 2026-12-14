//! Real-time thread configuration (Linux CPU pinning, `SCHED_FIFO`),
//! cyclic execution jitter statistics, and EtherCAT RTT latency telemetry.

use std::time::Duration;

use tracing::info;

/// Real-time scheduling configuration for the EtherCAT master thread.
///
/// Mirrors `EcatV2_Master` (`rt_cpu`, `non_rt_cpus`, `SCHED_FIFO` priority 49
/// below NIC IRQ priority so Ethernet interrupts preempt the polling thread).
#[derive(Debug, Clone)]
pub struct RtConfig {
    /// CPU core index to pin the master thread to (`None` = no pinning).
    pub cpu_core: Option<usize>,
    /// `SCHED_FIFO` real-time priority (`49` by default to match `EcatV2_Master`).
    pub fifo_priority: Option<i32>,
    /// Lock process memory (`mlockall`) to avoid page faults.
    pub lock_memory: bool,
}

impl Default for RtConfig {
    fn default() -> Self {
        Self {
            cpu_core: Some(2),
            fifo_priority: Some(49),
            lock_memory: true,
        }
    }
}

impl RtConfig {
    /// Apply real-time thread attributes on the current thread.
    ///
    /// On Linux, applies `mlockall`, CPU affinity (`sched_setaffinity`), and `SCHED_FIFO`
    /// priority (`sched_setscheduler`) with graceful fallback warnings when run without
    /// `CAP_SYS_NICE` / `CAP_IPC_LOCK`. On non-Linux hosts (Windows/macOS), logs a notice
    /// and succeeds as a no-op so host simulation works seamlessly.
    pub fn apply_current_thread(&self) {
        #[cfg(target_os = "linux")]
        {
            self.apply_linux_rt();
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

    #[cfg(target_os = "linux")]
    #[allow(unsafe_code)]
    fn apply_linux_rt(&self) {
        use tracing::warn;

        if self.lock_memory {
            let rc = unsafe { libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE) };
            if rc != 0 {
                let err = std::io::Error::last_os_error();
                warn!(error = %err, "mlockall failed (grant CAP_IPC_LOCK or raise RLIMIT_MEMLOCK for hard RT)");
            } else {
                info!("Locked process memory with mlockall(MCL_CURRENT | MCL_FUTURE)");
            }
        }

        if let Some(core) = self.cpu_core {
            unsafe {
                let mut set: libc::cpu_set_t = std::mem::zeroed();
                libc::CPU_ZERO(&mut set);
                libc::CPU_SET(core, &mut set);
                let rc = libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
                if rc != 0 {
                    let err = std::io::Error::last_os_error();
                    warn!(cpu_core = core, error = %err, "sched_setaffinity failed");
                } else {
                    info!(cpu_core = core, "Pinned EtherCAT cyclic thread to CPU core");
                }
            }
        }

        if let Some(prio) = self.fifo_priority {
            unsafe {
                let param = libc::sched_param {
                    sched_priority: prio,
                };
                let rc = libc::sched_setscheduler(0, libc::SCHED_FIFO, &param);
                if rc != 0 {
                    let err = std::io::Error::last_os_error();
                    warn!(
                        fifo_priority = prio,
                        error = %err,
                        "sched_setscheduler(SCHED_FIFO) failed (grant CAP_SYS_NICE for hard RT)"
                    );
                } else {
                    info!(
                        fifo_priority = prio,
                        "Enabled SCHED_FIFO real-time priority on EtherCAT cyclic thread"
                    );
                }
            }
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

    pub fn min_exec(&self) -> Duration {
        if self.samples == 0 {
            Duration::ZERO
        } else {
            self.min_exec
        }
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

/// Round-trip time (RTT) latency statistics in milliseconds measured via the
/// AIMEtherCAT `master_status`/`slave_status` sequence ping-pong protocol.
#[derive(Debug, Clone, Default)]
pub struct LatencyStats {
    samples: u64,
    last_ms: f32,
    min_ms: f32,
    max_ms: f32,
    sum_ms: f64,
}

impl LatencyStats {
    pub fn new() -> Self {
        Self {
            samples: 0,
            last_ms: 0.0,
            min_ms: f32::MAX,
            max_ms: 0.0,
            sum_ms: 0.0,
        }
    }

    pub fn record_ms(&mut self, rtt_ms: f32) {
        self.samples += 1;
        self.last_ms = rtt_ms;
        if rtt_ms < self.min_ms {
            self.min_ms = rtt_ms;
        }
        if rtt_ms > self.max_ms {
            self.max_ms = rtt_ms;
        }
        self.sum_ms += f64::from(rtt_ms);
    }

    pub fn samples(&self) -> u64 {
        self.samples
    }

    pub fn last_ms(&self) -> f32 {
        self.last_ms
    }

    pub fn min_ms(&self) -> f32 {
        if self.samples == 0 { 0.0 } else { self.min_ms }
    }

    pub fn max_ms(&self) -> f32 {
        self.max_ms
    }

    pub fn avg_ms(&self) -> f32 {
        if self.samples == 0 {
            0.0
        } else {
            (self.sum_ms / self.samples as f64) as f32
        }
    }
}
