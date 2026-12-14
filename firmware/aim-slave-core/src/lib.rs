//! Pure `#![no_std]` AIMEtherCAT Universal Module Slave Firmware Core (`aim-slave-core`).
//!
//! Hardware-independent runtime engine designed for STM32H750 / STM32H723 + AX58100
//! (and host-side deterministic closed-loop verification against `aim-ecat-master`).
//!
//! Zero heap allocations (`no_std`, no `alloc`), zero `unsafe`:
//! - CoE `0x8000:00` (`sdo_len`) + byte-by-byte PDO parameter handshake (`ArgTransferFrame`)
//! - Dynamic task instantiation for all 14 official AIMEtherCAT task types
//! - Onboard DJI motor Speed & cascaded Single-Round Position PID loops
//! - Raw CAN / UART (DBUS/SBUS/VT13/ExternalPWM) / I2C (MS5837) / PWM / DSHOT600 codecs
//! - Connection-lost fail-safe policies (`KeepLast` / `ResetToDefault`) and RTT status echo

#![cfg_attr(not(any(test, feature = "std")), no_std)]

pub mod devices;
pub mod hal;
pub mod pid;
pub mod runtime;

pub use hal::{
    CanBusId, CanFrame, DshotOutputFrame, ExternalPwmOutputFrame, PwmOutputFrame, SlaveOutputs,
};
pub use pid::PidController;
pub use runtime::{
    ActivePeripheralProfile, MAX_ARG_BUF_LEN, MAX_TASKS, RcProtocolMode, SlavePhase,
    UniversalSlaveRuntime,
};
