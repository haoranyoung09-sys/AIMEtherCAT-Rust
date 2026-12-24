//! Sensor & power-module task codecs:
//! - `0x08` MS5837-30BA I2C depth/pressure sensor (`ms5837_30ba.cpp`)
//! - `0x0A` CAN PMU UAVCAN power monitor (`pmu_can.cpp`)
//! - `0x0D` Super Capacitor controller (`super_cap.cpp`)

use crate::io::{ByteReader, ByteWriter};
use crate::pdo::{ConnectionLostAction, PdoError};

/// Oversampling ratio for MS5837-30BA (`0x01..=0x06`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Ms5837Osr {
    Osr256 = 0x01,
    Osr512 = 0x02,
    Osr1024 = 0x03,
    Osr2048 = 0x04,
    #[default]
    Osr4096 = 0x05,
    Osr8192 = 0x06,
}

impl Ms5837Osr {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x01 => Some(Self::Osr256),
            0x02 => Some(Self::Osr512),
            0x03 => Some(Self::Osr1024),
            0x04 => Some(Self::Osr2048),
            0x05 => Some(Self::Osr4096),
            0x06 => Some(Self::Osr8192),
            _ => None,
        }
    }
}

/// SDO configuration for MS5837-30BA (`TaskTypeId::Ms5837 = 0x08`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ms5837TaskConfig {
    pub i2c_id: u8,
    pub osr_id: Ms5837Osr,
}

impl Ms5837TaskConfig {
    pub const PDO_READ_LEN: usize = 9;

    #[inline]
    pub const fn pdo_read_len(&self) -> usize {
        Self::PDO_READ_LEN
    }

    #[inline]
    pub const fn pdo_write_len(&self) -> usize {
        0
    }

    pub fn encode_sdo_args(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.i2c_id)?;
        w.write_u8(self.osr_id as u8)?;
        Ok(())
    }

    pub fn decode_sdo_args(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        let i2c_id = r.read_u8()?;
        let osr_raw = r.read_u8()?;
        let osr_id = Ms5837Osr::from_u8(osr_raw)
            .ok_or(PdoError::InvalidParameter("invalid MS5837 osr_id"))?;
        Ok(Self { i2c_id, osr_id })
    }
}

/// Decoded MS5837-30BA pressure/temperature sample (`ReadMS5837BA30`, 9B TxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Ms5837Frame {
    pub online: bool,
    /// Temperature in degrees Celsius (`raw_i32 / 100.0`).
    pub temperature_c: f64,
    /// Pressure in mbar (`raw_i32 / 10.0`).
    pub pressure_mbar: f64,
}

impl Ms5837Frame {
    pub const PDO_SIZE: usize = 9;

    pub fn decode_pdo(buf: &[u8], offset: usize) -> Result<Self, PdoError> {
        let end = offset + Self::PDO_SIZE;
        if buf.len() < end {
            return Err(PdoError::BufferTooShort {
                expected: end,
                actual: buf.len(),
            });
        }
        if buf[offset + 8] == 0 {
            return Ok(Self::default());
        }
        let mut r = ByteReader::with_offset(buf, offset);
        let temp_raw = r.read_i32()?;
        let press_raw = r.read_i32()?;
        Ok(Self {
            online: true,
            temperature_c: temp_raw as f64 / 100.0,
            pressure_mbar: press_raw as f64 / 10.0,
        })
    }

    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        w.write_i32((self.temperature_c * 100.0) as i32)?;
        w.write_i32((self.pressure_mbar * 10.0) as i32)?;
        w.write_u8(u8::from(self.online))?;
        Ok(Self::PDO_SIZE)
    }
}

/// Decoded CAN PMU (UAVCAN) power monitor sample (`TaskTypeId::CanPmu = 0x0A`, 7B TxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CanPmuFrame {
    pub online: bool,
    /// Temperature in degrees Celsius (`kelvin_f16 - 273.15`).
    pub temperature_c: f32,
    /// Bus voltage in Volts (`f16`).
    pub voltage_v: f32,
    /// Bus current in Amperes (`f16`).
    pub current_a: f32,
}

impl CanPmuFrame {
    pub const PDO_SIZE: usize = 7;

    pub fn decode_pdo(buf: &[u8], offset: usize) -> Result<Self, PdoError> {
        let end = offset + Self::PDO_SIZE;
        if buf.len() < end {
            return Err(PdoError::BufferTooShort {
                expected: end,
                actual: buf.len(),
            });
        }
        if buf[offset + 6] == 0 {
            return Ok(Self::default());
        }
        let mut r = ByteReader::with_offset(buf, offset);
        let temp_k = r.read_f16()?;
        let voltage_v = r.read_f16()?;
        let current_a = r.read_f16()?;
        Ok(Self {
            online: true,
            temperature_c: temp_k - 273.15,
            voltage_v,
            current_a,
        })
    }

    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        w.write_f16(self.temperature_c + 273.15)?;
        w.write_f16(self.voltage_v)?;
        w.write_f16(self.current_a)?;
        w.write_u8(u8::from(self.online))?;
        Ok(Self::PDO_SIZE)
    }
}

/// Reported operating/protection state of the AIM Super Capacitor controller.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SuperCapState {
    Discharge = 0,
    Charge = 1,
    Wait = 2,
    SoftStartProtection = 3,
    OcpProtection = 4,
    OvpBatProtection = 5,
    UvpBatProtection = 6,
    UvpCapProtection = 7,
    OtpProtection = 8,
    #[default]
    Unknown = 255,
}

impl SuperCapState {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Discharge,
            1 => Self::Charge,
            2 => Self::Wait,
            3 => Self::SoftStartProtection,
            4 => Self::OcpProtection,
            5 => Self::OvpBatProtection,
            6 => Self::UvpBatProtection,
            7 => Self::UvpCapProtection,
            8 => Self::OtpProtection,
            _ => Self::Unknown,
        }
    }
}

/// SDO configuration for Super Capacitor task (`TaskTypeId::SuperCap = 0x0D`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuperCapTaskConfig {
    pub connection_lost_write_action: ConnectionLostAction,
    pub can_inst: u8,
    pub chassis_to_cap_id: u32,
    pub cap_to_chassis_id: u32,
}

impl SuperCapTaskConfig {
    pub const PDO_READ_LEN: usize = 7;
    pub const PDO_WRITE_LEN: usize = 4;

    #[inline]
    pub const fn pdo_read_len(&self) -> usize {
        Self::PDO_READ_LEN
    }

    #[inline]
    pub const fn pdo_write_len(&self) -> usize {
        Self::PDO_WRITE_LEN
    }

    pub fn encode_sdo_args(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.connection_lost_write_action.as_u8())?;
        w.write_u8(self.can_inst)?;
        w.write_u32(self.chassis_to_cap_id)?;
        w.write_u32(self.cap_to_chassis_id)?;
        Ok(())
    }

    pub fn decode_sdo_args(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        let action_raw = r.read_u8()?;
        let connection_lost_write_action = ConnectionLostAction::from_u8(action_raw).ok_or(
            PdoError::InvalidParameter("invalid SuperCap connection_lost_write_action"),
        )?;
        Ok(Self {
            connection_lost_write_action,
            can_inst: r.read_u8()?,
            chassis_to_cap_id: r.read_u32()?,
            cap_to_chassis_id: r.read_u32()?,
        })
    }
}

/// Decoded Super Capacitor telemetry (`ReadSuperCap`, 7B TxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SuperCapFeedback {
    pub online: u8,
    pub cap_valid: bool,
    pub cap_status: SuperCapState,
    pub cap_remain_percentage: u8,
    pub chassis_power: u8,
    pub battery_voltage: u8,
    pub chassis_only_power: u8,
}

impl SuperCapFeedback {
    pub const PDO_SIZE: usize = 7;

    pub fn decode_pdo(buf: &[u8], offset: usize) -> Result<Self, PdoError> {
        let mut r = ByteReader::with_offset(buf, offset);
        Ok(Self {
            online: r.read_u8()?,
            cap_valid: r.read_u8()? != 0,
            cap_status: SuperCapState::from_u8(r.read_u8()?),
            cap_remain_percentage: r.read_u8()?,
            chassis_power: r.read_u8()?,
            battery_voltage: r.read_u8()?,
            chassis_only_power: r.read_u8()?,
        })
    }

    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        w.write_u8(self.online)?;
        w.write_u8(u8::from(self.cap_valid))?;
        w.write_u8(self.cap_status as u8)?;
        w.write_u8(self.cap_remain_percentage)?;
        w.write_u8(self.chassis_power)?;
        w.write_u8(self.battery_voltage)?;
        w.write_u8(self.chassis_only_power)?;
        Ok(Self::PDO_SIZE)
    }
}

/// Super Capacitor command (`WriteSuperCap`, 4B RxPDO).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SuperCapCmd {
    pub cap_enable: u8,
    pub do_charge: u8,
    pub max_charge_power: u8,
    pub allow_charge_power: u8,
}

impl SuperCapCmd {
    pub const PDO_SIZE: usize = 4;

    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        w.write_u8(self.cap_enable)?;
        w.write_u8(self.do_charge)?;
        w.write_u8(self.max_charge_power)?;
        w.write_u8(self.allow_charge_power)?;
        Ok(Self::PDO_SIZE)
    }

    pub fn decode_pdo(buf: &[u8], offset: usize) -> Result<Self, PdoError> {
        let mut r = ByteReader::with_offset(buf, offset);
        Ok(Self {
            cap_enable: r.read_u8()?,
            do_charge: r.read_u8()?,
            max_charge_power: r.read_u8()?,
            allow_charge_power: r.read_u8()?,
        })
    }

    pub fn write_init_value(buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        Self::default().encode_pdo(buf, offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ms5837_pmu_supercap_roundtrip() {
        let mut buf = [0u8; 80];

        let ms = Ms5837Frame {
            online: true,
            temperature_c: 24.35,
            pressure_mbar: 1013.2,
        };
        assert_eq!(ms.encode_pdo(&mut buf, 0).unwrap(), 9);
        let dec_ms = Ms5837Frame::decode_pdo(&buf, 0).unwrap();
        assert!(dec_ms.online);
        assert!((dec_ms.temperature_c - 24.35).abs() < 0.01);
        assert!((dec_ms.pressure_mbar - 1013.2).abs() < 0.1);

        let pmu = CanPmuFrame {
            online: true,
            temperature_c: 35.0,
            voltage_v: 24.5,
            current_a: 12.25,
        };
        assert_eq!(pmu.encode_pdo(&mut buf, 10).unwrap(), 7);
        let dec_pmu = CanPmuFrame::decode_pdo(&buf, 10).unwrap();
        assert!(dec_pmu.online);
        assert!((dec_pmu.temperature_c - 35.0).abs() < 0.5);
        assert!((dec_pmu.voltage_v - 24.5).abs() < 0.1);
        assert!((dec_pmu.current_a - 12.25).abs() < 0.1);

        let cap = SuperCapFeedback {
            online: 1,
            cap_valid: true,
            cap_status: SuperCapState::Charge,
            cap_remain_percentage: 87,
            chassis_power: 60,
            battery_voltage: 24,
            chassis_only_power: 45,
        };
        assert_eq!(cap.encode_pdo(&mut buf, 20).unwrap(), 7);
        assert_eq!(SuperCapFeedback::decode_pdo(&buf, 20).unwrap(), cap);
    }
}
