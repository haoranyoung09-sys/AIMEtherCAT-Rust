//! Peripheral device frame codecs (`no_std` compatible).
//!
//! Includes codecs for DJI motors (M3508 / GM6020 / M2006), Damiao motors,
//! IMU telemetry frames, and RC (DR16/SBUS) frames.

pub mod damiao;
pub mod dji;
pub mod imu;
pub mod rc;
