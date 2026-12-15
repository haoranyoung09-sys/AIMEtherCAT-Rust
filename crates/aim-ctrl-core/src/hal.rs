//! Hardware Abstraction Layer (`RobotHal`) decoupling control algorithms from EtherCAT transport.

use aim_ecat_protocol::devices::dji::DjiMotorGroupFeedback;
use aim_ecat_protocol::devices::imu::ImuFrame;
use aim_ecat_protocol::devices::rc::{DjiRcFrame, RcSwitch};
use aim_ecat_protocol::devices::sensors::SuperCapFeedback;

/// Normalized remote-controller input consumed by robot FSMs.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RcControlInput {
    pub online: bool,
    pub vx_norm: f32,
    pub vy_norm: f32,
    pub yaw_norm: f32,
    pub pitch_norm: f32,
    pub dial: f32,
    pub left_switch: RcSwitch,
    pub right_switch: RcSwitch,
}

impl From<&DjiRcFrame> for RcControlInput {
    fn from(rc: &DjiRcFrame) -> Self {
        Self {
            online: rc.online,
            vx_norm: rc.left_y,
            vy_norm: -rc.left_x,
            yaw_norm: -rc.right_x,
            pitch_norm: rc.right_y,
            dial: rc.dial,
            left_switch: rc.left_switch,
            right_switch: rc.right_switch,
        }
    }
}

/// Aggregated chassis wheel + power feedback.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ChassisFeedback {
    /// 4-wheel motor rotor RPM (`[FL, FR, RL, RR]`).
    pub wheel_rpm: [f32; 4],
    /// Online flags per wheel motor.
    pub wheel_online: [bool; 4],
    /// Measured chassis power in Watts.
    pub chassis_power_w: f32,
    /// SuperCap remaining energy percentage (`0..=100`).
    pub cap_remain_pct: u8,
}

impl ChassisFeedback {
    pub fn from_protocol(dji: &DjiMotorGroupFeedback, cap: Option<&SuperCapFeedback>) -> Self {
        Self {
            wheel_rpm: [
                dji.motors[0].rpm as f32,
                dji.motors[1].rpm as f32,
                dji.motors[2].rpm as f32,
                dji.motors[3].rpm as f32,
            ],
            wheel_online: [
                dji.motors[0].online != 0,
                dji.motors[1].online != 0,
                dji.motors[2].online != 0,
                dji.motors[3].online != 0,
            ],
            chassis_power_w: cap.map_or(0.0, |c| f32::from(c.chassis_power)),
            cap_remain_pct: cap.map_or(100, |c| c.cap_remain_percentage),
        }
    }
}

/// Aggregated gimbal attitude & gyro feedback.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GimbalFeedback {
    pub yaw_rad: f32,
    pub pitch_rad: f32,
    pub yaw_rate_rad_s: f32,
    pub pitch_rate_rad_s: f32,
}

impl GimbalFeedback {
    /// Extract approximate yaw/pitch Euler angles and body rates from an [`ImuFrame`].
    pub fn from_imu(imu: &ImuFrame) -> Self {
        let [w, x, y, z] = imu.quat;
        // Standard ZYX aerospace yaw/pitch extraction without requiring std::f32 trig when no_std
        // (uses fast Taylor/atan2 approximation when std is disabled, exact atan2/asin under std).
        #[cfg(feature = "std")]
        let (yaw_rad, pitch_rad) = {
            let siny_cosp = 2.0 * (w * z + x * y);
            let cosy_cosp = 1.0 - 2.0 * (y * y + z * z);
            let sinp = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0);
            (siny_cosp.atan2(cosy_cosp), sinp.asin())
        };
        #[cfg(not(feature = "std"))]
        let (yaw_rad, pitch_rad) = {
            let sinp = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0);
            let siny = (2.0 * (w * z + x * y)).clamp(-1.0, 1.0);
            (siny, sinp)
        };
        Self {
            yaw_rad,
            pitch_rad,
            yaw_rate_rad_s: imu.gyro[2],
            pitch_rate_rad_s: imu.gyro[1],
        }
    }
}

/// Hardware-agnostic robot I/O interface implemented by EtherCAT hosts or unit-test harnesses.
pub trait RobotHal {
    fn read_rc(&self) -> RcControlInput;
    fn read_chassis(&self) -> ChassisFeedback;
    fn read_gimbal(&self) -> GimbalFeedback;
    fn write_chassis_currents(&mut self, enable: bool, currents: [i16; 4]);
    fn write_gimbal_effort(&mut self, enable: bool, yaw_cmd: i16, pitch_cmd: i16);
}
