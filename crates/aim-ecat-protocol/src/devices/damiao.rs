//! Damiao (达妙) MIT-mode motor frame codec.

/// Parameter limits for mapping floating-point MIT commands to fixed-width integers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamiaoLimits {
    pub p_max: f32,
    pub v_max: f32,
    pub t_max: f32,
    pub kp_max: f32,
    pub kd_max: f32,
}

impl Default for DamiaoLimits {
    fn default() -> Self {
        Self {
            p_max: 12.5,
            v_max: 30.0,
            t_max: 10.0,
            kp_max: 500.0,
            kd_max: 5.0,
        }
    }
}

/// MIT-mode command for a Damiao motor.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DamiaoMitCmd {
    pub pos_rad: f32,
    pub vel_rad_s: f32,
    pub kp: f32,
    pub kd: f32,
    pub torque_nm: f32,
}

/// Decoded Damiao feedback frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DamiaoFeedback {
    pub motor_id: u8,
    pub error_code: u8,
    pub pos_rad: f32,
    pub vel_rad_s: f32,
    pub torque_nm: f32,
    pub temp_mos_c: u8,
    pub temp_rotor_c: u8,
}

#[inline]
fn float_to_uint(x: f32, x_min: f32, x_max: f32, bits: u32) -> u32 {
    let clamped = x.clamp(x_min, x_max);
    let span = x_max - x_min;
    let max_int = ((1u32 << bits) - 1) as f32;
    (((clamped - x_min) * max_int) / span) as u32
}

#[inline]
fn uint_to_float(x_int: u32, x_min: f32, x_max: f32, bits: u32) -> f32 {
    let span = x_max - x_min;
    let max_int = ((1u32 << bits) - 1) as f32;
    (x_int as f32) * span / max_int + x_min
}

impl DamiaoMitCmd {
    pub fn encode(&self, lim: &DamiaoLimits) -> [u8; 8] {
        let p = float_to_uint(self.pos_rad, -lim.p_max, lim.p_max, 16);
        let v = float_to_uint(self.vel_rad_s, -lim.v_max, lim.v_max, 12);
        let kp = float_to_uint(self.kp, 0.0, lim.kp_max, 12);
        let kd = float_to_uint(self.kd, 0.0, lim.kd_max, 12);
        let t = float_to_uint(self.torque_nm, -lim.t_max, lim.t_max, 12);

        [
            (p >> 8) as u8,
            (p & 0xFF) as u8,
            (v >> 4) as u8,
            (((v & 0xF) << 4) | (kp >> 8)) as u8,
            (kp & 0xFF) as u8,
            (kd >> 4) as u8,
            (((kd & 0xF) << 4) | (t >> 8)) as u8,
            (t & 0xFF) as u8,
        ]
    }
}

impl DamiaoFeedback {
    pub fn decode(data: &[u8; 8], lim: &DamiaoLimits) -> Self {
        let motor_id = data[0] & 0x0F;
        let error_code = data[0] >> 4;
        let p_int = ((data[1] as u32) << 8) | (data[2] as u32);
        let v_int = ((data[3] as u32) << 4) | ((data[4] as u32) >> 4);
        let t_int = (((data[4] as u32) & 0x0F) << 8) | (data[5] as u32);
        Self {
            motor_id,
            error_code,
            pos_rad: uint_to_float(p_int, -lim.p_max, lim.p_max, 16),
            vel_rad_s: uint_to_float(v_int, -lim.v_max, lim.v_max, 12),
            torque_nm: uint_to_float(t_int, -lim.t_max, lim.t_max, 12),
            temp_mos_c: data[6],
            temp_rotor_c: data[7],
        }
    }
}
