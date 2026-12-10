//! DJI RoboMaster motor codecs (M3508 / GM6020 / M2006).

/// Decoded feedback from a DJI motor CAN frame (0x201..=0x20B).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DjiMotorFeedback {
    /// Raw mechanical angle (0..=8191).
    pub raw_angle: u16,
    /// Rotor speed in RPM.
    pub speed_rpm: i16,
    /// Torque current (raw ADC units).
    pub torque_current: i16,
    /// Motor temperature in Celsius.
    pub temperature_c: u8,
}

impl DjiMotorFeedback {
    /// Decode an 8-byte big-endian DJI motor feedback frame.
    pub fn decode(data: &[u8; 8]) -> Self {
        Self {
            raw_angle: u16::from_be_bytes([data[0], data[1]]),
            speed_rpm: i16::from_be_bytes([data[2], data[3]]),
            torque_current: i16::from_be_bytes([data[4], data[5]]),
            temperature_c: data[6],
        }
    }

    /// Mechanical angle in radians `[0, 2π)`.
    #[inline]
    pub fn angle_rad(&self) -> f32 {
        (self.raw_angle as f32) * (core::f32::consts::TAU / 8192.0)
    }

    /// Rotor angular velocity in rad/s.
    #[inline]
    pub fn velocity_rad_s(&self) -> f32 {
        (self.speed_rpm as f32) * (core::f32::consts::TAU / 60.0)
    }
}

/// Encode 4 DJI motor current/voltage commands (big-endian `i16`) into an 8-byte CAN frame.
pub fn encode_dji_group_cmd(currents: [i16; 4]) -> [u8; 8] {
    let mut out = [0u8; 8];
    for (i, &c) in currents.iter().enumerate() {
        let bytes = c.to_be_bytes();
        out[i * 2] = bytes[0];
        out[i * 2 + 1] = bytes[1];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dji_encode_decode() {
        let cmd = encode_dji_group_cmd([1000, -500, 0, 16384]);
        assert_eq!(i16::from_be_bytes([cmd[0], cmd[1]]), 1000);
        assert_eq!(i16::from_be_bytes([cmd[2], cmd[3]]), -500);

        let fb = DjiMotorFeedback::decode(&[0x10, 0x00, 0x00, 0x3C, 0x01, 0x00, 40, 0]);
        assert_eq!(fb.raw_angle, 4096);
        assert_eq!(fb.speed_rpm, 60);
        assert_eq!(fb.temperature_c, 40);
    }
}
