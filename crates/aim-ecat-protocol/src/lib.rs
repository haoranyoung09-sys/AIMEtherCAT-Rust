//! L0 EtherCAT Protocol Layer (`aim-ecat-protocol`).
//!
//! Designed to be `#![no_std]` compatible (disable default `std` feature) so that
//! wire PDO layouts, byte-by-byte argument handshake frames, SDO serializers,
//! and all 14 official AIMEtherCAT task codecs can be shared directly between
//! the host EtherCAT master and STM32H750 / H723 / HPM6E80 slave firmware.

#![cfg_attr(not(feature = "std"), no_std)]

pub mod devices;
pub mod io;
pub mod pdo;

#[cfg(feature = "std")]
pub mod config;

/// Protocol version tag aligned with `AIMEtherCAT` EcatV2.
pub const PROTOCOL_VERSION: u16 = 0x0002;
