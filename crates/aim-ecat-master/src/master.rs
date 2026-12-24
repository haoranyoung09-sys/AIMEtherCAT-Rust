//! EtherCAT cyclic master coordinator, state machine, watchdog, and fault-recovery loop
//! aligned with `AIMEtherCAT/EcatV2_Master`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use aim_ecat_protocol::config::TopologyConfig;
use aim_ecat_protocol::devices::TaskCommand;
use thiserror::Error;
use tracing::{error, info, warn};

use crate::backend::{DiscoveredSlave, TransportBackend};
use crate::realtime::JitterStats;
use crate::registry::{DeviceRegistry, RegisteredKind};
use crate::store::DoubleBuffer;
use crate::universal_module::{AimUniversalModule, SlaveSnapshot};
use crate::watchdog::Watchdog;

/// Standard EtherCAT Application Layer (AL) states (matching SOEM `ec_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcatState {
    None,
    Init,
    PreOp,
    SafeOp,
    Op,
    Fault,
}

#[derive(Debug, Error)]
pub enum MasterError {
    #[error("transport I/O error: {0}")]
    Transport(String),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("configuration error: {0}")]
    Config(String),
    #[error("no EtherCAT slaves discovered on bus")]
    NoSlavesFound,
    #[error(
        "unregistered slave at index {slave_index}: vendor=0x{vendor_id:08X}, product=0x{product_code:08X} ({name})"
    )]
    UnregisteredSlave {
        slave_index: u16,
        vendor_id: u32,
        product_code: u32,
        name: String,
    },
    #[error("missing YAML configuration for slave index {slave_index} (sn{sn})")]
    MissingSlaveConfig { slave_index: u16, sn: u32 },
    #[error(
        "slave index {slave_index} (sn{sn}) firmware rev {found} is below minimum required {minimum}"
    )]
    FirmwareTooOld {
        slave_index: u16,
        sn: u32,
        found: u32,
        minimum: u32,
    },
    #[error(
        "slave index {slave_index} reconnected with wrong board SN (expected sn{expected_sn}, found sn{found_sn})"
    )]
    RecoveryRejected {
        slave_index: u16,
        expected_sn: u32,
        found_sn: u32,
    },
    #[error("master is not in operational state (current: {0:?})")]
    NotOperational(EcatState),
}

/// Bus-wide snapshot exchanged between the cyclic master thread and upper control loops.
#[derive(Debug, Clone, Default)]
pub struct BusSnapshot {
    pub cycle_count: u64,
    pub state: Option<EcatState>,
    pub wkc: u16,
    pub expected_wkc: u16,
    pub all_ready: bool,
    pub slaves: Vec<SlaveSnapshot>,
}

/// EtherCAT cyclic master coordinator supporting AIM Universal Modules.
pub struct EcatMaster<B: TransportBackend> {
    topology: TopologyConfig,
    registry: DeviceRegistry,
    backend: B,
    state: EcatState,
    cycle_count: u64,
    last_wkc: u16,
    all_ready_logged: bool,
    slaves: Vec<AimUniversalModule>,
    discovered: Vec<DiscoveredSlave>,
    raw_outputs: Vec<Vec<u8>>,
    raw_inputs: Vec<Vec<u8>>,
    watchdog: Watchdog,
    watchdog_was_tripped: bool,
    jitter: JitterStats,
    snapshot_store: Arc<DoubleBuffer<BusSnapshot>>,
}

impl<B: TransportBackend> EcatMaster<B> {
    pub fn new(topology: TopologyConfig, backend: B) -> Self {
        Self::with_registry(topology, backend, DeviceRegistry::with_aim_defaults())
    }

    pub fn with_registry(topology: TopologyConfig, backend: B, registry: DeviceRegistry) -> Self {
        let wd_timeout = Duration::from_millis(topology.watchdog_timeout_ms);
        let cycle_period = Duration::from_micros(topology.cycle_us);
        Self {
            topology,
            registry,
            backend,
            state: EcatState::Init,
            cycle_count: 0,
            last_wkc: 0,
            all_ready_logged: false,
            slaves: Vec::new(),
            discovered: Vec::new(),
            raw_outputs: Vec::new(),
            raw_inputs: Vec::new(),
            watchdog: Watchdog::new(wd_timeout),
            watchdog_was_tripped: false,
            jitter: JitterStats::new(cycle_period),
            snapshot_store: Arc::new(DoubleBuffer::new(BusSnapshot::default())),
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    pub fn topology(&self) -> &TopologyConfig {
        &self.topology
    }

    pub fn discovered_slaves(&self) -> &[DiscoveredSlave] {
        &self.discovered
    }

    pub fn slaves(&self) -> &[AimUniversalModule] {
        &self.slaves
    }

    /// Scan bus, match against [`DeviceRegistry`], run CoE SDO configuration (`PRE_OP -> SAFE_OP`),
    /// allocate IO maps, and transition all slaves to `OP`.
    pub fn start(&mut self) -> Result<(), MasterError> {
        let discovered = self.backend.scan(&self.topology)?;
        if discovered.is_empty() {
            return Err(MasterError::NoSlavesFound);
        }

        self.slaves.clear();
        self.raw_outputs.clear();
        self.raw_inputs.clear();

        for dev in &discovered {
            let entry = self
                .registry
                .find(dev.vendor_id, dev.product_code)
                .ok_or_else(|| MasterError::UnregisteredSlave {
                    slave_index: dev.index,
                    vendor_id: dev.vendor_id,
                    product_code: dev.product_code,
                    name: dev.name.clone(),
                })?;

            match &entry.kind {
                RegisteredKind::AimUniversal(spec) => {
                    let module = AimUniversalModule::new(dev.index, *spec);
                    self.raw_outputs.push(vec![0u8; spec.rx_wire_len()]);
                    self.raw_inputs.push(vec![0u8; spec.tx_wire_len()]);
                    self.slaves.push(module);
                }
                RegisteredKind::ThirdParty {
                    rx_pdo_len,
                    tx_pdo_len,
                } => {
                    return Err(MasterError::Protocol(format!(
                        "third-party slave {} (rx={rx_pdo_len}, tx={tx_pdo_len}) requires custom driver",
                        entry.name
                    )));
                }
            }
        }
        self.discovered = discovered;

        // Reset slaves to INIT -> PRE_OP, configure SDOs, transition SAFE_OP -> OP
        self.backend.request_state(0, EcatState::Init)?;
        self.backend.request_state(0, EcatState::PreOp)?;
        self.state = EcatState::PreOp;

        for slave in &mut self.slaves {
            slave.configure(&mut self.backend, &self.topology)?;
        }

        self.backend.request_state(0, EcatState::SafeOp)?;
        self.state = EcatState::SafeOp;

        self.backend.request_state(0, EcatState::Op)?;
        self.state = EcatState::Op;
        self.all_ready_logged = false;
        self.watchdog_was_tripped = false;
        self.jitter = JitterStats::new(Duration::from_micros(self.topology.cycle_us));
        self.watchdog.kick(Instant::now());
        self.publish_snapshot();

        info!(
            slaves = self.slaves.len(),
            expected_wkc = self.backend.expected_wkc(),
            cycle_us = self.topology.cycle_us,
            "EtherCAT master entered OP; starting SDO argument handshake"
        );
        Ok(())
    }

    /// Write a typed command to `task_index` on slave `slave_pos` (0-based into `slaves()`),
    /// and kick the safety watchdog.
    pub fn write_task_command(
        &mut self,
        slave_pos: usize,
        task_index: usize,
        cmd: &TaskCommand,
    ) -> Result<(), MasterError> {
        let slave = self.slaves.get_mut(slave_pos).ok_or_else(|| {
            MasterError::Protocol(format!("slave position {slave_pos} out of bounds"))
        })?;
        slave.write_task_command(task_index, cmd)?;
        self.watchdog.kick(Instant::now());
        Ok(())
    }

    /// Kick the watchdog explicitly (e.g., for read-only monitor sessions).
    pub fn kick_watchdog(&self) {
        self.watchdog.kick(Instant::now());
    }

    /// Immediately override all slave actuator outputs with their safe initial/zero values.
    ///
    /// Used by emergency-stop commands from ROS 2 or local control clients while keeping
    /// the EtherCAT bus in `OP` so telemetry continues to stream.
    pub fn emergency_stop(&mut self) {
        for (i, slave) in self.slaves.iter_mut().enumerate() {
            slave.write_safe_outputs();
            if let Some(out) = self.raw_outputs.get_mut(i) {
                slave.on_transmit(out);
            }
        }
        warn!("Emergency stop triggered: all slave outputs driven to safe init/zero values");
    }

    /// Returns true once every AIM Universal Module on the bus has finished its argument
    /// handshake and entered `SLAVE_CONFIRM_READY`.
    pub fn all_slaves_ready(&self) -> bool {
        !self.slaves.is_empty() && self.slaves.iter().all(|s| s.is_ready())
    }

    /// Run cyclic steps until all slaves finish the byte-by-byte argument handshake and
    /// reach `SLAVE_CONFIRM_READY` (bounded by `max_cycles`).
    pub fn wait_until_ready(&mut self, max_cycles: usize) -> Result<usize, MasterError> {
        for cycle in 1..=max_cycles {
            self.kick_watchdog();
            self.step()?;
            if self.all_slaves_ready() {
                return Ok(cycle);
            }
        }
        Err(MasterError::Protocol(format!(
            "slaves did not reach READY within {max_cycles} cycles"
        )))
    }

    /// Read the latest double-buffered bus snapshot.
    pub fn read_snapshot(&self) -> BusSnapshot {
        self.snapshot_store.read()
    }

    /// Inspect the latest double-buffered bus snapshot without cloning it.
    pub fn read_snapshot_with<R>(&self, f: impl FnOnce(&BusSnapshot) -> R) -> R {
        self.snapshot_store.read_with(f)
    }

    /// Obtain a shared handle to the internal triple-buffered snapshot store so external
    /// threads (e.g., `ecat-daemon` telemetry streamers) can read directly with zero extra copies.
    pub fn shared_snapshot(&self) -> Arc<DoubleBuffer<BusSnapshot>> {
        Arc::clone(&self.snapshot_store)
    }

    /// Execute one deterministic EtherCAT cycle:
    /// 1. Exchange raw PDO frames with transport backend (`WKC`)
    /// 2. Feed received TxPDO bytes into each slave state machine
    /// 3. Advance handshake / RTT ping-pong / telemetry decoding
    /// 4. Enforce watchdog safe zero-torque outputs if tripped
    /// 5. Pack RxPDO output frames and update snapshots + jitter telemetry
    pub fn step(&mut self) -> Result<(), MasterError> {
        if self.state != EcatState::Op {
            return Err(MasterError::NotOperational(self.state));
        }
        let cycle_start = Instant::now();
        self.cycle_count += 1;

        // 1. Exchange process data with EtherCAT bus
        let wkc = self
            .backend
            .exchange(&self.raw_outputs, &mut self.raw_inputs)?;
        self.last_wkc = wkc;

        // 2. Copy inputs into slave buffers & run per-slave cycle logic
        let now = Instant::now();
        for (i, slave) in self.slaves.iter_mut().enumerate() {
            slave.on_receive(&self.raw_inputs[i]);
            if slave.is_configured() {
                slave.on_cycle(now);
            }
        }

        if !self.all_ready_logged && self.all_slaves_ready() {
            self.all_ready_logged = true;
            info!(
                slaves = self.slaves.len(),
                cycle = self.cycle_count,
                "========== All slave(s) ready, system started =========="
            );
        }

        // 3. Enforce watchdog safe outputs if control thread stalled (edge-triggered logging)
        let wd_tripped = self.watchdog.check(now).is_tripped();
        if wd_tripped && !self.watchdog_was_tripped {
            self.watchdog_was_tripped = true;
            warn!("Watchdog tripped! Overriding all slaves with safe init outputs.");
        } else if !wd_tripped && self.watchdog_was_tripped {
            self.watchdog_was_tripped = false;
            info!("Watchdog heartbeat restored; resuming normal slave outputs.");
        }

        // 4. Transfer slave outputs back into raw EtherCAT TX buffers
        for (i, slave) in self.slaves.iter_mut().enumerate() {
            if wd_tripped {
                slave.write_safe_outputs();
            }
            slave.on_transmit(&mut self.raw_outputs[i]);
        }

        self.publish_snapshot();
        self.jitter.record(cycle_start.elapsed());
        Ok(())
    }

    /// Health-checker & hot-recovery pass mirroring `EthercatNode::state_check_callback`.
    ///
    /// Detects WKC drops, triggers `on_connection_lost` (reset/backup), reconfigures
    /// reconnected slaves (rejecting mismatched SNs), and triggers `pre_recover` to
    /// resend SDO arguments and restore outputs.
    pub fn check_health_and_recover(&mut self) -> Result<(), MasterError> {
        let expected_wkc = self.backend.expected_wkc();
        if self.last_wkc >= expected_wkc && self.slaves.iter().all(|s| s.is_ready()) {
            return Ok(());
        }

        for slave in &mut self.slaves {
            let idx = slave.index();
            let al = self.backend.read_state(idx)?;
            if al == EcatState::Op {
                continue;
            }

            match al {
                EcatState::None => {
                    if !slave.is_connection_lost_handled()
                        && (slave.is_ready() || slave.is_configured())
                    {
                        error!(slave_idx = idx, sn = slave.sn(), "Slave connection lost");
                        slave.reset_state();
                        slave.on_connection_lost();
                    }
                }
                EcatState::Init => {
                    // Attempt SDO reconfiguration (also enforces SN match check)
                    self.backend.request_state(idx, EcatState::PreOp)?;
                    match slave.configure(&mut self.backend, &self.topology) {
                        Ok(()) => {
                            self.backend.request_state(idx, EcatState::SafeOp)?;
                            slave.pre_recover();
                            self.backend.request_state(idx, EcatState::Op)?;
                            info!(
                                slave_idx = idx,
                                sn = slave.sn(),
                                reconnects = slave.reconnected_times(),
                                "Slave reconfigured and returned to OP; resending SDO args"
                            );
                        }
                        Err(MasterError::RecoveryRejected { .. }) => {
                            let _ = self.backend.request_state(idx, EcatState::Init);
                        }
                        Err(e) => {
                            warn!(slave_idx = idx, error = %e, "Slave reconfiguration attempt failed");
                        }
                    }
                }
                EcatState::SafeOp if !slave.is_recover_rejected() => {
                    slave.pre_recover();
                    self.backend.request_state(idx, EcatState::Op)?;
                    info!(
                        slave_idx = idx,
                        sn = slave.sn(),
                        "Slave returned to OP from SAFE_OP; resending SDO args"
                    );
                }
                _ if !slave.is_recover_rejected() => {
                    if slave.is_ready() {
                        slave.reset_state();
                        slave.on_connection_lost();
                    }
                    self.backend.request_state(idx, EcatState::Init)?;
                }
                _ => {}
            }
        }

        self.publish_snapshot();
        Ok(())
    }

    /// Graceful shutdown mirroring `EthercatNode::do_shutdown`:
    /// overrides all outputs with safe init values, transmits safe frames, and returns slaves to `INIT`.
    pub fn shutdown(&mut self) -> Result<(), MasterError> {
        if self.state == EcatState::Op {
            for (i, slave) in self.slaves.iter_mut().enumerate() {
                slave.write_safe_outputs();
                slave.on_transmit(&mut self.raw_outputs[i]);
            }
            let _ = self
                .backend
                .exchange(&self.raw_outputs, &mut self.raw_inputs);
        }
        let _ = self.backend.request_state(0, EcatState::Init);
        self.state = EcatState::Init;
        self.publish_snapshot();
        info!("Safe outputs sent and all slaves transitioned back to INIT");
        Ok(())
    }

    pub fn state(&self) -> EcatState {
        self.state
    }

    pub fn cycle_count(&self) -> u64 {
        self.cycle_count
    }

    pub fn last_wkc(&self) -> u16 {
        self.last_wkc
    }

    pub fn expected_wkc(&self) -> u16 {
        self.backend.expected_wkc()
    }

    pub fn jitter_stats(&self) -> &JitterStats {
        &self.jitter
    }

    fn populate_snapshot(&self, snap: &mut BusSnapshot) {
        snap.cycle_count = self.cycle_count;
        snap.state = Some(self.state);
        snap.wkc = self.last_wkc;
        snap.expected_wkc = self.backend.expected_wkc();
        snap.all_ready = self.all_slaves_ready();

        if snap.slaves.len() == self.slaves.len() {
            for (dst, slave) in snap.slaves.iter_mut().zip(&self.slaves) {
                slave.write_snapshot_into(dst);
            }
        } else {
            snap.slaves.clear();
            snap.slaves.reserve(self.slaves.len());
            for slave in &self.slaves {
                snap.slaves.push(slave.snapshot());
            }
        }
    }

    fn publish_snapshot(&self) {
        // Non-blocking in-place update on steady-state 1 kHz cycles (zero heap allocation
        // and zero priority inversion behind slow telemetry readers).
        let _ = self
            .snapshot_store
            .try_update_in_place(|snap| self.populate_snapshot(snap));
    }
}

#[cfg(test)]
mod tests {
    use aim_ecat_protocol::devices::TaskFeedback;
    use aim_ecat_protocol::devices::dji::{DjiMotorCmd, DjiMotorGroupCmd};

    use super::*;
    use crate::backend::MockBackend;

    const SAMPLE_YAML: &str = r#"
interface: mock0
cycle_us: 1000
watchdog_timeout_ms: 50
slaves:
  - sn4587574:
      sdo_len: !uint16_t 42
      task_count: !uint8_t 3
      latency_pub_topic: !std::string '/ecat/sn4587574/latency'
      tasks:
        - app_1:
            sdowrite_task_type: !uint8_t 5
            conf_connection_lost_read_action: !uint8_t 0x02
            sdowrite_connection_lost_write_action: !uint8_t 0x02
            pub_topic: !std::string '/ecat/sn4587574/app1/read'
            pdoread_offset: !uint16_t 0
            sub_topic: !std::string '/ecat/sn4587574/app1/write'
            pdowrite_offset: !uint16_t 0
            sdowrite_control_period: !uint16_t 1
            sdowrite_can_packet_id: !uint32_t 0x200
            sdowrite_motor1_can_id: !uint32_t 0x201
            sdowrite_motor2_can_id: !uint32_t 0
            sdowrite_motor3_can_id: !uint32_t 0
            sdowrite_motor4_can_id: !uint32_t 0
            sdowrite_can_inst: !uint8_t 1
            sdowrite_motor1_control_type: !uint8_t 1
        - app_2:
            sdowrite_task_type: !uint8_t 3
            conf_connection_lost_read_action: !uint8_t 0x02
            pub_topic: !std::string '/ecat/sn4587574/app2/read'
            pdoread_offset: !uint16_t 9
            sdowrite_can_inst: !uint8_t 1
            sdowrite_packet1_id: !uint32_t 0x181
            sdowrite_packet2_id: !uint32_t 0x281
            sdowrite_packet3_id: !uint32_t 0x381
            conf_frame_name: !std::string 'imu_link'
        - app_3:
            sdowrite_task_type: !uint8_t 1
            conf_connection_lost_read_action: !uint8_t 0x02
            pub_topic: !std::string '/ecat/sn4587574/app3/read'
            pdoread_offset: !uint16_t 30
"#;

    #[test]
    fn full_sdo_handshake_and_dji_motor_simulation() {
        let topo = TopologyConfig::from_yaml_str(SAMPLE_YAML).unwrap();
        let expected_args = topo.slaves[0].compile_arg_buf().unwrap();

        let mut master = EcatMaster::new(topo, MockBackend::new());
        master.start().unwrap();
        assert_eq!(master.state(), EcatState::Op);

        let handshake_cycles = master.wait_until_ready(500).unwrap();
        assert!(handshake_cycles >= expected_args.len());
        assert!(master.all_slaves_ready());
        // Verify mock firmware received byte-for-byte identical SDO arguments!
        assert_eq!(
            master.backend().slaves()[0].received_arg_bytes(),
            expected_args.as_slice()
        );

        // Command DJI motor 1 with 1000 current and run 20 cycles
        let mut cmd = DjiMotorGroupCmd::default();
        cmd.motors[0] = DjiMotorCmd {
            enable: 1,
            cmd: 1000,
        };
        for _ in 0..20 {
            master
                .write_task_command(0, 0, &TaskCommand::DjiMotor(cmd))
                .unwrap();
            master.step().unwrap();
        }

        let snap = master.read_snapshot();
        assert!(snap.all_ready);
        assert_eq!(snap.wkc, snap.expected_wkc);
        assert_eq!(snap.slaves[0].tasks.len(), 3);

        match snap.slaves[0].tasks[0].feedback {
            TaskFeedback::DjiMotor(dji) => {
                assert_eq!(dji.motors[0].online, 1);
                assert!(
                    dji.motors[0].rpm > 100,
                    "expected motor rpm > 100, got {}",
                    dji.motors[0].rpm
                );
            }
            other => panic!("unexpected feedback: {other:?}"),
        }

        master.shutdown().unwrap();
        assert_eq!(master.state(), EcatState::Init);
    }

    #[test]
    fn hot_reconnect_recovery_and_wrong_board_rejection() {
        let topo = TopologyConfig::from_yaml_str(SAMPLE_YAML).unwrap();
        let mut master = EcatMaster::new(topo, MockBackend::new());
        master.start().unwrap();
        master.wait_until_ready(500).unwrap();

        // 1. Inject cable disconnect -> WKC drops -> health check resets telemetry
        master.backend_mut().inject_disconnect(1);
        master.step().unwrap();
        assert_eq!(master.last_wkc(), 0);
        master.check_health_and_recover().unwrap();
        assert!(!master.all_slaves_ready());

        // 2. Reconnect SAME board SN -> reconfigures, resends args, becomes ready again!
        master.backend_mut().inject_reconnect(1, None);
        master.check_health_and_recover().unwrap();
        master.wait_until_ready(500).unwrap();
        assert_eq!(master.slaves()[0].reconnected_times(), 1);

        // 3. Disconnect and plug in a DIFFERENT board SN -> MUST reject recovery!
        master.backend_mut().inject_disconnect(1);
        master.step().unwrap();
        master.check_health_and_recover().unwrap();

        master.backend_mut().inject_reconnect(1, Some(9999999));
        master.check_health_and_recover().unwrap();
        assert!(master.slaves()[0].is_recover_rejected());
        assert!(!master.all_slaves_ready());
    }
}
