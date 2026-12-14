//! ROS 2 Bridge Protocol & Topic Router (`aim-bridge-ros2`).
//!
//! Decouples the 1 kHz hard-real-time EtherCAT master loop (`ecat-daemon`) from
//! ROS 2 DDS executors (`aim_ecat_ros2_bridge` / `rclpy` / `rclcpp`) via a strongly typed,
//! `127.0.0.1`-only authenticated NDJSON IPC protocol.
//!
//! Covers:
//! - Deterministic ROS 2 topic manifest generation from TaskEditor `TopologyConfig`
//! - Bidirectional typed mapping for all 14 official AIMEtherCAT task types + latency topics
//! - Canonical `custom_msgs`, `sensor_msgs/msg/Imu`, and `std_msgs/msg/Float32` schemas
//! - Strict validation of actuator commands against configured task modes and channel counts

pub mod codec;
pub mod manifest;
pub mod router;
pub mod wire;

pub use codec::{Ros2ReadPayload, Ros2WritePayload};
pub use manifest::{Ros2TopicManifest, SlaveTopicManifest, TopicDirection, TopicEndpoint};
pub use router::{BridgeError, Ros2BridgeRouter, RouteTarget};
pub use wire::{
    BRIDGE_PROTOCOL_VERSION, ClientMessage, PublishedTopicMessage, ServerMessage, SlaveStatusWire,
    TelemetryFrame,
};
