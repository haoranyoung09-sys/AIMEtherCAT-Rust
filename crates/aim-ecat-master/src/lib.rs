//! L1 EtherCAT Master Driver Layer (`aim-ecat-master`).
//!
//! Aligned with `AIMEtherCAT/EcatV2_Master`, providing:
//! - [`DeviceRegistry`] keyed by `(vendor_id, product_code)` (`H750`, `H750 Large PDO`, `HPM6E80`)
//! - [`AimUniversalModule`] SDO identification, byte-by-byte PDO arg handshake, RTT latency,
//!   connection-lost policies (`KeepLast` / `ResetToDefault`), and hot-reconnect recovery
//! - [`TransportBackend`] abstraction + high-fidelity [`MockBackend`] virtual firmware simulator
//! - [`EcatMaster`] cyclic loop, health checker, [`Watchdog`], [`DoubleBuffer`], and [`RtConfig`]

pub mod backend;
pub mod ecat_wire;
#[cfg(feature = "firmware-sim")]
pub mod firmware_sim;
pub mod master;
pub mod realtime;
pub mod registry;
pub mod store;
pub mod universal_module;
pub mod watchdog;

pub use backend::{DiscoveredSlave, MockBackend, MockUniversalSlave, TransportBackend};
pub use ecat_wire::{EcatCmd, RawLink, RawNicBackend};
#[cfg(target_os = "linux")]
pub use ecat_wire::{LinuxRawSocketLink, open_linux_raw_nic};
#[cfg(feature = "firmware-sim")]
pub use firmware_sim::FirmwareSimBackend;
pub use master::{BusSnapshot, EcatMaster, EcatState, MasterError};
pub use realtime::{
    CyclicTimer, JitterStats, LatencyStats, RtConfig, install_shutdown_handler,
    parse_log_level_str, parse_rust_log_level, request_shutdown, shutdown_requested,
};
pub use registry::{DeviceEntry, DeviceRegistry, RegisteredKind};
pub use store::DoubleBuffer;
pub use universal_module::{AimUniversalModule, SlaveSnapshot, TaskSnapshot};
pub use watchdog::{Watchdog, WatchdogState};
