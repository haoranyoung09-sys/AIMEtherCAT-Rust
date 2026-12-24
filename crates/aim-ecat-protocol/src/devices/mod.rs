//! Official AIMEtherCAT peripheral task codecs & SDO argument builders (`#![no_std]` compatible).
//!
//! Covers all 14 active task types from `AIMEtherCAT/EcatV2_Master` and `AIMEtherCAT/TaskEditor`:
//! - `0x01` DJI RC (DR16 / DBUS)
//! - `0x02` LkTech Motor (8 control modes, single & broadcast)
//! - `0x03` HIPNUC IMU (CAN HI92)
//! - `0x04` DSHOT600 ESC
//! - `0x05` DJI Motor (M3508 / GM6020 / M2006, onboard Current/Speed/Position PID)
//! - `0x06` OnBoard PWM (4-ch)
//! - `0x07` External PWM (16-ch UART servo controller)
//! - `0x08` MS5837-30BA I2C depth/pressure sensor
//! - `0x0A` CAN PMU (UAVCAN power monitor)
//! - `0x0B` SBUS RC (16-ch)
//! - `0x0C` DM (Damiao) Motor (MIT / Position+Speed / Speed)
//! - `0x0D` Super Capacitor (CAN)
//! - `0x0E` VT13 RC (image-transmission remote)
//! - `0x0F` DD (Direct Drive) Motor

pub mod damiao;
pub mod dd_motor;
pub mod dji;
pub mod imu;
pub mod lk_motor;
pub mod pwm;
pub mod rc;
pub mod sensors;

use crate::io::{ByteReader, ByteWriter};
use crate::pdo::{ConnectionLostAction, PdoError};

/// Official AIMEtherCAT Task / App Type ID (`aim::ecat::task::*_APP_ID`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TaskTypeId {
    DjiRc = 0x01,
    LkMotor = 0x02,
    HipnucImuCan = 0x03,
    Dshot = 0x04,
    DjiMotor = 0x05,
    OnBoardPwm = 0x06,
    ExternalPwm = 0x07,
    Ms5837 = 0x08,
    Adc = 0x09,
    CanPmu = 0x0A,
    SbusRc = 0x0B,
    DmMotor = 0x0C,
    SuperCap = 0x0D,
    Vt13Rc = 0x0E,
    DdMotor = 0x0F,
}

impl TaskTypeId {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x01 => Some(Self::DjiRc),
            0x02 => Some(Self::LkMotor),
            0x03 => Some(Self::HipnucImuCan),
            0x04 => Some(Self::Dshot),
            0x05 => Some(Self::DjiMotor),
            0x06 => Some(Self::OnBoardPwm),
            0x07 => Some(Self::ExternalPwm),
            0x08 => Some(Self::Ms5837),
            0x09 => Some(Self::Adc),
            0x0A => Some(Self::CanPmu),
            0x0B => Some(Self::SbusRc),
            0x0C => Some(Self::DmMotor),
            0x0D => Some(Self::SuperCap),
            0x0E => Some(Self::Vt13Rc),
            0x0F => Some(Self::DdMotor),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::DjiRc => "DJIRC",
            Self::LkMotor => "LK_MOTOR",
            Self::HipnucImuCan => "HIPNUC_IMU",
            Self::Dshot => "DSHOT",
            Self::DjiMotor => "DJI_MOTOR",
            Self::OnBoardPwm => "ONBOARD_PWM",
            Self::ExternalPwm => "EXTERNAL_PWM",
            Self::Ms5837 => "MS5837_30BA",
            Self::Adc => "ADC",
            Self::CanPmu => "PMU_CAN",
            Self::SbusRc => "SBUSRC",
            Self::DmMotor => "DM_MOTOR",
            Self::SuperCap => "SUPER_CAP",
            Self::Vt13Rc => "VT13_RC",
            Self::DdMotor => "DD_MOTOR",
        }
    }
}

/// Strongly typed `no_std` task definition covering all 14 active AIMEtherCAT tasks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TaskKind {
    DjiRc,
    LkMotor(lk_motor::LkMotorTaskConfig),
    HipnucImuCan(imu::HipnucImuTaskConfig),
    Dshot(pwm::DshotTaskConfig),
    DjiMotor(dji::DjiMotorTaskConfig),
    OnBoardPwm(pwm::OnBoardPwmTaskConfig),
    ExternalPwm(pwm::ExternalPwmTaskConfig),
    Ms5837(sensors::Ms5837TaskConfig),
    CanPmu,
    SbusRc,
    DmMotor(damiao::DmMotorTaskConfig),
    SuperCap(sensors::SuperCapTaskConfig),
    Vt13Rc,
    DdMotor(dd_motor::DdMotorTaskConfig),
}

impl TaskKind {
    #[inline]
    pub const fn type_id(&self) -> TaskTypeId {
        match self {
            Self::DjiRc => TaskTypeId::DjiRc,
            Self::LkMotor(_) => TaskTypeId::LkMotor,
            Self::HipnucImuCan(_) => TaskTypeId::HipnucImuCan,
            Self::Dshot(_) => TaskTypeId::Dshot,
            Self::DjiMotor(_) => TaskTypeId::DjiMotor,
            Self::OnBoardPwm(_) => TaskTypeId::OnBoardPwm,
            Self::ExternalPwm(_) => TaskTypeId::ExternalPwm,
            Self::Ms5837(_) => TaskTypeId::Ms5837,
            Self::CanPmu => TaskTypeId::CanPmu,
            Self::SbusRc => TaskTypeId::SbusRc,
            Self::DmMotor(_) => TaskTypeId::DmMotor,
            Self::SuperCap(_) => TaskTypeId::SuperCap,
            Self::Vt13Rc => TaskTypeId::Vt13Rc,
            Self::DdMotor(_) => TaskTypeId::DdMotor,
        }
    }

    #[inline]
    pub fn has_read(&self) -> bool {
        self.pdo_read_len() > 0
    }

    #[inline]
    pub fn has_write(&self) -> bool {
        self.pdo_write_len() > 0
    }

    #[inline]
    pub fn pdo_read_len(&self) -> usize {
        match self {
            Self::DjiRc => rc::DjiRcFrame::PDO_SIZE,
            Self::LkMotor(c) => c.pdo_read_len(),
            Self::HipnucImuCan(c) => c.pdo_read_len(),
            Self::Dshot(_) | Self::OnBoardPwm(_) | Self::ExternalPwm(_) => 0,
            Self::DjiMotor(c) => c.pdo_read_len(),
            Self::Ms5837(c) => c.pdo_read_len(),
            Self::CanPmu => sensors::CanPmuFrame::PDO_SIZE,
            Self::SbusRc => rc::SbusRcFrame::PDO_SIZE,
            Self::DmMotor(c) => c.pdo_read_len(),
            Self::SuperCap(c) => c.pdo_read_len(),
            Self::Vt13Rc => rc::Vt13RcFrame::PDO_SIZE,
            Self::DdMotor(c) => c.pdo_read_len(),
        }
    }

    #[inline]
    pub fn pdo_write_len(&self) -> usize {
        match self {
            Self::DjiRc
            | Self::HipnucImuCan(_)
            | Self::Ms5837(_)
            | Self::CanPmu
            | Self::SbusRc
            | Self::Vt13Rc => 0,
            Self::LkMotor(c) => c.pdo_write_len(),
            Self::Dshot(c) => c.pdo_write_len(),
            Self::DjiMotor(c) => c.pdo_write_len(),
            Self::OnBoardPwm(c) => c.pdo_write_len(),
            Self::ExternalPwm(c) => c.pdo_write_len(),
            Self::DmMotor(c) => c.pdo_write_len(),
            Self::SuperCap(c) => c.pdo_write_len(),
            Self::DdMotor(c) => c.pdo_write_len(),
        }
    }

    #[inline]
    pub const fn connection_lost_write_action(&self) -> ConnectionLostAction {
        match self {
            Self::LkMotor(c) => c.connection_lost_write_action,
            Self::Dshot(c) => c.connection_lost_write_action,
            Self::DjiMotor(c) => c.connection_lost_write_action,
            Self::OnBoardPwm(c) => c.connection_lost_write_action,
            Self::ExternalPwm(c) => c.connection_lost_write_action,
            Self::DmMotor(c) => c.connection_lost_write_action,
            Self::SuperCap(c) => c.connection_lost_write_action,
            Self::DdMotor(c) => c.connection_lost_write_action,
            Self::DjiRc
            | Self::HipnucImuCan(_)
            | Self::Ms5837(_)
            | Self::CanPmu
            | Self::SbusRc
            | Self::Vt13Rc => ConnectionLostAction::None,
        }
    }

    /// Encode this task's SDO argument slice (including leading `task_type: u8` byte).
    pub fn encode_sdo_entry(&self, w: &mut ByteWriter<'_>) -> Result<(), PdoError> {
        w.write_u8(self.type_id() as u8)?;
        match self {
            Self::DjiRc | Self::CanPmu | Self::SbusRc | Self::Vt13Rc => Ok(()),
            Self::LkMotor(c) => c.encode_sdo_args(w),
            Self::HipnucImuCan(c) => c.encode_sdo_args(w),
            Self::Dshot(c) => c.encode_sdo_args(w),
            Self::DjiMotor(c) => c.encode_sdo_args(w),
            Self::OnBoardPwm(c) => c.encode_sdo_args(w),
            Self::ExternalPwm(c) => c.encode_sdo_args(w),
            Self::Ms5837(c) => c.encode_sdo_args(w),
            Self::DmMotor(c) => c.encode_sdo_args(w),
            Self::SuperCap(c) => c.encode_sdo_args(w),
            Self::DdMotor(c) => c.encode_sdo_args(w),
        }
    }

    /// Decode a task's SDO argument slice (including leading `task_type: u8` byte) on slave firmware.
    pub fn decode_sdo_entry(r: &mut ByteReader<'_>) -> Result<Self, PdoError> {
        let type_raw = r.read_u8()?;
        let type_id = TaskTypeId::from_u8(type_raw).ok_or(PdoError::UnknownTaskType(type_raw))?;
        match type_id {
            TaskTypeId::DjiRc => Ok(Self::DjiRc),
            TaskTypeId::LkMotor => Ok(Self::LkMotor(lk_motor::LkMotorTaskConfig::decode_sdo_args(
                r,
            )?)),
            TaskTypeId::HipnucImuCan => Ok(Self::HipnucImuCan(
                imu::HipnucImuTaskConfig::decode_sdo_args(r)?,
            )),
            TaskTypeId::Dshot => Ok(Self::Dshot(pwm::DshotTaskConfig::decode_sdo_args(r)?)),
            TaskTypeId::DjiMotor => {
                Ok(Self::DjiMotor(dji::DjiMotorTaskConfig::decode_sdo_args(r)?))
            }
            TaskTypeId::OnBoardPwm => Ok(Self::OnBoardPwm(
                pwm::OnBoardPwmTaskConfig::decode_sdo_args(r)?,
            )),
            TaskTypeId::ExternalPwm => Ok(Self::ExternalPwm(
                pwm::ExternalPwmTaskConfig::decode_sdo_args(r)?,
            )),
            TaskTypeId::Ms5837 => Ok(Self::Ms5837(sensors::Ms5837TaskConfig::decode_sdo_args(r)?)),
            TaskTypeId::Adc => Err(PdoError::InvalidParameter("ADC task (0x09) is disabled")),
            TaskTypeId::CanPmu => Ok(Self::CanPmu),
            TaskTypeId::SbusRc => Ok(Self::SbusRc),
            TaskTypeId::DmMotor => Ok(Self::DmMotor(damiao::DmMotorTaskConfig::decode_sdo_args(
                r,
            )?)),
            TaskTypeId::SuperCap => Ok(Self::SuperCap(
                sensors::SuperCapTaskConfig::decode_sdo_args(r)?,
            )),
            TaskTypeId::Vt13Rc => Ok(Self::Vt13Rc),
            TaskTypeId::DdMotor => Ok(Self::DdMotor(dd_motor::DdMotorTaskConfig::decode_sdo_args(
                r,
            )?)),
        }
    }

    /// Write safe initial/reset command bytes into `master_to_slave_buf` at `pdowrite_offset`.
    pub fn write_init_value(&self, buf: &mut [u8], offset: usize) -> Result<usize, PdoError> {
        match self {
            Self::DjiRc
            | Self::HipnucImuCan(_)
            | Self::Ms5837(_)
            | Self::CanPmu
            | Self::SbusRc
            | Self::Vt13Rc => Ok(0),
            Self::LkMotor(c) => lk_motor::LkMotorCmd::write_init_value(buf, offset, c.control_type),
            Self::Dshot(c) => pwm::DshotCmd::write_init_value(buf, offset, c.init_value),
            Self::DjiMotor(c) => {
                dji::DjiMotorGroupCmd::write_init_value(buf, offset, c.enabled_mask())
            }
            Self::OnBoardPwm(c) => pwm::OnBoardPwmCmd::write_init_value(buf, offset, c.init_value),
            Self::ExternalPwm(c) => {
                pwm::ExternalPwmCmd::write_init_value(buf, offset, c.channel_num, c.init_value)
            }
            Self::DmMotor(c) => damiao::DmMotorCmd::write_init_value(buf, offset, c.control_type),
            Self::SuperCap(_) => sensors::SuperCapCmd::write_init_value(buf, offset),
            Self::DdMotor(c) => {
                dd_motor::DdMotorGroupCmd::write_init_value(buf, offset, c.enabled_mask())
            }
        }
    }

    /// Decode this task's telemetry from `slave_to_master_buf` at `pdoread_offset`.
    pub fn decode_feedback(
        &self,
        buf: &[u8],
        offset: usize,
    ) -> Result<Option<TaskFeedback>, PdoError> {
        Ok(match self {
            Self::DjiRc => Some(TaskFeedback::DjiRc(rc::DjiRcFrame::decode_pdo(
                buf, offset,
            )?)),
            Self::LkMotor(c) => Some(TaskFeedback::LkMotor(if c.control_type.is_broadcast() {
                lk_motor::LkMotorFeedback::Multi(lk_motor::LkMultiFeedback::decode_pdo(
                    buf, offset,
                )?)
            } else {
                lk_motor::LkMotorFeedback::Single(lk_motor::LkSingleFeedback::decode_pdo(
                    buf, offset,
                )?)
            })),
            Self::HipnucImuCan(_) => Some(TaskFeedback::HipnucImu(imu::ImuFrame::decode_pdo(
                buf, offset,
            )?)),
            Self::DjiMotor(c) => Some(TaskFeedback::DjiMotor(
                dji::DjiMotorGroupFeedback::decode_pdo(buf, offset, c.enabled_mask())?,
            )),
            Self::Ms5837(_) => Some(TaskFeedback::Ms5837(sensors::Ms5837Frame::decode_pdo(
                buf, offset,
            )?)),
            Self::CanPmu => Some(TaskFeedback::CanPmu(sensors::CanPmuFrame::decode_pdo(
                buf, offset,
            )?)),
            Self::SbusRc => Some(TaskFeedback::SbusRc(rc::SbusRcFrame::decode_pdo(
                buf, offset,
            )?)),
            Self::DmMotor(c) => Some(TaskFeedback::DmMotor(damiao::DamiaoFeedback::decode_pdo(
                buf, offset, &c.limits,
            )?)),
            Self::SuperCap(_) => Some(TaskFeedback::SuperCap(
                sensors::SuperCapFeedback::decode_pdo(buf, offset)?,
            )),
            Self::Vt13Rc => Some(TaskFeedback::Vt13Rc(rc::Vt13RcFrame::decode_pdo(
                buf, offset,
            )?)),
            Self::DdMotor(c) => Some(TaskFeedback::DdMotor(
                dd_motor::DdMotorGroupFeedback::decode_pdo(buf, offset, c.enabled_mask())?,
            )),
            Self::Dshot(_) | Self::OnBoardPwm(_) | Self::ExternalPwm(_) => None,
        })
    }

    /// Return zeroed/empty telemetry used when `connection_lost_read_action == ResetToDefault`.
    pub fn empty_feedback(&self) -> Option<TaskFeedback> {
        match self {
            Self::DjiRc => Some(TaskFeedback::DjiRc(rc::DjiRcFrame::default())),
            Self::LkMotor(c) => Some(TaskFeedback::LkMotor(if c.control_type.is_broadcast() {
                lk_motor::LkMotorFeedback::Multi(lk_motor::LkMultiFeedback::default())
            } else {
                lk_motor::LkMotorFeedback::Single(lk_motor::LkSingleFeedback::default())
            })),
            Self::HipnucImuCan(_) => Some(TaskFeedback::HipnucImu(imu::ImuFrame::empty())),
            Self::DjiMotor(_) => {
                Some(TaskFeedback::DjiMotor(dji::DjiMotorGroupFeedback::default()))
            }
            Self::Ms5837(_) => Some(TaskFeedback::Ms5837(sensors::Ms5837Frame::default())),
            Self::CanPmu => Some(TaskFeedback::CanPmu(sensors::CanPmuFrame::default())),
            Self::SbusRc => Some(TaskFeedback::SbusRc(rc::SbusRcFrame::default())),
            Self::DmMotor(_) => Some(TaskFeedback::DmMotor(damiao::DamiaoFeedback::default())),
            Self::SuperCap(_) => Some(TaskFeedback::SuperCap(sensors::SuperCapFeedback::default())),
            Self::Vt13Rc => Some(TaskFeedback::Vt13Rc(rc::Vt13RcFrame::default())),
            Self::DdMotor(_) => Some(TaskFeedback::DdMotor(
                dd_motor::DdMotorGroupFeedback::default(),
            )),
            Self::Dshot(_) | Self::OnBoardPwm(_) | Self::ExternalPwm(_) => None,
        }
    }

    /// Encode a typed command into `master_to_slave_buf` at `pdowrite_offset`.
    ///
    /// Enforces strict mode/channel compatibility against the task's configured PDO slice
    /// so mismatched command variants can never overwrite adjacent tasks in the RxPDO buffer.
    pub fn encode_command(
        &self,
        cmd: &TaskCommand,
        buf: &mut [u8],
        offset: usize,
    ) -> Result<usize, PdoError> {
        match (self, cmd) {
            (Self::DjiMotor(cfg), TaskCommand::DjiMotor(c)) => {
                c.encode_pdo(buf, offset, cfg.enabled_mask())
            }
            (Self::DmMotor(cfg), TaskCommand::DmMotor(c)) => {
                if c.control_type() != cfg.control_type {
                    return Err(PdoError::InvalidParameter(
                        "DM motor command control_type does not match task config",
                    ));
                }
                c.encode_pdo(buf, offset, &cfg.limits)
            }
            (Self::LkMotor(cfg), TaskCommand::LkMotor(c)) => {
                if c.control_type() != cfg.control_type {
                    return Err(PdoError::InvalidParameter(
                        "LK motor command control_type does not match task config",
                    ));
                }
                c.encode_pdo(buf, offset)
            }
            (Self::DdMotor(cfg), TaskCommand::DdMotor(c)) => {
                c.encode_pdo(buf, offset, cfg.enabled_mask())
            }
            (Self::Dshot(_), TaskCommand::Dshot(c)) => c.encode_pdo(buf, offset),
            (Self::OnBoardPwm(_), TaskCommand::OnBoardPwm(c)) => c.encode_pdo(buf, offset),
            (Self::ExternalPwm(cfg), TaskCommand::ExternalPwm(c)) => {
                if c.channel_num > cfg.channel_num
                    || usize::from(cfg.channel_num) > pwm::MAX_EXTERNAL_PWM_CHANNELS
                {
                    return Err(PdoError::InvalidParameter(
                        "ExternalPwm command channel_num exceeds configured channels",
                    ));
                }
                c.encode_pdo(buf, offset)
            }
            (Self::SuperCap(_), TaskCommand::SuperCap(c)) => c.encode_pdo(buf, offset),
            _ => Err(PdoError::InvalidParameter(
                "task command variant does not match task kind",
            )),
        }
    }
}

/// Decoded telemetry snapshot for any readable AIMEtherCAT task.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TaskFeedback {
    DjiRc(rc::DjiRcFrame),
    LkMotor(lk_motor::LkMotorFeedback),
    HipnucImu(imu::ImuFrame),
    DjiMotor(dji::DjiMotorGroupFeedback),
    Ms5837(sensors::Ms5837Frame),
    CanPmu(sensors::CanPmuFrame),
    SbusRc(rc::SbusRcFrame),
    DmMotor(damiao::DamiaoFeedback),
    SuperCap(sensors::SuperCapFeedback),
    Vt13Rc(rc::Vt13RcFrame),
    DdMotor(dd_motor::DdMotorGroupFeedback),
}

/// Command payload for any writable AIMEtherCAT task.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TaskCommand {
    LkMotor(lk_motor::LkMotorCmd),
    Dshot(pwm::DshotCmd),
    DjiMotor(dji::DjiMotorGroupCmd),
    OnBoardPwm(pwm::OnBoardPwmCmd),
    ExternalPwm(pwm::ExternalPwmCmd),
    DmMotor(damiao::DmMotorCmd),
    SuperCap(sensors::SuperCapCmd),
    DdMotor(dd_motor::DdMotorGroupCmd),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_14_task_kinds_sdo_encode_decode_roundtrip() {
        let tasks = [
            TaskKind::DjiRc,
            TaskKind::LkMotor(lk_motor::LkMotorTaskConfig {
                connection_lost_write_action: ConnectionLostAction::ResetToDefault,
                control_period: 1,
                control_type: lk_motor::LkControlType::SpeedWithTorqueLimit,
                can_packet_id: Some(0x141),
                can_inst: 1,
            }),
            TaskKind::LkMotor(lk_motor::LkMotorTaskConfig {
                connection_lost_write_action: ConnectionLostAction::KeepLast,
                control_period: 2,
                control_type: lk_motor::LkControlType::BroadcastCurrent,
                can_packet_id: None,
                can_inst: 2,
            }),
            TaskKind::HipnucImuCan(imu::HipnucImuTaskConfig {
                can_inst: 1,
                packet1_id: 0x181,
                packet2_id: 0x281,
                packet3_id: 0x381,
            }),
            TaskKind::Dshot(pwm::DshotTaskConfig {
                connection_lost_write_action: ConnectionLostAction::ResetToDefault,
                dshot_id: 1,
                init_value: 0,
            }),
            TaskKind::DjiMotor(dji::DjiMotorTaskConfig {
                connection_lost_write_action: ConnectionLostAction::ResetToDefault,
                control_period: 1,
                can_packet_id: 0x200,
                can_inst: 1,
                motors: [
                    dji::DjiMotorSlotConfig {
                        can_id: 0x201,
                        control_type: dji::DjiControlType::SingleRoundPosition,
                        speed_pid: Some(dji::PidParams {
                            kp: 12.0,
                            ki: 0.2,
                            kd: 0.0,
                            max_out: 16000.0,
                            max_iout: 2000.0,
                        }),
                        angle_pid: Some(dji::PidParams {
                            kp: 0.5,
                            ki: 0.0,
                            kd: 0.1,
                            max_out: 3000.0,
                            max_iout: 0.0,
                        }),
                    },
                    dji::DjiMotorSlotConfig::default(),
                    dji::DjiMotorSlotConfig::default(),
                    dji::DjiMotorSlotConfig::default(),
                ],
            }),
            TaskKind::OnBoardPwm(pwm::OnBoardPwmTaskConfig {
                connection_lost_write_action: ConnectionLostAction::ResetToDefault,
                port_id: 1,
                pwm_period: 20000,
                init_value: 1500,
            }),
            TaskKind::ExternalPwm(pwm::ExternalPwmTaskConfig {
                connection_lost_write_action: ConnectionLostAction::KeepLast,
                uart_id: 3,
                pwm_period: 20000,
                channel_num: 8,
                init_value: 1500,
            }),
            TaskKind::Ms5837(sensors::Ms5837TaskConfig {
                i2c_id: 1,
                osr_id: sensors::Ms5837Osr::Osr4096,
            }),
            TaskKind::CanPmu,
            TaskKind::SbusRc,
            TaskKind::DmMotor(damiao::DmMotorTaskConfig {
                connection_lost_write_action: ConnectionLostAction::ResetToDefault,
                control_period: 1,
                can_id: 0x01,
                master_id: 0x11,
                can_inst: 1,
                control_type: damiao::DmControlType::Mit,
                limits: damiao::DamiaoLimits::default(),
            }),
            TaskKind::SuperCap(sensors::SuperCapTaskConfig {
                connection_lost_write_action: ConnectionLostAction::ResetToDefault,
                can_inst: 1,
                chassis_to_cap_id: 0x210,
                cap_to_chassis_id: 0x211,
            }),
            TaskKind::Vt13Rc,
            TaskKind::DdMotor(dd_motor::DdMotorTaskConfig {
                can_baudrate: 1,
                connection_lost_write_action: ConnectionLostAction::ResetToDefault,
                control_period: 1,
                can_packet_id: 0x32,
                can_inst: 2,
                motors: [
                    dd_motor::DdMotorSlotConfig {
                        can_id: 0x97,
                        control_type: 2,
                    },
                    dd_motor::DdMotorSlotConfig::default(),
                    dd_motor::DdMotorSlotConfig::default(),
                    dd_motor::DdMotorSlotConfig::default(),
                ],
            }),
        ];

        let mut buf = [0u8; 512];
        let mut w = ByteWriter::new(&mut buf);
        for task in &tasks {
            task.encode_sdo_entry(&mut w).unwrap();
        }
        let encoded_len = w.offset();

        let mut r = ByteReader::new(&buf[..encoded_len]);
        for expected in &tasks {
            let decoded = TaskKind::decode_sdo_entry(&mut r).unwrap();
            assert_eq!(&decoded, expected);
        }
        assert_eq!(r.remaining(), 0);
    }
}
