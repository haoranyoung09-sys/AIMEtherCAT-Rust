//! Direct Drive (DD / 本末) motor task (`0x0F`) codec & SDO serializer.
//!
//! Aligned with `EcatV2_Master/src/soem_wrapper/src/tasks/dd_motor.cpp`.

use crate::io::{ByteReader, ByteWriter};
use crate::pdo::{ConnectionLostAction, PdoError};

/// Per-motor configuration inside a DD motor group task (up to 4 motors).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DdMotorSlotConfig {
    /// Motor CAN feedback report ID (`0` = disabled; typically `0x96 + motor_id`).
    pub can_id: u32,
    pub control_type: u8,
}

impl DdMotorSlotConfig {
    #[inline]
    pub const fn is_enabled(&self) -> bool {
        self.can_id > 0
    }
}

/// Complete SDO configuration for a DD Motor task (`TaskTypeId::DdMotor = 0x0F`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DdMotorTaskConfig {
    pub can_baudrate: u8,
    pub connection_lost_write_action: ConnectionLostAction,
    pub control_period: u16,
    pub can_packet_id: u32,
    pub can_inst: u8,
    pub motors: [DdMotorSlotConfig; 4],
}

impl DdMotorTaskConfig {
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

    #[inline]
    pub fn pdo_read_len(&self) -> usize {
        self.enabled_count() * DdMotorFeedback::PDO_SIZE
    }

    #[inline]
    pub fn pdo_write_len(&self) -> usize {
        self.enabled_count() * DdMotorCmd::PDO_SIZE
    }

    /// Serialize SDO arguments (excluding leading `task_type` byte) matching `dd_motor.cpp`.
    pub fn encode_sdo_args(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.can_baudrate)?;
        w.write_u8(self.connection_lost_write_action.as_u8())?;
        w.write_u16(self.control_period)?;
        w.write_u32(self.can_packet_id)?;
        for m in &self.motors {
            w.write_u32(m.can_id)?;
        }
        w.write_u8(self.can_inst)?;
        for m in &self.motors {
            if m.is_enabled() {
                w.write_u8(m.control_type)?;
            }
        }
        Ok(())
    }

    /// Deserialize SDO arguments (excluding leading `task_type` byte) on slave firmware.
    pub fn decode_sdo_args(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        let can_baudrate = r.read_u8()?;
        let action_raw = r.read_u8()?;
        let connection_lost_write_action = ConnectionLostAction::from_u8(action_raw).ok_or(
            PdoError::InvalidParameter("invalid DD connection_lost_write_action"),
        )?;
        let control_period = r.read_u16()?;
        let can_packet_id = r.read_u32()?;
        let mut motors = [DdMotorSlotConfig::default(); 4];
        for m in &mut motors {
            m.can_id = r.read_u32()?;
        }
        let can_inst = r.read_u8()?;
        for m in &mut motors {
            if m.is_enabled() {
                m.control_type = r.read_u8()?;
            }
        }
        Ok(Self {
            can_baudrate,
            connection_lost_write_action,
            control_period,
            can_packet_id,
            can_inst,
            motors,
        })
    }
}

/// Decoded feedback for a single DD motor (9 bytes in TxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DdMotorFeedback {
    pub online: u8,
    pub ecd: u16,
    pub rpm: i16,
    pub current: i16,
    pub mode: u8,
    pub error_code: u8,
}

impl DdMotorFeedback {
    pub const PDO_SIZE: usize = 9;

    pub fn decode_pdo(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        Ok(Self {
            online: r.read_u8()?,
            ecd: r.read_u16()?,
            rpm: r.read_i16()?,
            current: r.read_i16()?,
            mode: r.read_u8()?,
            error_code: r.read_u8()?,
        })
    }

    pub fn encode_pdo(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.online)?;
        w.write_u16(self.ecd)?;
        w.write_i16(self.rpm)?;
        w.write_i16(self.current)?;
        w.write_u8(self.mode)?;
        w.write_u8(self.error_code)?;
        Ok(())
    }
}

/// Group feedback for up to 4 DD motors (`ReadDDMotor`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DdMotorGroupFeedback {
    pub motors: [DdMotorFeedback; 4],
}

impl DdMotorGroupFeedback {
    pub fn decode_pdo(buf: &[u8], offset: usize, enabled: [bool; 4]) -> Result<Self, PdoError> {
        let mut r = ByteReader::with_offset(buf, offset);
        let mut out = Self::default();
        for (motor, &is_en) in out.motors.iter_mut().zip(&enabled) {
            if is_en {
                *motor = DdMotorFeedback::decode_pdo(&mut r)?;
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

/// Single DD motor command (3 bytes in RxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DdMotorCmd {
    pub enable: u8,
    pub cmd: i16,
}

impl DdMotorCmd {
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

/// Group command for up to 4 DD motors (`WriteDDMotor`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DdMotorGroupCmd {
    pub motors: [DdMotorCmd; 4],
}

impl DdMotorGroupCmd {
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
                *motor = DdMotorCmd::decode_pdo(&mut r)?;
            }
        }
        Ok(out)
    }

    pub fn write_init_value(
        buf: &mut [u8],
        offset: usize,
        enabled: [bool; 4],
    ) -> Result<usize, PdoError> {
        Self::default().encode_pdo(buf, offset, enabled)
    }
}
