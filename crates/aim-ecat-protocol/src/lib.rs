//! L0 EtherCAT Protocol Layer (`aim-ecat-protocol`).
//!
//! Designed to be `#![no_std]` compatible (disable default `std` feature) so that
//! PDO memory layouts and device frame codecs can be shared directly between the
//! host EtherCAT master and STM32 slave firmware.

#![cfg_attr(not(feature = "std"), no_std)]

pub mod devices;
pub mod pdo;

#[cfg(feature = "std")]
pub mod config;

/// Protocol version tag for master-slave compatibility checks.
pub const PROTOCOL_VERSION: u16 = 0x0001;
