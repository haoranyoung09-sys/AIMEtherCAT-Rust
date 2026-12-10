//! L1 EtherCAT Master Driver Layer (`aim-ecat-master`).
//!
//! Responsibilities:
//! - EtherCAT bus initialization, state machine, and cyclic PDO exchange (`master`)
//! - Linux RT thread pinning, `SCHED_FIFO`, and cycle jitter telemetry (`realtime`)
//! - Watchdog timeout detection and automatic zero-torque e-stop (`watchdog`)
//! - Double-buffered snapshot store isolating master I/O from control loops (`store`)

pub mod master;
pub mod realtime;
pub mod store;
pub mod watchdog;

pub use master::{EcatMaster, EcatState, MasterError, MockBackend, TransportBackend};
pub use realtime::{JitterStats, RtConfig};
pub use store::DoubleBuffer;
pub use watchdog::{Watchdog, WatchdogState};
