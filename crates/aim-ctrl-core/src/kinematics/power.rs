//! RoboMaster SuperCap-aware chassis power limiter.

/// Tuning parameters for chassis current power limiting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PowerLimitConfig {
    /// Allowed continuous power budget in Watts (e.g. `60.0` W).
    pub power_limit_w: f32,
    /// SuperCap remaining percentage threshold below which limiting tightens (`0..=100`).
    pub low_cap_pct: u8,
    /// Minimum scale factor preserved even under severe over-power (`0.0..=1.0`).
    pub min_scale: f32,
    /// Nominal per-motor current-to-Watt quadratic/linear estimation coefficient.
    pub watts_per_amp_unit: f32,
}

impl Default for PowerLimitConfig {
    fn default() -> Self {
        Self {
            power_limit_w: 60.0,
            low_cap_pct: 20,
            min_scale: 0.15,
            watts_per_amp_unit: 0.0025,
        }
    }
}

/// Scales 4-wheel motor current commands smoothly to respect chassis power limits.
#[derive(Debug, Clone, Copy)]
pub struct PowerLimiter {
    cfg: PowerLimitConfig,
}

impl PowerLimiter {
    pub const fn new(cfg: PowerLimitConfig) -> Self {
        Self { cfg }
    }

    /// Scale 4 motor current commands (`i16` raw DJI units) based on measured chassis power
    /// and SuperCap state-of-charge percentage (`cap_remain_pct`).
    pub fn limit_currents(
        &self,
        raw_currents: [f32; 4],
        measured_power_w: f32,
        cap_remain_pct: u8,
    ) -> [i16; 4] {
        let sum_abs: f32 = raw_currents.iter().map(|c| c.abs()).sum();
        let est_power = sum_abs * self.cfg.watts_per_amp_unit;
        let effective_power = measured_power_w.max(est_power);

        let budget = if cap_remain_pct < self.cfg.low_cap_pct {
            self.cfg.power_limit_w * 0.75
        } else {
            self.cfg.power_limit_w
        };

        let scale = if effective_power > budget && effective_power > 1e-3 {
            (budget / effective_power).clamp(self.cfg.min_scale, 1.0)
        } else {
            1.0
        };

        [
            (raw_currents[0] * scale).clamp(-16384.0, 16384.0) as i16,
            (raw_currents[1] * scale).clamp(-16384.0, 16384.0) as i16,
            (raw_currents[2] * scale).clamp(-16384.0, 16384.0) as i16,
            (raw_currents[3] * scale).clamp(-16384.0, 16384.0) as i16,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_limiter_attenuates_over_budget_currents() {
        let limiter = PowerLimiter::new(PowerLimitConfig::default());
        let limited = limiter.limit_currents([10000.0, 10000.0, 10000.0, 10000.0], 120.0, 80);
        assert!(limited[0] <= 5000);
        assert!(limited[0] > 0);
    }
}
