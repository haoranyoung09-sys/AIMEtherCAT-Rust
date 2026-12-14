//! Pure `#![no_std]` PID controller for onboard DJI motor speed and single-round position loops.

use aim_ecat_protocol::devices::dji::PidParams;

/// Discrete-time positional PID controller matching RoboMaster / AIMEtherCAT onboard control.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PidController {
    params: PidParams,
    integral: f32,
    prev_error: f32,
    has_prev: bool,
}

impl PidController {
    /// Create a new PID controller with the given parameters.
    #[inline]
    pub const fn new(params: PidParams) -> Self {
        Self {
            params,
            integral: 0.0,
            prev_error: 0.0,
            has_prev: false,
        }
    }

    /// Clear accumulated integral and derivative history (called on disable or link loss).
    #[inline]
    pub fn reset(&mut self) {
        self.integral = 0.0;
        self.prev_error = 0.0;
        self.has_prev = false;
    }

    /// Compute one PID update step for a linear error `target - measured`.
    pub fn update(&mut self, target: f32, measured: f32) -> f32 {
        self.update_error(target - measured)
    }

    /// Compute one PID update step for a single-round DJI mechanical encoder (`0..8191`),
    /// taking the shortest angular path across the `0 / 8192` wrap boundary.
    pub fn update_single_round_ecd(&mut self, target_ecd: i16, measured_ecd: u16) -> f32 {
        let tgt = (target_ecd as i32).rem_euclid(8192);
        let cur = (measured_ecd as i32) & 0x1FFF;
        let mut err = tgt - cur;
        if err > 4096 {
            err -= 8192;
        } else if err < -4096 {
            err += 8192;
        }
        self.update_error(err as f32)
    }

    /// Compute one PID update step directly from an error signal.
    pub fn update_error(&mut self, error: f32) -> f32 {
        if !error.is_finite() {
            return 0.0;
        }
        let max_i = self.params.max_iout.abs();
        let max_out = self.params.max_out.abs();

        let p_out = self.params.kp * error;

        if self.params.ki != 0.0 && max_i > 0.0 {
            self.integral = (self.integral + self.params.ki * error).clamp(-max_i, max_i);
        } else {
            self.integral = 0.0;
        }

        let d_out = if self.has_prev {
            self.params.kd * (error - self.prev_error)
        } else {
            self.has_prev = true;
            0.0
        };
        self.prev_error = error;

        (p_out + self.integral + d_out).clamp(-max_out, max_out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_pid_clamps_integral_and_output() {
        let mut pid = PidController::new(PidParams {
            kp: 10.0,
            ki: 1.0,
            kd: 0.5,
            max_out: 1000.0,
            max_iout: 200.0,
        });
        let out1 = pid.update(500.0, 0.0);
        assert_eq!(out1, 1000.0);
        assert_eq!(pid.integral, 200.0);

        pid.reset();
        assert_eq!(pid.integral, 0.0);
        assert!(!pid.has_prev);
    }

    #[test]
    fn single_round_encoder_takes_shortest_path() {
        let mut pid = PidController::new(PidParams {
            kp: 1.0,
            ki: 0.0,
            kd: 0.0,
            max_out: 5000.0,
            max_iout: 0.0,
        });
        // Crossing 8192 -> 0: target 10, current 8182 => error = +20
        let out_fwd = pid.update_single_round_ecd(10, 8182);
        assert!((out_fwd - 20.0).abs() < 1e-4);

        // Crossing 0 -> 8192: target 8182, current 10 => error = -20
        pid.reset();
        let out_rev = pid.update_single_round_ecd(8182, 10);
        assert!((out_rev - (-20.0)).abs() < 1e-4);
    }
}
