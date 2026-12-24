//! DJI RoboMaster motor task (`0x05`: M3508 / GM6020 / M2006) codec & SDO serializer.
//!
//! Aligned with `EcatV2_Master/src/soem_wrapper/src/tasks/dji_motor.cpp` and `TaskEditor`.

use crate::io::{ByteReader, ByteWriter};
use crate::pdo::{ConnectionLostAction, PdoError};

/// Onboard STM32 control loop mode for a DJI motor slot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum DjiControlType {
    /// Direct current/voltage command (`0x01`).
    #[default]
    Current = 0x01,
    /// Onboard speed PID loop on slave MCU (`0x02`).
    Speed = 0x02,
    /// Onboard cascaded angle + speed PID loop on slave MCU (`0x03`).
    SingleRoundPosition = 0x03,
}

impl DjiControlType {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x01 => Some(Self::Current),
            0x02 => Some(Self::Speed),
            0x03 => Some(Self::SingleRoundPosition),
            _ => None,
        }
    }
}

/// PID parameter block serialized to slave MCU via SDO (`5 * f32 = 20 bytes`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PidParams {
    pub kp: f32,
    pub ki: f32,
    pub kd: f32,
    pub max_out: f32,
    pub max_iout: f32,
}

impl PidParams {
    pub const SIZE: usize = 20;

    pub fn encode(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_f32(self.kp)?;
        w.write_f32(self.ki)?;
        w.write_f32(self.kd)?;
        w.write_f32(self.max_out)?;
        w.write_f32(self.max_iout)?;
        Ok(())
    }

    pub fn decode(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        Ok(Self {
            kp: r.read_f32()?,
            ki: r.read_f32()?,
            kd: r.read_f32()?,
            max_out: r.read_f32()?,
            max_iout: r.read_f32()?,
        })
    }
}

/// Per-motor configuration inside a DJI motor group task (up to 4 motors).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DjiMotorSlotConfig {
    /// Motor CAN feedback report ID (`0` = slot disabled, e.g., `0x201..=0x20B`).
    pub can_id: u32,
    pub control_type: DjiControlType,
    pub speed_pid: Option<PidParams>,
    pub angle_pid: Option<PidParams>,
}

impl DjiMotorSlotConfig {
    #[inline]
    pub const fn is_enabled(&self) -> bool {
        self.can_id > 0
    }
}

/// Complete SDO configuration for a DJI Motor task (`TaskTypeId::DjiMotor = 0x05`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DjiMotorTaskConfig {
    pub connection_lost_write_action: ConnectionLostAction,
    pub control_period: u16,
    /// Group CAN control packet ID (`0x200`, `0x1FF`, `0x2FF`, `0x1FE`, `0x2FE`).
    pub can_packet_id: u32,
    /// CAN peripheral instance (`1` = CAN1, `2` = CAN2).
    pub can_inst: u8,
    pub motors: [DjiMotorSlotConfig; 4],
}

impl DjiMotorTaskConfig {
    #[inline]
    pub fn enabled_mask(&self) -> [bool; 4] {
        [
            self.motors[0].is_enabled(),
            self.motors[1].is_enabled(),
            self.motors[2].is_enabled(),
            self.motors[3].is_enabled(),
        ]
    }

    #[inline]
    pub fn enabled_count(&self) -> usize {
        self.motors.iter().filter(|m| m.is_enabled()).count()
    }

    /// TxPDO bytes occupied in `slave_to_master_buf` (`9 * enabled_count`).
    #[inline]
    pub fn pdo_read_len(&self) -> usize {
        self.enabled_count() * DjiMotorFeedback::PDO_SIZE
    }

    /// RxPDO bytes occupied in `master_to_slave_buf` (`3 * enabled_count`).
    #[inline]
    pub fn pdo_write_len(&self) -> usize {
        self.enabled_count() * DjiMotorCmd::PDO_SIZE
    }

    /// Serialize SDO arguments (excluding leading `task_type` byte) matching `dji_motor.cpp`.
    pub fn encode_sdo_args(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.connection_lost_write_action.as_u8())?;
        w.write_u16(self.control_period)?;
        w.write_u32(self.can_packet_id)?;
        for m in &self.motors {
            w.write_u32(m.can_id)?;
        }
        w.write_u8(self.can_inst)?;

        for m in &self.motors {
            if !m.is_enabled() {
                continue;
            }
            w.write_u8(m.control_type as u8)?;
            match m.control_type {
                DjiControlType::Current => {}
                DjiControlType::Speed => {
                    m.speed_pid.unwrap_or_default().encode(w)?;
                }
                DjiControlType::SingleRoundPosition => {
                    m.speed_pid.unwrap_or_default().encode(w)?;
                    m.angle_pid.unwrap_or_default().encode(w)?;
                }
            }
        }
        Ok(())
    }

    /// Deserialize SDO arguments (excluding leading `task_type` byte) on slave firmware.
    pub fn decode_sdo_args(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        let action_raw = r.read_u8()?;
        let connection_lost_write_action = ConnectionLostAction::from_u8(action_raw).ok_or(
            PdoError::InvalidParameter("invalid DJI connection_lost_write_action"),
        )?;
        let control_period = r.read_u16()?;
        let can_packet_id = r.read_u32()?;
        let mut motors = [DjiMotorSlotConfig::default(); 4];
        for m in &mut motors {
            m.can_id = r.read_u32()?;
        }
        let can_inst = r.read_u8()?;

        for m in &mut motors {
            if !m.is_enabled() {
                continue;
            }
            let ctrl_raw = r.read_u8()?;
            let ctrl = DjiControlType::from_u8(ctrl_raw)
                .ok_or(PdoError::InvalidParameter("invalid DJI control_type"))?;
            m.control_type = ctrl;
            match ctrl {
                DjiControlType::Current => {}
                DjiControlType::Speed => {
                    m.speed_pid = Some(PidParams::decode(r)?);
                }
                DjiControlType::SingleRoundPosition => {
                    m.speed_pid = Some(PidParams::decode(r)?);
                    m.angle_pid = Some(PidParams::decode(r)?);
                }
            }
        }

        Ok(Self {
            connection_lost_write_action,
            control_period,
            can_packet_id,
            can_inst,
            motors,
        })
    }
}

/// Compute the DJI motor CAN report ID from group control ID and 1-based motor ID,
/// matching `TaskEditor/src/utils/generate-module-def.js::get_dji_motor_report_id`.
pub const fn dji_motor_report_id(ctrl_id: u32, motor_id: u32) -> Option<u32> {
    match ctrl_id {
        0x200 => Some(0x200 + motor_id),
        0x2FF | 0x2FE | 0x1FE => Some(0x204 + motor_id),
        0x1FF => {
            if motor_id >= 1 && motor_id <= 4 {
                Some(0x204 + motor_id)
            } else {
                Some(0x200 + motor_id)
            }
        }
        _ => None,
    }
}

/// Decoded feedback for a single DJI motor inside the AIMEtherCAT packed TxPDO (9 bytes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DjiMotorFeedback {
    pub online: u8,
    /// Raw mechanical encoder angle (`0..=8191`).
    pub ecd: u16,
    /// Rotor speed in RPM.
    pub rpm: i16,
    /// Torque current (raw units).
    pub current: i16,
    /// Motor temperature in Celsius.
    pub temperature: u8,
    /// Firmware error code.
    pub error_code: u8,
}

impl DjiMotorFeedback {
    pub const PDO_SIZE: usize = 9;

    pub fn decode_pdo(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        Ok(Self {
            online: r.read_u8()?,
            ecd: r.read_u16()?,
            rpm: r.read_i16()?,
            current: r.read_i16()?,
            temperature: r.read_u8()?,
            error_code: r.read_u8()?,
        })
    }

    pub fn encode_pdo(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.online)?;
        w.write_u16(self.ecd)?;
        w.write_i16(self.rpm)?;
        w.write_i16(self.current)?;
        w.write_u8(self.temperature)?;
        w.write_u8(self.error_code)?;
        Ok(())
    }

    /// Decode a raw 8-byte big-endian DJI CAN feedback frame directly (`0x201..=0x20B`).
    pub fn decode_raw_can(data: &[u8; 8]) -> Self {
        Self {
            online: 1,
            ecd: u16::from_be_bytes([data[0], data[1]]),
            rpm: i16::from_be_bytes([data[2], data[3]]),
            current: i16::from_be_bytes([data[4], data[5]]),
            temperature: data[6],
            error_code: 0,
        }
    }

    /// Mechanical angle in radians `[0, 2π)`.
    #[inline]
    pub fn angle_rad(&self) -> f32 {
        (self.ecd as f32) * (core::f32::consts::TAU / 8192.0)
    }

    /// Rotor angular velocity in rad/s.
    #[inline]
    pub fn velocity_rad_s(&self) -> f32 {
        (self.rpm as f32) * (core::f32::consts::TAU / 60.0)
    }
}

/// Group feedback for up to 4 DJI motors (maps directly to `custom_msgs/ReadDJIMotor`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DjiMotorGroupFeedback {
    pub motors: [DjiMotorFeedback; 4],
}

impl DjiMotorGroupFeedback {
    pub fn decode_pdo(buf: &[u8], offset: usize, enabled: [bool; 4]) -> Result<Self, PdoError> {
        let mut r = ByteReader::with_offset(buf, offset);
        let mut out = Self::default();
        for (motor, &is_en) in out.motors.iter_mut().zip(&enabled) {
            if is_en {
                *motor = DjiMotorFeedback::decode_pdo(&mut r)?;
            }
        }
        Ok(out)
    }

    pub fn encode_pdo(
        &self,
        buf: &mut [u8],
        offset: usize,
        enabled: [bool; 4],
    ) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        for (motor, &is_en) in self.motors.iter().zip(&enabled) {
            if is_en {
                motor.encode_pdo(&mut w)?;
            }
        }
        Ok(w.offset() - offset)
    }
}

/// Single DJI motor command inside AIMEtherCAT packed RxPDO (3 bytes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DjiMotorCmd {
    pub enable: u8,
    pub cmd: i16,
}

impl DjiMotorCmd {
    pub const PDO_SIZE: usize = 3;

    pub fn encode_pdo(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.enable)?;
        w.write_i16(self.cmd)?;
        Ok(())
    }

    pub fn decode_pdo(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        Ok(Self {
            enable: r.read_u8()?,
            cmd: r.read_i16()?,
        })
    }
}

/// Group command for up to 4 DJI motors (maps directly to `custom_msgs/WriteDJIMotor`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DjiMotorGroupCmd {
    pub motors: [DjiMotorCmd; 4],
}

impl DjiMotorGroupCmd {
    pub fn encode_pdo(
        &self,
        buf: &mut [u8],
        offset: usize,
        enabled: [bool; 4],
    ) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        for (motor, &is_en) in self.motors.iter().zip(&enabled) {
            if is_en {
                motor.encode_pdo(&mut w)?;
            }
        }
        Ok(w.offset() - offset)
    }

    pub fn decode_pdo(buf: &[u8], offset: usize, enabled: [bool; 4]) -> Result<Self, PdoError> {
        let mut r = ByteReader::with_offset(buf, offset);
        let mut out = Self::default();
        for (motor, &is_en) in out.motors.iter_mut().zip(&enabled) {
            if is_en {
                *motor = DjiMotorCmd::decode_pdo(&mut r)?;
            }
        }
        Ok(out)
    }

    /// Write safe disabled zero command for all enabled motors.
    pub fn write_init_value(
        buf: &mut [u8],
        offset: usize,
        enabled: [bool; 4],
    ) -> Result<usize, PdoError> {
        Self::default().encode_pdo(buf, offset, enabled)
    }
}

/// Encode 4 DJI motor raw CAN current/voltage commands (big-endian `i16`) into an 8-byte CAN frame.
pub fn encode_dji_raw_can_group_cmd(currents: [i16; 4]) -> [u8; 8] {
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
    fn dji_pdo_roundtrip_partial_enabled() {
        let enabled = [true, false, true, false];
        let cmd = DjiMotorGroupCmd {
            motors: [
                DjiMotorCmd {
                    enable: 1,
                    cmd: 1200,
                },
                DjiMotorCmd {
                    enable: 1,
                    cmd: 9999,
                }, // disabled -> ignored
                DjiMotorCmd {
                    enable: 1,
                    cmd: -850,
                },
                DjiMotorCmd::default(),
            ],
        };
        let mut rx = [0u8; 80];
        let written = cmd.encode_pdo(&mut rx, 4, enabled).unwrap();
        assert_eq!(written, 6);
        let decoded_cmd = DjiMotorGroupCmd::decode_pdo(&rx, 4, enabled).unwrap();
        assert_eq!(
            decoded_cmd.motors[0],
            DjiMotorCmd {
                enable: 1,
                cmd: 1200
            }
        );
        assert_eq!(decoded_cmd.motors[1], DjiMotorCmd::default());
        assert_eq!(
            decoded_cmd.motors[2],
            DjiMotorCmd {
                enable: 1,
                cmd: -850
            }
        );

        let fb = DjiMotorGroupFeedback {
            motors: [
                DjiMotorFeedback {
                    online: 1,
                    ecd: 4096,
                    rpm: 1500,
                    current: 300,
                    temperature: 38,
                    error_code: 0,
                },
                DjiMotorFeedback::default(),
                DjiMotorFeedback {
                    online: 1,
                    ecd: 100,
                    rpm: -200,
                    current: -50,
                    temperature: 35,
                    error_code: 0,
                },
                DjiMotorFeedback::default(),
            ],
        };
        let mut tx = [0u8; 80];
        let tx_len = fb.encode_pdo(&mut tx, 2, enabled).unwrap();
        assert_eq!(tx_len, 18);
        let decoded_fb = DjiMotorGroupFeedback::decode_pdo(&tx, 2, enabled).unwrap();
        assert_eq!(decoded_fb, fb);
    }

    #[test]
    fn dji_report_id_matches_task_editor() {
        assert_eq!(dji_motor_report_id(0x200, 1), Some(0x201));
        assert_eq!(dji_motor_report_id(0x1FF, 1), Some(0x205));
        assert_eq!(dji_motor_report_id(0x1FF, 5), Some(0x205));
        assert_eq!(dji_motor_report_id(0x2FF, 1), Some(0x205));
        assert_eq!(dji_motor_report_id(0x1FE, 2), Some(0x206));
    }

    #[test]
    fn dji_sdo_arg_length_matches_task_editor() {
        let cfg = DjiMotorTaskConfig {
            connection_lost_write_action: ConnectionLostAction::ResetToDefault,
            control_period: 1,
            can_packet_id: 0x200,
            can_inst: 1,
            motors: [
                DjiMotorSlotConfig {
                    can_id: 0x201,
                    control_type: DjiControlType::Speed,
                    speed_pid: Some(PidParams {
                        kp: 10.0,
                        ki: 0.1,
                        kd: 0.0,
                        max_out: 16000.0,
                        max_iout: 2000.0,
                    }),
                    angle_pid: None,
                },
                DjiMotorSlotConfig::default(),
                DjiMotorSlotConfig::default(),
                DjiMotorSlotConfig::default(),
            ],
        };
        let mut buf = [0u8; 128];
        let mut w = ByteWriter::new(&mut buf);
        cfg.encode_sdo_args(&mut w).unwrap();
        // 1 (action) + 2 (period) + 4*5 (ids) + 1 (can_inst) + 1 (ctrl_type) + 20 (speed_pid) = 45 bytes
        assert_eq!(w.offset(), 45);
    }
}
