//! EtherCAT transport backend abstraction (`TransportBackend`) and a high-fidelity
//! STM32H750 / HPM6E80 Universal Module virtual slave simulator (`MockBackend`).

use aim_ecat_protocol::config::{SlaveModuleConfig, TopologyConfig};
use aim_ecat_protocol::devices::TaskKind;
use aim_ecat_protocol::devices::damiao::{DamiaoFeedback, DmMotorCmd, DmMotorState};
use aim_ecat_protocol::devices::dd_motor::{DdMotorGroupCmd, DdMotorGroupFeedback};
use aim_ecat_protocol::devices::dji::{DjiMotorGroupCmd, DjiMotorGroupFeedback};
use aim_ecat_protocol::devices::imu::ImuFrame;
use aim_ecat_protocol::devices::lk_motor::{LkMotorCmd, LkMultiFeedback, LkSingleFeedback};
use aim_ecat_protocol::devices::rc::{DjiRcFrame, RcSwitch, SbusRcFrame, Vt13RcFrame};
use aim_ecat_protocol::devices::sensors::{
    CanPmuFrame, Ms5837Frame, SuperCapCmd, SuperCapFeedback, SuperCapState,
};
use aim_ecat_protocol::pdo::{
    AIM_VENDOR_ID, AimModuleSpec, ArgTransferFrame, master_status, sdo, slave_status,
};
use tracing::info;

use crate::master::{EcatState, MasterError};

/// Identity metadata discovered during EtherCAT bus enumeration (`ec_config_init`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredSlave {
    /// 1-based EtherCAT slave index (matching SOEM `ec_slave[1..=N]`).
    pub index: u16,
    pub vendor_id: u32,
    pub product_code: u32,
    pub name: String,
}

/// Hardware transport abstraction (implemented by [`MockBackend`] and future `ethercrab`/SOEM NIC backends).
pub trait TransportBackend: Send {
    /// Discover all slaves on the daisy-chain bus.
    fn scan(&mut self, topology: &TopologyConfig) -> Result<Vec<DiscoveredSlave>, MasterError>;

    /// Read a CoE SDO object (`index:subindex`) from slave `slave_index` (1-based).
    fn sdo_read(
        &mut self,
        slave_index: u16,
        index: u16,
        subindex: u8,
        buf: &mut [u8],
    ) -> Result<usize, MasterError>;

    /// Write a CoE SDO object (`index:subindex`) to slave `slave_index` (1-based).
    fn sdo_write(
        &mut self,
        slave_index: u16,
        index: u16,
        subindex: u8,
        data: &[u8],
    ) -> Result<(), MasterError>;

    /// Request an EtherCAT AL state transition (`slave_index == 0` broadcasts to all slaves).
    fn request_state(&mut self, slave_index: u16, state: EcatState) -> Result<(), MasterError>;

    /// Read current EtherCAT AL state of slave `slave_index` (1-based).
    fn read_state(&mut self, slave_index: u16) -> Result<EcatState, MasterError>;

    /// Exchange cyclic process data for all slaves (`outputs` = Master->Slave, `inputs` = Slave->Master).
    /// Returns the observed Working Counter (`WKC`).
    fn exchange(&mut self, outputs: &[Vec<u8>], inputs: &mut [Vec<u8>])
    -> Result<u16, MasterError>;

    /// Expected Working Counter when all slaves are healthy and operational.
    fn expected_wkc(&self) -> u16;
}

/// Simulated plant physics state separated from `config` so `simulate_tasks`
/// runs with zero heap allocations per 1 kHz cycle.
#[derive(Debug, Clone)]
struct MockPhysicsState {
    tick: u64,
    dji_ecd: [f32; 4],
    dji_rpm: [f32; 4],
    dm_pos: f32,
    dm_vel: f32,
    lk_ecd: [f32; 4],
    lk_spd: [f32; 4],
    dd_ecd: [f32; 4],
    dd_rpm: [f32; 4],
}

impl Default for MockPhysicsState {
    fn default() -> Self {
        Self {
            tick: 0,
            dji_ecd: [2048.0; 4],
            dji_rpm: [0.0; 4],
            dm_pos: 0.0,
            dm_vel: 0.0,
            lk_ecd: [1000.0; 4],
            lk_spd: [0.0; 4],
            dd_ecd: [512.0; 4],
            dd_rpm: [0.0; 4],
        }
    }
}

/// Virtual STM32H750 + AX58100 / HPM6E80 Universal Module firmware simulator.
///
/// Faithfully simulates:
/// - CoE SDO `0x1018:04` (SN), `0x100A:00` (SW rev), `0x8000:00` (`sdo_len`)
/// - Byte-by-byte PDO argument handshake (`SLAVE_INITIALIZING` -> echo -> `SLAVE_READY` -> `SLAVE_CONFIRM_READY`)
/// - RTT ping-pong echo (`slave_status = master_status`)
/// - Realistic closed-loop motor/IMU/RC/SuperCap/PMU/MS5837 telemetry generation
/// - Link-loss and power-cycle fault injection for deterministic recovery tests
#[derive(Debug, Clone)]
pub struct MockUniversalSlave {
    pub index: u16,
    pub sn: u32,
    pub sw_rev: u32,
    pub spec: AimModuleSpec,
    pub al_state: EcatState,
    pub disconnected: bool,

    // Firmware handshake state
    expected_sdo_len: u16,
    received_args: Vec<u8>,
    received_mask: Vec<bool>,
    slave_status: u8,
    echo_frame: ArgTransferFrame,

    // Simulated task physics
    config: Option<SlaveModuleConfig>,
    physics: MockPhysicsState,
}

impl MockUniversalSlave {
    pub fn from_config(index: u16, cfg: &SlaveModuleConfig) -> Self {
        let spec = cfg.module_kind.spec();
        Self {
            index,
            sn: cfg.sn,
            sw_rev: spec.min_sw_rev,
            spec,
            al_state: EcatState::Init,
            disconnected: false,
            expected_sdo_len: 0,
            received_args: Vec::new(),
            received_mask: Vec::new(),
            slave_status: slave_status::INITIALIZING,
            echo_frame: ArgTransferFrame::default(),
            config: Some(cfg.clone()),
            physics: MockPhysicsState::default(),
        }
    }

    /// Bytes of `arg_buf` received so far over the byte-by-byte PDO handshake.
    pub fn received_arg_bytes(&self) -> &[u8] {
        &self.received_args
    }

    fn reset_firmware(&mut self) {
        self.slave_status = slave_status::INITIALIZING;
        self.received_args.clear();
        self.received_mask.clear();
        self.echo_frame = ArgTransferFrame::default();
    }

    fn process_exchange(&mut self, output: &[u8], input: &mut [u8]) {
        if input.len() < self.spec.tx_wire_len() || output.len() < self.spec.rx_wire_len() {
            return;
        }
        let m_status = output[0];
        let m_payload = &output[1..self.spec.rx_wire_len()];
        let s_payload = &mut input[1..self.spec.tx_wire_len()];
        s_payload.fill(0);

        // Phase 1: Argument handshake
        if m_status == master_status::SENDING_ARGUMENTS {
            if let Ok(frame) = ArgTransferFrame::decode(m_payload) {
                let idx = usize::from(frame.index);
                if idx >= 1 && idx <= usize::from(self.expected_sdo_len) {
                    self.received_args[idx - 1] = frame.value;
                    self.received_mask[idx - 1] = true;
                    self.echo_frame = frame;
                }
            }
            let _ = self.echo_frame.encode(s_payload);
            if !self.received_mask.is_empty() && self.received_mask.iter().all(|&b| b) {
                self.slave_status = slave_status::READY;
            } else {
                self.slave_status = slave_status::INITIALIZING;
            }
            input[0] = self.slave_status;
            return;
        }

        // Phase 2: Master confirmed ready -> slave confirms ready
        if m_status == master_status::READY && self.slave_status == slave_status::READY {
            self.slave_status = slave_status::CONFIRM_READY;
            input[0] = self.slave_status;
            return;
        }

        // Phase 3: Normal OP -> echo master_status for RTT measurement & simulate tasks
        if m_status >= master_status::READY {
            self.slave_status = m_status;
            self.physics.tick = self.physics.tick.wrapping_add(1);
            if let Some(cfg) = &self.config {
                Self::simulate_tasks(&mut self.physics, cfg, m_payload, s_payload);
            }
        }

        input[0] = self.slave_status;
    }

    fn simulate_tasks(
        phys: &mut MockPhysicsState,
        cfg: &SlaveModuleConfig,
        rx: &[u8],
        tx: &mut [u8],
    ) {
        for task in &cfg.tasks {
            let roff = usize::from(task.pdoread_offset);
            let woff = usize::from(task.pdowrite_offset);
            match task.kind {
                TaskKind::DjiMotor(c) => {
                    let mask = c.enabled_mask();
                    if let Ok(cmd) = DjiMotorGroupCmd::decode_pdo(rx, woff, mask) {
                        let mut fb = DjiMotorGroupFeedback::default();
                        for (i, &is_en) in mask.iter().enumerate() {
                            if !is_en {
                                continue;
                            }
                            let target_rpm = if cmd.motors[i].enable != 0 {
                                cmd.motors[i].cmd as f32 * 0.5
                            } else {
                                0.0
                            };
                            phys.dji_rpm[i] += (target_rpm - phys.dji_rpm[i]) * 0.15;
                            let delta_ecd = (phys.dji_rpm[i] / 60.0) * 8192.0 * 0.001;
                            phys.dji_ecd[i] = (phys.dji_ecd[i] + delta_ecd).rem_euclid(8192.0);

                            fb.motors[i].online = 1;
                            fb.motors[i].ecd = phys.dji_ecd[i] as u16;
                            fb.motors[i].rpm = phys.dji_rpm[i] as i16;
                            fb.motors[i].current = if cmd.motors[i].enable != 0 {
                                cmd.motors[i].cmd
                            } else {
                                0
                            };
                            fb.motors[i].temperature = 36;
                            fb.motors[i].error_code = 0;
                        }
                        let _ = fb.encode_pdo(tx, roff, mask);
                    }
                }
                TaskKind::DmMotor(c) => {
                    if let Ok(cmd) = DmMotorCmd::decode_pdo(rx, woff, c.control_type, &c.limits) {
                        let (enabled, target_vel, torque) = match cmd {
                            DmMotorCmd::Mit(m) => {
                                let t = m.kp * (m.pos_rad - phys.dm_pos)
                                    + m.kd * (m.vel_rad_s - phys.dm_vel)
                                    + m.torque_nm;
                                (m.enable != 0, m.vel_rad_s + t * 0.05, t)
                            }
                            DmMotorCmd::PositionWithSpeedLimit {
                                enable,
                                position,
                                speed,
                            } => {
                                let err = position - phys.dm_pos;
                                let v = err.clamp(-speed.abs(), speed.abs());
                                (enable != 0, v, err * 0.2)
                            }
                            DmMotorCmd::Speed { enable, speed } => {
                                (enable != 0, speed, speed * 0.1)
                            }
                        };
                        if enabled {
                            phys.dm_vel += (target_vel - phys.dm_vel) * 0.2;
                            phys.dm_pos = (phys.dm_pos + phys.dm_vel * 0.001)
                                .clamp(-c.limits.p_max, c.limits.p_max);
                        } else {
                            phys.dm_vel *= 0.9;
                        }
                        let fb = DamiaoFeedback {
                            motor_id: (c.can_id & 0x0F) as u8,
                            state: if enabled {
                                DmMotorState::Enabled
                            } else {
                                DmMotorState::Disabled
                            },
                            online: 1,
                            pos_rad: phys.dm_pos,
                            vel_rad_s: phys.dm_vel,
                            torque_nm: if enabled {
                                torque.clamp(-c.limits.t_max, c.limits.t_max)
                            } else {
                                0.0
                            },
                            temp_mos_c: 38,
                            temp_rotor_c: 40,
                        };
                        let _ = fb.encode_pdo(tx, roff, &c.limits);
                    }
                }
                TaskKind::LkMotor(c) => {
                    if let Ok(cmd) = LkMotorCmd::decode_pdo(rx, woff, c.control_type) {
                        if c.control_type.is_broadcast() {
                            let currents = match cmd {
                                LkMotorCmd::BroadcastCurrent { currents } => currents,
                                _ => [0; 4],
                            };
                            let mut fb = LkMultiFeedback::default();
                            for (i, &cur) in currents.iter().enumerate() {
                                phys.lk_spd[i] += (cur as f32 * 0.4 - phys.lk_spd[i]) * 0.15;
                                phys.lk_ecd[i] =
                                    (phys.lk_ecd[i] + phys.lk_spd[i] * 0.05).rem_euclid(65536.0);
                                fb.motors[i].online = 1;
                                fb.motors[i].current = cur;
                                fb.motors[i].speed = phys.lk_spd[i] as i16;
                                fb.motors[i].encoder = phys.lk_ecd[i] as u16;
                                fb.motors[i].temperature = 35;
                            }
                            let _ = fb.encode_pdo(tx, roff);
                        } else {
                            let (en, cur) = match cmd {
                                LkMotorCmd::OpenloopCurrent { enable, torque }
                                | LkMotorCmd::Torque { enable, torque } => (enable, torque),
                                LkMotorCmd::SpeedWithTorqueLimit {
                                    enable,
                                    torque_limit,
                                    ..
                                } => (enable, torque_limit),
                                LkMotorCmd::MultiRoundPosition { enable, .. }
                                | LkMotorCmd::MultiRoundPositionWithSpeedLimit { enable, .. }
                                | LkMotorCmd::SingleRoundPosition { enable, .. }
                                | LkMotorCmd::SingleRoundPositionWithSpeedLimit {
                                    enable, ..
                                } => (enable, 0),
                                LkMotorCmd::BroadcastCurrent { .. } => (0, 0),
                            };
                            let target = if en != 0 { cur as f32 * 0.4 } else { 0.0 };
                            phys.lk_spd[0] += (target - phys.lk_spd[0]) * 0.15;
                            phys.lk_ecd[0] =
                                (phys.lk_ecd[0] + phys.lk_spd[0] * 0.05).rem_euclid(65536.0);
                            let fb = LkSingleFeedback {
                                online: 1,
                                enabled: u8::from(en != 0),
                                current: if en != 0 { cur } else { 0 },
                                speed: phys.lk_spd[0] as i16,
                                encoder: phys.lk_ecd[0] as u16,
                                temperature: 35,
                            };
                            let _ = fb.encode_pdo(tx, roff);
                        }
                    }
                }
                TaskKind::DdMotor(c) => {
                    let mask = c.enabled_mask();
                    if let Ok(cmd) = DdMotorGroupCmd::decode_pdo(rx, woff, mask) {
                        let mut fb = DdMotorGroupFeedback::default();
                        for (i, &is_en) in mask.iter().enumerate() {
                            if !is_en {
                                continue;
                            }
                            let target = if cmd.motors[i].enable != 0 {
                                cmd.motors[i].cmd as f32 * 0.3
                            } else {
                                0.0
                            };
                            phys.dd_rpm[i] += (target - phys.dd_rpm[i]) * 0.15;
                            phys.dd_ecd[i] =
                                (phys.dd_ecd[i] + phys.dd_rpm[i] * 0.1).rem_euclid(32768.0);
                            fb.motors[i].online = 1;
                            fb.motors[i].ecd = phys.dd_ecd[i] as u16;
                            fb.motors[i].rpm = phys.dd_rpm[i] as i16;
                            fb.motors[i].current = if cmd.motors[i].enable != 0 {
                                cmd.motors[i].cmd
                            } else {
                                0
                            };
                            fb.motors[i].mode = c.motors[i].control_type;
                        }
                        let _ = fb.encode_pdo(tx, roff, mask);
                    }
                }
                TaskKind::HipnucImuCan(_) => {
                    let imu = ImuFrame {
                        quat: [1.0, 0.0, 0.0, 0.0],
                        accel: [0.0, 0.0, 9.81],
                        gyro: [0.001 * ((phys.tick % 10) as f32 - 5.0), 0.0, 0.0],
                    };
                    let _ = imu.encode_pdo(tx, roff);
                }
                TaskKind::DjiRc => {
                    let rc = DjiRcFrame {
                        right_switch: RcSwitch::Mid,
                        left_switch: RcSwitch::Mid,
                        online: true,
                        ..Default::default()
                    };
                    let _ = rc.encode_pdo(tx, roff);
                }
                TaskKind::SbusRc => {
                    let rc = SbusRcFrame {
                        channels: [1024; 16],
                        online: true,
                        ..Default::default()
                    };
                    let _ = rc.encode_pdo(tx, roff);
                }
                TaskKind::Vt13Rc => {
                    let rc = Vt13RcFrame {
                        gear_switching: 1,
                        online: true,
                        ..Default::default()
                    };
                    let _ = rc.encode_pdo(tx, roff);
                }
                TaskKind::SuperCap(_) => {
                    let cmd = SuperCapCmd::decode_pdo(rx, woff).unwrap_or_default();
                    let fb = SuperCapFeedback {
                        online: 1,
                        cap_valid: true,
                        cap_status: if cmd.do_charge != 0 {
                            SuperCapState::Charge
                        } else {
                            SuperCapState::Discharge
                        },
                        cap_remain_percentage: 92,
                        chassis_power: 45,
                        battery_voltage: 24,
                        chassis_only_power: 40,
                    };
                    let _ = fb.encode_pdo(tx, roff);
                }
                TaskKind::CanPmu => {
                    let pmu = CanPmuFrame {
                        online: true,
                        temperature_c: 32.0,
                        voltage_v: 24.4,
                        current_a: 5.2,
                    };
                    let _ = pmu.encode_pdo(tx, roff);
                }
                TaskKind::Ms5837(_) => {
                    let ms = Ms5837Frame {
                        online: true,
                        temperature_c: 23.5,
                        pressure_mbar: 1013.2,
                    };
                    let _ = ms.encode_pdo(tx, roff);
                }
                TaskKind::Dshot(_) | TaskKind::OnBoardPwm(_) | TaskKind::ExternalPwm(_) => {}
            }
        }
    }
}

/// In-memory EtherCAT bus simulator hosting one or more [`MockUniversalSlave`]s.
#[derive(Debug, Default)]
pub struct MockBackend {
    slaves: Vec<MockUniversalSlave>,
}

impl MockBackend {
    pub fn new() -> Self {
        Self { slaves: Vec::new() }
    }

    pub fn slaves(&self) -> &[MockUniversalSlave] {
        &self.slaves
    }

    /// Simulate unplugging/power-cycling slave `slave_index` (1-based).
    pub fn inject_disconnect(&mut self, slave_index: u16) {
        if let Some(s) = self.slaves.iter_mut().find(|s| s.index == slave_index) {
            s.disconnected = true;
            s.al_state = EcatState::None;
            s.reset_firmware();
        }
    }

    /// Simulate reconnecting slave `slave_index` (1-based) in `INIT` state,
    /// optionally swapping in a different Serial Number to test mismatched-board rejection.
    pub fn inject_reconnect(&mut self, slave_index: u16, override_sn: Option<u32>) {
        if let Some(s) = self.slaves.iter_mut().find(|s| s.index == slave_index) {
            if let Some(new_sn) = override_sn {
                s.sn = new_sn;
            }
            s.disconnected = false;
            s.al_state = EcatState::Init;
            s.reset_firmware();
        }
    }

    fn get_slave_mut(&mut self, slave_index: u16) -> Result<&mut MockUniversalSlave, MasterError> {
        self.slaves
            .iter_mut()
            .find(|s| s.index == slave_index)
            .ok_or_else(|| {
                MasterError::Transport(format!("mock slave index {slave_index} not found"))
            })
    }
}

impl TransportBackend for MockBackend {
    fn scan(&mut self, topology: &TopologyConfig) -> Result<Vec<DiscoveredSlave>, MasterError> {
        self.slaves.clear();
        for (i, cfg) in topology.slaves.iter().enumerate() {
            let idx = (i + 1) as u16;
            self.slaves.push(MockUniversalSlave::from_config(idx, cfg));
        }
        info!(
            interface = %topology.interface,
            slaves = self.slaves.len(),
            "MockBackend scanned virtual AIM Universal Module bus"
        );
        Ok(self
            .slaves
            .iter()
            .map(|s| DiscoveredSlave {
                index: s.index,
                vendor_id: AIM_VENDOR_ID,
                product_code: s.spec.product_code,
                name: s.spec.name.to_string(),
            })
            .collect())
    }

    fn sdo_read(
        &mut self,
        slave_index: u16,
        index: u16,
        subindex: u8,
        buf: &mut [u8],
    ) -> Result<usize, MasterError> {
        let s = self.get_slave_mut(slave_index)?;
        if s.disconnected {
            return Err(MasterError::Transport(format!(
                "slave {slave_index} disconnected during SDO read"
            )));
        }
        match (index, subindex) {
            (sdo::INDEX_IDENTITY, sdo::SUBINDEX_SERIAL_NUMBER) => {
                if buf.len() < 4 {
                    return Err(MasterError::Transport("SDO buffer too small for SN".into()));
                }
                buf[..4].copy_from_slice(&s.sn.to_le_bytes());
                Ok(4)
            }
            (sdo::INDEX_SW_VERSION, sdo::SUBINDEX_SW_VERSION) => {
                let text = format!("{:03}", s.sw_rev);
                let bytes = text.as_bytes();
                let n = bytes.len().min(buf.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                Ok(n)
            }
            _ => Err(MasterError::Transport(format!(
                "unsupported mock SDO read 0x{index:04X}:0x{subindex:02X}"
            ))),
        }
    }

    fn sdo_write(
        &mut self,
        slave_index: u16,
        index: u16,
        subindex: u8,
        data: &[u8],
    ) -> Result<(), MasterError> {
        let s = self.get_slave_mut(slave_index)?;
        if s.disconnected {
            return Err(MasterError::Transport(format!(
                "slave {slave_index} disconnected during SDO write"
            )));
        }
        match (index, subindex) {
            (sdo::INDEX_ARG_LEN, sdo::SUBINDEX_ARG_LEN) => {
                if data.len() < 2 {
                    return Err(MasterError::Transport(
                        "SDO 0x8000:00 requires 2 bytes".into(),
                    ));
                }
                let len = u16::from_le_bytes([data[0], data[1]]);
                s.expected_sdo_len = len;
                s.received_args = vec![0u8; usize::from(len)];
                s.received_mask = vec![false; usize::from(len)];
                s.slave_status = if len == 0 {
                    slave_status::READY
                } else {
                    slave_status::INITIALIZING
                };
                Ok(())
            }
            _ => Err(MasterError::Transport(format!(
                "unsupported mock SDO write 0x{index:04X}:0x{subindex:02X}"
            ))),
        }
    }

    fn request_state(&mut self, slave_index: u16, state: EcatState) -> Result<(), MasterError> {
        if slave_index == 0 {
            for s in &mut self.slaves {
                if !s.disconnected {
                    s.al_state = state;
                }
            }
            return Ok(());
        }
        let s = self.get_slave_mut(slave_index)?;
        if !s.disconnected {
            s.al_state = state;
        }
        Ok(())
    }

    fn read_state(&mut self, slave_index: u16) -> Result<EcatState, MasterError> {
        let s = self.get_slave_mut(slave_index)?;
        Ok(if s.disconnected {
            EcatState::None
        } else {
            s.al_state
        })
    }

    fn exchange(
        &mut self,
        outputs: &[Vec<u8>],
        inputs: &mut [Vec<u8>],
    ) -> Result<u16, MasterError> {
        let mut wkc = 0u16;
        for (i, slave) in self.slaves.iter_mut().enumerate() {
            if slave.disconnected || slave.al_state != EcatState::Op {
                if let Some(inp) = inputs.get_mut(i) {
                    inp.fill(0);
                }
                continue;
            }
            if let (Some(out), Some(inp)) = (outputs.get(i), inputs.get_mut(i)) {
                slave.process_exchange(out, inp);
                // Each healthy slave with both outputs + inputs contributes 2 + 1 = 3 to WKC
                wkc += 3;
            }
        }
        Ok(wkc)
    }

    fn expected_wkc(&self) -> u16 {
        (self.slaves.len() as u16) * 3
    }
}
