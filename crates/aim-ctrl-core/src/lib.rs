//! L2 Pure-Rust Robot Control Core (`aim-ctrl-core`, `#![no_std]` compatible).
//!
//! Provides deterministic, zero-heap robotics control building blocks:
//! - [`algo`]: Industrial PID (with anti-windup, D-filter, shortest-path angular wrapping),
//!   first-order low-pass filter, and slew-rate ramp limiter
//! - [`kinematics`]: 4-wheel Mecanum & Omni-X chassis kinematics and SuperCap-aware power limiting
//! - [`hal`]: Hardware-agnostic robot telemetry/actuator abstractions bridging `aim-ecat-protocol`

#![cfg_attr(not(feature = "std"), no_std)]

pub mod algo;
pub mod hal;
pub mod kinematics;

pub use algo::{
    LowPassFilter, PidConfig, PidController, RampLimiter, wrap_angle_rad, wrap_encoder_8192,
};
pub use hal::{ChassisFeedback, GimbalFeedback, RcControlInput, RobotHal};
pub use kinematics::{
    ChassisTwist, MecanumGeometry, MecanumKinematics, OmniKinematics, PowerLimitConfig,
    PowerLimiter, WheelSpeeds,
};
