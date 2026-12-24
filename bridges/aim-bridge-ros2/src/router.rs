//! O(1) ROS 2 topic router converting between `BusSnapshot` / `TaskCommand` and wire messages.

use std::collections::HashMap;

use aim_ecat_master::BusSnapshot;
use aim_ecat_protocol::config::TopologyConfig;
use aim_ecat_protocol::devices::{TaskCommand, TaskKind};
use thiserror::Error;

use crate::codec::{Ros2ReadPayload, Ros2WritePayload, feedback_to_ros2, ros2_to_command};
use crate::manifest::{
    Ros2TopicManifest, resolve_latency_topic, resolve_pub_topic, resolve_sub_topic,
};
use crate::wire::{PublishedTopicMessage, SlaveStatusWire, TelemetryFrame};

#[derive(Debug, Error)]
pub enum BridgeError {
    #[error("unknown ROS 2 subscribe topic '{0}'")]
    UnknownTopic(String),
    #[error("payload type mismatch: expected {expected}, got {actual}")]
    PayloadMismatch { expected: String, actual: String },
    #[error("invalid payload: {0}")]
    InvalidPayload(String),
    #[error("duplicate ROS 2 subscribe topic '{0}' in topology")]
    DuplicateSubscribeTopic(String),
}

/// Target slave/task slot resolved from a ROS 2 subscribe topic name.
#[derive(Debug, Clone)]
pub struct RouteTarget {
    pub slave_pos: usize,
    pub slave_sn: u32,
    pub task_index: usize,
    pub app_name: String,
    pub kind: TaskKind,
}

#[derive(Debug, Clone)]
struct ReadTaskRoute {
    app_name: String,
    pub_topic: String,
    frame_id: Option<String>,
}

#[derive(Debug, Clone)]
struct SlaveReadRoute {
    sn: u32,
    latency_topic: String,
    tasks_by_app: HashMap<String, ReadTaskRoute>,
}

/// Compiled ROS 2 topic router built once from [`TopologyConfig`].
pub struct Ros2BridgeRouter {
    manifest: Ros2TopicManifest,
    sub_routes: HashMap<String, RouteTarget>,
    slave_read_routes: HashMap<u32, SlaveReadRoute>,
}

impl Ros2BridgeRouter {
    /// Compile a router and topic manifest from a validated [`TopologyConfig`].
    pub fn from_topology(topology: &TopologyConfig) -> Result<Self, BridgeError> {
        let manifest = Ros2TopicManifest::from_topology(topology);
        let mut sub_routes = HashMap::new();
        let mut slave_read_routes = HashMap::new();

        for (slave_pos, slave) in topology.slaves.iter().enumerate() {
            let latency_topic = resolve_latency_topic(slave);
            let mut tasks_by_app = HashMap::new();

            for (task_index, task) in slave.tasks.iter().enumerate() {
                if task.kind.has_read() {
                    let pub_topic = resolve_pub_topic(slave.sn, task_index, task);
                    let frame_id = match task.kind {
                        TaskKind::HipnucImuCan(_) => Some(
                            task.frame_name
                                .clone()
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| "imu_link".to_string()),
                        ),
                        _ => None,
                    };
                    tasks_by_app.insert(
                        task.app_name.clone(),
                        ReadTaskRoute {
                            app_name: task.app_name.clone(),
                            pub_topic,
                            frame_id,
                        },
                    );
                }

                if task.kind.has_write() {
                    let sub_topic = resolve_sub_topic(slave.sn, task_index, task);
                    if sub_routes.contains_key(&sub_topic) {
                        return Err(BridgeError::DuplicateSubscribeTopic(sub_topic));
                    }
                    sub_routes.insert(
                        sub_topic,
                        RouteTarget {
                            slave_pos,
                            slave_sn: slave.sn,
                            task_index,
                            app_name: task.app_name.clone(),
                            kind: task.kind,
                        },
                    );
                }
            }

            slave_read_routes.insert(
                slave.sn,
                SlaveReadRoute {
                    sn: slave.sn,
                    latency_topic,
                    tasks_by_app,
                },
            );
        }

        Ok(Self {
            manifest,
            sub_routes,
            slave_read_routes,
        })
    }

    pub fn manifest(&self) -> &Ros2TopicManifest {
        &self.manifest
    }

    pub fn lookup_subscribe_topic(&self, topic: &str) -> Option<&RouteTarget> {
        self.sub_routes.get(topic)
    }

    /// Resolve a ROS 2 command topic and decode/validate its payload into a strongly typed
    /// `(slave_pos, task_index, TaskCommand)` tuple ready for `EcatMaster::write_task_command`.
    pub fn route_command(
        &self,
        topic: &str,
        payload: &Ros2WritePayload,
    ) -> Result<(usize, usize, TaskCommand), BridgeError> {
        let target = self
            .sub_routes
            .get(topic)
            .ok_or_else(|| BridgeError::UnknownTopic(topic.to_string()))?;
        let cmd = ros2_to_command(&target.kind, payload)?;
        Ok((target.slave_pos, target.task_index, cmd))
    }

    /// Convert a live [`BusSnapshot`] into a ROS 2 [`TelemetryFrame`] containing slave status
    /// and all resolved publish topic payloads.
    pub fn snapshot_to_telemetry(&self, snapshot: &BusSnapshot) -> TelemetryFrame {
        let mut slaves = Vec::with_capacity(snapshot.slaves.len());
        let mut topics = Vec::new();

        for slave in &snapshot.slaves {
            slaves.push(SlaveStatusWire {
                index: slave.index,
                sn: slave.sn,
                sw_rev: slave.sw_rev,
                model_name: slave.model_name.clone(),
                is_ready: slave.is_ready,
                is_recover_rejected: slave.is_recover_rejected,
                reconnected_times: slave.reconnected_times,
                latency_ms: slave.latency_ms,
            });

            if let Some(route) = self.slave_read_routes.get(&slave.sn) {
                debug_assert_eq!(route.sn, slave.sn);
                topics.push(PublishedTopicMessage {
                    topic: route.latency_topic.clone(),
                    payload: Ros2ReadPayload::Float32 {
                        data: slave.latency_ms,
                    },
                });

                for task_snap in &slave.tasks {
                    let (topic_name, frame_id) =
                        if let Some(t_route) = route.tasks_by_app.get(&task_snap.app_name) {
                            debug_assert_eq!(t_route.app_name, task_snap.app_name);
                            (t_route.pub_topic.clone(), t_route.frame_id.as_deref())
                        } else if let Some(ref p) = task_snap.pub_topic {
                            (p.clone(), None)
                        } else {
                            continue;
                        };

                    topics.push(PublishedTopicMessage {
                        topic: topic_name,
                        payload: feedback_to_ros2(&task_snap.feedback, frame_id),
                    });
                }
            }
        }

        let state = match snapshot.state {
            Some(s) => format!("{s:?}"),
            None => "Unknown".to_string(),
        };

        TelemetryFrame {
            cycle_count: snapshot.cycle_count,
            state,
            wkc: snapshot.wkc,
            expected_wkc: snapshot.expected_wkc,
            all_ready: snapshot.all_ready,
            slaves,
            topics,
        }
    }
}

#[cfg(test)]
mod tests {
    use aim_ecat_master::{EcatMaster, MockBackend};
    use aim_ecat_protocol::config::TopologyConfig;

    use super::*;
    use crate::wire::{ClientMessage, ServerMessage};

    const ROBOT_FULL_YAML: &str = include_str!("../../../configs/topology/robot_full_example.yaml");
    const BENCH_YAML: &str = include_str!("../../../configs/topology/ax58100_bench.yaml");

    #[test]
    fn manifest_and_router_match_bench_and_full_topologies() {
        let bench = TopologyConfig::from_yaml_str(BENCH_YAML).unwrap();
        bench.validate().unwrap();
        let router = Ros2BridgeRouter::from_topology(&bench).unwrap();

        assert_eq!(router.manifest().slaves.len(), 1);
        // Latency + DJI Motor + IMU + DJI RC = 4 publishers
        assert_eq!(router.manifest().publishers.len(), 4);
        // DJI Motor = 1 subscriber
        assert_eq!(router.manifest().subscribers.len(), 1);
        assert_eq!(
            router.manifest().subscribers[0].topic,
            "/ecat/sn4587574/app1/write"
        );
        assert_eq!(
            router.manifest().subscribers[0].msg_type,
            "custom_msgs/msg/WriteDJIMotor"
        );

        let full = TopologyConfig::from_yaml_str(ROBOT_FULL_YAML).unwrap();
        full.validate().unwrap();
        let full_router = Ros2BridgeRouter::from_topology(&full).unwrap();
        // Latency + RC + DM + LK Multi + SuperCap + IMU = 6 publishers
        assert_eq!(full_router.manifest().publishers.len(), 6);
        // DM MIT + LK Multi + SuperCap = 3 subscribers
        assert_eq!(full_router.manifest().subscribers.len(), 3);
    }

    #[test]
    fn closed_loop_command_routing_and_telemetry_json_roundtrip() {
        let topo = TopologyConfig::from_yaml_str(ROBOT_FULL_YAML).unwrap();
        let router = Ros2BridgeRouter::from_topology(&topo).unwrap();

        let mut master = EcatMaster::new(topo, MockBackend::new());
        master.start().unwrap();
        master.wait_until_ready(500).unwrap();

        // Route DM MIT command via ROS 2 topic name
        let dm_msg = ClientMessage::PublishCommand {
            topic: "/ecat/sn1008601/app2/write".into(),
            payload: Ros2WritePayload::WriteDmMotorMit {
                enable: 1,
                position: 1.25,
                velocity: 0.5,
                kp: 20.0,
                kd: 1.0,
                torque: 0.2,
            },
        };
        let encoded = serde_json::to_string(&dm_msg).unwrap();
        let decoded: ClientMessage = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, dm_msg);

        if let ClientMessage::PublishCommand { topic, payload } = decoded {
            let (slave_pos, task_index, cmd) = router.route_command(&topic, &payload).unwrap();
            assert_eq!((slave_pos, task_index), (0, 1));
            master
                .write_task_command(slave_pos, task_index, &cmd)
                .unwrap();
        }

        // Route LK broadcast 4-motor command
        let lk_payload = Ros2WritePayload::WriteLkMotorMultiCurrent {
            currents: [400, -400, 200, 0],
        };
        let (sp, ti, lk_cmd) = router
            .route_command("/ecat/sn1008601/app3/write", &lk_payload)
            .unwrap();
        master.write_task_command(sp, ti, &lk_cmd).unwrap();

        // Reject mismatched payload type safely
        let wrong_payload = Ros2WritePayload::WriteDjiMotor {
            enable: [1, 0, 0, 0],
            cmd: [100, 0, 0, 0],
        };
        assert!(matches!(
            router.route_command("/ecat/sn1008601/app2/write", &wrong_payload),
            Err(BridgeError::PayloadMismatch { .. })
        ));

        // Reject non-finite float safely
        let nan_payload = Ros2WritePayload::WriteDmMotorMit {
            enable: 1,
            position: f32::NAN,
            velocity: 0.0,
            kp: 10.0,
            kd: 1.0,
            torque: 0.0,
        };
        assert!(matches!(
            router.route_command("/ecat/sn1008601/app2/write", &nan_payload),
            Err(BridgeError::InvalidPayload(_))
        ));

        for _ in 0..15 {
            master.kick_watchdog();
            master.step().unwrap();
        }

        let snap = master.read_snapshot();
        let frame = router.snapshot_to_telemetry(&snap);
        assert!(frame.all_ready);
        assert_eq!(frame.topics.len(), 6);

        let wire_msg = ServerMessage::Telemetry(frame);
        let wire_json = serde_json::to_string(&wire_msg).unwrap();
        let roundtrip: ServerMessage = serde_json::from_str(&wire_json).unwrap();
        assert_eq!(roundtrip, wire_msg);
    }
}
