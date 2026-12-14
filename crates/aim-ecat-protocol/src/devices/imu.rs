//! HIPNUC IMU (CAN) task (`0x03`, HI92 protocol) codec & SDO serializer.
//!
//! Aligned with `EcatV2_Master/src/soem_wrapper/src/tasks/hipnuc_imu_can.cpp`
//! and `TaskEditor/src/utils/generate-module-def.js`.

use crate::io::{ByteReader, ByteWriter};
use crate::pdo::PdoError;

/// Complete SDO configuration for a HIPNUC IMU CAN task (`TaskTypeId::HipnucImuCan = 0x03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HipnucImuTaskConfig {
    pub can_inst: u8,
    pub packet1_id: u32,
    pub packet2_id: u32,
    pub packet3_id: u32,
}

impl HipnucImuTaskConfig {
    /// TxPDO reservation in `slave_to_master_buf` (`8 + 8 + 5 = 21` bytes per `TaskEditor`).
    pub const PDO_READ_LEN: usize = 21;

    #[inline]
    pub const fn pdo_read_len(&self) -> usize {
        Self::PDO_READ_LEN
    }

    #[inline]
    pub const fn pdo_write_len(&self) -> usize {
        0
    }

    /// Serialize SDO arguments (excluding leading `task_type` byte) matching `hipnuc_imu_can.cpp`.
    pub fn encode_sdo_args(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.can_inst)?;
        w.write_u32(self.packet1_id)?;
        w.write_u32(self.packet2_id)?;
        w.write_u32(self.packet3_id)?;
        Ok(())
    }

    /// Deserialize SDO arguments (excluding leading `task_type` byte) on slave firmware.
    pub fn decode_sdo_args(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        Ok(Self {
            can_inst: r.read_u8()?,
            packet1_id: r.read_u32()?,
            packet2_id: r.read_u32()?,
            packet3_id: r.read_u32()?,
        })
    }
}

/// IMU attitude and inertial measurement sample (HIPNUC HI92 protocol).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuFrame {
    /// Quaternion `[w, x, y, z]` (scaled by `0.0001`).
    pub quat: [f32; 4],
    /// Linear acceleration `[ax, ay, az]` (scaled by `0.0048828`).
    pub accel: [f32; 3],
    /// Angular velocity `[gx, gy, gz]` (scaled by `0.001`).
    pub gyro: [f32; 3],
}

impl Default for ImuFrame {
    fn default() -> Self {
        Self::empty()
    }
}

impl ImuFrame {
    pub const PDO_SIZE: usize = 21;
    pub const QUAT_SCALE: f32 = 0.0001;
    pub const ACCEL_SCALE: f32 = 0.0048828;
    pub const GYRO_SCALE: f32 = 0.001;

    /// Empty/identity IMU frame matching `HIPNUC_IMU_CAN::publish_empty_message`.
    pub const fn empty() -> Self {
        Self {
            quat: [1.0, 0.0, 0.0, 0.0],
            accel: [0.0; 3],
            gyro: [0.0; 3],
        }
    }

    /// Decode from AIMEtherCAT packed TxPDO (`10 * i16` little-endian + 1 reserved byte = 21 bytes).
    pub fn decode_pdo(buf: &[u8], offset: usize) -> Result<Self, PdoError> {
        if buf.len() < offset + Self::PDO_SIZE {
            return Err(PdoError::BufferTooShort {
                expected: offset + Self::PDO_SIZE,
                actual: buf.len(),
            });
        }
        let mut r = ByteReader::with_offset(buf, offset);
        let qw = r.read_i16()? as f32 * Self::QUAT_SCALE;
        let qx = r.read_i16()? as f32 * Self::QUAT_SCALE;
        let qy = r.read_i16()? as f32 * Self::QUAT_SCALE;
        let qz = r.read_i16()? as f32 * Self::QUAT_SCALE;

        let ax = r.read_i16()? as f32 * Self::ACCEL_SCALE;
        let ay = r.read_i16()? as f32 * Self::ACCEL_SCALE;
        let az = r.read_i16()? as f32 * Self::ACCEL_SCALE;

        let gx = r.read_i16()? as f32 * Self::GYRO_SCALE;
        let gy = r.read_i16()? as f32 * Self::GYRO_SCALE;
        let gz = r.read_i16()? as f32 * Self::GYRO_SCALE;

        Ok(Self {
            quat: [qw, qx, qy, qz],
            accel: [ax, ay, az],
            gyro: [gx, gy, gz],
        })
    }

    /// Encode into AIMEtherCAT packed TxPDO (21 bytes).
    pub fn encode_pdo(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        let mut w = ByteWriter::with_offset(buf, offset);
        for q in self.quat {
            w.write_i16((q / Self::QUAT_SCALE) as i16)?;
        }
        for a in self.accel {
            w.write_i16((a / Self::ACCEL_SCALE) as i16)?;
        }
        for g in self.gyro {
            w.write_i16((g / Self::GYRO_SCALE) as i16)?;
        }
        w.write_u8(0)?; // trailing byte of the 21-byte slot
        Ok(Self::PDO_SIZE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hipnuc_imu_pdo_roundtrip() {
        let frame = ImuFrame {
            quat: [1.0, 0.0, 0.0, 0.0],
            accel: [0.0, 0.0, 9.81],
            gyro: [0.1, -0.2, 0.3],
        };
        let mut buf = [0u8; 80];
        assert_eq!(frame.encode_pdo(&mut buf, 4).unwrap(), 21);
        let decoded = ImuFrame::decode_pdo(&buf, 4).unwrap();
        assert!((decoded.quat[0] - 1.0).abs() < 0.001);
        assert!((decoded.accel[2] - 9.81).abs() < 0.01);
        assert!((decoded.gyro[1] - (-0.2)).abs() < 0.002);
    }
}
