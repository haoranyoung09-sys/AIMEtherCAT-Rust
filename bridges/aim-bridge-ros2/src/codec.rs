//! Bidirectional conversion between `aim-ecat-protocol` task telemetry/commands
//! and canonical ROS 2 `custom_msgs` / `sensor_msgs` / `std_msgs` payloads.

use aim_ecat_protocol::devices::damiao::{DamiaoMitCmd, DmControlType, DmMotorCmd};
use aim_ecat_protocol::devices::dd_motor::{DdMotorCmd, DdMotorGroupCmd};
use aim_ecat_protocol::devices::dji::{DjiMotorCmd, DjiMotorGroupCmd};
use aim_ecat_protocol::devices::lk_motor::{LkControlType, LkMotorCmd, LkMotorFeedback};
use aim_ecat_protocol::devices::pwm::{
    DshotCmd, ExternalPwmCmd, MAX_EXTERNAL_PWM_CHANNELS, OnBoardPwmCmd,
};
use aim_ecat_protocol::devices::sensors::SuperCapCmd;
use aim_ecat_protocol::devices::{TaskCommand, TaskFeedback, TaskKind};
use serde::{Deserialize, Serialize};

use crate::router::BridgeError;

/// Canonical ROS 2 telemetry payload published from `ecat-daemon` -> ROS 2 bridge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "msg_type", content = "data")]
pub enum Ros2ReadPayload {
    #[serde(rename = "std_msgs/msg/Float32")]
    Float32 { data: f32 },

    #[serde(rename = "sensor_msgs/msg/Imu")]
    Imu {
        frame_id: String,
        /// Quaternion `[w, x, y, z]`.
        orientation_wxyz: [f32; 4],
        /// Linear acceleration `[ax, ay, az]` (m/s^2).
        linear_acceleration: [f32; 3],
        /// Angular velocity `[gx, gy, gz]` (rad/s).
        angular_velocity: [f32; 3],
    },

    #[serde(rename = "custom_msgs/msg/ReadDJIRC")]
    ReadDjiRc {
        online: u8,
        right_x: f32,
        right_y: f32,
        left_x: f32,
        left_y: f32,
        dial: f32,
        right_switch: u8,
        left_switch: u8,
        mouse_x: i16,
        mouse_y: i16,
        mouse_left: u8,
        mouse_right: u8,
        key: u16,
    },

    #[serde(rename = "custom_msgs/msg/ReadVT13RC")]
    ReadVt13Rc {
        online: u8,
        right_x: f32,
        right_y: f32,
        left_x: f32,
        left_y: f32,
        dial: f32,
        gear_switching: u8,
        pause_button: u8,
        left_custom_button: u8,
        right_custom_button: u8,
        trigger_button: u8,
        mouse_x: i16,
        mouse_y: i16,
        mouse_z: i16,
        mouse_left: u8,
        mouse_mid: u8,
        mouse_right: u8,
        key: u16,
    },

    #[serde(rename = "custom_msgs/msg/ReadSBUSRC")]
    ReadSbusRc {
        online: u8,
        channels: [u16; 16],
        ch17: bool,
        ch18: bool,
        fail_safe: bool,
        frame_lost: bool,
    },

    #[serde(rename = "custom_msgs/msg/ReadSuperCap")]
    ReadSuperCap {
        online: u8,
        cap_valid: bool,
        cap_status: u8,
        cap_remain_percentage: u8,
        chassis_power: u8,
        battery_voltage: u8,
        chassis_only_power: u8,
    },

    #[serde(rename = "custom_msgs/msg/ReadMS5837BA30")]
    ReadMs5837 {
        online: bool,
        temperature: f64,
        pressure: f64,
    },

    #[serde(rename = "custom_msgs/msg/ReadCANPMU")]
    ReadCanPmu {
        online: bool,
        temperature: f32,
        voltage: f32,
        current: f32,
    },

    #[serde(rename = "custom_msgs/msg/ReadDJIMotor")]
    ReadDjiMotor {
        online: [u8; 4],
        ecd: [u16; 4],
        rpm: [i16; 4],
        current: [i16; 4],
        temperature: [u8; 4],
        error_code: [u8; 4],
    },

    #[serde(rename = "custom_msgs/msg/ReadDmMotor")]
    ReadDmMotor {
        motor_id: u8,
        online: u8,
        state: u8,
        position: f32,
        velocity: f32,
        torque: f32,
        t_mos: u8,
        t_rotor: u8,
    },

    #[serde(rename = "custom_msgs/msg/ReadDDMotor")]
    ReadDdMotor {
        online: [u8; 4],
        ecd: [u16; 4],
        rpm: [i16; 4],
        current: [i16; 4],
        mode: [u8; 4],
        error_code: [u8; 4],
    },

    #[serde(rename = "custom_msgs/msg/ReadLkMotor")]
    ReadLkMotor {
        online: u8,
        enabled: u8,
        current: i16,
        speed: i16,
        encoder: u16,
        temperature: u8,
    },

    #[serde(rename = "custom_msgs/msg/ReadLkMotorMulti")]
    ReadLkMotorMulti {
        online: [u8; 4],
        current: [i16; 4],
        speed: [i16; 4],
        encoder: [u16; 4],
        temperature: [u8; 4],
    },
}

/// Canonical ROS 2 actuator command payload sent from ROS 2 bridge -> `ecat-daemon`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "msg_type", content = "data")]
pub enum Ros2WritePayload {
    #[serde(rename = "custom_msgs/msg/WriteDJIMotor")]
    WriteDjiMotor { enable: [u8; 4], cmd: [i16; 4] },

    #[serde(rename = "custom_msgs/msg/WriteDmMotorMit")]
    WriteDmMotorMit {
        enable: u8,
        position: f32,
        velocity: f32,
        kp: f32,
        kd: f32,
        torque: f32,
    },

    #[serde(rename = "custom_msgs/msg/WriteDmMotorPosSpeed")]
    WriteDmMotorPosSpeed {
        enable: u8,
        position: f32,
        speed: f32,
    },

    #[serde(rename = "custom_msgs/msg/WriteDmMotorSpeed")]
    WriteDmMotorSpeed { enable: u8, speed: f32 },

    #[serde(rename = "custom_msgs/msg/WriteDDMotor")]
    WriteDdMotor { enable: [u8; 4], cmd: [i16; 4] },

    #[serde(rename = "custom_msgs/msg/WriteLkMotorCurrent")]
    WriteLkMotorCurrent { enable: u8, torque: i16 },

    #[serde(rename = "custom_msgs/msg/WriteLkMotorSpeed")]
    WriteLkMotorSpeed {
        enable: u8,
        torque_limit: i16,
        speed: i32,
    },

    #[serde(rename = "custom_msgs/msg/WriteLkMotorPos")]
    WriteLkMotorPos { enable: u8, angle: i32 },

    #[serde(rename = "custom_msgs/msg/WriteLkMotorPosSpeed")]
    WriteLkMotorPosSpeed {
        enable: u8,
        speed_limit: u16,
        angle: i32,
    },

    #[serde(rename = "custom_msgs/msg/WriteLkMotorSinglePos")]
    WriteLkMotorSinglePos {
        enable: u8,
        direction: u8,
        angle: u32,
    },

    #[serde(rename = "custom_msgs/msg/WriteLkMotorSinglePosSpeed")]
    WriteLkMotorSinglePosSpeed {
        enable: u8,
        direction: u8,
        speed_limit: u16,
        angle: u32,
    },

    #[serde(rename = "custom_msgs/msg/WriteLkMotorMultiCurrent")]
    WriteLkMotorMultiCurrent { currents: [i16; 4] },

    #[serde(rename = "custom_msgs/msg/WriteSuperCap")]
    WriteSuperCap {
        cap_enable: u8,
        do_charge: u8,
        max_charge_power: u8,
        allow_charge_power: u8,
    },

    #[serde(rename = "custom_msgs/msg/WriteDSHOT")]
    WriteDshot { channels: [u16; 4] },

    #[serde(rename = "custom_msgs/msg/WriteOnBoardPWM")]
    WriteOnBoardPwm { channels: [u16; 4] },

    #[serde(rename = "custom_msgs/msg/WriteExternalPWM")]
    WriteExternalPwm { channels: Vec<u16> },
}

/// Convert a decoded `TaskFeedback` into its canonical ROS 2 read payload.
pub fn feedback_to_ros2(feedback: &TaskFeedback, imu_frame_id: Option<&str>) -> Ros2ReadPayload {
    match feedback {
        TaskFeedback::DjiRc(rc) => Ros2ReadPayload::ReadDjiRc {
            online: u8::from(rc.online),
            right_x: rc.right_x,
            right_y: rc.right_y,
            left_x: rc.left_x,
            left_y: rc.left_y,
            dial: rc.dial,
            right_switch: rc.right_switch.to_dr16(),
            left_switch: rc.left_switch.to_dr16(),
            mouse_x: rc.mouse_x,
            mouse_y: rc.mouse_y,
            mouse_left: rc.mouse_left_clicked,
            mouse_right: rc.mouse_right_clicked,
            key: rc.key_bits,
        },
        TaskFeedback::Vt13Rc(rc) => Ros2ReadPayload::ReadVt13Rc {
            online: u8::from(rc.online),
            right_x: rc.right_x,
            right_y: rc.right_y,
            left_x: rc.left_x,
            left_y: rc.left_y,
            dial: rc.dial,
            gear_switching: rc.gear_switching,
            pause_button: rc.pause_button,
            left_custom_button: rc.left_custom_button,
            right_custom_button: rc.right_custom_button,
            trigger_button: rc.trigger_button,
            mouse_x: rc.mouse_x,
            mouse_y: rc.mouse_y,
            mouse_z: rc.mouse_z,
            mouse_left: rc.mouse_left_clicked,
            mouse_mid: rc.mouse_mid_clicked,
            mouse_right: rc.mouse_right_clicked,
            key: rc.key_bits,
        },
        TaskFeedback::SbusRc(rc) => Ros2ReadPayload::ReadSbusRc {
            online: u8::from(rc.online),
            channels: rc.channels,
            ch17: rc.ch17,
            ch18: rc.ch18,
            fail_safe: rc.fail_safe,
            frame_lost: rc.frame_lost,
        },
        TaskFeedback::HipnucImu(imu) => Ros2ReadPayload::Imu {
            frame_id: imu_frame_id.unwrap_or("imu_link").to_string(),
            orientation_wxyz: imu.quat,
            linear_acceleration: imu.accel,
            angular_velocity: imu.gyro,
        },
        TaskFeedback::SuperCap(c) => Ros2ReadPayload::ReadSuperCap {
            online: c.online,
            cap_valid: c.cap_valid,
            cap_status: c.cap_status as u8,
            cap_remain_percentage: c.cap_remain_percentage,
            chassis_power: c.chassis_power,
            battery_voltage: c.battery_voltage,
            chassis_only_power: c.chassis_only_power,
        },
        TaskFeedback::Ms5837(m) => Ros2ReadPayload::ReadMs5837 {
            online: m.online,
            temperature: m.temperature_c,
            pressure: m.pressure_mbar,
        },
        TaskFeedback::CanPmu(p) => Ros2ReadPayload::ReadCanPmu {
            online: p.online,
            temperature: p.temperature_c,
            voltage: p.voltage_v,
            current: p.current_a,
        },
        TaskFeedback::DjiMotor(g) => Ros2ReadPayload::ReadDjiMotor {
            online: std::array::from_fn(|i| g.motors[i].online),
            ecd: std::array::from_fn(|i| g.motors[i].ecd),
            rpm: std::array::from_fn(|i| g.motors[i].rpm),
            current: std::array::from_fn(|i| g.motors[i].current),
            temperature: std::array::from_fn(|i| g.motors[i].temperature),
            error_code: std::array::from_fn(|i| g.motors[i].error_code),
        },
        TaskFeedback::DmMotor(m) => Ros2ReadPayload::ReadDmMotor {
            motor_id: m.motor_id,
            online: m.online,
            state: m.state as u8,
            position: m.pos_rad,
            velocity: m.vel_rad_s,
            torque: m.torque_nm,
            t_mos: m.temp_mos_c,
            t_rotor: m.temp_rotor_c,
        },
        TaskFeedback::DdMotor(g) => Ros2ReadPayload::ReadDdMotor {
            online: std::array::from_fn(|i| g.motors[i].online),
            ecd: std::array::from_fn(|i| g.motors[i].ecd),
            rpm: std::array::from_fn(|i| g.motors[i].rpm),
            current: std::array::from_fn(|i| g.motors[i].current),
            mode: std::array::from_fn(|i| g.motors[i].mode),
            error_code: std::array::from_fn(|i| g.motors[i].error_code),
        },
        TaskFeedback::LkMotor(LkMotorFeedback::Single(m)) => Ros2ReadPayload::ReadLkMotor {
            online: m.online,
            enabled: m.enabled,
            current: m.current,
            speed: m.speed,
            encoder: m.encoder,
            temperature: m.temperature,
        },
        TaskFeedback::LkMotor(LkMotorFeedback::Multi(g)) => Ros2ReadPayload::ReadLkMotorMulti {
            online: std::array::from_fn(|i| g.motors[i].online),
            current: std::array::from_fn(|i| g.motors[i].current),
            speed: std::array::from_fn(|i| g.motors[i].speed),
            encoder: std::array::from_fn(|i| g.motors[i].encoder),
            temperature: std::array::from_fn(|i| g.motors[i].temperature),
        },
    }
}

fn ensure_finite(name: &str, v: f32) -> Result<(), BridgeError> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(BridgeError::InvalidPayload(format!(
            "non-finite float value for '{name}'"
        )))
    }
}

/// Convert and strictly validate a ROS 2 write payload against the target task's `TaskKind`.
pub fn ros2_to_command(
    kind: &TaskKind,
    payload: &Ros2WritePayload,
) -> Result<TaskCommand, BridgeError> {
    match (kind, payload) {
        (TaskKind::DjiMotor(_), Ros2WritePayload::WriteDjiMotor { enable, cmd }) => {
            let motors = std::array::from_fn(|i| DjiMotorCmd {
                enable: enable[i],
                cmd: cmd[i],
            });
            Ok(TaskCommand::DjiMotor(DjiMotorGroupCmd { motors }))
        }
        (
            TaskKind::DmMotor(cfg),
            Ros2WritePayload::WriteDmMotorMit {
                enable,
                position,
                velocity,
                kp,
                kd,
                torque,
            },
        ) if cfg.control_type == DmControlType::Mit => {
            ensure_finite("position", *position)?;
            ensure_finite("velocity", *velocity)?;
            ensure_finite("kp", *kp)?;
            ensure_finite("kd", *kd)?;
            ensure_finite("torque", *torque)?;
            Ok(TaskCommand::DmMotor(DmMotorCmd::Mit(DamiaoMitCmd {
                enable: *enable,
                pos_rad: *position,
                vel_rad_s: *velocity,
                kp: *kp,
                kd: *kd,
                torque_nm: *torque,
            })))
        }
        (
            TaskKind::DmMotor(cfg),
            Ros2WritePayload::WriteDmMotorPosSpeed {
                enable,
                position,
                speed,
            },
        ) if cfg.control_type == DmControlType::PositionWithSpeedLimit => {
            ensure_finite("position", *position)?;
            ensure_finite("speed", *speed)?;
            Ok(TaskCommand::DmMotor(DmMotorCmd::PositionWithSpeedLimit {
                enable: *enable,
                position: *position,
                speed: *speed,
            }))
        }
        (TaskKind::DmMotor(cfg), Ros2WritePayload::WriteDmMotorSpeed { enable, speed })
            if cfg.control_type == DmControlType::Speed =>
        {
            ensure_finite("speed", *speed)?;
            Ok(TaskCommand::DmMotor(DmMotorCmd::Speed {
                enable: *enable,
                speed: *speed,
            }))
        }
        (TaskKind::DdMotor(_), Ros2WritePayload::WriteDdMotor { enable, cmd }) => {
            let motors = std::array::from_fn(|i| DdMotorCmd {
                enable: enable[i],
                cmd: cmd[i],
            });
            Ok(TaskCommand::DdMotor(DdMotorGroupCmd { motors }))
        }
        (TaskKind::LkMotor(cfg), Ros2WritePayload::WriteLkMotorCurrent { enable, torque }) => {
            match cfg.control_type {
                LkControlType::OpenloopCurrent => {
                    Ok(TaskCommand::LkMotor(LkMotorCmd::OpenloopCurrent {
                        enable: *enable,
                        torque: *torque,
                    }))
                }
                LkControlType::Torque => Ok(TaskCommand::LkMotor(LkMotorCmd::Torque {
                    enable: *enable,
                    torque: *torque,
                })),
                other => Err(BridgeError::PayloadMismatch {
                    expected: format!("LkMotor({other:?})"),
                    actual: "WriteLkMotorCurrent".into(),
                }),
            }
        }
        (
            TaskKind::LkMotor(cfg),
            Ros2WritePayload::WriteLkMotorSpeed {
                enable,
                torque_limit,
                speed,
            },
        ) if cfg.control_type == LkControlType::SpeedWithTorqueLimit => {
            Ok(TaskCommand::LkMotor(LkMotorCmd::SpeedWithTorqueLimit {
                enable: *enable,
                torque_limit: *torque_limit,
                speed: *speed,
            }))
        }
        (TaskKind::LkMotor(cfg), Ros2WritePayload::WriteLkMotorPos { enable, angle })
            if cfg.control_type == LkControlType::MultiRoundPosition =>
        {
            Ok(TaskCommand::LkMotor(LkMotorCmd::MultiRoundPosition {
                enable: *enable,
                angle: *angle,
            }))
        }
        (
            TaskKind::LkMotor(cfg),
            Ros2WritePayload::WriteLkMotorPosSpeed {
                enable,
                speed_limit,
                angle,
            },
        ) if cfg.control_type == LkControlType::MultiRoundPositionWithSpeedLimit => {
            Ok(TaskCommand::LkMotor(
                LkMotorCmd::MultiRoundPositionWithSpeedLimit {
                    enable: *enable,
                    speed_limit: *speed_limit,
                    angle: *angle,
                },
            ))
        }
        (
            TaskKind::LkMotor(cfg),
            Ros2WritePayload::WriteLkMotorSinglePos {
                enable,
                direction,
                angle,
            },
        ) if cfg.control_type == LkControlType::SingleRoundPosition => {
            Ok(TaskCommand::LkMotor(LkMotorCmd::SingleRoundPosition {
                enable: *enable,
                direction: *direction,
                angle: *angle,
            }))
        }
        (
            TaskKind::LkMotor(cfg),
            Ros2WritePayload::WriteLkMotorSinglePosSpeed {
                enable,
                direction,
                speed_limit,
                angle,
            },
        ) if cfg.control_type == LkControlType::SingleRoundPositionWithSpeedLimit => {
            Ok(TaskCommand::LkMotor(
                LkMotorCmd::SingleRoundPositionWithSpeedLimit {
                    enable: *enable,
                    direction: *direction,
                    speed_limit: *speed_limit,
                    angle: *angle,
                },
            ))
        }
        (TaskKind::LkMotor(cfg), Ros2WritePayload::WriteLkMotorMultiCurrent { currents })
            if cfg.control_type == LkControlType::BroadcastCurrent =>
        {
            Ok(TaskCommand::LkMotor(LkMotorCmd::BroadcastCurrent {
                currents: *currents,
            }))
        }
        (
            TaskKind::SuperCap(_),
            Ros2WritePayload::WriteSuperCap {
                cap_enable,
                do_charge,
                max_charge_power,
                allow_charge_power,
            },
        ) => Ok(TaskCommand::SuperCap(SuperCapCmd {
            cap_enable: *cap_enable,
            do_charge: *do_charge,
            max_charge_power: *max_charge_power,
            allow_charge_power: *allow_charge_power,
        })),
        (TaskKind::Dshot(_), Ros2WritePayload::WriteDshot { channels }) => {
            Ok(TaskCommand::Dshot(DshotCmd {
                channels: *channels,
            }))
        }
        (TaskKind::OnBoardPwm(_), Ros2WritePayload::WriteOnBoardPwm { channels }) => {
            Ok(TaskCommand::OnBoardPwm(OnBoardPwmCmd {
                channels: *channels,
            }))
        }
        (TaskKind::ExternalPwm(cfg), Ros2WritePayload::WriteExternalPwm { channels }) => {
            let expected = usize::from(cfg.channel_num);
            if channels.len() != expected || expected > MAX_EXTERNAL_PWM_CHANNELS {
                return Err(BridgeError::InvalidPayload(format!(
                    "ExternalPwm expects exactly {expected} channels, got {}",
                    channels.len()
                )));
            }
            let mut arr = [0u16; MAX_EXTERNAL_PWM_CHANNELS];
            arr[..expected].copy_from_slice(channels);
            Ok(TaskCommand::ExternalPwm(ExternalPwmCmd {
                channel_num: cfg.channel_num,
                channels: arr,
            }))
        }
        (other_kind, other_payload) => Err(BridgeError::PayloadMismatch {
            expected: crate::manifest::write_msg_type(other_kind).to_string(),
            actual: format!("{other_payload:?}"),
        }),
    }
}
