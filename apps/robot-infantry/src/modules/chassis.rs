//! Closed-loop Mecanum chassis controller with slew-rate ramping and SuperCap power limiting.

use aim_ctrl_core::{
    ChassisFeedback, ChassisTwist, MecanumGeometry, MecanumKinematics, PidConfig, PidController,
    PowerLimitConfig, PowerLimiter, RampLimiter,
};

const M3508_GEAR_RATIO: f32 = 19.203;

/// 4-wheel Mecanum chassis velocity controller.
pub struct ChassisModule {
    kinematics: MecanumKinematics,
    wheel_pids: [PidController; 4],
    vx_ramp: RampLimiter,
    vy_ramp: RampLimiter,
    power_limiter: PowerLimiter,
}

impl ChassisModule {
    pub fn new() -> Self {
        let pid_cfg = PidConfig {
            kp: 6.5,
            ki: 12.0,
            kd: 0.02,
            max_out: 14000.0,
            max_iout: 2500.0,
            deadband: 5.0,
            d_alpha: 0.3,
        };
        Self {
            kinematics: MecanumKinematics::new(MecanumGeometry::default()),
            wheel_pids: [PidController::new(pid_cfg); 4],
            vx_ramp: RampLimiter::new(4.0),
            vy_ramp: RampLimiter::new(4.0),
            power_limiter: PowerLimiter::new(PowerLimitConfig::default()),
        }
    }

    pub fn reset(&mut self) {
        for pid in &mut self.wheel_pids {
            pid.reset();
        }
        self.vx_ramp.reset(0.0);
        self.vy_ramp.reset(0.0);
    }

    /// Compute 4 power-limited DJI M3508 current commands (`[FL, FR, RL, RR]`).
    pub fn update(
        &mut self,
        enabled: bool,
        target_twist: ChassisTwist,
        fb: &ChassisFeedback,
        dt_s: f32,
    ) -> [i16; 4] {
        if !enabled {
            self.reset();
            return [0; 4];
        }

        let smooth_twist = ChassisTwist {
            vx: self.vx_ramp.update(target_twist.vx, dt_s),
            vy: self.vy_ramp.update(target_twist.vy, dt_s),
            wz: target_twist.wz,
        };
        let target_wheels = self.kinematics.inverse(smooth_twist);
        let target_rpm = target_wheels.to_motor_rpm(M3508_GEAR_RATIO);

        let mut raw_currents = [0.0f32; 4];
        for i in 0..4 {
            raw_currents[i] = self.wheel_pids[i].update(target_rpm[i], fb.wheel_rpm[i], dt_s);
        }

        self.power_limiter
            .limit_currents(raw_currents, fb.chassis_power_w, fb.cap_remain_pct)
    }
}
