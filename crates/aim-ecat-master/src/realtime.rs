//! Real-time thread configuration (Linux CPU pinning, `SCHED_FIFO`),
//! cyclic execution jitter statistics, and EtherCAT RTT latency telemetry.

use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tracing::info;
use tracing::level_filters::LevelFilter;

static SHUTDOWN_FLAG: AtomicBool = AtomicBool::new(false);
static SIGNAL_HANDLER_ONCE: Once = Once::new();

/// Install OS termination signal handlers (`SIGINT`/`SIGTERM` on Unix; `CTRL_C`/`CTRL_BREAK`/
/// `CTRL_CLOSE` on Windows) with zero external crate dependencies.
///
/// Safe to call multiple times; subsequent calls are no-ops.
pub fn install_shutdown_handler() -> &'static AtomicBool {
    SIGNAL_HANDLER_ONCE.call_once(|| {
        #[cfg(unix)]
        #[allow(unsafe_code)]
        {
            extern "C" fn handle_unix_signal(_sig: libc::c_int) {
                SHUTDOWN_FLAG.store(true, Ordering::SeqCst);
            }
            unsafe {
                let handler = handle_unix_signal as *const () as libc::sighandler_t;
                libc::signal(libc::SIGINT, handler);
                libc::signal(libc::SIGTERM, handler);
            }
        }
        #[cfg(windows)]
        #[allow(unsafe_code)]
        {
            type HandlerRoutine = extern "system" fn(u32) -> i32;
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn SetConsoleCtrlHandler(handler: Option<HandlerRoutine>, add: i32) -> i32;
            }
            extern "system" fn handle_windows_ctrl(ctrl_type: u32) -> i32 {
                // CTRL_C_EVENT (0), CTRL_BREAK_EVENT (1), CTRL_CLOSE_EVENT (2)
                if ctrl_type <= 2 {
                    SHUTDOWN_FLAG.store(true, Ordering::SeqCst);
                    1
                } else {
                    0
                }
            }
            unsafe {
                let _ = SetConsoleCtrlHandler(Some(handle_windows_ctrl), 1);
            }
        }
    });
    &SHUTDOWN_FLAG
}

/// Returns `true` once an OS shutdown signal or [`request_shutdown`] has been triggered.
#[inline]
pub fn shutdown_requested() -> bool {
    SHUTDOWN_FLAG.load(Ordering::Acquire)
}

/// Programmatically trigger the process-wide graceful shutdown flag.
#[inline]
pub fn request_shutdown() {
    SHUTDOWN_FLAG.store(true, Ordering::Release);
}

/// Deterministic absolute-deadline cyclic wakeup timer for 1 kHz real-time loops.
///
/// Uses `clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME)` on Linux to eliminate relative
/// timer drift and falls back to monotonic `Instant` sleeps on non-Linux hosts.
pub struct CyclicTimer {
    period: Duration,
    #[cfg(target_os = "linux")]
    next_deadline_ns: i64,
    #[cfg(not(target_os = "linux"))]
    next_tick: Instant,
}

impl CyclicTimer {
    pub fn new(period: Duration) -> Self {
        #[cfg(target_os = "linux")]
        {
            Self {
                period,
                next_deadline_ns: linux_monotonic_now_ns(),
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            Self {
                period,
                next_tick: Instant::now(),
            }
        }
    }

    /// Sleep until the next absolute cycle boundary.
    pub fn wait_next(&mut self) {
        #[cfg(target_os = "linux")]
        #[allow(unsafe_code)]
        {
            let period_ns = self.period.as_nanos().min(i64::MAX as u128) as i64;
            self.next_deadline_ns = self.next_deadline_ns.saturating_add(period_ns);
            let now_ns = linux_monotonic_now_ns();
            if self.next_deadline_ns <= now_ns {
                self.next_deadline_ns = now_ns;
                return;
            }
            let ts = libc::timespec {
                tv_sec: (self.next_deadline_ns / 1_000_000_000) as libc::time_t,
                tv_nsec: (self.next_deadline_ns % 1_000_000_000) as libc::c_long,
            };
            unsafe {
                let _ = libc::clock_nanosleep(
                    libc::CLOCK_MONOTONIC,
                    libc::TIMER_ABSTIME,
                    &ts,
                    std::ptr::null_mut(),
                );
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            self.next_tick += self.period;
            let now = Instant::now();
            if self.next_tick > now {
                std::thread::sleep(self.next_tick - now);
            } else {
                self.next_tick = now;
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
fn linux_monotonic_now_ns() -> i64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe {
        let _ = libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    }
    (ts.tv_sec as i64)
        .saturating_mul(1_000_000_000)
        .saturating_add(ts.tv_nsec as i64)
}

/// Parse the `RUST_LOG` environment variable into a `LevelFilter` without pulling in regex crates.
///
/// Supports plain levels (`error`, `warn`, `info`, `debug`, `trace`, `off`) as well as
/// comma-separated `target=level` directives by selecting the most verbose valid level.
pub fn parse_rust_log_level() -> LevelFilter {
    let raw = match std::env::var("RUST_LOG") {
        Ok(v) if !v.trim().is_empty() => v,
        _ => return LevelFilter::INFO,
    };
    parse_log_level_str(&raw)
}

/// Parse a `RUST_LOG`-style string into a [`LevelFilter`], defaulting to [`LevelFilter::INFO`].
pub fn parse_log_level_str(spec: &str) -> LevelFilter {
    let mut best: Option<LevelFilter> = None;
    for part in spec.split(',') {
        let token = part
            .rsplit_once('=')
            .map_or(part, |(_, rhs)| rhs)
            .trim()
            .to_ascii_lowercase();
        let parsed = match token.as_str() {
            "off" => Some(LevelFilter::OFF),
            "error" => Some(LevelFilter::ERROR),
            "warn" | "warning" => Some(LevelFilter::WARN),
            "info" => Some(LevelFilter::INFO),
            "debug" => Some(LevelFilter::DEBUG),
            "trace" => Some(LevelFilter::TRACE),
            _ => None,
        };
        if let Some(lvl) = parsed {
            best = Some(match best {
                Some(prev) => prev.max(lvl),
                None => lvl,
            });
        }
    }
    best.unwrap_or(LevelFilter::INFO)
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_log_level_supports_plain_and_targeted_specs() {
        assert_eq!(parse_log_level_str("warn"), LevelFilter::WARN);
        assert_eq!(
            parse_log_level_str("aim_ecat_master=debug"),
            LevelFilter::DEBUG
        );
        assert_eq!(
            parse_log_level_str("info,aim_ecat_master=trace"),
            LevelFilter::TRACE
        );
        assert_eq!(parse_log_level_str("off"), LevelFilter::OFF);
        assert_eq!(parse_log_level_str("not_a_level"), LevelFilter::INFO);
    }

    #[test]
    fn cyclic_timer_advances_without_panicking() {
        let mut timer = CyclicTimer::new(Duration::from_micros(200));
        timer.wait_next();
        timer.wait_next();
    }
}
