//! IMU-stabilized 2-axis (Yaw / Pitch) cascaded PID gimbal controller.

use aim_ctrl_core::{GimbalFeedback, PidConfig, PidController, wrap_angle_rad};

/// Cascaded angle -> angular-velocity gimbal stabilizer.
pub struct GimbalModule {
    yaw_angle_pid: PidController,
    yaw_rate_pid: PidController,
    pitch_angle_pid: PidController,
    pitch_rate_pid: PidController,
    target_yaw_rad: f32,
    target_pitch_rad: f32,
}

impl GimbalModule {
    pub fn new() -> Self {
        let angle_cfg = PidConfig {
            kp: 12.0,
            ki: 0.0,
            kd: 0.2,
            max_out: 8.0,
            max_iout: 0.5,
            deadband: 0.002,
            d_alpha: 0.5,
        };
        let rate_cfg = PidConfig {
            kp: 1800.0,
            ki: 300.0,
            kd: 10.0,
            max_out: 24000.0,
            max_iout: 4000.0,
            deadband: 0.0,
            d_alpha: 0.3,
        };
        Self {
            yaw_angle_pid: PidController::new(angle_cfg),
            yaw_rate_pid: PidController::new(rate_cfg),
            pitch_angle_pid: PidController::new(angle_cfg),
            pitch_rate_pid: PidController::new(rate_cfg),
            target_yaw_rad: 0.0,
            target_pitch_rad: 0.0,
        }
    }

    pub fn reset(&mut self, fb: &GimbalFeedback) {
        self.yaw_angle_pid.reset();
        self.yaw_rate_pid.reset();
        self.pitch_angle_pid.reset();
        self.pitch_rate_pid.reset();
        self.target_yaw_rad = fb.yaw_rad;
        self.target_pitch_rad = fb.pitch_rad.clamp(-0.45, 0.55);
    }

    /// Update gimbal setpoints by angular rate commands and compute `(yaw_effort, pitch_effort)`.
    pub fn update(
        &mut self,
        enabled: bool,
        yaw_rate_cmd: f32,
        pitch_rate_cmd: f32,
        fb: &GimbalFeedback,
        dt_s: f32,
    ) -> (i16, i16) {
        if !enabled {
            self.reset(fb);
            return (0, 0);
        }

        self.target_yaw_rad = wrap_angle_rad(self.target_yaw_rad + yaw_rate_cmd * dt_s);
        self.target_pitch_rad = (self.target_pitch_rad + pitch_rate_cmd * dt_s).clamp(-0.45, 0.55);

        let yaw_rate_ref =
            self.yaw_angle_pid
                .update_angle_rad(self.target_yaw_rad, fb.yaw_rad, dt_s);
        let yaw_out = self
            .yaw_rate_pid
            .update(yaw_rate_ref, fb.yaw_rate_rad_s, dt_s);

        let pitch_rate_ref = self
            .pitch_angle_pid
            .update(self.target_pitch_rad, fb.pitch_rad, dt_s);
        let pitch_out = self
            .pitch_rate_pid
            .update(pitch_rate_ref, fb.pitch_rate_rad_s, dt_s);

        (
            yaw_out.clamp(-25000.0, 25000.0) as i16,
            pitch_out.clamp(-25000.0, 25000.0) as i16,
        )
    }
}
