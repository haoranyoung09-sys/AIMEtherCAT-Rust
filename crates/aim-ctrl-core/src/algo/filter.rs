//! Signal conditioning filters (`LowPassFilter` and `RampLimiter`).

use core::f32::consts::TAU;

/// First-order exponential low-pass filter (`y += alpha * (x - y)`).
#[derive(Debug, Clone, Copy)]
pub struct LowPassFilter {
    cutoff_hz: f32,
    state: f32,
    initialized: bool,
}

impl LowPassFilter {
    pub const fn new(cutoff_hz: f32) -> Self {
        Self {
            cutoff_hz,
            state: 0.0,
            initialized: false,
        }
    }

    pub fn reset(&mut self) {
        self.state = 0.0;
        self.initialized = false;
    }

    pub fn update(&mut self, input: f32, dt_s: f32) -> f32 {
        if !input.is_finite() || !dt_s.is_finite() || dt_s <= 0.0 {
            return self.state;
        }
        if !self.initialized || self.cutoff_hz <= 0.0 {
            self.state = input;
            self.initialized = true;
            return self.state;
        }
        let rc = 1.0 / (TAU * self.cutoff_hz);
        let alpha = (dt_s / (rc + dt_s)).clamp(0.0, 1.0);
        self.state += alpha * (input - self.state);
        self.state
    }

    pub const fn value(&self) -> f32 {
        self.state
    }
}

/// Slew-rate / ramp limiter bounding maximum rate of change per second.
#[derive(Debug, Clone, Copy)]
pub struct RampLimiter {
    max_rate_per_s: f32,
    current: f32,
}

impl RampLimiter {
    pub const fn new(max_rate_per_s: f32) -> Self {
        Self {
            max_rate_per_s,
            current: 0.0,
        }
    }

    pub fn reset(&mut self, value: f32) {
        self.current = value;
    }

    pub fn update(&mut self, target: f32, dt_s: f32) -> f32 {
        if !target.is_finite() || !dt_s.is_finite() || dt_s <= 0.0 {
            return self.current;
        }
        let max_step = self.max_rate_per_s.abs() * dt_s;
        let delta = (target - self.current).clamp(-max_step, max_step);
        self.current += delta;
        self.current
    }

    pub const fn value(&self) -> f32 {
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_limiter_bounds_slew_rate() {
        let mut ramp = RampLimiter::new(10.0);
        assert!((ramp.update(5.0, 0.1) - 1.0).abs() < 1e-5);
        assert!((ramp.update(5.0, 0.1) - 2.0).abs() < 1e-5);
    }
}
