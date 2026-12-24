//! Full closed-loop integration test:
//! Real `aim-ecat-master::EcatMaster` <-> Real `aim-ax58100::Ax58100Controller` (over simulated ET1100 SPI PDI)
//! <-> Real `aim-slave-core::UniversalSlaveRuntime` (STM32 firmware engine).

use aim_ax58100::regs::al_status_code;
use aim_ax58100::sim::SimulatedAx58100;
use aim_ax58100::{AlState, Ax58100Controller};
use aim_ecat_master::backend::{DiscoveredSlave, TransportBackend};
use aim_ecat_master::master::{EcatMaster, EcatState, MasterError};
use aim_ecat_protocol::config::TopologyConfig;
use aim_ecat_protocol::devices::dji::{DjiMotorCmd, DjiMotorGroupCmd};
use aim_ecat_protocol::devices::{TaskCommand, TaskFeedback};
use aim_ecat_protocol::pdo::AIM_VENDOR_ID;
use aim_slave_core::{CanBusId, CanFrame, SlaveOutputs, UniversalSlaveRuntime};

struct RealFirmwareSlaveNode {
    index: u16,
    controller: Ax58100Controller<SimulatedAx58100>,
    runtime: UniversalSlaveRuntime,
    last_outputs: SlaveOutputs,
}

impl RealFirmwareSlaveNode {
    fn new(index: u16, sn: u32, spec: aim_ecat_protocol::pdo::AimModuleSpec) -> Self {
        let esc = SimulatedAx58100::new(spec.rx_wire_len(), spec.tx_wire_len());
        let mut controller = Ax58100Controller::new(esc);
        let (esc_type, esc_rev, ram_kb) = controller.init().expect("AX58100 init failed");
        assert_eq!(esc_type, 0x11);
        assert_eq!(esc_rev, 0x02);
        assert_eq!(ram_kb, 8);
        Self {
            index,
            controller,
            runtime: UniversalSlaveRuntime::new(sn, spec),
            last_outputs: SlaveOutputs::new(),
        }
    }

    fn poll_mcu(&mut self) {
        self.controller
            .poll(&mut self.runtime, &mut self.last_outputs)
            .expect("MCU AX58100 poll failed");
    }
}

struct FirmwareLoopbackBackend {
    nodes: Vec<RealFirmwareSlaveNode>,
}

impl FirmwareLoopbackBackend {
    fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    fn to_al_state(state: EcatState) -> AlState {
        match state {
            EcatState::Init | EcatState::None | EcatState::Fault => AlState::Init,
            EcatState::PreOp => AlState::PreOp,
            EcatState::SafeOp => AlState::SafeOp,
            EcatState::Op => AlState::Op,
        }
    }

    fn from_al_status(status: u16) -> EcatState {
        if (status & AlState::ERROR_BIT) != 0 {
            return EcatState::Fault;
        }
        match status & 0x0F {
            0x01 => EcatState::Init,
            0x02 => EcatState::PreOp,
            0x04 => EcatState::SafeOp,
            0x08 => EcatState::Op,
            _ => EcatState::None,
        }
    }
}

impl TransportBackend for FirmwareLoopbackBackend {
    fn scan(&mut self, topology: &TopologyConfig) -> Result<Vec<DiscoveredSlave>, MasterError> {
        self.nodes.clear();
        let mut out = Vec::new();
        for (i, cfg) in topology.slaves.iter().enumerate() {
            let idx = (i + 1) as u16;
            let spec = cfg.module_kind.spec();
            self.nodes
                .push(RealFirmwareSlaveNode::new(idx, cfg.sn, spec));
            out.push(DiscoveredSlave {
                index: idx,
                vendor_id: AIM_VENDOR_ID,
                product_code: spec.product_code,
                name: spec.name.to_string(),
            });
        }
        Ok(out)
    }

    fn sdo_read(
        &mut self,
        slave_index: u16,
        index: u16,
        subindex: u8,
        buf: &mut [u8],
    ) -> Result<usize, MasterError> {
        let node = self
            .nodes
            .iter_mut()
            .find(|n| n.index == slave_index)
            .ok_or_else(|| MasterError::Transport("slave not found".into()))?;
        node.controller
            .esc_mut()
            .inner_mut()
            .master_post_sdo_read(index, subindex);
        node.poll_mcu();
        let (cmd, len) = node
            .controller
            .esc_mut()
            .inner_mut()
            .master_read_sdo_response(buf)
            .ok_or_else(|| MasterError::Transport("no SDO response in SM1".into()))?;
        if cmd == 0x80 {
            return Err(MasterError::Transport(format!(
                "SDO abort on read 0x{index:04X}:0x{subindex:02X}"
            )));
        }
        Ok(len)
    }

    fn sdo_write(
        &mut self,
        slave_index: u16,
        index: u16,
        subindex: u8,
        data: &[u8],
    ) -> Result<(), MasterError> {
        let node = self
            .nodes
            .iter_mut()
            .find(|n| n.index == slave_index)
            .ok_or_else(|| MasterError::Transport("slave not found".into()))?;
        node.controller
            .esc_mut()
            .inner_mut()
            .master_post_sdo_write(index, subindex, data);
        node.poll_mcu();
        let mut scratch = [0u8; 16];
        let (cmd, _) = node
            .controller
            .esc_mut()
            .inner_mut()
            .master_read_sdo_response(&mut scratch)
            .ok_or_else(|| MasterError::Transport("no SDO response in SM1".into()))?;
        if cmd == 0x80 {
            return Err(MasterError::Transport(format!(
                "SDO abort on write 0x{index:04X}:0x{subindex:02X}"
            )));
        }
        Ok(())
    }

    fn request_state(&mut self, slave_index: u16, state: EcatState) -> Result<(), MasterError> {
        let al = Self::to_al_state(state);
        for node in &mut self.nodes {
            if slave_index == 0 || node.index == slave_index {
                node.controller
                    .esc_mut()
                    .inner_mut()
                    .master_request_state(al);
                node.poll_mcu();
            }
        }
        Ok(())
    }

    fn read_state(&mut self, slave_index: u16) -> Result<EcatState, MasterError> {
        let node = self
            .nodes
            .iter()
            .find(|n| n.index == slave_index)
            .ok_or_else(|| MasterError::Transport("slave not found".into()))?;
        let raw = node.controller.esc().inner().master_read_al_status();
        Ok(Self::from_al_status(raw))
    }

    fn exchange(
        &mut self,
        outputs: &[Vec<u8>],
        inputs: &mut [Vec<u8>],
    ) -> Result<u16, MasterError> {
        let mut wkc = 0u16;
        for (i, node) in self.nodes.iter_mut().enumerate() {
            if node.controller.al_state() != AlState::Op {
                continue;
            }
            if let (Some(out), Some(inp)) = (outputs.get(i), inputs.get_mut(i)) {
                node.controller
                    .esc_mut()
                    .inner_mut()
                    .master_write_rxpdo(out);
                node.poll_mcu();
                node.controller.esc().inner().master_read_txpdo(inp);
                wkc += 3;
            }
        }
        Ok(wkc)
    }

    fn expected_wkc(&self) -> u16 {
        (self.nodes.len() as u16) * 3
    }
}

#[test]
fn master_and_stm32_rust_firmware_full_bench_closed_loop() {
    let yaml = include_str!("../../../configs/topology/ax58100_bench.yaml");
    let topo = TopologyConfig::from_yaml_str(yaml).unwrap();

    let mut master = EcatMaster::new(topo, FirmwareLoopbackBackend::new());
    master
        .start()
        .expect("Master start against Rust AX58100+STM32 firmware failed");

    // Drive handshake cycles until slave enters operational state
    for _ in 0..120 {
        master.step().unwrap();
        if master.all_slaves_ready() {
            break;
        }
    }
    assert!(
        master.all_slaves_ready(),
        "Master and Rust STM32 firmware did not reach OP READY"
    );

    // Inject real DJI motor CAN feedback (0x201) into the STM32 firmware
    master.backend_mut().nodes[0]
        .runtime
        .on_can_rx(&CanFrame::standard(
            CanBusId::Can1,
            0x201,
            [0x08, 0x00, 0x03, 0xE8, 0x01, 0x90, 41, 0], // ecd=2048, rpm=1000, cur=400, temp=41
        ));

    // Command motor 0 to 1500 raw current from the master
    let mut cmd = DjiMotorGroupCmd::default();
    cmd.motors[0] = DjiMotorCmd {
        enable: 1,
        cmd: 1500,
    };
    master
        .write_task_command(0, 0, &TaskCommand::DjiMotor(cmd))
        .unwrap();

    // Step 2 cycles so command reaches STM32 and TxPDO returns to master
    master.step().unwrap();
    master.step().unwrap();

    // Verify the STM32 firmware emitted the exact big-endian DJI CAN frame 0x200
    let emitted = master.backend().nodes[0].last_outputs.can_frames();
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].id, 0x200);
    assert_eq!(&emitted[0].data[0..2], &1500i16.to_be_bytes());

    // Verify the master decoded the exact DJI motor telemetry reported by STM32
    let snap = master.read_snapshot();
    let TaskFeedback::DjiMotor(fb) = snap.slaves[0].tasks[0].feedback else {
        panic!("expected DjiMotor feedback");
    };
    assert_eq!(fb.motors[0].online, 1);
    assert_eq!(fb.motors[0].ecd, 2048);
    assert_eq!(fb.motors[0].rpm, 1000);
    assert_eq!(fb.motors[0].temperature, 41);

    // Trigger AX58100 PDI Watchdog expiry -> STM32 must zero motor current & drop to SAFE-OP+ERROR
    let node = &mut master.backend_mut().nodes[0];
    node.controller.esc_mut().inner_mut().trigger_pdi_watchdog();
    let res = node
        .controller
        .poll(&mut node.runtime, &mut node.last_outputs)
        .unwrap();
    assert!(res.watchdog_expired);
    assert_eq!(res.al_state, AlState::SafeOp);
    assert_eq!(
        node.controller.esc().inner().master_read_al_status_code(),
        al_status_code::SM_WATCHDOG_EXPIRED
    );
    assert_eq!(node.last_outputs.can_frames().len(), 1);
    assert_eq!(node.last_outputs.can_frames()[0].id, 0x200);
    assert_eq!(node.last_outputs.can_frames()[0].data, [0u8; 8]);
}

#[test]
fn master_and_stm32_rust_firmware_large_pdo_robot_full() {
    let yaml = include_str!("../../../configs/topology/robot_full_example.yaml");
    let topo = TopologyConfig::from_yaml_str(yaml).unwrap();

    let mut master = EcatMaster::new(topo, FirmwareLoopbackBackend::new());
    master
        .start()
        .expect("Master start on Large PDO 0x04 failed");

    for _ in 0..150 {
        master.step().unwrap();
        if master.all_slaves_ready() {
            break;
        }
    }
    assert!(master.all_slaves_ready());
    assert_eq!(master.backend().nodes[0].runtime.task_count(), 5);

    // Verify CoE PDO mapping objects `0x1C00`, `0x1C12`, `0x1C13`, `0x1600`, `0x1A00` for Large PDO (0x04)
    let mut sdo_buf = [0u8; 16];
    let n = master
        .backend_mut()
        .sdo_read(1, 0x1A00, 0x00, &mut sdo_buf)
        .unwrap();
    assert_eq!(n, 1);
    // 1 byte slave_status + 14 * 8 bytes (112B) = 15 mapped entries
    assert_eq!(sdo_buf[0], 15);
    let n2 = master
        .backend_mut()
        .sdo_read(1, 0x1600, 0x00, &mut sdo_buf)
        .unwrap();
    assert_eq!(n2, 1);
    // 1 byte master_status + 10 * 8 bytes (80B) = 11 mapped entries
    assert_eq!(sdo_buf[0], 11);
}

#[test]
fn master_and_stm32_firmware_hot_reconnect_recovery() {
    let yaml = include_str!("../../../configs/topology/ax58100_bench.yaml");
    let topo = TopologyConfig::from_yaml_str(yaml).unwrap();

    let mut master = EcatMaster::new(topo, FirmwareLoopbackBackend::new());
    master.start().unwrap();
    for _ in 0..120 {
        master.step().unwrap();
        if master.all_slaves_ready() {
            break;
        }
    }
    assert!(master.all_slaves_ready());

    // Simulate power-cycling the STM32+AX58100 slave (drops to INIT, wipes dynamic tasks)
    master
        .backend_mut()
        .request_state(1, EcatState::Init)
        .unwrap();
    assert_eq!(master.backend().nodes[0].runtime.task_count(), 0);

    // Run master step (WKC drops to 0) + health recovery loop -> slave re-handshakes and returns to OP!
    master.step().unwrap();
    master.check_health_and_recover().unwrap();
    for _ in 0..150 {
        master.step().unwrap();
        if master.all_slaves_ready() {
            break;
        }
    }
    assert!(master.all_slaves_ready());
    assert_eq!(master.backend().nodes[0].runtime.task_count(), 3);
    assert!(master.slaves()[0].reconnected_times() >= 1);
}
