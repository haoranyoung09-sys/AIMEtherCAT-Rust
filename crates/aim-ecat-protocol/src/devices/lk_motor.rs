//! LkTech (瓴控) motor task (`0x02`) codec & SDO serializer.
//!
//! Supports all 8 official control modes from `EcatV2_Master/src/soem_wrapper/src/tasks/lk_motor.cpp`.

use crate::io::{ByteReader, ByteWriter};
use crate::pdo::{ConnectionLostAction, PdoError};

/// Control mode for an LkTech motor task (`0x01..=0x08`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum LkControlType {
    /// Open-loop current control (`0x01`, RxPDO 3B, TxPDO 8B).
    #[default]
    OpenloopCurrent = 0x01,
    /// Closed-loop torque control (`0x02`, RxPDO 3B, TxPDO 8B).
    Torque = 0x02,
    /// Speed control with torque limit (`0x03`, RxPDO 7B, TxPDO 8B).
    SpeedWithTorqueLimit = 0x03,
    /// Multi-round position control (`0x04`, RxPDO 5B, TxPDO 8B).
    MultiRoundPosition = 0x04,
    /// Multi-round position with speed limit (`0x05`, RxPDO 7B, TxPDO 8B).
    MultiRoundPositionWithSpeedLimit = 0x05,
    /// Single-round position control (`0x06`, RxPDO 6B, TxPDO 8B).
    SingleRoundPosition = 0x06,
    /// Single-round position with speed limit (`0x07`, RxPDO 8B, TxPDO 8B).
    SingleRoundPositionWithSpeedLimit = 0x07,
    /// Broadcast current control for motors 1..4 (`0x08`, RxPDO 8B, TxPDO 32B).
    BroadcastCurrent = 0x08,
}

impl LkControlType {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x01 => Some(Self::OpenloopCurrent),
            0x02 => Some(Self::Torque),
            0x03 => Some(Self::SpeedWithTorqueLimit),
            0x04 => Some(Self::MultiRoundPosition),
            0x05 => Some(Self::MultiRoundPositionWithSpeedLimit),
            0x06 => Some(Self::SingleRoundPosition),
            0x07 => Some(Self::SingleRoundPositionWithSpeedLimit),
            0x08 => Some(Self::BroadcastCurrent),
            _ => None,
        }
    }

    #[inline]
    pub const fn is_broadcast(self) -> bool {
        matches!(self, Self::BroadcastCurrent)
    }

    #[inline]
    pub const fn pdo_read_len(self) -> usize {
        if self.is_broadcast() { 32 } else { 8 }
    }

    #[inline]
    pub const fn pdo_write_len(self) -> usize {
        match self {
            Self::OpenloopCurrent | Self::Torque => 3,
            Self::SpeedWithTorqueLimit | Self::MultiRoundPositionWithSpeedLimit => 7,
            Self::MultiRoundPosition => 5,
            Self::SingleRoundPosition => 6,
            Self::SingleRoundPositionWithSpeedLimit | Self::BroadcastCurrent => 8,
        }
    }
}

/// Complete SDO configuration for an LkTech motor task (`TaskTypeId::LkMotor = 0x02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LkMotorTaskConfig {
    pub connection_lost_write_action: ConnectionLostAction,
    pub control_period: u16,
    pub control_type: LkControlType,
    /// Single-motor CAN packet ID (`0x140 + motor_id`); omitted in SDO when `BroadcastCurrent`.
    pub can_packet_id: Option<u32>,
    pub can_inst: u8,
}

impl LkMotorTaskConfig {
    #[inline]
    pub const fn pdo_read_len(&self) -> usize {
        self.control_type.pdo_read_len()
    }

    #[inline]
    pub const fn pdo_write_len(&self) -> usize {
        self.control_type.pdo_write_len()
    }

    /// Serialize SDO arguments (excluding leading `task_type` byte) matching `lk_motor.cpp` field order.
    pub fn encode_sdo_args(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.connection_lost_write_action.as_u8())?;
        w.write_u16(self.control_period)?;
        w.write_u8(self.control_type as u8)?;
        if !self.control_type.is_broadcast() {
            let can_id = self.can_packet_id.ok_or(PdoError::InvalidParameter(
                "single-mode LkMotor requires can_packet_id",
            ))?;
            w.write_u32(can_id)?;
        }
        w.write_u8(self.can_inst)?;
        Ok(())
    }

    /// Deserialize SDO arguments (excluding leading `task_type` byte) on slave firmware.
    pub fn decode_sdo_args(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        let action_raw = r.read_u8()?;
        let connection_lost_write_action = ConnectionLostAction::from_u8(action_raw).ok_or(
            PdoError::InvalidParameter("invalid LK connection_lost_write_action"),
        )?;
        let control_period = r.read_u16()?;
        let ctrl_raw = r.read_u8()?;
        let control_type = LkControlType::from_u8(ctrl_raw)
            .ok_or(PdoError::InvalidParameter("invalid LK control_type"))?;
        let can_packet_id = if control_type.is_broadcast() {
            None
        } else {
            Some(r.read_u32()?)
        };
        let can_inst = r.read_u8()?;
        Ok(Self {
            connection_lost_write_action,
            control_period,
            control_type,
            can_packet_id,
            can_inst,
        })
    }
}

/// Single LkTech motor feedback (`ReadLkMotor`, 8 bytes in TxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LkSingleFeedback {
    pub online: u8,
    pub enabled: u8,
    pub current: i16,
    pub speed: i16,
    pub encoder: u16,
    pub temperature: u8,
}

impl LkSingleFeedback {
    pub const PDO_SIZE: usize = 8;

    pub fn decode_pdo(buf: &[u8], offset: usize) -> Result<Self, PdoError> {
        let mut r = ByteReader::with_offset(buf, offset);
        let state = r.read_u8()?;
        Ok(Self {
            online: state & 0x01,
            enabled: (state >> 2) & 0x01,
            current: r.read_i16()?,
            speed: r.read_i16()?,
            encoder: r.read_u16()?,
            temperature: r.read_u8()?,
        })
    }

    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        let state = (self.online & 0x01) | ((self.enabled & 0x01) << 2);
        w.write_u8(state)?;
        w.write_i16(self.current)?;
        w.write_i16(self.speed)?;
        w.write_u16(self.encoder)?;
        w.write_u8(self.temperature)?;
        Ok(Self::PDO_SIZE)
    }
}

/// One motor entry in LkTech broadcast feedback (8 bytes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LkBroadcastMotorFeedback {
    pub online: u8,
    pub current: i16,
    pub speed: i16,
    pub encoder: u16,
    pub temperature: u8,
}

/// Broadcast LkTech feedback for 4 motors (`ReadLkMotorMulti`, 32 bytes in TxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LkMultiFeedback {
    pub motors: [LkBroadcastMotorFeedback; 4],
}

impl LkMultiFeedback {
    pub const PDO_SIZE: usize = 32;

    pub fn decode_pdo(buf: &[u8], offset: usize) -> Result<Self, PdoError> {
        let mut r = ByteReader::with_offset(buf, offset);
        let mut out = Self::default();
        for m in &mut out.motors {
            m.online = r.read_u8()?;
            m.current = r.read_i16()?;
            m.speed = r.read_i16()?;
            m.encoder = r.read_u16()?;
            m.temperature = r.read_u8()?;
        }
        Ok(out)
    }

    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        for m in &self.motors {
            w.write_u8(m.online)?;
            w.write_i16(m.current)?;
            w.write_i16(m.speed)?;
            w.write_u16(m.encoder)?;
            w.write_u8(m.temperature)?;
        }
        Ok(Self::PDO_SIZE)
    }
}

/// Unified LkTech feedback enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LkMotorFeedback {
    Single(LkSingleFeedback),
    Multi(LkMultiFeedback),
}

/// Unified LkTech motor command covering all 8 control modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LkMotorCmd {
    OpenloopCurrent {
        enable: u8,
        torque: i16,
    },
    Torque {
        enable: u8,
        torque: i16,
    },
    SpeedWithTorqueLimit {
        enable: u8,
        torque_limit: i16,
        speed: i32,
    },
    MultiRoundPosition {
        enable: u8,
        angle: i32,
    },
    MultiRoundPositionWithSpeedLimit {
        enable: u8,
        speed_limit: u16,
        angle: i32,
    },
    SingleRoundPosition {
        enable: u8,
        direction: u8,
        angle: u32,
    },
    SingleRoundPositionWithSpeedLimit {
        enable: u8,
        direction: u8,
        speed_limit: u16,
        angle: u32,
    },
    BroadcastCurrent {
        currents: [i16; 4],
    },
}

impl LkMotorCmd {
    #[inline]
    pub const fn control_type(&self) -> LkControlType {
        match self {
            Self::OpenloopCurrent { .. } => LkControlType::OpenloopCurrent,
            Self::Torque { .. } => LkControlType::Torque,
            Self::SpeedWithTorqueLimit { .. } => LkControlType::SpeedWithTorqueLimit,
            Self::MultiRoundPosition { .. } => LkControlType::MultiRoundPosition,
            Self::MultiRoundPositionWithSpeedLimit { .. } => {
                LkControlType::MultiRoundPositionWithSpeedLimit
            }
            Self::SingleRoundPosition { .. } => LkControlType::SingleRoundPosition,
            Self::SingleRoundPositionWithSpeedLimit { .. } => {
                LkControlType::SingleRoundPositionWithSpeedLimit
            }
            Self::BroadcastCurrent { .. } => LkControlType::BroadcastCurrent,
        }
    }

    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        match *self {
            Self::OpenloopCurrent { enable, torque } | Self::Torque { enable, torque } => {
                w.write_u8(enable)?;
                w.write_i16(torque)?;
            }
            Self::SpeedWithTorqueLimit {
                enable,
                torque_limit,
                speed,
            } => {
                w.write_u8(enable)?;
                w.write_i16(torque_limit)?;
                w.write_i32(speed)?;
            }
            Self::MultiRoundPosition { enable, angle } => {
                w.write_u8(enable)?;
                w.write_i32(angle)?;
            }
            Self::MultiRoundPositionWithSpeedLimit {
                enable,
                speed_limit,
                angle,
            } => {
                w.write_u8(enable)?;
                w.write_u16(speed_limit)?;
                w.write_i32(angle)?;
            }
            Self::SingleRoundPosition {
                enable,
                direction,
                angle,
            } => {
                w.write_u8(enable)?;
                w.write_u8(direction)?;
                w.write_u32(angle)?;
            }
            Self::SingleRoundPositionWithSpeedLimit {
                enable,
                direction,
                speed_limit,
                angle,
            } => {
                w.write_u8(enable)?;
                w.write_u8(direction)?;
                w.write_u16(speed_limit)?;
                w.write_u32(angle)?;
            }
            Self::BroadcastCurrent { currents } => {
                for c in currents {
                    w.write_i16(c)?;
                }
            }
        }
        Ok(w.offset() - offset)
    }

    pub fn decode_pdo(
        buf: &[u8],
        offset: usize,
        control_type: LkControlType,
    ) -> Result<Self, PdoError> {
        let mut r = ByteReader::with_offset(buf, offset);
        Ok(match control_type {
            LkControlType::OpenloopCurrent => Self::OpenloopCurrent {
                enable: r.read_u8()?,
                torque: r.read_i16()?,
            },
            LkControlType::Torque => Self::Torque {
                enable: r.read_u8()?,
                torque: r.read_i16()?,
            },
            LkControlType::SpeedWithTorqueLimit => Self::SpeedWithTorqueLimit {
                enable: r.read_u8()?,
                torque_limit: r.read_i16()?,
                speed: r.read_i32()?,
            },
            LkControlType::MultiRoundPosition => Self::MultiRoundPosition {
                enable: r.read_u8()?,
                angle: r.read_i32()?,
            },
            LkControlType::MultiRoundPositionWithSpeedLimit => {
                Self::MultiRoundPositionWithSpeedLimit {
                    enable: r.read_u8()?,
                    speed_limit: r.read_u16()?,
                    angle: r.read_i32()?,
                }
            }
            LkControlType::SingleRoundPosition => Self::SingleRoundPosition {
                enable: r.read_u8()?,
                direction: r.read_u8()?,
                angle: r.read_u32()?,
            },
            LkControlType::SingleRoundPositionWithSpeedLimit => {
                Self::SingleRoundPositionWithSpeedLimit {
                    enable: r.read_u8()?,
                    direction: r.read_u8()?,
                    speed_limit: r.read_u16()?,
                    angle: r.read_u32()?,
                }
            }
            LkControlType::BroadcastCurrent => Self::BroadcastCurrent {
                currents: [r.read_i16()?, r.read_i16()?, r.read_i16()?, r.read_i16()?],
            },
        })
    }

    pub fn write_init_value(
        buf: &mut [u8],
        offset: usize,
        control_type: LkControlType,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lk_all_modes_roundtrip() {
        let cases = [
            (
                LkControlType::OpenloopCurrent,
                LkMotorCmd::OpenloopCurrent {
                    enable: 1,
                    torque: -420,
                },
            ),
            (
                LkControlType::Torque,
                LkMotorCmd::Torque {
                    enable: 1,
                    torque: 500,
                },
            ),
            (
                LkControlType::SpeedWithTorqueLimit,
                LkMotorCmd::SpeedWithTorqueLimit {
                    enable: 1,
                    torque_limit: 300,
                    speed: -12000,
                },
            ),
            (
                LkControlType::MultiRoundPosition,
                LkMotorCmd::MultiRoundPosition {
                    enable: 1,
                    angle: 36000,
                },
            ),
            (
                LkControlType::MultiRoundPositionWithSpeedLimit,
                LkMotorCmd::MultiRoundPositionWithSpeedLimit {
                    enable: 1,
                    speed_limit: 500,
                    angle: -72000,
                },
            ),
            (
                LkControlType::SingleRoundPosition,
                LkMotorCmd::SingleRoundPosition {
                    enable: 1,
                    direction: 1,
                    angle: 18000,
                },
            ),
            (
                LkControlType::SingleRoundPositionWithSpeedLimit,
                LkMotorCmd::SingleRoundPositionWithSpeedLimit {
                    enable: 1,
                    direction: 0,
                    speed_limit: 200,
                    angle: 9000,
                },
            ),
            (
                LkControlType::BroadcastCurrent,
                LkMotorCmd::BroadcastCurrent {
                    currents: [100, -200, 300, -400],
                },
            ),
        ];

        for (mode, cmd) in cases {
            let mut buf = [0u8; 80];
            let written = cmd.encode_pdo(&mut buf, 2).unwrap();
            assert_eq!(written, mode.pdo_write_len());
            let decoded = LkMotorCmd::decode_pdo(&buf, 2, mode).unwrap();
            assert_eq!(decoded, cmd);
        }
    }
}
