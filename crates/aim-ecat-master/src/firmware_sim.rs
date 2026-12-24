//! `FirmwareSimBackend`: Full pure-Rust STM32 slave firmware loopback simulator
//! (`aim-ax58100::Ax58100Controller` + `aim-slave-core::UniversalSlaveRuntime`)
//! with a virtual CAN/UART peripheral plant responding to emitted actuator frames.

use aim_ax58100::sim::SimulatedAx58100;
use aim_ax58100::{AlState, Ax58100Controller};
use aim_ecat_protocol::config::{SlaveModuleConfig, TopologyConfig};
use aim_ecat_protocol::devices::TaskKind;
use aim_ecat_protocol::devices::imu::ImuFrame;
use aim_ecat_protocol::devices::rc::{DjiRcFrame, RcSwitch};
use aim_ecat_protocol::pdo::AIM_VENDOR_ID;
use aim_slave_core::{CanBusId, CanFrame, SlaveOutputs, UniversalSlaveRuntime};
use tracing::info;

use crate::backend::{DiscoveredSlave, TransportBackend};
use crate::master::{EcatState, MasterError};

struct VirtualPlant {
    tick: u64,
    dji_ecd: [f32; 4],
    dji_rpm: [f32; 4],
    lk_ecd: [f32; 4],
    lk_spd: [f32; 4],
}

impl Default for VirtualPlant {
    fn default() -> Self {
        Self {
            tick: 0,
            dji_ecd: [2048.0; 4],
            dji_rpm: [0.0; 4],
            lk_ecd: [1000.0; 4],
            lk_spd: [0.0; 4],
        }
    }
}

struct FirmwareNode {
    index: u16,
    cfg: SlaveModuleConfig,
    controller: Ax58100Controller<SimulatedAx58100>,
    runtime: UniversalSlaveRuntime,
    outputs: SlaveOutputs,
    plant: VirtualPlant,
}

impl FirmwareNode {
    fn new(index: u16, cfg: SlaveModuleConfig) -> Result<Self, MasterError> {
        let spec = cfg.module_kind.spec();
        let esc = SimulatedAx58100::new(spec.rx_wire_len(), spec.tx_wire_len());
        let mut controller = Ax58100Controller::new(esc);
        controller
            .init()
            .map_err(|_| MasterError::Transport("simulated AX58100 init failed".into()))?;
        Ok(Self {
            index,
            runtime: UniversalSlaveRuntime::new(cfg.sn, spec),
            cfg,
            controller,
            outputs: SlaveOutputs::new(),
            plant: VirtualPlant::default(),
        })
    }

    fn poll_mcu(&mut self) -> Result<(), MasterError> {
        self.controller
            .poll(&mut self.runtime, &mut self.outputs)
            .map_err(|_| MasterError::Transport("AX58100 SPI poll failed".into()))?;
        Ok(())
    }

    /// Feed realistic CAN / UART responses back into the simulated STM32 firmware
    /// based on its emitted actuator frames.
    fn step_virtual_plant(&mut self) {
        self.plant.tick = self.plant.tick.wrapping_add(1);

        let mut emitted = [CanFrame::default(); 24];
        let count = self.outputs.can_frames().len().min(emitted.len());
        emitted[..count].copy_from_slice(&self.outputs.can_frames()[..count]);

        for frame in &emitted[..count] {
            for task in &self.cfg.tasks {
                match task.kind {
                    TaskKind::DjiMotor(c) if c.can_packet_id == frame.id => {
                        for i in 0..4 {
                            if !c.motors[i].is_enabled() {
                                continue;
                            }
                            let cur =
                                i16::from_be_bytes([frame.data[i * 2], frame.data[i * 2 + 1]]);
                            let target_rpm = cur as f32 * 0.5;
                            self.plant.dji_rpm[i] += (target_rpm - self.plant.dji_rpm[i]) * 0.15;
                            let d_ecd = (self.plant.dji_rpm[i] / 60.0) * 8192.0 * 0.001;
                            self.plant.dji_ecd[i] =
                                (self.plant.dji_ecd[i] + d_ecd).rem_euclid(8192.0);
                            let ecd = (self.plant.dji_ecd[i] as u16).to_be_bytes();
                            let rpm = (self.plant.dji_rpm[i] as i16).to_be_bytes();
                            let c_be = cur.to_be_bytes();
                            self.runtime.on_can_rx(&CanFrame::standard(
                                CanBusId::from_inst(c.can_inst),
                                c.motors[i].can_id,
                                [ecd[0], ecd[1], rpm[0], rpm[1], c_be[0], c_be[1], 37, 0],
                            ));
                        }
                    }
                    TaskKind::LkMotor(c) if c.control_type.is_broadcast() && frame.id == 0x280 => {
                        for i in 0..4 {
                            let cur =
                                i16::from_le_bytes([frame.data[i * 2], frame.data[i * 2 + 1]]);
                            self.plant.lk_spd[i] +=
                                (cur as f32 * 0.4 - self.plant.lk_spd[i]) * 0.15;
                            self.plant.lk_ecd[i] = (self.plant.lk_ecd[i]
                                + self.plant.lk_spd[i] * 0.05)
                                .rem_euclid(65536.0);
                            let c_le = cur.to_le_bytes();
                            let s_le = (self.plant.lk_spd[i] as i16).to_le_bytes();
                            let e_le = (self.plant.lk_ecd[i] as u16).to_le_bytes();
                            self.runtime.on_can_rx(&CanFrame::standard(
                                CanBusId::from_inst(c.can_inst),
                                0x141 + i as u32,
                                [
                                    0xA1, 35, c_le[0], c_le[1], s_le[0], s_le[1], e_le[0], e_le[1],
                                ],
                            ));
                        }
                    }
                    TaskKind::SuperCap(c) if c.chassis_to_cap_id == frame.id => {
                        let status = if frame.data[1] != 0 { 1 } else { 0 };
                        self.runtime.on_can_rx(&CanFrame::standard(
                            CanBusId::from_inst(c.can_inst),
                            c.cap_to_chassis_id,
                            [1, status, 94, 48, 24, 42, 0, 0],
                        ));
                    }
                    TaskKind::DmMotor(c)
                        if frame.id == u32::from(c.can_id)
                            || frame.id == u32::from(c.can_id) + 0x100
                            || frame.id == u32::from(c.can_id) + 0x200 =>
                    {
                        let state_nibble =
                            if frame.data == aim_slave_core::devices::DM_DISABLE_PAYLOAD {
                                0x00
                            } else {
                                0x10
                            };
                        let id_nibble = (c.can_id & 0x0F) as u8;
                        self.runtime.on_can_rx(&CanFrame::standard(
                            CanBusId::from_inst(c.can_inst),
                            u32::from(c.master_id),
                            [
                                state_nibble | id_nibble,
                                0x80,
                                0x00,
                                0x80,
                                0x08,
                                0x00,
                                38,
                                40,
                            ],
                        ));
                    }
                    _ => {}
                }
            }
        }

        for task in &self.cfg.tasks {
            match task.kind {
                TaskKind::HipnucImuCan(c) => {
                    let imu = ImuFrame {
                        quat: [1.0, 0.0, 0.0, 0.0],
                        accel: [0.0, 0.0, 9.81],
                        gyro: [0.001 * ((self.plant.tick % 10) as f32 - 5.0), 0.0, 0.0],
                    };
                    let mut buf = [0u8; 21];
                    if imu.encode_pdo(&mut buf, 0).is_ok() {
                        let bus = CanBusId::from_inst(c.can_inst);
                        let mut p1 = [0u8; 8];
                        p1.copy_from_slice(&buf[0..8]);
                        let mut p2 = [0u8; 8];
                        p2[..6].copy_from_slice(&buf[8..14]);
                        let mut p3 = [0u8; 8];
                        p3[..6].copy_from_slice(&buf[14..20]);
                        self.runtime
                            .on_can_rx(&CanFrame::standard(bus, c.packet1_id, p1));
                        self.runtime
                            .on_can_rx(&CanFrame::standard(bus, c.packet2_id, p2));
                        self.runtime
                            .on_can_rx(&CanFrame::standard(bus, c.packet3_id, p3));
                    }
                }
                TaskKind::DjiRc => {
                    let rc = DjiRcFrame {
                        left_switch: RcSwitch::Mid,
                        right_switch: RcSwitch::Mid,
                        online: true,
                        ..Default::default()
                    };
                    let mut pdo = [0u8; 19];
                    if rc.encode_pdo(&mut pdo, 0).is_ok() {
                        let mut raw18 = [0u8; 18];
                        raw18.copy_from_slice(&pdo[..18]);
                        self.runtime.on_dbus_rx(&raw18);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Shared pure-Rust STM32 firmware (`aim-ax58100` + `aim-slave-core`) transport backend
/// used by both `ecat-cli` and `ecat-daemon` for full-stack host loopback verification.
#[derive(Default)]
pub struct FirmwareSimBackend {
    nodes: Vec<FirmwareNode>,
}

impl FirmwareSimBackend {
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    fn to_al(state: EcatState) -> AlState {
        match state {
            EcatState::Init | EcatState::None | EcatState::Fault => AlState::Init,
            EcatState::PreOp => AlState::PreOp,
            EcatState::SafeOp => AlState::SafeOp,
            EcatState::Op => AlState::Op,
        }
    }

    fn from_al(status: u16) -> EcatState {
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

impl TransportBackend for FirmwareSimBackend {
    fn scan(&mut self, topology: &TopologyConfig) -> Result<Vec<DiscoveredSlave>, MasterError> {
        self.nodes.clear();
        let mut discovered = Vec::new();
        for (i, cfg) in topology.slaves.iter().enumerate() {
            let idx = (i + 1) as u16;
            let spec = cfg.module_kind.spec();
            self.nodes.push(FirmwareNode::new(idx, cfg.clone())?);
            discovered.push(DiscoveredSlave {
                index: idx,
                vendor_id: AIM_VENDOR_ID,
                product_code: spec.product_code,
                name: spec.name.to_string(),
            });
        }
        info!(
            interface = %topology.interface,
            slaves = self.nodes.len(),
            "FirmwareSimBackend initialized real Rust AX58100 + STM32 slave stack"
        );
        Ok(discovered)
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
        node.poll_mcu()?;
        let (cmd, len) = node
            .controller
            .esc_mut()
            .inner_mut()
            .master_read_sdo_response(buf)
            .ok_or_else(|| MasterError::Transport("missing CoE SDO upload response".into()))?;
        if cmd == 0x80 {
            return Err(MasterError::Transport(format!(
                "CoE SDO abort on read 0x{index:04X}:0x{subindex:02X}"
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
        node.poll_mcu()?;
        let mut scratch = [0u8; 16];
        let (cmd, _) = node
            .controller
            .esc_mut()
            .inner_mut()
            .master_read_sdo_response(&mut scratch)
            .ok_or_else(|| MasterError::Transport("missing CoE SDO download response".into()))?;
        if cmd == 0x80 {
            return Err(MasterError::Transport(format!(
                "CoE SDO abort on write 0x{index:04X}:0x{subindex:02X}"
            )));
        }
        Ok(())
    }

    fn request_state(&mut self, slave_index: u16, state: EcatState) -> Result<(), MasterError> {
        let al = Self::to_al(state);
        for node in &mut self.nodes {
            if slave_index == 0 || node.index == slave_index {
                node.controller
                    .esc_mut()
                    .inner_mut()
                    .master_request_state(al);
                node.poll_mcu()?;
            }
        }
        Ok(())
    }

    fn read_state(&mut self, slave_index: u16) -> Result<EcatState, MasterError> {
        let node = self
            .nodes
            .iter_mut()
            .find(|n| n.index == slave_index)
            .ok_or_else(|| MasterError::Transport("slave not found".into()))?;
        let raw = node.controller.esc().inner().master_read_al_status();
        Ok(Self::from_al(raw))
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
                node.poll_mcu()?;
                node.step_virtual_plant();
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
