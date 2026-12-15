//! Chassis kinematics (`MecanumKinematics`, `OmniKinematics`) and power limiting (`PowerLimiter`).

pub mod mecanum;
pub mod omni;
pub mod power;

pub use mecanum::{ChassisTwist, MecanumGeometry, MecanumKinematics, WheelSpeeds};
pub use omni::OmniKinematics;
pub use power::{PowerLimitConfig, PowerLimiter};
