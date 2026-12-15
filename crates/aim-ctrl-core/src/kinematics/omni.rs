//! 4-wheel X-drive omnidirectional chassis kinematics (`45°` wheel layout).

use crate::kinematics::mecanum::{ChassisTwist, WheelSpeeds};

const INV_SQRT2: f32 = core::f32::consts::FRAC_1_SQRT_2;

/// 4-wheel X-drive Omni kinematics (`[FL, FR, RL, RR]` mounted at ±45°).
#[derive(Debug, Clone, Copy)]
pub struct OmniKinematics {
    pub wheel_radius_m: f32,
    /// Distance from chassis center to each wheel contact point (m).
    pub wheel_distance_m: f32,
    pub max_wheel_rad_s: f32,
}

impl Default for OmniKinematics {
    fn default() -> Self {
        Self {
            wheel_radius_m: 0.076,
            wheel_distance_m: 0.27,
            max_wheel_rad_s: 45.0,
        }
    }
}

impl OmniKinematics {
    pub fn inverse(&self, twist: ChassisTwist) -> WheelSpeeds {
        let inv_r = if self.geo_valid() {
            1.0 / self.wheel_radius_m
        } else {
            0.0
        };
        let rot = self.wheel_distance_m * twist.wz;
        let mut w = [
            ((twist.vx - twist.vy) * INV_SQRT2 - rot) * inv_r,
            ((twist.vx + twist.vy) * INV_SQRT2 + rot) * inv_r,
            ((twist.vx + twist.vy) * INV_SQRT2 - rot) * inv_r,
            ((twist.vx - twist.vy) * INV_SQRT2 + rot) * inv_r,
        ];
        let max_mag = w.iter().fold(0.0f32, |acc, v| acc.max(v.abs()));
        if self.max_wheel_rad_s > 0.0 && max_mag > self.max_wheel_rad_s {
            let scale = self.max_wheel_rad_s / max_mag;
            for v in &mut w {
                *v *= scale;
            }
        }
        WheelSpeeds { rad_s: w }
    }

    fn geo_valid(&self) -> bool {
        self.wheel_radius_m > 1e-6
    }
}
