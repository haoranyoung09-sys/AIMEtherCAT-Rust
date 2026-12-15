//! 4-wheel Mecanum chassis forward/inverse kinematics with proportional wheel speed normalization.

use core::f32::consts::TAU;

/// 2D planar robot body velocity command (`+x` forward, `+y` left, `+wz` CCW).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ChassisTwist {
    /// Forward linear velocity (m/s).
    pub vx: f32,
    /// Left lateral velocity (m/s).
    pub vy: f32,
    /// Counter-clockwise angular velocity (rad/s).
    pub wz: f32,
}

/// 4-wheel angular speeds in `[front_left, front_right, rear_left, rear_right]` order.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WheelSpeeds {
    /// Wheel shaft angular velocities (rad/s).
    pub rad_s: [f32; 4],
}

impl WheelSpeeds {
    /// Convert wheel shaft rad/s into motor rotor RPM given `gear_ratio` (e.g. `19.203` for M3508).
    pub fn to_motor_rpm(&self, gear_ratio: f32) -> [f32; 4] {
        let factor = (60.0 / TAU) * gear_ratio;
        [
            self.rad_s[0] * factor,
            self.rad_s[1] * factor,
            self.rad_s[2] * factor,
            self.rad_s[3] * factor,
        ]
    }
}

/// Physical Mecanum chassis geometry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MecanumGeometry {
    /// Wheel radius in meters (e.g. `0.076` m for standard 152 mm RoboMaster Mecanum).
    pub wheel_radius_m: f32,
    /// Half of wheelbase length (`L / 2`, front-to-rear / 2) in meters.
    pub half_length_m: f32,
    /// Half of track width (`W / 2`, left-to-right / 2) in meters.
    pub half_width_m: f32,
    /// Maximum allowed wheel angular speed (rad/s) for proportional desaturation.
    pub max_wheel_rad_s: f32,
}

impl Default for MecanumGeometry {
    fn default() -> Self {
        Self {
            wheel_radius_m: 0.076,
            half_length_m: 0.20,
            half_width_m: 0.19,
            max_wheel_rad_s: 45.0,
        }
    }
}

/// Stateless 4-wheel Mecanum kinematic solver (`#![no_std]`).
#[derive(Debug, Clone, Copy)]
pub struct MecanumKinematics {
    geo: MecanumGeometry,
}

impl MecanumKinematics {
    pub const fn new(geo: MecanumGeometry) -> Self {
        Self { geo }
    }

    /// Inverse kinematics: body twist `(vx, vy, wz)` -> 4 wheel speeds `[FL, FR, RL, RR]` (rad/s),
    /// proportionally desaturated if any wheel exceeds `max_wheel_rad_s`.
    pub fn inverse(&self, twist: ChassisTwist) -> WheelSpeeds {
        let inv_r = if self.geo.wheel_radius_m > 1e-6 {
            1.0 / self.geo.wheel_radius_m
        } else {
            0.0
        };
        let k = self.geo.half_length_m + self.geo.half_width_m;

        // Standard O-configuration Mecanum sign convention:
        // FL = (vx - vy - k*wz) / r
        // FR = (vx + vy + k*wz) / r
        // RL = (vx + vy - k*wz) / r
        // RR = (vx - vy + k*wz) / r
        let mut w = [
            (twist.vx - twist.vy - k * twist.wz) * inv_r,
            (twist.vx + twist.vy + k * twist.wz) * inv_r,
            (twist.vx + twist.vy - k * twist.wz) * inv_r,
            (twist.vx - twist.vy + k * twist.wz) * inv_r,
        ];

        let max_mag = w.iter().fold(0.0f32, |acc, v| acc.max(v.abs()));
        if self.geo.max_wheel_rad_s > 0.0 && max_mag > self.geo.max_wheel_rad_s {
            let scale = self.geo.max_wheel_rad_s / max_mag;
            for v in &mut w {
                *v *= scale;
            }
        }
        WheelSpeeds { rad_s: w }
    }

    /// Forward kinematics: 4 wheel speeds `[FL, FR, RL, RR]` (rad/s) -> body twist `(vx, vy, wz)`.
    pub fn forward(&self, wheels: WheelSpeeds) -> ChassisTwist {
        let r = self.geo.wheel_radius_m;
        let k = self.geo.half_length_m + self.geo.half_width_m;
        let [fl, fr, rl, rr] = wheels.rad_s;
        let vx = (fl + fr + rl + rr) * (r * 0.25);
        let vy = (-fl + fr + rl - rr) * (r * 0.25);
        let wz = if k > 1e-6 {
            (-fl + fr - rl + rr) * (r / (4.0 * k))
        } else {
            0.0
        };
        ChassisTwist { vx, vy, wz }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mecanum_inverse_forward_roundtrip_and_desaturation() {
        let kin = MecanumKinematics::new(MecanumGeometry::default());
        let cmd = ChassisTwist {
            vx: 1.5,
            vy: -0.8,
            wz: 2.0,
        };
        let wheels = kin.inverse(cmd);
        let recovered = kin.forward(wheels);
        assert!((recovered.vx - cmd.vx).abs() < 1e-4);
        assert!((recovered.vy - cmd.vy).abs() < 1e-4);
        assert!((recovered.wz - cmd.wz).abs() < 1e-4);

        // Excessive command should desaturate proportionally without exceeding max_wheel_rad_s
        let huge = kin.inverse(ChassisTwist {
            vx: 20.0,
            vy: 10.0,
            wz: 15.0,
        });
        for v in huge.rad_s {
            assert!(v.abs() <= kin.geo.max_wheel_rad_s + 1e-4);
        }
    }
}
