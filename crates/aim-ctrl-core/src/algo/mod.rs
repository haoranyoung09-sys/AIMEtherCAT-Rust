//! Control algorithms (`PidController`, `LowPassFilter`, `RampLimiter`).

pub mod filter;
pub mod pid;

pub use filter::{LowPassFilter, RampLimiter};
pub use pid::{PidConfig, PidController, wrap_angle_rad, wrap_encoder_8192};
