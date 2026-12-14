//! Pure `#![no_std]` ASIX AX58100 (ET1100-compatible) SPI PDI Driver & Lightweight EtherCAT Slave Stack.
//!
//! Provides a zero-heap, zero-C-dependency EtherCAT Slave Controller stack tailored for
//! STM32H750 / STM32H723 AIM Universal Modules:
//! - [`regs`]: ET1100/AX58100 ESC register addresses, AL states, SyncManager & Watchdog flags
//! - [`spi`]: Exact 2-byte/3-byte SPI PDI protocol framing (`embedded-hal` 1.0 `SpiDevice`)
//! - [`coe`]: EtherCAT Mailbox (SM0/SM1) + CoE SDO server (`0x1000`, `0x1008`, `0x100A`, `0x1018:04`, `0x8000:00`, PDO mappings)
//! - [`esm`]: EtherCAT State Machine (`INIT` / `PRE-OP` / `SAFE-OP` / `OP`) & cyclic SM2/SM3 PDO bridge into [`aim_slave_core::UniversalSlaveRuntime`]
//! - [`sim`]: Cycle-accurate in-memory AX58100 SPI ESC simulator for host testing (`sim` feature or `#[cfg(test)]`)

#![cfg_attr(not(any(test, feature = "std")), no_std)]

pub mod coe;
pub mod esm;
pub mod regs;
pub mod sii;
pub mod spi;

#[cfg(any(test, feature = "sim"))]
pub mod sim;

pub use esm::{Ax58100Controller, Ax58100Error, EscPollResult};
pub use regs::{AlState, SyncManagerConfig};
pub use spi::{Ax58100Spi, EscSpiBus, SpiSegment};
