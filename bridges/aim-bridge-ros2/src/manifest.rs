//! Deterministic ROS 2 topic manifest derived from TaskEditor `TopologyConfig`.

use aim_ecat_protocol::config::{SlaveModuleConfig, TaskEntry, TopologyConfig};
use aim_ecat_protocol::devices::TaskKind;
use aim_ecat_protocol::devices::damiao::DmControlType;
use aim_ecat_protocol::devices::lk_motor::LkControlType;
use serde::{Deserialize, Serialize};

/// Direction of a ROS 2 topic relative to the EtherCAT master daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopicDirection {
    /// Master -> ROS 2 (telemetry published by the ROS 2 bridge node).
    Publish,
    /// ROS 2 -> Master (commands subscribed by the ROS 2 bridge node).
    Subscribe,
}

/// Metadata describing one ROS 2 topic endpoint bridged to/from `ecat-daemon`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicEndpoint {
    /// Full ROS 2 topic name (e.g. `/ecat/sn4587574/app1/read`).
    pub topic: String,
    /// Direction relative to the ROS 2 bridge node.
    pub direction: TopicDirection,
    /// Canonical ROS 2 message type (e.g. `custom_msgs/msg/ReadDJIMotor`, `sensor_msgs/msg/Imu`).
    pub msg_type: String,
    /// 0-based slave position in `TopologyConfig::slaves`.
    pub slave_pos: usize,
    /// 32-bit hardware Serial Number of the slave.
    pub slave_sn: u32,
    /// Optional 0-based task index inside `slave.tasks` (`None` for slave latency topic).
    pub task_index: Option<usize>,
    /// Task app name (`app_1`..`app_N`) or `latency`.
    pub app_name: String,
    /// Official AIMEtherCAT task type label (`DJI_MOTOR`, `HIPNUC_IMU`, `LATENCY`, etc.).
    pub task_type: String,
    /// Optional TF frame ID (used by `sensor_msgs/msg/Imu`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_id: Option<String>,
    /// Optional channel count (used by `ExternalPwm`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_num: Option<u8>,
}

/// Per-slave ROS 2 topic summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlaveTopicManifest {
    pub slave_pos: usize,
    pub sn: u32,
    pub model_name: String,
    pub latency_topic: String,
    pub task_count: usize,
}

/// Complete ROS 2 topic manifest returned by `ecat-daemon` after authentication.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ros2TopicManifest {
    pub interface: String,
    pub cycle_us: u64,
    pub watchdog_timeout_ms: u64,
    pub slaves: Vec<SlaveTopicManifest>,
    pub publishers: Vec<TopicEndpoint>,
    pub subscribers: Vec<TopicEndpoint>,
}

impl Ros2TopicManifest {
    /// Build a complete, deterministic ROS 2 topic manifest from a validated `TopologyConfig`.
    pub fn from_topology(topology: &TopologyConfig) -> Self {
        let mut slaves = Vec::with_capacity(topology.slaves.len());
        let mut publishers = Vec::new();
        let mut subscribers = Vec::new();

        for (slave_pos, slave) in topology.slaves.iter().enumerate() {
            let latency_topic = resolve_latency_topic(slave);
            slaves.push(SlaveTopicManifest {
                slave_pos,
                sn: slave.sn,
                model_name: slave.module_kind.spec().name.to_string(),
                latency_topic: latency_topic.clone(),
                task_count: slave.tasks.len(),
            });

            publishers.push(TopicEndpoint {
                topic: latency_topic,
                direction: TopicDirection::Publish,
                msg_type: "std_msgs/msg/Float32".to_string(),
                slave_pos,
                slave_sn: slave.sn,
                task_index: None,
                app_name: "latency".to_string(),
                task_type: "LATENCY".to_string(),
                frame_id: None,
                channel_num: None,
            });

            for (task_index, task) in slave.tasks.iter().enumerate() {
                if task.kind.has_read() {
                    let topic = resolve_pub_topic(slave.sn, task_index, task);
                    let frame_id = match task.kind {
                        TaskKind::HipnucImuCan(_) => Some(
                            task.frame_name
                                .clone()
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| "imu_link".to_string()),
                        ),
                        _ => None,
                    };
                    publishers.push(TopicEndpoint {
                        topic,
                        direction: TopicDirection::Publish,
                        msg_type: read_msg_type(&task.kind).to_string(),
                        slave_pos,
                        slave_sn: slave.sn,
                        task_index: Some(task_index),
                        app_name: task.app_name.clone(),
                        task_type: task.kind.type_id().name().to_string(),
                        frame_id,
                        channel_num: None,
                    });
                }

                if task.kind.has_write() {
                    let topic = resolve_sub_topic(slave.sn, task_index, task);
                    let channel_num = match task.kind {
                        TaskKind::ExternalPwm(c) => Some(c.channel_num),
                        _ => None,
                    };
                    subscribers.push(TopicEndpoint {
                        topic,
                        direction: TopicDirection::Subscribe,
                        msg_type: write_msg_type(&task.kind).to_string(),
                        slave_pos,
                        slave_sn: slave.sn,
                        task_index: Some(task_index),
                        app_name: task.app_name.clone(),
                        task_type: task.kind.type_id().name().to_string(),
                        frame_id: None,
                        channel_num,
                    });
                }
            }
        }

        Self {
            interface: topology.interface.clone(),
            cycle_us: topology.cycle_us,
            watchdog_timeout_ms: topology.watchdog_timeout_ms,
            slaves,
            publishers,
            subscribers,
        }
    }
}

/// Resolve the latency publish topic name, falling back to `/ecat/sn<SN>/latency`.
pub fn resolve_latency_topic(slave: &SlaveModuleConfig) -> String {
    let trimmed = slave.latency_pub_topic.trim();
    if trimmed.is_empty() {
        format!("/ecat/sn{}/latency", slave.sn)
    } else {
        trimmed.to_string()
    }
}

/// Resolve the task read/publish topic name, falling back to `/ecat/sn<SN>/app<N>/read`.
pub fn resolve_pub_topic(sn: u32, task_index: usize, task: &TaskEntry) -> String {
    task.pub_topic
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("/ecat/sn{sn}/app{}/read", task_index + 1))
}

/// Resolve the task write/subscribe topic name, falling back to `/ecat/sn<SN>/app<N>/write`.
pub fn resolve_sub_topic(sn: u32, task_index: usize, task: &TaskEntry) -> String {
    task.sub_topic
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("/ecat/sn{sn}/app{}/write", task_index + 1))
}

/// Canonical ROS 2 message type published for a readable task.
pub const fn read_msg_type(kind: &TaskKind) -> &'static str {
    match kind {
        TaskKind::DjiRc => "custom_msgs/msg/ReadDJIRC",
        TaskKind::Vt13Rc => "custom_msgs/msg/ReadVT13RC",
        TaskKind::SbusRc => "custom_msgs/msg/ReadSBUSRC",
        TaskKind::HipnucImuCan(_) => "sensor_msgs/msg/Imu",
        TaskKind::SuperCap(_) => "custom_msgs/msg/ReadSuperCap",
        TaskKind::Ms5837(_) => "custom_msgs/msg/ReadMS5837BA30",
        TaskKind::CanPmu => "custom_msgs/msg/ReadCANPMU",
        TaskKind::DjiMotor(_) => "custom_msgs/msg/ReadDJIMotor",
        TaskKind::DmMotor(_) => "custom_msgs/msg/ReadDmMotor",
        TaskKind::DdMotor(_) => "custom_msgs/msg/ReadDDMotor",
        TaskKind::LkMotor(c) => {
            if c.control_type.is_broadcast() {
                "custom_msgs/msg/ReadLkMotorMulti"
            } else {
                "custom_msgs/msg/ReadLkMotor"
            }
        }
        TaskKind::Dshot(_) | TaskKind::OnBoardPwm(_) | TaskKind::ExternalPwm(_) => "",
    }
}

/// Canonical ROS 2 message type subscribed for a writable task.
pub const fn write_msg_type(kind: &TaskKind) -> &'static str {
    match kind {
        TaskKind::DjiMotor(_) => "custom_msgs/msg/WriteDJIMotor",
        TaskKind::DmMotor(c) => match c.control_type {
            DmControlType::Mit => "custom_msgs/msg/WriteDmMotorMit",
            DmControlType::PositionWithSpeedLimit => "custom_msgs/msg/WriteDmMotorPosSpeed",
            DmControlType::Speed => "custom_msgs/msg/WriteDmMotorSpeed",
        },
        TaskKind::DdMotor(_) => "custom_msgs/msg/WriteDDMotor",
        TaskKind::LkMotor(c) => match c.control_type {
            LkControlType::OpenloopCurrent | LkControlType::Torque => {
                "custom_msgs/msg/WriteLkMotorCurrent"
            }
            LkControlType::SpeedWithTorqueLimit => "custom_msgs/msg/WriteLkMotorSpeed",
            LkControlType::MultiRoundPosition => "custom_msgs/msg/WriteLkMotorPos",
            LkControlType::MultiRoundPositionWithSpeedLimit => {
                "custom_msgs/msg/WriteLkMotorPosSpeed"
            }
            LkControlType::SingleRoundPosition => "custom_msgs/msg/WriteLkMotorSinglePos",
            LkControlType::SingleRoundPositionWithSpeedLimit => {
                "custom_msgs/msg/WriteLkMotorSinglePosSpeed"
            }
            LkControlType::BroadcastCurrent => "custom_msgs/msg/WriteLkMotorMultiCurrent",
        },
        TaskKind::SuperCap(_) => "custom_msgs/msg/WriteSuperCap",
        TaskKind::Dshot(_) => "custom_msgs/msg/WriteDSHOT",
        TaskKind::OnBoardPwm(_) => "custom_msgs/msg/WriteOnBoardPWM",
        TaskKind::ExternalPwm(_) => "custom_msgs/msg/WriteExternalPWM",
        TaskKind::DjiRc
        | TaskKind::HipnucImuCan(_)
        | TaskKind::Ms5837(_)
        | TaskKind::CanPmu
        | TaskKind::SbusRc
        | TaskKind::Vt13Rc => "",
    }
}
