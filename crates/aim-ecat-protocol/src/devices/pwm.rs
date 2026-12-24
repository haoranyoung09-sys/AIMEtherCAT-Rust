//! PWM & DSHOT actuator task codecs (`0x04` DSHOT600, `0x06` OnBoard PWM, `0x07` External PWM).
//!
//! Aligned with `dshot.cpp`, `onboard_pwm.cpp`, and `external_pwm.cpp` in `EcatV2_Master`.

use crate::io::{ByteReader, ByteWriter};
use crate::pdo::{ConnectionLostAction, PdoError};

/// Maximum supported channels on the 16-channel UART servo controller board (`servo_controller`).
pub const MAX_EXTERNAL_PWM_CHANNELS: usize = 16;

/// SDO configuration for a DSHOT600 task (`TaskTypeId::Dshot = 0x04`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DshotTaskConfig {
    pub connection_lost_write_action: ConnectionLostAction,
    pub dshot_id: u8,
    pub init_value: u16,
}

impl DshotTaskConfig {
    pub const PDO_WRITE_LEN: usize = 8;

    #[inline]
    pub const fn pdo_read_len(&self) -> usize {
        0
    }

    #[inline]
    pub const fn pdo_write_len(&self) -> usize {
        Self::PDO_WRITE_LEN
    }

    pub fn encode_sdo_args(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.connection_lost_write_action.as_u8())?;
        w.write_u8(self.dshot_id)?;
        w.write_u16(self.init_value)?;
        Ok(())
    }

    pub fn decode_sdo_args(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        let action_raw = r.read_u8()?;
        let connection_lost_write_action = ConnectionLostAction::from_u8(action_raw).ok_or(
            PdoError::InvalidParameter("invalid DSHOT connection_lost_write_action"),
        )?;
        Ok(Self {
            connection_lost_write_action,
            dshot_id: r.read_u8()?,
            init_value: r.read_u16()?,
        })
    }
}

/// 4-channel DSHOT command (`WriteDSHOT`, 8B RxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DshotCmd {
    pub channels: [u16; 4],
}

impl DshotCmd {
    pub const PDO_SIZE: usize = 8;

    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        for ch in self.channels {
            w.write_u16(ch)?;
        }
        Ok(Self::PDO_SIZE)
    }

    pub fn decode_pdo(buf: &[u8], offset: usize) -> Result<Self, PdoError> {
        let mut r = ByteReader::with_offset(buf, offset);
        Ok(Self {
            channels: [r.read_u16()?, r.read_u16()?, r.read_u16()?, r.read_u16()?],
        })
    }

    pub fn write_init_value(
        buf: &mut [u8],
        offset: usize,
        init_value: u16,
    ) -> Result<usize, PdoError> {
        Self {
            channels: [init_value; 4],
        }
        .encode_pdo(buf, offset)
    }
}

/// SDO configuration for an OnBoard PWM task (`TaskTypeId::OnBoardPwm = 0x06`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnBoardPwmTaskConfig {
    pub connection_lost_write_action: ConnectionLostAction,
    pub port_id: u8,
    pub pwm_period: u16,
    pub init_value: u16,
}

impl OnBoardPwmTaskConfig {
    pub const PDO_WRITE_LEN: usize = 8;

    #[inline]
    pub const fn pdo_read_len(&self) -> usize {
        0
    }

    #[inline]
    pub const fn pdo_write_len(&self) -> usize {
        Self::PDO_WRITE_LEN
    }

    pub fn encode_sdo_args(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.connection_lost_write_action.as_u8())?;
        w.write_u8(self.port_id)?;
        w.write_u16(self.pwm_period)?;
        w.write_u16(self.init_value)?;
        Ok(())
    }

    pub fn decode_sdo_args(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        let action_raw = r.read_u8()?;
        let connection_lost_write_action = ConnectionLostAction::from_u8(action_raw).ok_or(
            PdoError::InvalidParameter("invalid OnBoardPwm connection_lost_write_action"),
        )?;
        Ok(Self {
            connection_lost_write_action,
            port_id: r.read_u8()?,
            pwm_period: r.read_u16()?,
            init_value: r.read_u16()?,
        })
    }
}

/// 4-channel OnBoard PWM command (`WriteOnBoardPWM`, 8B RxPDO).
pub type OnBoardPwmCmd = DshotCmd;

/// SDO configuration for an External UART 16-ch PWM/servo board (`TaskTypeId::ExternalPwm = 0x07`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExternalPwmTaskConfig {
    pub connection_lost_write_action: ConnectionLostAction,
    pub uart_id: u8,
    pub pwm_period: u16,
    pub channel_num: u8,
    pub init_value: u16,
}

impl ExternalPwmTaskConfig {
    #[inline]
    pub const fn pdo_read_len(&self) -> usize {
        0
    }

    #[inline]
    pub const fn pdo_write_len(&self) -> usize {
        (self.channel_num as usize) * 2
    }

    pub fn encode_sdo_args(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.connection_lost_write_action.as_u8())?;
        w.write_u8(self.uart_id)?;
        w.write_u16(self.pwm_period)?;
        w.write_u8(self.channel_num)?;
        w.write_u16(self.init_value)?;
        Ok(())
    }

    pub fn decode_sdo_args(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        let action_raw = r.read_u8()?;
        let connection_lost_write_action = ConnectionLostAction::from_u8(action_raw).ok_or(
            PdoError::InvalidParameter("invalid ExternalPwm connection_lost_write_action"),
        )?;
        let uart_id = r.read_u8()?;
        let pwm_period = r.read_u16()?;
        let channel_num = r.read_u8()?;
        if channel_num == 0 || usize::from(channel_num) > MAX_EXTERNAL_PWM_CHANNELS {
            return Err(PdoError::InvalidParameter(
                "ExternalPwm channel_num out of range 1..=16",
            ));
        }
        let init_value = r.read_u16()?;
        Ok(Self {
            connection_lost_write_action,
            uart_id,
            pwm_period,
            channel_num,
            init_value,
        })
    }
}

/// Up to 16-channel External PWM command (`WriteExternalPWM`, `channel_num * 2` bytes RxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExternalPwmCmd {
    pub channel_num: u8,
    pub channels: [u16; MAX_EXTERNAL_PWM_CHANNELS],
}

impl ExternalPwmCmd {
    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let count = (self.channel_num as usize).min(MAX_EXTERNAL_PWM_CHANNELS);
        let mut w = ByteWriter::with_offset(buf, offset);
        for i in 0..count {
            w.write_u16(self.channels[i])?;
        }
        Ok(count * 2)
    }

    pub fn decode_pdo(buf: &[u8], offset: usize, channel_num: u8) -> Result<Self, PdoError> {
        let count = (channel_num as usize).min(MAX_EXTERNAL_PWM_CHANNELS);
        let mut r = ByteReader::with_offset(buf, offset);
        let mut out = Self {
            channel_num: count as u8,
            channels: [0u16; MAX_EXTERNAL_PWM_CHANNELS],
        };
        for i in 0..count {
            out.channels[i] = r.read_u16()?;
        }
        Ok(out)
    }

    pub fn write_init_value(
        buf: &mut [u8],
        offset: usize,
        channel_num: u8,
        init_value: u16,
    ) -> Result<usize, PdoError> {
        let count = (channel_num as usize).min(MAX_EXTERNAL_PWM_CHANNELS);
        let mut w = ByteWriter::with_offset(buf, offset);
        for _ in 0..count {
            w.write_u16(init_value)?;
        }
        Ok(count * 2)
    }
}
