//! YAML topology & TaskEditor task list parser (requires `std` feature).

use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config file: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to parse YAML config: {0}")]
    Yaml(#[from] serde_yaml::Error),
}

/// Top-level EtherCAT bus topology configuration (compatible with TaskEditor output).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologyConfig {
    /// Network interface name on Linux/IPC (e.g., `eth0`, `enp2s0`).
    pub interface: String,
    /// Cycle period in microseconds (e.g., `1000` for 1 kHz).
    pub cycle_us: u64,
    /// Watchdog timeout in milliseconds.
    #[serde(default = "default_watchdog_ms")]
    pub watchdog_timeout_ms: u64,
    /// Ordered list of EtherCAT slaves on the daisy-chain bus.
    #[serde(default)]
    pub slaves: Vec<SlaveConfig>,
}

fn default_watchdog_ms() -> u64 {
    20
}

/// Single EtherCAT slave node configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlaveConfig {
    /// Logical name of the slave (e.g., `chassis_board`, `gimbal_board`).
    pub name: String,
    /// Expected EtherCAT position / alias on the bus.
    pub position: u16,
    /// Expected vendor ID (optional verification).
    pub vendor_id: Option<u32>,
    /// Expected product code (optional verification).
    pub product_code: Option<u32>,
    /// Peripheral tasks scheduled on this slave (TaskEditor entries).
    #[serde(default)]
    pub tasks: Vec<TaskEntry>,
}

/// A single peripheral task entry produced by TaskEditor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskEntry {
    /// Logical device name (e.g., `wheel_fl`, `gimbal_yaw`).
    pub name: String,
    /// Device driver kind (e.g., `dji_m3508`, `dji_gm6020`, `damiao_4310`, `imu`, `dr16`).
    pub kind: String,
    /// CAN bus index on the slave (0 or 1).
    #[serde(default)]
    pub bus: u8,
    /// Device CAN TX/RX identifier.
    pub can_id: u16,
    /// PDO slot index bound to this task.
    pub pdo_slot: usize,
}

impl TopologyConfig {
    pub fn from_yaml_str(yaml: &str) -> Result<Self, ConfigError> {
        Ok(serde_yaml::from_str(yaml)?)
    }

    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let content = std::fs::read_to_string(path)?;
        Self::from_yaml_str(&content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_sample_topology_yaml() {
        let yaml = r#"
interface: eth0
cycle_us: 1000
watchdog_timeout_ms: 15
slaves:
  - name: chassis_board
    position: 0
    tasks:
      - name: wheel_fl
        kind: dji_m3508
        bus: 0
        can_id: 0x201
        pdo_slot: 0
"#;
        let cfg = TopologyConfig::from_yaml_str(yaml).unwrap();
        assert_eq!(cfg.interface, "eth0");
        assert_eq!(cfg.cycle_us, 1000);
        assert_eq!(cfg.slaves.len(), 1);
        assert_eq!(cfg.slaves[0].tasks[0].can_id, 0x201);
    }
}
