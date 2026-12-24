//! Remote controller task codecs (`0x01` DJI RC / DR16, `0x0B` SBUS RC, `0x0E` VT13 RC).
//!
//! Aligned with `dji_rc.cpp`, `sbus_rc.cpp`, and `vt13_rc.cpp` in `EcatV2_Master`.

use crate::pdo::PdoError;

/// Switch position on a 3-way DJI RC toggle switch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RcSwitch {
    #[default]
    Unknown,
    Up,
    Mid,
    Down,
}

impl RcSwitch {
    pub const fn from_dr16(val: u8) -> Self {
        match val {
            1 => Self::Up,
            3 => Self::Mid,
            2 => Self::Down,
            _ => Self::Unknown,
        }
    }

    pub const fn to_dr16(self) -> u8 {
        match self {
            Self::Up => 1,
            Self::Down => 2,
            Self::Mid => 3,
            Self::Unknown => 0,
        }
    }
}

/// Normalize 11-bit DJI stick value (`364..=1684`, center `1024`) to `[-1.0, 1.0]` with `±5` deadband,
/// matching `dji_rc.cpp` / `vt13_rc.cpp`.
#[inline]
fn dji_stick_percentage(raw_data: u16) -> f32 {
    let centered = (raw_data as i32 - 1024) as f32;
    if (-5.0..=5.0).contains(&centered) {
        0.0
    } else {
        centered / 660.0
    }
}

/// Decoded DJI DBUS/DR16 remote controller frame (`TaskTypeId::DjiRc = 0x01`, 19B TxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DjiRcFrame {
    pub right_x: f32,
    pub right_y: f32,
    pub left_x: f32,
    pub left_y: f32,
    pub dial: f32,
    pub right_switch: RcSwitch,
    pub left_switch: RcSwitch,
    pub mouse_x: i16,
    pub mouse_y: i16,
    pub mouse_left_clicked: u8,
    pub mouse_right_clicked: u8,
    /// Bitmask of keys `[w, s, a, d, shift, ctrl, q, e, r, f, g, z, x, c, v, b]` (bit 0..15).
    pub key_bits: u16,
    pub online: bool,
}

impl DjiRcFrame {
    pub const PDO_SIZE: usize = 19;

    pub fn decode_pdo(buf: &[u8], offset: usize) -> Result<Self, PdoError> {
        let end = offset + Self::PDO_SIZE;
        if buf.len() < end {
            return Err(PdoError::BufferTooShort {
                expected: end,
                actual: buf.len(),
            });
        }
        let b = &buf[offset..end];
        if b[18] == 0 {
            return Ok(Self::default());
        }

        let ch0 = ((b[0] as u16) | ((b[1] as u16) << 8)) & 0x07FF;
        let ch1 = (((b[1] as u16) >> 3) | ((b[2] as u16) << 5)) & 0x07FF;
        let ch2 = (((b[2] as u16) >> 6) | ((b[3] as u16) << 2) | ((b[4] as u16) << 10)) & 0x07FF;
        let ch3 = (((b[4] as u16) >> 1) | ((b[5] as u16) << 7)) & 0x07FF;
        let dial = ((b[16] as u16) | ((b[17] as u16) << 8)) & 0x07FF;

        Ok(Self {
            right_x: dji_stick_percentage(ch0),
            right_y: dji_stick_percentage(ch1),
            left_x: dji_stick_percentage(ch2),
            left_y: dji_stick_percentage(ch3),
            dial: dji_stick_percentage(dial),
            right_switch: RcSwitch::from_dr16((b[5] >> 4) & 0x03),
            left_switch: RcSwitch::from_dr16((b[5] >> 6) & 0x03),
            mouse_x: i16::from_le_bytes([b[6], b[7]]),
            mouse_y: i16::from_le_bytes([b[8], b[9]]),
            mouse_left_clicked: b[12],
            mouse_right_clicked: b[13],
            key_bits: u16::from_le_bytes([b[14], b[15]]),
            online: true,
        })
    }

    /// Encode into 19-byte AIMEtherCAT packed TxPDO (useful for simulation and tests).
    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let end = offset + Self::PDO_SIZE;
        if buf.len() < end {
            return Err(PdoError::BufferTooShort {
                expected: end,
                actual: buf.len(),
            });
        }
        let b = &mut buf[offset..end];
        b.fill(0);
        if !self.online {
            return Ok(Self::PDO_SIZE);
        }

        let to_raw = |v: f32| -> u16 { ((v.clamp(-1.0, 1.0) * 660.0 + 1024.0) as u16) & 0x07FF };
        let ch0 = to_raw(self.right_x);
        let ch1 = to_raw(self.right_y);
        let ch2 = to_raw(self.left_x);
        let ch3 = to_raw(self.left_y);
        let dial = to_raw(self.dial);

        b[0] = (ch0 & 0xFF) as u8;
        b[1] = ((ch0 >> 8) | ((ch1 & 0x1F) << 3)) as u8;
        b[2] = ((ch1 >> 5) | ((ch2 & 0x03) << 6)) as u8;
        b[3] = ((ch2 >> 2) & 0xFF) as u8;
        b[4] = ((ch2 >> 10) | ((ch3 & 0x7F) << 1)) as u8;
        b[5] = ((ch3 >> 7) as u8 & 0x0F)
            | ((self.right_switch.to_dr16() & 0x03) << 4)
            | ((self.left_switch.to_dr16() & 0x03) << 6);

        let mx = self.mouse_x.to_le_bytes();
        let my = self.mouse_y.to_le_bytes();
        b[6] = mx[0];
        b[7] = mx[1];
        b[8] = my[0];
        b[9] = my[1];
        b[12] = self.mouse_left_clicked;
        b[13] = self.mouse_right_clicked;
        let kb = self.key_bits.to_le_bytes();
        b[14] = kb[0];
        b[15] = kb[1];
        let dl = dial.to_le_bytes();
        b[16] = dl[0];
        b[17] = dl[1];
        b[18] = 1;
        Ok(Self::PDO_SIZE)
    }
}

/// Decoded SBUS remote controller frame (`TaskTypeId::SbusRc = 0x0B`, 24B TxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SbusRcFrame {
    pub channels: [u16; 16],
    pub ch17: bool,
    pub ch18: bool,
    pub fail_safe: bool,
    pub frame_lost: bool,
    pub online: bool,
}

impl SbusRcFrame {
    pub const PDO_SIZE: usize = 24;

    pub fn decode_pdo(buf: &[u8], offset: usize) -> Result<Self, PdoError> {
        let end = offset + Self::PDO_SIZE;
        if buf.len() < end {
            return Err(PdoError::BufferTooShort {
                expected: end,
                actual: buf.len(),
            });
        }
        let b = &buf[offset..end];
        if b[23] == 0 {
            return Ok(Self::default());
        }

        let mut ch = [0u16; 16];
        ch[0] = ((b[0] as u16) | ((b[1] as u16) << 8)) & 0x07FF;
        ch[1] = (((b[1] as u16) >> 3) | ((b[2] as u16) << 5)) & 0x07FF;
        ch[2] = (((b[2] as u16) >> 6) | ((b[3] as u16) << 2) | ((b[4] as u16) << 10)) & 0x07FF;
        ch[3] = (((b[4] as u16) >> 1) | ((b[5] as u16) << 7)) & 0x07FF;
        ch[4] = (((b[5] as u16) >> 4) | ((b[6] as u16) << 4)) & 0x07FF;
        ch[5] = (((b[6] as u16) >> 7) | ((b[7] as u16) << 1) | ((b[8] as u16) << 9)) & 0x07FF;
        ch[6] = (((b[8] as u16) >> 2) | ((b[9] as u16) << 6)) & 0x07FF;
        ch[7] = (((b[9] as u16) >> 5) | ((b[10] as u16) << 3)) & 0x07FF;
        ch[8] = ((b[11] as u16) | ((b[12] as u16) << 8)) & 0x07FF;
        ch[9] = (((b[12] as u16) >> 3) | ((b[13] as u16) << 5)) & 0x07FF;
        ch[10] = (((b[13] as u16) >> 6) | ((b[14] as u16) << 2) | ((b[15] as u16) << 10)) & 0x07FF;
        ch[11] = (((b[15] as u16) >> 1) | ((b[16] as u16) << 7)) & 0x07FF;
        ch[12] = (((b[16] as u16) >> 4) | ((b[17] as u16) << 4)) & 0x07FF;
        ch[13] = (((b[17] as u16) >> 7) | ((b[18] as u16) << 1) | ((b[19] as u16) << 9)) & 0x07FF;
        ch[14] = (((b[19] as u16) >> 2) | ((b[20] as u16) << 6)) & 0x07FF;
        ch[15] = (((b[20] as u16) >> 5) | ((b[21] as u16) << 3)) & 0x07FF;

        Ok(Self {
            channels: ch,
            ch17: (b[22] & 0x01) != 0,
            ch18: (b[22] & 0x02) != 0,
            fail_safe: (b[22] & 0x04) != 0,
            frame_lost: (b[22] & 0x08) != 0,
            online: true,
        })
    }

    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let end = offset + Self::PDO_SIZE;
        if buf.len() < end {
            return Err(PdoError::BufferTooShort {
                expected: end,
                actual: buf.len(),
            });
        }
        let b = &mut buf[offset..end];
        b.fill(0);
        if !self.online {
            return Ok(Self::PDO_SIZE);
        }

        // Pack 16 * 11-bit channels into 22 bytes (LSB-first bitstream)
        for (i, &val) in self.channels.iter().enumerate() {
            let v = (val & 0x07FF) as u32;
            let bit_pos = i * 11;
            let byte_idx = bit_pos / 8;
            let bit_off = bit_pos % 8;
            let shifted = v << bit_off;
            b[byte_idx] |= (shifted & 0xFF) as u8;
            if byte_idx + 1 < 22 {
                b[byte_idx + 1] |= ((shifted >> 8) & 0xFF) as u8;
            }
            if byte_idx + 2 < 22 {
                b[byte_idx + 2] |= ((shifted >> 16) & 0xFF) as u8;
            }
        }
        let mut flags = 0u8;
        if self.ch17 {
            flags |= 0x01;
        }
        if self.ch18 {
            flags |= 0x02;
        }
        if self.fail_safe {
            flags |= 0x04;
        }
        if self.frame_lost {
            flags |= 0x08;
        }
        b[22] = flags;
        b[23] = 1;
        Ok(Self::PDO_SIZE)
    }
}

/// Decoded DJI VT13 image-transmission remote controller frame (`TaskTypeId::Vt13Rc = 0x0E`, 18B TxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vt13RcFrame {
    pub right_x: f32,
    pub right_y: f32,
    pub left_x: f32,
    pub left_y: f32,
    pub dial: f32,
    pub gear_switching: u8,
    pub pause_button: u8,
    pub left_custom_button: u8,
    pub right_custom_button: u8,
    pub trigger_button: u8,
    pub mouse_x: i16,
    pub mouse_y: i16,
    pub mouse_z: i16,
    pub mouse_left_clicked: u8,
    pub mouse_mid_clicked: u8,
    pub mouse_right_clicked: u8,
    pub key_bits: u16,
    pub online: bool,
}

impl Vt13RcFrame {
    pub const PDO_SIZE: usize = 18;

    pub fn decode_pdo(buf: &[u8], offset: usize) -> Result<Self, PdoError> {
        let end = offset
            .checked_add(Self::PDO_SIZE)
            .ok_or(PdoError::BufferTooShort {
                expected: usize::MAX,
                actual: buf.len(),
            })?;
        if buf.len() < end {
            return Err(PdoError::BufferTooShort {
                expected: end,
                actual: buf.len(),
            });
        }
        let b = &buf[offset..end];
        if b[17] == 0 {
            return Ok(Self::default());
        }

        let ch0 = ((b[0] as u16) | ((b[1] as u16) << 8)) & 0x07FF;
        let ch1 = (((b[1] as u16) >> 3) | ((b[2] as u16) << 5)) & 0x07FF;
        let ch2 = (((b[2] as u16) >> 6) | ((b[3] as u16) << 2) | ((b[4] as u16) << 10)) & 0x07FF;
        let ch3 = (((b[4] as u16) >> 1) | ((b[5] as u16) << 7)) & 0x07FF;
        let dial = (((b[6] as u16) >> 1) | ((b[7] as u16) << 7)) & 0x07FF;

        Ok(Self {
            right_x: dji_stick_percentage(ch0),
            right_y: dji_stick_percentage(ch1),
            left_x: dji_stick_percentage(ch2),
            left_y: dji_stick_percentage(ch3),
            dial: dji_stick_percentage(dial),
            gear_switching: (b[5] >> 4) & 0x03,
            pause_button: (b[5] >> 6) & 0x01,
            left_custom_button: (b[5] >> 7) & 0x01,
            right_custom_button: b[6] & 0x01,
            trigger_button: (b[7] >> 4) & 0x01,
            mouse_x: i16::from_le_bytes([b[8], b[9]]),
            mouse_y: i16::from_le_bytes([b[10], b[11]]),
            mouse_z: i16::from_le_bytes([b[12], b[13]]),
            mouse_left_clicked: b[14] & 0x03,
            mouse_mid_clicked: (b[14] >> 2) & 0x03,
            mouse_right_clicked: (b[14] >> 4) & 0x03,
            key_bits: u16::from_le_bytes([b[15], b[16]]),
            online: true,
        })
    }

    /// Encode into 18-byte AIMEtherCAT packed TxPDO (useful for simulation and tests).
    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let end = offset
            .checked_add(Self::PDO_SIZE)
            .ok_or(PdoError::BufferTooShort {
                expected: usize::MAX,
                actual: buf.len(),
            })?;
        if buf.len() < end {
            return Err(PdoError::BufferTooShort {
                expected: end,
                actual: buf.len(),
            });
        }
        let b = &mut buf[offset..end];
        b.fill(0);
        if !self.online {
            return Ok(Self::PDO_SIZE);
        }

        let to_raw = |v: f32| -> u16 { ((v.clamp(-1.0, 1.0) * 660.0 + 1024.0) as u16) & 0x07FF };
        let ch0 = to_raw(self.right_x);
        let ch1 = to_raw(self.right_y);
        let ch2 = to_raw(self.left_x);
        let ch3 = to_raw(self.left_y);
        let dial = to_raw(self.dial);

        b[0] = (ch0 & 0xFF) as u8;
        b[1] = ((ch0 >> 8) | ((ch1 & 0x1F) << 3)) as u8;
        b[2] = ((ch1 >> 5) | ((ch2 & 0x03) << 6)) as u8;
        b[3] = ((ch2 >> 2) & 0xFF) as u8;
        b[4] = ((ch2 >> 10) | ((ch3 & 0x7F) << 1)) as u8;
        b[5] = ((ch3 >> 7) as u8 & 0x0F)
            | ((self.gear_switching & 0x03) << 4)
            | ((self.pause_button & 0x01) << 6)
            | ((self.left_custom_button & 0x01) << 7);
        b[6] = (self.right_custom_button & 0x01) | (((dial & 0x7F) as u8) << 1);
        b[7] = ((dial >> 7) as u8 & 0x0F) | ((self.trigger_button & 0x01) << 4);

        b[8..10].copy_from_slice(&self.mouse_x.to_le_bytes());
        b[10..12].copy_from_slice(&self.mouse_y.to_le_bytes());
        b[12..14].copy_from_slice(&self.mouse_z.to_le_bytes());
        b[14] = (self.mouse_left_clicked & 0x03)
            | ((self.mouse_mid_clicked & 0x03) << 2)
            | ((self.mouse_right_clicked & 0x03) << 4);
        b[15..17].copy_from_slice(&self.key_bits.to_le_bytes());
        b[17] = 1;
        Ok(Self::PDO_SIZE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dji_rc_roundtrip() {
        let rc = DjiRcFrame {
            right_x: 0.5,
            right_y: -0.5,
            left_x: 0.0,
            left_y: 1.0,
            dial: -0.25,
            right_switch: RcSwitch::Up,
            left_switch: RcSwitch::Mid,
            mouse_x: -120,
            mouse_y: 45,
            mouse_left_clicked: 1,
            mouse_right_clicked: 0,
            key_bits: 0x0015, // w + a + shift
            online: true,
        };
        let mut buf = [0u8; 80];
        assert_eq!(rc.encode_pdo(&mut buf, 2).unwrap(), 19);
        let dec = DjiRcFrame::decode_pdo(&buf, 2).unwrap();
        assert!(dec.online);
        assert!((dec.right_x - 0.5).abs() < 0.01);
        assert!((dec.right_y - (-0.5)).abs() < 0.01);
        assert_eq!(dec.left_x, 0.0);
        assert!((dec.left_y - 1.0).abs() < 0.01);
        assert_eq!(dec.right_switch, RcSwitch::Up);
        assert_eq!(dec.left_switch, RcSwitch::Mid);
        assert_eq!(dec.mouse_x, -120);
        assert_eq!(dec.key_bits, 0x0015);
    }

    #[test]
    fn sbus_rc_roundtrip() {
        let mut ch = [1024u16; 16];
        ch[0] = 300;
        ch[7] = 1700;
        ch[15] = 1500;
        let rc = SbusRcFrame {
            channels: ch,
            ch17: true,
            ch18: false,
            fail_safe: true,
            frame_lost: false,
            online: true,
        };
        let mut buf = [0u8; 80];
        assert_eq!(rc.encode_pdo(&mut buf, 0).unwrap(), 24);
        let dec = SbusRcFrame::decode_pdo(&buf, 0).unwrap();
        assert_eq!(dec, rc);
    }

    #[test]
    fn vt13_rc_roundtrip() {
        let rc = Vt13RcFrame {
            right_x: -0.5,
            right_y: 0.75,
            left_x: 0.25,
            left_y: -1.0,
            dial: 0.5,
            gear_switching: 2,
            pause_button: 1,
            left_custom_button: 0,
            right_custom_button: 1,
            trigger_button: 1,
            mouse_x: -30,
            mouse_y: 80,
            mouse_z: -5,
            mouse_left_clicked: 1,
            mouse_mid_clicked: 0,
            mouse_right_clicked: 1,
            key_bits: 0x00A5,
            online: true,
        };
        let mut buf = [0u8; 80];
        assert_eq!(rc.encode_pdo(&mut buf, 4).unwrap(), 18);
        let dec = Vt13RcFrame::decode_pdo(&buf, 4).unwrap();
        assert!(dec.online);
        assert!((dec.right_x - (-0.5)).abs() < 0.01);
        assert!((dec.right_y - 0.75).abs() < 0.01);
        assert!((dec.left_x - 0.25).abs() < 0.01);
        assert!((dec.left_y - (-1.0)).abs() < 0.01);
        assert!((dec.dial - 0.5).abs() < 0.01);
        assert_eq!(dec.gear_switching, 2);
        assert_eq!(dec.pause_button, 1);
        assert_eq!(dec.right_custom_button, 1);
        assert_eq!(dec.trigger_button, 1);
        assert_eq!(dec.mouse_x, -30);
        assert_eq!(dec.mouse_y, 80);
        assert_eq!(dec.mouse_z, -5);
        assert_eq!(dec.mouse_left_clicked, 1);
        assert_eq!(dec.mouse_right_clicked, 1);
        assert_eq!(dec.key_bits, 0x00A5);
    }
}
