//! Authenticated NDJSON wire protocol between `ecat-daemon` (`127.0.0.1`)
//! and ROS 2 bridge clients (`aim_ecat_ros2_bridge`).

use serde::{Deserialize, Serialize};

use crate::codec::{Ros2ReadPayload, Ros2WritePayload};
use crate::manifest::Ros2TopicManifest;

/// Bridge wire protocol version.
pub const BRIDGE_PROTOCOL_VERSION: u32 = 1;

/// Messages sent from a ROS 2 bridge client to `ecat-daemon`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// Mandatory first message on every connection. Unauthenticated requests are rejected.
    Auth { token: String },
    /// Start or update telemetry streaming rate (`1..=1000` Hz).
    Subscribe { telemetry_hz: u16 },
    /// Write a typed ROS 2 actuator command to a configured subscribe topic.
    PublishCommand {
        topic: String,
        payload: Ros2WritePayload,
    },
    /// Explicit watchdog heartbeat (for read-only sessions or idle periods).
    Heartbeat,
    /// Immediately drive all slave actuators to safe init/zero outputs.
    EmergencyStop,
    /// Request the current ROS 2 topic manifest.
    GetManifest,
    /// Connection liveness check.
    Ping,
}

/// One published ROS 2 topic message inside a [`TelemetryFrame`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublishedTopicMessage {
    pub topic: String,
    pub payload: Ros2ReadPayload,
}

/// Compact runtime status for one AIM Universal Module slave.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlaveStatusWire {
    pub index: u16,
    pub sn: u32,
    pub sw_rev: u32,
    pub model_name: String,
    pub is_ready: bool,
    pub is_recover_rejected: bool,
    pub reconnected_times: u32,
    pub latency_ms: f32,
}

/// Periodic bus-wide telemetry frame streamed from `ecat-daemon` to authenticated subscribers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryFrame {
    pub cycle_count: u64,
    pub state: String,
    pub wkc: u16,
    pub expected_wkc: u16,
    pub all_ready: bool,
    pub slaves: Vec<SlaveStatusWire>,
    pub topics: Vec<PublishedTopicMessage>,
}

/// Messages sent from `ecat-daemon` to a ROS 2 bridge client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Authentication succeeded; returns protocol version and full ROS 2 topic manifest.
    AuthOk {
        protocol_version: u32,
        manifest: Ros2TopicManifest,
    },
    /// Authentication failed (server will immediately close the TCP stream).
    AuthError { message: String },
    /// Response to `GetManifest`.
    Manifest { manifest: Ros2TopicManifest },
    /// Periodic bus snapshot + all readable ROS 2 topic payloads.
    Telemetry(TelemetryFrame),
    /// Optional acknowledgment for `PublishCommand` / `EmergencyStop` errors or confirmation.
    CommandAck {
        topic: String,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Response to `EmergencyStop`.
    EmergencyStopAck { ok: bool },
    /// Response to `Ping`.
    Pong,
    /// Protocol or runtime error.
    Error { message: String },
}
