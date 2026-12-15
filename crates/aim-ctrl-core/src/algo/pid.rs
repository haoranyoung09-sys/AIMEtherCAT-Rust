//! Deterministic PID controller with anti-windup, derivative filtering, and circular wrapping.

use core::f32::consts::{PI, TAU};

/// PID controller tuning parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PidConfig {
    pub kp: f32,
    pub ki: f32,
    pub kd: f32,
    /// Symmetric absolute output saturation limit (`>= 0`).
    pub max_out: f32,
    /// Symmetric absolute integral accumulator saturation limit (`>= 0`).
    pub max_iout: f32,
    /// Optional deadband around zero error (`0.0` disables deadband).
    pub deadband: f32,
    /// Optional derivative low-pass filter coefficient in `(0.0, 1.0]` (`1.0` = unfiltered).
    pub d_alpha: f32,
}

impl Default for PidConfig {
    fn default() -> Self {
        Self {
            kp: 0.0,
            ki: 0.0,
            kd: 0.0,
            max_out: 16000.0,
            max_iout: 2000.0,
            deadband: 0.0,
            d_alpha: 1.0,
        }
    }
}

/// Stateful discrete-time PID controller (zero heap allocation, `#![no_std]`).
#[derive(Debug, Clone, Copy)]
pub struct PidController {
    cfg: PidConfig,
    integral: f32,
    prev_error: f32,
    filtered_d: f32,
    initialized: bool,
}

impl PidController {
    pub const fn new(cfg: PidConfig) -> Self {
        Self {
            cfg,
            integral: 0.0,
            prev_error: 0.0,
            filtered_d: 0.0,
            initialized: false,
        }
    }

    pub const fn config(&self) -> &PidConfig {
        &self.cfg
    }

    pub fn set_config(&mut self, cfg: PidConfig) {
        self.cfg = cfg;
    }

    pub fn reset(&mut self) {
        self.integral = 0.0;
        self.prev_error = 0.0;
        self.filtered_d = 0.0;
        self.initialized = false;
    }

    /// Compute PID output for linear error `target - measured` with timestep `dt_s` (seconds).
    pub fn update(&mut self, target: f32, measured: f32, dt_s: f32) -> f32 {
        self.update_error(target - measured, dt_s)
    }

    /// Compute PID output for a circular radian angle error wrapped into `[-π, π)`.
    pub fn update_angle_rad(&mut self, target_rad: f32, measured_rad: f32, dt_s: f32) -> f32 {
        self.update_error(wrap_angle_rad(target_rad - measured_rad), dt_s)
    }

    /// Compute PID output for a 13-bit DJI mechanical encoder (`0..8192`) taking shortest path.
    pub fn update_encoder_8192(&mut self, target_ecd: u16, measured_ecd: u16, dt_s: f32) -> f32 {
        self.update_error(wrap_encoder_8192(target_ecd, measured_ecd), dt_s)
    }

    /// Core PID step from a pre-computed error and timestep `dt_s`.
    pub fn update_error(&mut self, raw_error: f32, dt_s: f32) -> f32 {
        if !raw_error.is_finite() || !dt_s.is_finite() || dt_s <= 0.0 {
            return 0.0;
        }
        let err = if raw_error.abs() < self.cfg.deadband {
            0.0
        } else {
            raw_error
        };

        let p_out = self.cfg.kp * err;

        let max_i = self.cfg.max_iout.abs();
        self.integral = (self.integral + self.cfg.ki * err * dt_s).clamp(-max_i, max_i);

        let d_raw = if self.initialized {
            (err - self.prev_error) / dt_s
        } else {
            0.0
        };
        let alpha = self.cfg.d_alpha.clamp(0.01, 1.0);
        self.filtered_d += alpha * (d_raw - self.filtered_d);
        let d_out = self.cfg.kd * self.filtered_d;

        self.prev_error = err;
        self.initialized = true;

        let max_out = self.cfg.max_out.abs();
        (p_out + self.integral + d_out).clamp(-max_out, max_out)
    }
}

/// Wrap an angle difference (radians) into `[-π, π)`.
#[inline]
pub fn wrap_angle_rad(mut rad: f32) -> f32 {
    if !rad.is_finite() {
        return 0.0;
    }
    while rad >= PI {
        rad -= TAU;
    }
    while rad < -PI {
        rad += TAU;
    }
    rad
}

/// Shortest signed delta on a 13-bit encoder (`0..8192`), returning a value in `[-4096, 4095]`.
#[inline]
pub fn wrap_encoder_8192(target: u16, measured: u16) -> f32 {
    let mut diff = (target & 0x1FFF) as i32 - (measured & 0x1FFF) as i32;
    if diff > 4096 {
        diff -= 8192;
    } else if diff < -4096 {
        diff += 8192;
    }
    diff as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_clamps_integral_and_wraps_circular_angles() {
        let mut pid = PidController::new(PidConfig {
            kp: 10.0,
            ki: 100.0,
            kd: 0.1,
            max_out: 500.0,
            max_iout: 100.0,
            deadband: 0.0,
            d_alpha: 1.0,
        });
        for _ in 0..200 {
            let out = pid.update(100.0, 0.0, 0.001);
            assert!(out <= 500.0);
        }
        assert!((pid.integral - 100.0).abs() < 1e-3);

        // Shortest path across 8192 wrap: 100 - 8100 => +192
        assert_eq!(wrap_encoder_8192(100, 8100), 192.0);
        assert!((wrap_angle_rad(3.5 * PI) - (-0.5 * PI)).abs() < 1e-5);
    }
}
