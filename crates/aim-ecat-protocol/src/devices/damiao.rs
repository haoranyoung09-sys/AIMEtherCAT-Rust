//! Damiao (达妙) motor task (`0x0C`) codec & SDO serializer.
//!
//! Aligned with `EcatV2_Master/src/soem_wrapper/src/tasks/dm_motor.cpp`.

use crate::io::{ByteReader, ByteWriter};
use crate::pdo::{ConnectionLostAction, PdoError};

/// Control mode for a Damiao motor task.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum DmControlType {
    /// MIT impedance control (`0x01`, 9B RxPDO: `enable` + 8B bit-packed MIT).
    #[default]
    Mit = 0x01,
    /// Position control with speed limit (`0x02`, 9B RxPDO: `enable`, `pos: f32`, `speed: f32`).
    PositionWithSpeedLimit = 0x02,
    /// Speed control (`0x03`, 5B RxPDO: `enable`, `speed: f32`).
    Speed = 0x03,
}

impl DmControlType {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x01 => Some(Self::Mit),
            0x02 => Some(Self::PositionWithSpeedLimit),
            0x03 => Some(Self::Speed),
            _ => None,
        }
    }

    #[inline]
    pub const fn pdo_write_len(self) -> usize {
        match self {
            Self::Mit | Self::PositionWithSpeedLimit => 9,
            Self::Speed => 5,
        }
    }
}

/// Complete SDO + host configuration for a Damiao motor task (`TaskTypeId::DmMotor = 0x0C`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DmMotorTaskConfig {
    pub connection_lost_write_action: ConnectionLostAction,
    pub control_period: u16,
    pub can_id: u16,
    pub master_id: u16,
    pub can_inst: u8,
    pub control_type: DmControlType,
    pub limits: DamiaoLimits,
}

impl DmMotorTaskConfig {
    #[inline]
    pub const fn pdo_read_len(&self) -> usize {
        DamiaoFeedback::PDO_SIZE
    }

    #[inline]
    pub const fn pdo_write_len(&self) -> usize {
        self.control_type.pdo_write_len()
    }

    /// Serialize SDO arguments (excluding leading `task_type` byte) matching `dm_motor.cpp`.
    pub fn encode_sdo_args(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.connection_lost_write_action.as_u8())?;
        w.write_u16(self.control_period)?;
        w.write_u16(self.can_id)?;
        w.write_u16(self.master_id)?;
        w.write_u8(self.can_inst)?;
        w.write_u8(self.control_type as u8)?;
        Ok(())
    }

    /// Deserialize SDO arguments (excluding leading `task_type` byte) on slave firmware.
    pub fn decode_sdo_args(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        let action_raw = r.read_u8()?;
        let connection_lost_write_action = ConnectionLostAction::from_u8(action_raw).ok_or(
            PdoError::InvalidParameter("invalid DM connection_lost_write_action"),
        )?;
        let control_period = r.read_u16()?;
        let can_id = r.read_u16()?;
        let master_id = r.read_u16()?;
        let can_inst = r.read_u8()?;
        let ctrl_raw = r.read_u8()?;
        let control_type = DmControlType::from_u8(ctrl_raw)
            .ok_or(PdoError::InvalidParameter("invalid DM control_type"))?;
        Ok(Self {
            connection_lost_write_action,
            control_period,
            can_id,
            master_id,
            can_inst,
            control_type,
            limits: DamiaoLimits::default(),
        })
    }
}

/// Parameter limits for mapping floating-point MIT commands/feedback to fixed-width integers.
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

/// Damiao motor reported state nibble (`data[0] >> 4`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum DmMotorState {
    #[default]
    Disabled = 0x0,
    Enabled = 0x1,
    Overvoltage = 0x8,
    Undervoltage = 0x9,
    Overcurrent = 0xA,
    MosOvertemperature = 0xB,
    RotorOvertemperature = 0xC,
    CommunicationLost = 0xD,
    Overload = 0xE,
    Unknown = 0xF,
}

impl DmMotorState {
    pub const fn from_nibble(v: u8) -> Self {
        match v & 0x0F {
            0x0 => Self::Disabled,
            0x1 => Self::Enabled,
            0x8 => Self::Overvoltage,
            0x9 => Self::Undervoltage,
            0xA => Self::Overcurrent,
            0xB => Self::MosOvertemperature,
            0xC => Self::RotorOvertemperature,
            0xD => Self::CommunicationLost,
            0xE => Self::Overload,
            _ => Self::Unknown,
        }
    }
}

/// MIT-mode command for a Damiao motor (`WriteDmMotorMITControl`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DamiaoMitCmd {
    pub enable: u8,
    pub pos_rad: f32,
    pub vel_rad_s: f32,
    pub kp: f32,
    pub kd: f32,
    pub torque_nm: f32,
}

/// Unified command for any Damiao control mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DmMotorCmd {
    Mit(DamiaoMitCmd),
    PositionWithSpeedLimit {
        enable: u8,
        position: f32,
        speed: f32,
    },
    Speed {
        enable: u8,
        speed: f32,
    },
}

impl DmMotorCmd {
    #[inline]
    pub const fn control_type(&self) -> DmControlType {
        match self {
            Self::Mit(_) => DmControlType::Mit,
            Self::PositionWithSpeedLimit { .. } => DmControlType::PositionWithSpeedLimit,
            Self::Speed { .. } => DmControlType::Speed,
        }
    }

    pub fn encode_pdo(
        &self,
        buf: &mut [u8],
        offset: usize,
        lim: &DamiaoLimits,
    ) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        match *self {
            Self::Mit(cmd) => {
                w.write_u8(cmd.enable)?;
                let raw = cmd.encode_mit_payload(lim);
                w.write_bytes(&raw)?;
            }
            Self::PositionWithSpeedLimit {
                enable,
                position,
                speed,
            } => {
                w.write_u8(enable)?;
                w.write_f32(position)?;
                w.write_f32(speed)?;
            }
            Self::Speed { enable, speed } => {
                w.write_u8(enable)?;
                w.write_f32(speed)?;
            }
        }
        Ok(w.offset() - offset)
    }

    pub fn decode_pdo(
        buf: &[u8],
        offset: usize,
        control_type: DmControlType,
        lim: &DamiaoLimits,
    ) -> Result<Self, PdoError> {
        let mut r = ByteReader::with_offset(buf, offset);
        let enable = r.read_u8()?;
        match control_type {
            DmControlType::Mit => {
                let raw = r.read_bytes(8)?;
                let p_int = ((raw[0] as u32) << 8) | (raw[1] as u32);
                let v_int = ((raw[2] as u32) << 4) | ((raw[3] as u32) >> 4);
                let kp_int = (((raw[3] as u32) & 0x0F) << 8) | (raw[4] as u32);
                let kd_int = ((raw[5] as u32) << 4) | ((raw[6] as u32) >> 4);
                let t_int = (((raw[6] as u32) & 0x0F) << 8) | (raw[7] as u32);
                Ok(Self::Mit(DamiaoMitCmd {
                    enable,
                    pos_rad: uint_to_float(p_int, -lim.p_max, lim.p_max, 16),
                    vel_rad_s: uint_to_float(v_int, -lim.v_max, lim.v_max, 12),
                    kp: uint_to_float(kp_int, 0.0, lim.kp_max, 12),
                    kd: uint_to_float(kd_int, 0.0, lim.kd_max, 12),
                    torque_nm: uint_to_float(t_int, -lim.t_max, lim.t_max, 12),
                }))
            }
            DmControlType::PositionWithSpeedLimit => Ok(Self::PositionWithSpeedLimit {
                enable,
                position: r.read_f32()?,
                speed: r.read_f32()?,
            }),
            DmControlType::Speed => Ok(Self::Speed {
                enable,
                speed: r.read_f32()?,
            }),
        }
    }

    /// Write safe disabled command (`enable = 0`, matching `DM_MOTOR::init_value`).
    pub fn write_init_value(
        buf: &mut [u8],
        offset: usize,
        control_type: DmControlType,
    ) -> Result<usize, PdoError> {
        let len = control_type.pdo_write_len();
        let end = offset + len;
        if buf.len() < end {
            return Err(PdoError::BufferTooShort {
                expected: end,
                actual: buf.len(),
            });
        }
        buf[offset..end].fill(0);
        Ok(len)
    }
}

/// Decoded Damiao feedback frame (`ReadDmMotor`, 9 bytes in TxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DamiaoFeedback {
    pub motor_id: u8,
    pub state: DmMotorState,
    pub online: u8,
    pub pos_rad: f32,
    pub vel_rad_s: f32,
    pub torque_nm: f32,
    pub temp_mos_c: u8,
    pub temp_rotor_c: u8,
}

#[inline]
fn float_to_uint(x: f32, x_min: f32, x_max: f32, bits: u32) -> u32 {
    if !x.is_finite() || !x_min.is_finite() || !x_max.is_finite() || x_max <= x_min {
        return 0;
    }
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
    /// Encode the 8-byte MIT CAN payload.
    pub fn encode_mit_payload(&self, lim: &DamiaoLimits) -> [u8; 8] {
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
    /// Packed TxPDO size (`8` bytes CAN feedback + `1` byte `online` flag).
    pub const PDO_SIZE: usize = 9;

    /// Decode from the 8-byte raw Damiao CAN frame.
    pub fn decode_raw_can(data: &[u8; 8], lim: &DamiaoLimits) -> Self {
        let motor_id = data[0] & 0x0F;
        let state = DmMotorState::from_nibble(data[0] >> 4);
        let p_int = ((data[1] as u32) << 8) | (data[2] as u32);
        let v_int = ((data[3] as u32) << 4) | ((data[4] as u32) >> 4);
        let t_int = (((data[4] as u32) & 0x0F) << 8) | (data[5] as u32);
        Self {
            motor_id,
            state,
            online: 1,
            pos_rad: uint_to_float(p_int, -lim.p_max, lim.p_max, 16),
            vel_rad_s: uint_to_float(v_int, -lim.v_max, lim.v_max, 12),
            torque_nm: uint_to_float(t_int, -lim.t_max, lim.t_max, 12),
            temp_mos_c: data[6],
            temp_rotor_c: data[7],
        }
    }

    /// Decode from AIMEtherCAT packed TxPDO (9 bytes at `offset`).
    pub fn decode_pdo(buf: &[u8], offset: usize, lim: &DamiaoLimits) -> Result<Self, PdoError> {
        let mut r = ByteReader::with_offset(buf, offset);
        let slice = r.read_bytes(Self::PDO_SIZE)?;
        let mut raw = [0u8; 8];
        raw.copy_from_slice(&slice[0..8]);
        let mut fb = Self::decode_raw_can(&raw, lim);
        fb.online = slice[8];
        Ok(fb)
    }

    /// Encode into AIMEtherCAT packed TxPDO (9 bytes at `offset`).
    pub fn encode_pdo(
        &self,
        buf: &mut [u8],
        offset: usize,
        lim: &DamiaoLimits,
    ) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        let p = float_to_uint(self.pos_rad, -lim.p_max, lim.p_max, 16);
        let v = float_to_uint(self.vel_rad_s, -lim.v_max, lim.v_max, 12);
        let t = float_to_uint(self.torque_nm, -lim.t_max, lim.t_max, 12);
        let b0 = (((self.state as u8) & 0x0F) << 4) | (self.motor_id & 0x0F);
        let raw = [
            b0,
            (p >> 8) as u8,
            (p & 0xFF) as u8,
            (v >> 4) as u8,
            (((v & 0x0F) << 4) | ((t >> 8) & 0x0F)) as u8,
            (t & 0xFF) as u8,
            self.temp_mos_c,
            self.temp_rotor_c,
            self.online,
        ];
        w.write_bytes(&raw)?;
        Ok(Self::PDO_SIZE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dm_mit_and_feedback_pdo_roundtrip() {
        let lim = DamiaoLimits::default();
        let cmd = DmMotorCmd::Mit(DamiaoMitCmd {
            enable: 1,
            pos_rad: 1.5,
            vel_rad_s: -2.0,
            kp: 50.0,
            kd: 1.0,
            torque_nm: 0.5,
        });
        let mut rx = [0u8; 80];
        assert_eq!(cmd.encode_pdo(&mut rx, 0, &lim).unwrap(), 9);
        let dec = DmMotorCmd::decode_pdo(&rx, 0, DmControlType::Mit, &lim).unwrap();
        if let DmMotorCmd::Mit(m) = dec {
            assert_eq!(m.enable, 1);
            assert!((m.pos_rad - 1.5).abs() < 0.01);
            assert!((m.vel_rad_s - (-2.0)).abs() < 0.05);
            assert!((m.kp - 50.0).abs() < 0.3);
        } else {
            panic!("expected MIT cmd");
        }

        let fb = DamiaoFeedback {
            motor_id: 1,
            state: DmMotorState::Enabled,
            online: 1,
            pos_rad: -3.2,
            vel_rad_s: 4.5,
            torque_nm: -1.2,
            temp_mos_c: 42,
            temp_rotor_c: 45,
        };
        let mut tx = [0u8; 80];
        assert_eq!(fb.encode_pdo(&mut tx, 5, &lim).unwrap(), 9);
        let dec_fb = DamiaoFeedback::decode_pdo(&tx, 5, &lim).unwrap();
        assert_eq!(dec_fb.state, DmMotorState::Enabled);
        assert_eq!(dec_fb.online, 1);
        assert!((dec_fb.pos_rad - (-3.2)).abs() < 0.01);
        assert!((dec_fb.vel_rad_s - 4.5).abs() < 0.05);
        assert!((dec_fb.torque_nm - (-1.2)).abs() < 0.02);
    }
}
