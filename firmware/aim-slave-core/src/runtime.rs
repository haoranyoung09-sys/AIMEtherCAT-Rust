//! Core `#![no_std]` STM32 Universal Module Slave Runtime (`UniversalSlaveRuntime`).
//!
//! Implements the complete AIMEtherCAT EcatV2 slave lifecycle without heap allocations:
//! 1. Receives `sdo_len` via CoE `0x8000:00`
//! 2. Performs byte-by-byte PDO parameter handshake (`MASTER_SENDING_ARGUMENTS` -> echo -> `SLAVE_READY`)
//! 3. Parses `arg_buf` into up to `MAX_TASKS` active tasks with packed PDO offsets
//! 4. Confirms OP (`SLAVE_CONFIRM_READY`), echoes `master_status` for RTT measurement
//! 5. Runs 1 kHz peripheral control loops, emits CAN/PWM/DSHOT/UART outputs, packs TxPDO telemetry
//! 6. Enforces per-task `ConnectionLostAction` fail-safes on master disconnect or watchdog timeout

use aim_ecat_protocol::devices::TaskKind;
use aim_ecat_protocol::devices::damiao::DmMotorTaskConfig;
use aim_ecat_protocol::devices::dd_motor::{
    DdMotorGroupCmd, DdMotorGroupFeedback, DdMotorTaskConfig,
};
use aim_ecat_protocol::devices::dji::{
    DjiControlType, DjiMotorGroupCmd, DjiMotorGroupFeedback, DjiMotorTaskConfig,
    encode_dji_raw_can_group_cmd,
};
use aim_ecat_protocol::devices::imu::HipnucImuTaskConfig;
use aim_ecat_protocol::devices::lk_motor::{
    LkMotorCmd, LkMotorTaskConfig, LkMultiFeedback, LkSingleFeedback,
};
use aim_ecat_protocol::devices::pwm::{
    DshotCmd, DshotTaskConfig, ExternalPwmCmd, ExternalPwmTaskConfig, OnBoardPwmCmd,
    OnBoardPwmTaskConfig,
};
use aim_ecat_protocol::devices::sensors::{
    Ms5837TaskConfig, SuperCapCmd, SuperCapFeedback, SuperCapTaskConfig,
};
use aim_ecat_protocol::io::{ByteReader, ByteWriter};
use aim_ecat_protocol::pdo::{
    AimModuleSpec, ArgTransferFrame, ConnectionLostAction, PdoError, master_status, slave_status,
};

use crate::devices::{
    decode_dd_can_feedback, decode_lk_broadcast_can_feedback, decode_lk_single_can_feedback,
    decode_supercap_can_feedback, encode_damiao_can_frame, encode_dd_can_group_cmd,
    encode_dshot_packet, encode_lk_can_frame, encode_supercap_can_frame, extract_sbus_payload,
    extract_vt13_payload, validate_dbus_frame,
};
use crate::hal::{
    CanBusId, CanFrame, DshotOutputFrame, ExternalPwmOutputFrame, PwmOutputFrame, SlaveOutputs,
};
use crate::pid::PidController;

/// Maximum byte length of SDO `arg_buf` supported on STM32 slave firmware.
pub const MAX_ARG_BUF_LEN: usize = 1024;

/// Maximum number of concurrent dynamic tasks supported on one slave module.
pub const MAX_TASKS: usize = 16;

/// Maximum concurrent DJI 4-motor task groups per slave (up to 16 DJI motors on one module).
///
/// Storing DJI motor configs and dual PID loops in a dedicated fixed pool keeps
/// `TaskRuntimeState` compact (~112 B instead of ~556 B), cutting static RAM usage in half.
pub const MAX_DJI_TASKS: usize = 4;

/// Default firmware software revision ASCII string returned for CoE `0x100A:00` (`>= 8`).
pub const DEFAULT_SW_REV_ASCII: [u8; 3] = *b"008";

/// Default per-peripheral online watchdog timeout in 1 kHz ticks (150 ms).
pub const DEFAULT_DEVICE_TIMEOUT_TICKS: u16 = 150;

/// High-level phase of the slave firmware handshake state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlavePhase {
    /// Waiting for CoE `0x8000:00` (`sdo_len`) and byte-by-byte argument transfer.
    ReceivingArgs,
    /// All argument bytes received and parsed into active tasks; waiting for `MASTER_READY`.
    ArgsReady,
    /// Master confirmed ready; normal 1 kHz cyclic OP active.
    Operational,
    /// Argument parsing or length check failed; safe outputs held until reset.
    Fault,
}

/// Active remote-controller UART protocol required by the dynamically loaded tasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RcProtocolMode {
    /// DJI DBUS / DR16 (`100_000` baud, 8E1, 18 bytes).
    Dbus,
    /// Futaba / FrSky SBUS (`100_000` baud, 8E2, inverted RX, 25 bytes).
    Sbus,
    /// DJI VT13 image-transmission link (`921_600` baud, 8N1, 21 bytes + CRC16).
    Vt13,
}

/// Hardware peripheral profile derived automatically from SDO `arg_buf` after handshake completes.
///
/// Allows STM32 Embassy tasks (`USART1`, `I2C1`, `TIM1`, `FDCAN1/2`) to reconfigure baudrates,
/// parity/inversion, OSR commands, and PWM vs DSHOT timer modes dynamically without reflashing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActivePeripheralProfile {
    pub rc_mode: Option<RcProtocolMode>,
    pub ms5837: Option<Ms5837TaskConfig>,
    pub onboard_pwm: Option<OnBoardPwmTaskConfig>,
    pub dshot: Option<DshotTaskConfig>,
    pub ext_pwm: Option<ExternalPwmTaskConfig>,
    pub can1_active: bool,
    pub can2_active: bool,
    pub dd_can_baudrate: Option<u8>,
}

#[derive(Debug, Clone)]
struct DjiMotorRuntime {
    cfg: DjiMotorTaskConfig,
    fb: DjiMotorGroupFeedback,
    offline_ticks: [u16; 4],
    speed_pids: [PidController; 4],
    angle_pids: [PidController; 4],
    last_cmd: DjiMotorGroupCmd,
    tick_div: u16,
}

impl DjiMotorRuntime {
    fn from_config(cfg: DjiMotorTaskConfig) -> Self {
        let mut speed_pids = [PidController::default(); 4];
        let mut angle_pids = [PidController::default(); 4];
        for i in 0..4 {
            if let Some(p) = cfg.motors[i].speed_pid {
                speed_pids[i] = PidController::new(p);
            }
            if let Some(p) = cfg.motors[i].angle_pid {
                angle_pids[i] = PidController::new(p);
            }
        }
        Self {
            cfg,
            fb: DjiMotorGroupFeedback::default(),
            offline_ticks: [DEFAULT_DEVICE_TIMEOUT_TICKS; 4],
            speed_pids,
            angle_pids,
            last_cmd: DjiMotorGroupCmd::default(),
            tick_div: 0,
        }
    }
}

#[derive(Debug, Clone)]
enum TaskRuntimeState {
    DjiRc {
        raw18: [u8; 18],
        offline_ticks: u16,
    },
    SbusRc {
        body23: [u8; 23],
        offline_ticks: u16,
    },
    Vt13Rc {
        body17: [u8; 17],
        offline_ticks: u16,
    },
    HipnucImuCan {
        cfg: HipnucImuTaskConfig,
        raw20: [u8; 20],
        offline_ticks: u16,
    },
    CanPmu {
        raw6: [u8; 6],
        offline_ticks: u16,
    },
    Ms5837 {
        cfg: Ms5837TaskConfig,
        temp_centi_c: i32,
        press_deci_mbar: i32,
        offline_ticks: u16,
    },
    DjiMotor {
        slot: u8,
    },
    DmMotor {
        cfg: DmMotorTaskConfig,
        raw_fb: [u8; 8],
        offline_ticks: u16,
        was_enabled: bool,
        last_rx: [u8; 9],
        tick_div: u16,
    },
    LkMotor {
        cfg: LkMotorTaskConfig,
        single_fb: LkSingleFeedback,
        multi_fb: LkMultiFeedback,
        offline_ticks: [u16; 4],
        last_cmd: LkMotorCmd,
        tick_div: u16,
    },
    DdMotor {
        cfg: DdMotorTaskConfig,
        fb: DdMotorGroupFeedback,
        offline_ticks: [u16; 4],
        last_cmd: DdMotorGroupCmd,
        tick_div: u16,
    },
    SuperCap {
        cfg: SuperCapTaskConfig,
        fb: SuperCapFeedback,
        offline_ticks: u16,
        last_cmd: SuperCapCmd,
    },
    Dshot {
        cfg: DshotTaskConfig,
        last_cmd: DshotCmd,
    },
    OnBoardPwm {
        cfg: OnBoardPwmTaskConfig,
        last_cmd: OnBoardPwmCmd,
    },
    ExternalPwm {
        cfg: ExternalPwmTaskConfig,
        last_cmd: ExternalPwmCmd,
    },
}

#[derive(Debug, Clone)]
struct ActiveTask {
    pdoread_offset: usize,
    pdowrite_offset: usize,
    pdo_read_len: usize,
    pdo_write_len: usize,
    state: TaskRuntimeState,
}

impl ActiveTask {
    fn from_kind(
        kind: TaskKind,
        pdoread_offset: usize,
        pdowrite_offset: usize,
        dji_slot: Option<u8>,
    ) -> Self {
        let pdo_read_len = kind.pdo_read_len();
        let pdo_write_len = kind.pdo_write_len();
        let state = match kind {
            TaskKind::DjiRc => TaskRuntimeState::DjiRc {
                raw18: [0u8; 18],
                offline_ticks: DEFAULT_DEVICE_TIMEOUT_TICKS,
            },
            TaskKind::SbusRc => TaskRuntimeState::SbusRc {
                body23: [0u8; 23],
                offline_ticks: DEFAULT_DEVICE_TIMEOUT_TICKS,
            },
            TaskKind::Vt13Rc => TaskRuntimeState::Vt13Rc {
                body17: [0u8; 17],
                offline_ticks: DEFAULT_DEVICE_TIMEOUT_TICKS,
            },
            TaskKind::HipnucImuCan(cfg) => TaskRuntimeState::HipnucImuCan {
                cfg,
                raw20: [0u8; 20],
                offline_ticks: DEFAULT_DEVICE_TIMEOUT_TICKS,
            },
            TaskKind::CanPmu => TaskRuntimeState::CanPmu {
                raw6: [0u8; 6],
                offline_ticks: DEFAULT_DEVICE_TIMEOUT_TICKS,
            },
            TaskKind::Ms5837(cfg) => TaskRuntimeState::Ms5837 {
                cfg,
                temp_centi_c: 0,
                press_deci_mbar: 0,
                offline_ticks: DEFAULT_DEVICE_TIMEOUT_TICKS,
            },
            TaskKind::DjiMotor(_) => TaskRuntimeState::DjiMotor {
                slot: dji_slot.unwrap_or(0),
            },
            TaskKind::DmMotor(cfg) => TaskRuntimeState::DmMotor {
                cfg,
                raw_fb: [0u8; 8],
                offline_ticks: DEFAULT_DEVICE_TIMEOUT_TICKS,
                was_enabled: false,
                last_rx: [0u8; 9],
                tick_div: 0,
            },
            TaskKind::LkMotor(cfg) => {
                let default_cmd = match cfg.control_type {
                    aim_ecat_protocol::devices::lk_motor::LkControlType::OpenloopCurrent => {
                        LkMotorCmd::OpenloopCurrent { enable: 0, torque: 0 }
                    }
                    aim_ecat_protocol::devices::lk_motor::LkControlType::Torque => {
                        LkMotorCmd::Torque { enable: 0, torque: 0 }
                    }
                    aim_ecat_protocol::devices::lk_motor::LkControlType::SpeedWithTorqueLimit => {
                        LkMotorCmd::SpeedWithTorqueLimit {
                            enable: 0,
                            torque_limit: 0,
                            speed: 0,
                        }
                    }
                    aim_ecat_protocol::devices::lk_motor::LkControlType::MultiRoundPosition => {
                        LkMotorCmd::MultiRoundPosition { enable: 0, angle: 0 }
                    }
                    aim_ecat_protocol::devices::lk_motor::LkControlType::MultiRoundPositionWithSpeedLimit => {
                        LkMotorCmd::MultiRoundPositionWithSpeedLimit {
                            enable: 0,
                            speed_limit: 0,
                            angle: 0,
                        }
                    }
                    aim_ecat_protocol::devices::lk_motor::LkControlType::SingleRoundPosition => {
                        LkMotorCmd::SingleRoundPosition {
                            enable: 0,
                            direction: 0,
                            angle: 0,
                        }
                    }
                    aim_ecat_protocol::devices::lk_motor::LkControlType::SingleRoundPositionWithSpeedLimit => {
                        LkMotorCmd::SingleRoundPositionWithSpeedLimit {
                            enable: 0,
                            direction: 0,
                            speed_limit: 0,
                            angle: 0,
                        }
                    }
                    aim_ecat_protocol::devices::lk_motor::LkControlType::BroadcastCurrent => {
                        LkMotorCmd::BroadcastCurrent { currents: [0; 4] }
                    }
                };
                TaskRuntimeState::LkMotor {
                    cfg,
                    single_fb: LkSingleFeedback::default(),
                    multi_fb: LkMultiFeedback::default(),
                    offline_ticks: [DEFAULT_DEVICE_TIMEOUT_TICKS; 4],
                    last_cmd: default_cmd,
                    tick_div: 0,
                }
            }
            TaskKind::DdMotor(cfg) => TaskRuntimeState::DdMotor {
                cfg,
                fb: DdMotorGroupFeedback::default(),
                offline_ticks: [DEFAULT_DEVICE_TIMEOUT_TICKS; 4],
                last_cmd: DdMotorGroupCmd::default(),
                tick_div: 0,
            },
            TaskKind::SuperCap(cfg) => TaskRuntimeState::SuperCap {
                cfg,
                fb: SuperCapFeedback::default(),
                offline_ticks: DEFAULT_DEVICE_TIMEOUT_TICKS,
                last_cmd: SuperCapCmd::default(),
            },
            TaskKind::Dshot(cfg) => TaskRuntimeState::Dshot {
                cfg,
                last_cmd: DshotCmd {
                    channels: [cfg.init_value; 4],
                },
            },
            TaskKind::OnBoardPwm(cfg) => TaskRuntimeState::OnBoardPwm {
                cfg,
                last_cmd: OnBoardPwmCmd {
                    channels: [cfg.init_value; 4],
                },
            },
            TaskKind::ExternalPwm(cfg) => TaskRuntimeState::ExternalPwm {
                cfg,
                last_cmd: ExternalPwmCmd {
                    channel_num: cfg.channel_num,
                    channels: [cfg.init_value; 16],
                },
            },
        };

        Self {
            pdoread_offset,
            pdowrite_offset,
            pdo_read_len,
            pdo_write_len,
            state,
        }
    }
}

/// Complete `#![no_std]` runtime for an STM32H750 / STM32H723 + AX58100 Universal Module.
pub struct UniversalSlaveRuntime {
    sn: u32,
    sw_rev_ascii: [u8; 3],
    spec: AimModuleSpec,
    phase: SlavePhase,
    slave_status: u8,

    // Byte-by-byte argument handshake storage (no heap)
    expected_sdo_len: u16,
    received_count: u16,
    arg_buf: [u8; MAX_ARG_BUF_LEN],
    arg_received_bits: [u8; MAX_ARG_BUF_LEN / 8],
    echo_frame: ArgTransferFrame,

    // Active dynamic tasks (compact enum) + dedicated DJI motor PID pool
    tasks: [Option<ActiveTask>; MAX_TASKS],
    dji_pool: [Option<DjiMotorRuntime>; MAX_DJI_TASKS],
    task_count: usize,
    dji_count: usize,
    peripheral_profile: ActivePeripheralProfile,
    config_generation: u32,
    cycle_count: u64,
}

impl UniversalSlaveRuntime {
    /// Create a new universal slave runtime for the given hardware Serial Number and module spec.
    pub fn new(sn: u32, spec: AimModuleSpec) -> Self {
        Self {
            sn,
            sw_rev_ascii: DEFAULT_SW_REV_ASCII,
            spec,
            phase: SlavePhase::ReceivingArgs,
            slave_status: slave_status::INITIALIZING,
            expected_sdo_len: 0,
            received_count: 0,
            arg_buf: [0u8; MAX_ARG_BUF_LEN],
            arg_received_bits: [0u8; MAX_ARG_BUF_LEN / 8],
            echo_frame: ArgTransferFrame::default(),
            tasks: [const { None }; MAX_TASKS],
            dji_pool: [const { None }; MAX_DJI_TASKS],
            task_count: 0,
            dji_count: 0,
            peripheral_profile: ActivePeripheralProfile::default(),
            config_generation: 0,
            cycle_count: 0,
        }
    }

    #[inline]
    pub const fn sn(&self) -> u32 {
        self.sn
    }

    #[inline]
    pub const fn sw_rev_ascii(&self) -> [u8; 3] {
        self.sw_rev_ascii
    }

    #[inline]
    pub const fn spec(&self) -> AimModuleSpec {
        self.spec
    }

    #[inline]
    pub const fn phase(&self) -> SlavePhase {
        self.phase
    }

    #[inline]
    pub const fn slave_status(&self) -> u8 {
        self.slave_status
    }

    #[inline]
    pub const fn expected_sdo_len(&self) -> u16 {
        self.expected_sdo_len
    }

    #[inline]
    pub const fn task_count(&self) -> usize {
        self.task_count
    }

    #[inline]
    pub const fn is_operational(&self) -> bool {
        matches!(self.phase, SlavePhase::Operational)
    }

    #[inline]
    pub const fn cycle_count(&self) -> u64 {
        self.cycle_count
    }

    /// Peripheral requirements derived from the currently loaded dynamic task list.
    #[inline]
    pub const fn peripheral_profile(&self) -> ActivePeripheralProfile {
        self.peripheral_profile
    }

    /// Monotonic counter incremented every time a new dynamic task set is committed.
    #[inline]
    pub const fn config_generation(&self) -> u32 {
        self.config_generation
    }

    #[inline]
    pub fn received_arg_bytes(&self) -> &[u8] {
        let len = (self.expected_sdo_len as usize).min(MAX_ARG_BUF_LEN);
        &self.arg_buf[..len]
    }

    /// Handle CoE SDO write to `0x8000:00` (`sdo_len`).
    pub fn set_sdo_len(&mut self, len: u16) -> Result<(), PdoError> {
        if usize::from(len) > MAX_ARG_BUF_LEN {
            self.phase = SlavePhase::Fault;
            return Err(PdoError::InvalidParameter(
                "sdo_len exceeds MAX_ARG_BUF_LEN",
            ));
        }
        self.reset_handshake();
        self.expected_sdo_len = len;
        if len == 0 {
            self.phase = SlavePhase::ArgsReady;
            self.slave_status = slave_status::READY;
        }
        Ok(())
    }

    /// Reset dynamic tasks and argument handshake state (called on AL state drop or reboot request).
    pub fn reset_handshake(&mut self) {
        self.phase = SlavePhase::ReceivingArgs;
        self.slave_status = slave_status::INITIALIZING;
        self.received_count = 0;
        self.arg_received_bits.fill(0);
        self.echo_frame = ArgTransferFrame::default();
        self.task_count = 0;
        self.dji_count = 0;
        self.peripheral_profile = ActivePeripheralProfile::default();
        self.tasks.fill(None);
        self.dji_pool.fill(None);
    }

    /// Process one cyclic EtherCAT wire exchange (`rx_wire` = Master->Slave, `tx_wire` = Slave->Master).
    ///
    /// Emits CAN/PWM/DSHOT/ExternalPWM actions for this 1 kHz cycle into `out`.
    pub fn on_pdo_exchange(&mut self, rx_wire: &[u8], tx_wire: &mut [u8], out: &mut SlaveOutputs) {
        out.clear();
        let rx_len = self.spec.rx_wire_len();
        let tx_len = self.spec.tx_wire_len();
        if rx_wire.len() < rx_len || tx_wire.len() < tx_len {
            return;
        }

        let m_status = rx_wire[0];
        let m_payload = &rx_wire[1..rx_len];
        let s_payload = &mut tx_wire[1..tx_len];
        s_payload.fill(0);

        // Master explicitly requested slave reboot
        if m_status == master_status::REQUEST_REBOOT {
            self.reset_handshake();
            out.reboot_requested = true;
            tx_wire[0] = slave_status::INITIALIZING;
            return;
        }

        // Phase 1: Byte-by-byte argument transfer (`MASTER_SENDING_ARGUMENTS = 2`)
        if m_status == master_status::SENDING_ARGUMENTS {
            self.handle_arg_transfer(m_payload, s_payload);
            tx_wire[0] = self.slave_status;
            return;
        }

        // Phase 2: Master confirmed ready (`MASTER_READY = 3`) after slave reported `SLAVE_READY`
        if m_status == master_status::READY && self.phase == SlavePhase::ArgsReady {
            self.phase = SlavePhase::Operational;
            self.slave_status = slave_status::CONFIRM_READY;
            tx_wire[0] = self.slave_status;
            return;
        }

        // Phase 3: Normal 1 kHz cyclic OP
        if self.phase == SlavePhase::Operational && m_status >= master_status::READY {
            self.cycle_count = self.cycle_count.wrapping_add(1);
            // Echo master_status for RTT latency tracking
            self.slave_status = m_status;
            self.tick_device_watchdogs();
            self.step_tasks_op(m_payload, s_payload, out);
        }

        tx_wire[0] = self.slave_status;
    }

    /// Handle EtherCAT PDI watchdog / link loss: enforce each task's `ConnectionLostAction`.
    pub fn on_link_lost(&mut self, out: &mut SlaveOutputs) {
        out.clear();
        if self.phase != SlavePhase::Operational {
            return;
        }

        for task in self.tasks.iter_mut().take(self.task_count).flatten() {
            match &mut task.state {
                TaskRuntimeState::DjiMotor { slot } => {
                    if let Some(dji) = self
                        .dji_pool
                        .get_mut(usize::from(*slot))
                        .and_then(Option::as_mut)
                        && dji.cfg.connection_lost_write_action
                            == ConnectionLostAction::ResetToDefault
                    {
                        dji.last_cmd = DjiMotorGroupCmd::default();
                        for p in dji.speed_pids.iter_mut() {
                            p.reset();
                        }
                        for p in dji.angle_pids.iter_mut() {
                            p.reset();
                        }
                        let _ = out.push_can(CanFrame::standard(
                            CanBusId::from_inst(dji.cfg.can_inst),
                            dji.cfg.can_packet_id,
                            [0u8; 8],
                        ));
                    }
                }
                TaskRuntimeState::DmMotor {
                    cfg,
                    was_enabled,
                    last_rx,
                    ..
                } => {
                    if cfg.connection_lost_write_action == ConnectionLostAction::ResetToDefault {
                        *last_rx = [0u8; 9];
                        let (frame, en) = encode_damiao_can_frame(
                            CanBusId::from_inst(cfg.can_inst),
                            cfg.can_id,
                            cfg.control_type,
                            last_rx,
                            *was_enabled,
                        );
                        *was_enabled = en;
                        let _ = out.push_can(frame);
                    }
                }
                TaskRuntimeState::LkMotor { cfg, last_cmd, .. } => {
                    if cfg.connection_lost_write_action == ConnectionLostAction::ResetToDefault {
                        let safe = match *last_cmd {
                            LkMotorCmd::BroadcastCurrent { .. } => {
                                LkMotorCmd::BroadcastCurrent { currents: [0; 4] }
                            }
                            _ => LkMotorCmd::Torque {
                                enable: 0,
                                torque: 0,
                            },
                        };
                        *last_cmd = safe;
                        let _ = out.push_can(encode_lk_can_frame(
                            CanBusId::from_inst(cfg.can_inst),
                            cfg.can_packet_id,
                            safe,
                        ));
                    }
                }
                TaskRuntimeState::DdMotor { cfg, last_cmd, .. } => {
                    if cfg.connection_lost_write_action == ConnectionLostAction::ResetToDefault {
                        *last_cmd = DdMotorGroupCmd::default();
                        let _ = out.push_can(CanFrame::standard(
                            CanBusId::from_inst(cfg.can_inst),
                            cfg.can_packet_id,
                            [0u8; 8],
                        ));
                    }
                }
                TaskRuntimeState::SuperCap { cfg, last_cmd, .. } => {
                    if cfg.connection_lost_write_action == ConnectionLostAction::ResetToDefault {
                        *last_cmd = SuperCapCmd::default();
                        let _ = out.push_can(encode_supercap_can_frame(
                            CanBusId::from_inst(cfg.can_inst),
                            cfg.chassis_to_cap_id,
                            *last_cmd,
                        ));
                    }
                }
                TaskRuntimeState::Dshot { cfg, last_cmd } => {
                    if cfg.connection_lost_write_action == ConnectionLostAction::ResetToDefault {
                        let ch = [cfg.init_value; 4];
                        last_cmd.channels = ch;
                        let _ = out.push_dshot(DshotOutputFrame {
                            dshot_id: cfg.dshot_id,
                            raw_throttles: ch,
                            packets: [
                                encode_dshot_packet(ch[0], false),
                                encode_dshot_packet(ch[1], false),
                                encode_dshot_packet(ch[2], false),
                                encode_dshot_packet(ch[3], false),
                            ],
                        });
                    }
                }
                TaskRuntimeState::OnBoardPwm { cfg, last_cmd } => {
                    if cfg.connection_lost_write_action == ConnectionLostAction::ResetToDefault {
                        let ch = [cfg.init_value; 4];
                        last_cmd.channels = ch;
                        let _ = out.push_pwm(PwmOutputFrame {
                            port_id: cfg.port_id,
                            pwm_period_us: cfg.pwm_period,
                            channels: ch,
                        });
                    }
                }
                TaskRuntimeState::ExternalPwm { cfg, last_cmd }
                    if cfg.connection_lost_write_action == ConnectionLostAction::ResetToDefault =>
                {
                    let ch = [cfg.init_value; 16];
                    last_cmd.channels = ch;
                    let _ = out.push_ext_pwm(ExternalPwmOutputFrame {
                        uart_id: cfg.uart_id,
                        pwm_period_us: cfg.pwm_period,
                        channel_num: cfg.channel_num,
                        channels: ch,
                    });
                }
                _ => {}
            }
        }
    }

    /// Ingest an incoming FDCAN frame from STM32 hardware and route it to all matching active tasks.
    pub fn on_can_rx(&mut self, frame: &CanFrame) {
        for task in self.tasks.iter_mut().take(self.task_count).flatten() {
            match &mut task.state {
                TaskRuntimeState::DjiMotor { slot } => {
                    let Some(dji) = self
                        .dji_pool
                        .get_mut(usize::from(*slot))
                        .and_then(Option::as_mut)
                    else {
                        continue;
                    };
                    if CanBusId::from_inst(dji.cfg.can_inst) != frame.bus {
                        continue;
                    }
                    for (i, motor_slot) in dji.cfg.motors.iter().enumerate() {
                        if motor_slot.is_enabled() && motor_slot.can_id == frame.id {
                            dji.fb.motors[i] =
                                aim_ecat_protocol::devices::dji::DjiMotorFeedback::decode_raw_can(
                                    &frame.data,
                                );
                            dji.offline_ticks[i] = 0;
                        }
                    }
                }
                TaskRuntimeState::DmMotor {
                    cfg,
                    raw_fb,
                    offline_ticks,
                    ..
                } => {
                    if CanBusId::from_inst(cfg.can_inst) == frame.bus
                        && u32::from(cfg.master_id) == frame.id
                    {
                        let reported_id = frame.data[0] & 0x0F;
                        let expected_id = (cfg.can_id & 0x0F) as u8;
                        if reported_id == expected_id || expected_id == 0 {
                            *raw_fb = frame.data;
                            *offline_ticks = 0;
                        }
                    }
                }
                TaskRuntimeState::LkMotor {
                    cfg,
                    single_fb,
                    multi_fb,
                    offline_ticks,
                    last_cmd,
                    ..
                } => {
                    if CanBusId::from_inst(cfg.can_inst) != frame.bus {
                        continue;
                    }
                    if cfg.control_type.is_broadcast() {
                        if (0x141..=0x144).contains(&frame.id) {
                            let idx = (frame.id - 0x141) as usize;
                            multi_fb.motors[idx] = decode_lk_broadcast_can_feedback(&frame.data);
                            offline_ticks[idx] = 0;
                        }
                    } else if cfg.can_packet_id == Some(frame.id) {
                        let cmd_enabled = !matches!(
                            last_cmd,
                            LkMotorCmd::OpenloopCurrent { enable: 0, .. }
                                | LkMotorCmd::Torque { enable: 0, .. }
                                | LkMotorCmd::SpeedWithTorqueLimit { enable: 0, .. }
                                | LkMotorCmd::MultiRoundPosition { enable: 0, .. }
                                | LkMotorCmd::MultiRoundPositionWithSpeedLimit { enable: 0, .. }
                                | LkMotorCmd::SingleRoundPosition { enable: 0, .. }
                                | LkMotorCmd::SingleRoundPositionWithSpeedLimit { enable: 0, .. }
                        );
                        *single_fb = decode_lk_single_can_feedback(&frame.data, cmd_enabled);
                        offline_ticks[0] = 0;
                    }
                }
                TaskRuntimeState::DdMotor {
                    cfg,
                    fb,
                    offline_ticks,
                    ..
                } => {
                    if CanBusId::from_inst(cfg.can_inst) != frame.bus {
                        continue;
                    }
                    for (i, slot) in cfg.motors.iter().enumerate() {
                        if slot.is_enabled() && slot.can_id == frame.id {
                            fb.motors[i] = decode_dd_can_feedback(&frame.data);
                            offline_ticks[i] = 0;
                        }
                    }
                }
                TaskRuntimeState::HipnucImuCan {
                    cfg,
                    raw20,
                    offline_ticks,
                } => {
                    if CanBusId::from_inst(cfg.can_inst) != frame.bus {
                        continue;
                    }
                    if frame.id == cfg.packet1_id {
                        raw20[0..8].copy_from_slice(&frame.data[0..8]);
                        *offline_ticks = 0;
                    } else if frame.id == cfg.packet2_id {
                        raw20[8..14].copy_from_slice(&frame.data[0..6]);
                        *offline_ticks = 0;
                    } else if frame.id == cfg.packet3_id {
                        raw20[14..20].copy_from_slice(&frame.data[0..6]);
                        *offline_ticks = 0;
                    }
                }
                TaskRuntimeState::SuperCap {
                    cfg,
                    fb,
                    offline_ticks,
                    ..
                } => {
                    if CanBusId::from_inst(cfg.can_inst) == frame.bus
                        && frame.id == cfg.cap_to_chassis_id
                    {
                        *fb = decode_supercap_can_feedback(&frame.data);
                        *offline_ticks = 0;
                    }
                }
                TaskRuntimeState::CanPmu {
                    raw6,
                    offline_ticks,
                } if frame.len >= 6 && (frame.extended || frame.id == 0x301) => {
                    // UAVCAN BatteryInfo / AIM CAN PMU frame (`len >= 6`, extended or std PMU ID)
                    raw6.copy_from_slice(&frame.data[0..6]);
                    *offline_ticks = 0;
                }
                _ => {}
            }
        }
    }

    /// Ingest a raw 18-byte DJI DBUS / DR16 UART frame.
    pub fn on_dbus_rx(&mut self, raw18: &[u8; 18]) -> bool {
        if !validate_dbus_frame(raw18) {
            return false;
        }
        let mut matched = false;
        for task in self.tasks.iter_mut().take(self.task_count).flatten() {
            if let TaskRuntimeState::DjiRc {
                raw18: dst,
                offline_ticks,
            } = &mut task.state
            {
                *dst = *raw18;
                *offline_ticks = 0;
                matched = true;
            }
        }
        matched
    }

    /// Ingest a raw 25-byte SBUS UART frame.
    pub fn on_sbus_rx(&mut self, raw25: &[u8; 25]) -> bool {
        let Some(body) = extract_sbus_payload(raw25) else {
            return false;
        };
        let mut matched = false;
        for task in self.tasks.iter_mut().take(self.task_count).flatten() {
            if let TaskRuntimeState::SbusRc {
                body23,
                offline_ticks,
            } = &mut task.state
            {
                *body23 = body;
                *offline_ticks = 0;
                matched = true;
            }
        }
        matched
    }

    /// Ingest a raw 21-byte DJI VT13 UART frame.
    pub fn on_vt13_rx(&mut self, raw21: &[u8; 21]) -> bool {
        let Some(body) = extract_vt13_payload(raw21) else {
            return false;
        };
        let mut matched = false;
        for task in self.tasks.iter_mut().take(self.task_count).flatten() {
            if let TaskRuntimeState::Vt13Rc {
                body17,
                offline_ticks,
            } = &mut task.state
            {
                *body17 = body;
                *offline_ticks = 0;
                matched = true;
            }
        }
        matched
    }

    /// Ingest a compensated MS5837-30BA sample (`temp_centi_c`, `press_deci_mbar`).
    pub fn on_ms5837_sample(&mut self, i2c_id: u8, temp_centi_c: i32, press_deci_mbar: i32) {
        for task in self.tasks.iter_mut().take(self.task_count).flatten() {
            if let TaskRuntimeState::Ms5837 {
                cfg,
                temp_centi_c: t,
                press_deci_mbar: p,
                offline_ticks,
            } = &mut task.state
                && cfg.i2c_id == i2c_id
            {
                *t = temp_centi_c;
                *p = press_deci_mbar;
                *offline_ticks = 0;
            }
        }
    }

    fn handle_arg_transfer(&mut self, m_payload: &[u8], s_payload: &mut [u8]) {
        if let Ok(frame) = ArgTransferFrame::decode(m_payload) {
            let idx = usize::from(frame.index);
            let total = usize::from(self.expected_sdo_len);
            if idx >= 1 && idx <= total && total <= MAX_ARG_BUF_LEN {
                let zero_idx = idx - 1;
                self.arg_buf[zero_idx] = frame.value;
                let byte_i = zero_idx / 8;
                let bit_mask = 1u8 << (zero_idx % 8);
                if (self.arg_received_bits[byte_i] & bit_mask) == 0 {
                    self.arg_received_bits[byte_i] |= bit_mask;
                    self.received_count = self.received_count.saturating_add(1);
                }
                self.echo_frame = frame;
            }
        }

        let _ = self.echo_frame.encode(s_payload);

        if self.expected_sdo_len > 0
            && self.received_count == self.expected_sdo_len
            && self.phase == SlavePhase::ReceivingArgs
        {
            if self.parse_active_tasks().is_ok() {
                self.phase = SlavePhase::ArgsReady;
                self.slave_status = slave_status::READY;
            } else {
                self.phase = SlavePhase::Fault;
                self.slave_status = slave_status::INITIALIZING;
            }
        } else if self.phase == SlavePhase::ArgsReady {
            self.slave_status = slave_status::READY;
        } else {
            self.slave_status = slave_status::INITIALIZING;
        }
    }

    fn parse_active_tasks(&mut self) -> Result<(), PdoError> {
        let len = usize::from(self.expected_sdo_len);
        let mut r = ByteReader::new(&self.arg_buf[..len]);
        let count = usize::from(r.read_u8()?);
        if count > MAX_TASKS {
            return Err(PdoError::InvalidParameter("task_count exceeds MAX_TASKS"));
        }

        let mut read_cursor = 0usize;
        let mut write_cursor = 0usize;
        let mut profile = ActivePeripheralProfile::default();
        self.task_count = 0;
        self.dji_count = 0;
        self.tasks.fill(None);
        self.dji_pool.fill(None);

        for i in 0..count {
            let kind = TaskKind::decode_sdo_entry(&mut r)?;
            let rlen = kind.pdo_read_len();
            let wlen = kind.pdo_write_len();
            if read_cursor + rlen > self.spec.slave_to_master_buf_len {
                return Err(PdoError::InvalidParameter(
                    "TxPDO layout exceeds module limit",
                ));
            }
            if write_cursor + wlen > self.spec.master_to_slave_buf_len {
                return Err(PdoError::InvalidParameter(
                    "RxPDO layout exceeds module limit",
                ));
            }
            match kind {
                TaskKind::DjiRc => profile.rc_mode = Some(RcProtocolMode::Dbus),
                TaskKind::SbusRc => profile.rc_mode = Some(RcProtocolMode::Sbus),
                TaskKind::Vt13Rc => profile.rc_mode = Some(RcProtocolMode::Vt13),
                TaskKind::Ms5837(c) => profile.ms5837 = Some(c),
                TaskKind::OnBoardPwm(c) => profile.onboard_pwm = Some(c),
                TaskKind::Dshot(c) => profile.dshot = Some(c),
                TaskKind::ExternalPwm(c) => profile.ext_pwm = Some(c),
                TaskKind::DjiMotor(c) => {
                    if c.can_inst == 2 {
                        profile.can2_active = true;
                    } else {
                        profile.can1_active = true;
                    }
                }
                TaskKind::DmMotor(c) => {
                    if c.can_inst == 2 {
                        profile.can2_active = true;
                    } else {
                        profile.can1_active = true;
                    }
                }
                TaskKind::LkMotor(c) => {
                    if c.can_inst == 2 {
                        profile.can2_active = true;
                    } else {
                        profile.can1_active = true;
                    }
                }
                TaskKind::DdMotor(c) => {
                    if c.can_inst == 2 {
                        profile.can2_active = true;
                    } else {
                        profile.can1_active = true;
                    }
                    profile.dd_can_baudrate = Some(c.can_baudrate);
                }
                TaskKind::HipnucImuCan(c) => {
                    if c.can_inst == 2 {
                        profile.can2_active = true;
                    } else {
                        profile.can1_active = true;
                    }
                }
                TaskKind::SuperCap(c) => {
                    if c.can_inst == 2 {
                        profile.can2_active = true;
                    } else {
                        profile.can1_active = true;
                    }
                }
                TaskKind::CanPmu => {
                    profile.can1_active = true;
                }
            }
            let dji_slot = if let TaskKind::DjiMotor(cfg) = kind {
                if self.dji_count >= MAX_DJI_TASKS {
                    return Err(PdoError::InvalidParameter(
                        "DJI motor task count exceeds MAX_DJI_TASKS",
                    ));
                }
                let slot = self.dji_count;
                self.dji_pool[slot] = Some(DjiMotorRuntime::from_config(cfg));
                self.dji_count += 1;
                Some(slot as u8)
            } else {
                None
            };
            self.tasks[i] = Some(ActiveTask::from_kind(
                kind,
                read_cursor,
                write_cursor,
                dji_slot,
            ));
            read_cursor += rlen;
            write_cursor += wlen;
            self.task_count = i + 1;
        }

        if r.remaining() != 0 {
            return Err(PdoError::InvalidParameter(
                "trailing unconsumed bytes in SDO arg_buf",
            ));
        }
        self.peripheral_profile = profile;
        self.config_generation = self.config_generation.wrapping_add(1);
        Ok(())
    }

    fn tick_device_watchdogs(&mut self) {
        for task in self.tasks.iter_mut().take(self.task_count).flatten() {
            match &mut task.state {
                TaskRuntimeState::DjiRc { offline_ticks, .. }
                | TaskRuntimeState::SbusRc { offline_ticks, .. }
                | TaskRuntimeState::Vt13Rc { offline_ticks, .. }
                | TaskRuntimeState::HipnucImuCan { offline_ticks, .. }
                | TaskRuntimeState::CanPmu { offline_ticks, .. }
                | TaskRuntimeState::Ms5837 { offline_ticks, .. }
                | TaskRuntimeState::DmMotor { offline_ticks, .. }
                | TaskRuntimeState::SuperCap { offline_ticks, .. } => {
                    *offline_ticks = offline_ticks.saturating_add(1);
                }
                TaskRuntimeState::DjiMotor { slot } => {
                    if let Some(dji) = self
                        .dji_pool
                        .get_mut(usize::from(*slot))
                        .and_then(Option::as_mut)
                    {
                        for (tick, motor) in dji.offline_ticks.iter_mut().zip(&mut dji.fb.motors) {
                            *tick = tick.saturating_add(1);
                            if *tick >= DEFAULT_DEVICE_TIMEOUT_TICKS {
                                motor.online = 0;
                            }
                        }
                    }
                }
                TaskRuntimeState::LkMotor {
                    cfg,
                    single_fb,
                    multi_fb,
                    offline_ticks,
                    ..
                } => {
                    for (i, tick) in offline_ticks.iter_mut().enumerate() {
                        *tick = tick.saturating_add(1);
                        if *tick >= DEFAULT_DEVICE_TIMEOUT_TICKS {
                            if cfg.control_type.is_broadcast() {
                                multi_fb.motors[i].online = 0;
                            } else if i == 0 {
                                single_fb.online = 0;
                            }
                        }
                    }
                }
                TaskRuntimeState::DdMotor {
                    offline_ticks, fb, ..
                } => {
                    for (tick, motor) in offline_ticks.iter_mut().zip(&mut fb.motors) {
                        *tick = tick.saturating_add(1);
                        if *tick >= DEFAULT_DEVICE_TIMEOUT_TICKS {
                            motor.online = 0;
                        }
                    }
                }
                TaskRuntimeState::Dshot { .. }
                | TaskRuntimeState::OnBoardPwm { .. }
                | TaskRuntimeState::ExternalPwm { .. } => {}
            }
        }
    }

    fn step_tasks_op(&mut self, rx: &[u8], tx: &mut [u8], out: &mut SlaveOutputs) {
        for task in self.tasks.iter_mut().take(self.task_count).flatten() {
            let roff = task.pdoread_offset;
            let woff = task.pdowrite_offset;
            let rlen = task.pdo_read_len;
            let wlen = task.pdo_write_len;

            match &mut task.state {
                TaskRuntimeState::DjiRc {
                    raw18,
                    offline_ticks,
                } => {
                    if roff + rlen <= tx.len() {
                        if *offline_ticks < DEFAULT_DEVICE_TIMEOUT_TICKS {
                            tx[roff..roff + 18].copy_from_slice(raw18);
                            tx[roff + 18] = 1;
                        } else {
                            tx[roff..roff + 19].fill(0);
                        }
                    }
                }
                TaskRuntimeState::SbusRc {
                    body23,
                    offline_ticks,
                } => {
                    if roff + rlen <= tx.len() {
                        if *offline_ticks < DEFAULT_DEVICE_TIMEOUT_TICKS {
                            tx[roff..roff + 23].copy_from_slice(body23);
                            tx[roff + 23] = 1;
                        } else {
                            tx[roff..roff + 24].fill(0);
                        }
                    }
                }
                TaskRuntimeState::Vt13Rc {
                    body17,
                    offline_ticks,
                } => {
                    if roff + rlen <= tx.len() {
                        if *offline_ticks < DEFAULT_DEVICE_TIMEOUT_TICKS {
                            tx[roff..roff + 17].copy_from_slice(body17);
                            tx[roff + 17] = 1;
                        } else {
                            tx[roff..roff + 18].fill(0);
                        }
                    }
                }
                TaskRuntimeState::HipnucImuCan {
                    raw20,
                    offline_ticks,
                    ..
                } => {
                    if roff + rlen <= tx.len() {
                        tx[roff..roff + 20].copy_from_slice(raw20);
                        tx[roff + 20] = u8::from(*offline_ticks < DEFAULT_DEVICE_TIMEOUT_TICKS);
                    }
                }
                TaskRuntimeState::CanPmu {
                    raw6,
                    offline_ticks,
                } => {
                    if roff + rlen <= tx.len() {
                        if *offline_ticks < DEFAULT_DEVICE_TIMEOUT_TICKS {
                            tx[roff..roff + 6].copy_from_slice(raw6);
                            tx[roff + 6] = 1;
                        } else {
                            tx[roff..roff + 7].fill(0);
                        }
                    }
                }
                TaskRuntimeState::Ms5837 {
                    temp_centi_c,
                    press_deci_mbar,
                    offline_ticks,
                    ..
                } => {
                    if roff + rlen <= tx.len() {
                        let mut w = ByteWriter::with_offset(tx, roff);
                        let _ = w.write_i32(*temp_centi_c);
                        let _ = w.write_i32(*press_deci_mbar);
                        let _ = w.write_u8(u8::from(*offline_ticks < DEFAULT_DEVICE_TIMEOUT_TICKS));
                    }
                }
                TaskRuntimeState::DjiMotor { slot } => {
                    let Some(dji) = self
                        .dji_pool
                        .get_mut(usize::from(*slot))
                        .and_then(Option::as_mut)
                    else {
                        continue;
                    };
                    let mask = dji.cfg.enabled_mask();
                    if let Ok(cmd) = DjiMotorGroupCmd::decode_pdo(rx, woff, mask) {
                        dji.last_cmd = cmd;
                    }
                    let period = dji.cfg.control_period.max(1);
                    dji.tick_div = dji.tick_div.wrapping_add(1);
                    if dji.tick_div >= period {
                        dji.tick_div = 0;
                        let mut currents = [0i16; 4];
                        for i in 0..4 {
                            if !mask[i] {
                                continue;
                            }
                            let c = dji.last_cmd.motors[i];
                            if c.enable == 0 {
                                dji.speed_pids[i].reset();
                                dji.angle_pids[i].reset();
                                currents[i] = 0;
                                continue;
                            }
                            currents[i] = match dji.cfg.motors[i].control_type {
                                DjiControlType::Current => c.cmd,
                                DjiControlType::Speed => dji.speed_pids[i]
                                    .update(c.cmd as f32, dji.fb.motors[i].rpm as f32)
                                    as i16,
                                DjiControlType::SingleRoundPosition => {
                                    let target_rpm = dji.angle_pids[i]
                                        .update_single_round_ecd(c.cmd, dji.fb.motors[i].ecd);
                                    dji.speed_pids[i]
                                        .update(target_rpm, dji.fb.motors[i].rpm as f32)
                                        as i16
                                }
                            };
                        }
                        let raw = encode_dji_raw_can_group_cmd(currents);
                        let _ = out.push_can(CanFrame::standard(
                            CanBusId::from_inst(dji.cfg.can_inst),
                            dji.cfg.can_packet_id,
                            raw,
                        ));
                    }
                    let _ = dji.fb.encode_pdo(tx, roff, mask);
                }
                TaskRuntimeState::DmMotor {
                    cfg,
                    raw_fb,
                    offline_ticks,
                    was_enabled,
                    last_rx,
                    tick_div,
                } => {
                    if woff + wlen <= rx.len() {
                        last_rx[..wlen].copy_from_slice(&rx[woff..woff + wlen]);
                    }
                    let period = cfg.control_period.max(1);
                    *tick_div = tick_div.wrapping_add(1);
                    if *tick_div >= period {
                        *tick_div = 0;
                        let (frame, next_en) = encode_damiao_can_frame(
                            CanBusId::from_inst(cfg.can_inst),
                            cfg.can_id,
                            cfg.control_type,
                            &last_rx[..wlen],
                            *was_enabled,
                        );
                        *was_enabled = next_en;
                        let _ = out.push_can(frame);
                    }
                    if roff + 9 <= tx.len() {
                        tx[roff..roff + 8].copy_from_slice(raw_fb);
                        tx[roff + 8] = u8::from(*offline_ticks < DEFAULT_DEVICE_TIMEOUT_TICKS);
                    }
                }
                TaskRuntimeState::LkMotor {
                    cfg,
                    single_fb,
                    multi_fb,
                    last_cmd,
                    tick_div,
                    ..
                } => {
                    if let Ok(cmd) = LkMotorCmd::decode_pdo(rx, woff, cfg.control_type) {
                        *last_cmd = cmd;
                    }
                    let period = cfg.control_period.max(1);
                    *tick_div = tick_div.wrapping_add(1);
                    if *tick_div >= period {
                        *tick_div = 0;
                        let _ = out.push_can(encode_lk_can_frame(
                            CanBusId::from_inst(cfg.can_inst),
                            cfg.can_packet_id,
                            *last_cmd,
                        ));
                    }
                    if cfg.control_type.is_broadcast() {
                        let _ = multi_fb.encode_pdo(tx, roff);
                    } else {
                        let _ = single_fb.encode_pdo(tx, roff);
                    }
                }
                TaskRuntimeState::DdMotor {
                    cfg,
                    fb,
                    last_cmd,
                    tick_div,
                    ..
                } => {
                    let mask = cfg.enabled_mask();
                    if let Ok(cmd) = DdMotorGroupCmd::decode_pdo(rx, woff, mask) {
                        *last_cmd = cmd;
                    }
                    let period = cfg.control_period.max(1);
                    *tick_div = tick_div.wrapping_add(1);
                    if *tick_div >= period {
                        *tick_div = 0;
                        let mut values = [0i16; 4];
                        for i in 0..4 {
                            if mask[i] && last_cmd.motors[i].enable != 0 {
                                values[i] = last_cmd.motors[i].cmd;
                            }
                        }
                        let _ = out.push_can(CanFrame::standard(
                            CanBusId::from_inst(cfg.can_inst),
                            cfg.can_packet_id,
                            encode_dd_can_group_cmd(values),
                        ));
                    }
                    let _ = fb.encode_pdo(tx, roff, mask);
                }
                TaskRuntimeState::SuperCap {
                    cfg,
                    fb,
                    offline_ticks,
                    last_cmd,
                } => {
                    if let Ok(cmd) = SuperCapCmd::decode_pdo(rx, woff) {
                        *last_cmd = cmd;
                    }
                    let _ = out.push_can(encode_supercap_can_frame(
                        CanBusId::from_inst(cfg.can_inst),
                        cfg.chassis_to_cap_id,
                        *last_cmd,
                    ));
                    fb.online = u8::from(*offline_ticks < DEFAULT_DEVICE_TIMEOUT_TICKS);
                    let _ = fb.encode_pdo(tx, roff);
                }
                TaskRuntimeState::Dshot { cfg, last_cmd } => {
                    if let Ok(cmd) = DshotCmd::decode_pdo(rx, woff) {
                        *last_cmd = cmd;
                    }
                    let ch = last_cmd.channels;
                    let _ = out.push_dshot(DshotOutputFrame {
                        dshot_id: cfg.dshot_id,
                        raw_throttles: ch,
                        packets: [
                            encode_dshot_packet(ch[0], false),
                            encode_dshot_packet(ch[1], false),
                            encode_dshot_packet(ch[2], false),
                            encode_dshot_packet(ch[3], false),
                        ],
                    });
                }
                TaskRuntimeState::OnBoardPwm { cfg, last_cmd } => {
                    if let Ok(cmd) = OnBoardPwmCmd::decode_pdo(rx, woff) {
                        *last_cmd = cmd;
                    }
                    let _ = out.push_pwm(PwmOutputFrame {
                        port_id: cfg.port_id,
                        pwm_period_us: cfg.pwm_period,
                        channels: last_cmd.channels,
                    });
                }
                TaskRuntimeState::ExternalPwm { cfg, last_cmd } => {
                    if let Ok(cmd) = ExternalPwmCmd::decode_pdo(rx, woff, cfg.channel_num) {
                        *last_cmd = cmd;
                    }
                    let _ = out.push_ext_pwm(ExternalPwmOutputFrame {
                        uart_id: cfg.uart_id,
                        pwm_period_us: cfg.pwm_period,
                        channel_num: cfg.channel_num,
                        channels: last_cmd.channels,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_ecat_protocol::config::TopologyConfig;
    use aim_ecat_protocol::devices::dji::DjiMotorCmd;
    use aim_ecat_protocol::devices::imu::ImuFrame;

    #[test]
    fn full_handshake_and_dji_imu_rc_cycle_from_bench_yaml() {
        let yaml = include_str!("../../../configs/topology/ax58100_bench.yaml");
        let topo = TopologyConfig::from_yaml_str(yaml).unwrap();
        let slave_cfg = &topo.slaves[0];
        let arg_buf = slave_cfg.compile_arg_buf().unwrap();

        let mut rt = UniversalSlaveRuntime::new(slave_cfg.sn, slave_cfg.module_kind.spec());
        rt.set_sdo_len(arg_buf.len() as u16).unwrap();

        let mut rx = [0u8; 81];
        let mut tx = [0u8; 81];
        let mut out = SlaveOutputs::new();

        // Transfer all SDO argument bytes 1..=len
        for (i, &byte) in arg_buf.iter().enumerate() {
            rx.fill(0);
            rx[0] = master_status::SENDING_ARGUMENTS;
            ArgTransferFrame::new((i + 1) as u16, byte)
                .encode(&mut rx[1..])
                .unwrap();
            rt.on_pdo_exchange(&rx, &mut tx, &mut out);
            let echo = ArgTransferFrame::decode(&tx[1..]).unwrap();
            assert_eq!(echo, ArgTransferFrame::new((i + 1) as u16, byte));
        }

        assert_eq!(rt.phase(), SlavePhase::ArgsReady);
        assert_eq!(rt.slave_status(), slave_status::READY);
        assert_eq!(rt.task_count(), 3);

        // Master sends READY -> Slave replies CONFIRM_READY
        rx.fill(0);
        rx[0] = master_status::READY;
        rt.on_pdo_exchange(&rx, &mut tx, &mut out);
        assert_eq!(tx[0], slave_status::CONFIRM_READY);
        assert!(rt.is_operational());

        // Inject CAN feedback for DJI motor 0x201 and HIPNUC IMU packets
        rt.on_can_rx(&CanFrame::standard(
            CanBusId::Can1,
            0x201,
            [0x10, 0x00, 0x05, 0xDC, 0x01, 0x2C, 39, 0], // ecd=4096, rpm=1500, cur=300, temp=39
        ));
        let imu_in = ImuFrame {
            quat: [1.0, 0.0, 0.0, 0.0],
            accel: [0.0, 0.0, 9.81],
            gyro: [0.1, -0.2, 0.3],
        };
        let mut imu_buf = [0u8; 21];
        imu_in.encode_pdo(&mut imu_buf, 0).unwrap();
        let mut p1 = [0u8; 8];
        p1.copy_from_slice(&imu_buf[0..8]);
        let mut p2 = [0u8; 8];
        p2[0..6].copy_from_slice(&imu_buf[8..14]);
        let mut p3 = [0u8; 8];
        p3[0..6].copy_from_slice(&imu_buf[14..20]);
        rt.on_can_rx(&CanFrame::standard(CanBusId::Can1, 0x181, p1));
        rt.on_can_rx(&CanFrame::standard(CanBusId::Can1, 0x281, p2));
        rt.on_can_rx(&CanFrame::standard(CanBusId::Can1, 0x381, p3));

        // Send DJI motor command in OP with RTT seq = 4
        rx.fill(0);
        rx[0] = 4;
        let cmd = DjiMotorGroupCmd {
            motors: [
                DjiMotorCmd {
                    enable: 1,
                    cmd: 1200,
                },
                DjiMotorCmd::default(),
                DjiMotorCmd::default(),
                DjiMotorCmd::default(),
            ],
        };
        cmd.encode_pdo(&mut rx[1..], 0, [true, false, false, false])
            .unwrap();
        rt.on_pdo_exchange(&rx, &mut tx, &mut out);

        // Verify RTT echo
        assert_eq!(tx[0], 4);
        // Verify emitted DJI CAN control frame (0x200, big-endian 1200 = 0x04B0)
        assert_eq!(out.can_frames().len(), 1);
        assert_eq!(out.can_frames()[0].id, 0x200);
        assert_eq!(&out.can_frames()[0].data[0..2], &1200i16.to_be_bytes());

        // Verify decoded DJI feedback & IMU feedback from TxPDO
        let dji_fb =
            DjiMotorGroupFeedback::decode_pdo(&tx[1..], 0, [true, false, false, false]).unwrap();
        assert_eq!(dji_fb.motors[0].online, 1);
        assert_eq!(dji_fb.motors[0].ecd, 4096);
        assert_eq!(dji_fb.motors[0].rpm, 1500);
        assert_eq!(dji_fb.motors[0].temperature, 39);

        let imu_fb = ImuFrame::decode_pdo(&tx[1..], 9).unwrap();
        assert!((imu_fb.quat[0] - 1.0).abs() < 0.001);
        assert!((imu_fb.accel[2] - 9.81).abs() < 0.02);

        // Verify connection-lost fail-safe resets DJI motor current to 0
        rt.on_link_lost(&mut out);
        assert_eq!(out.can_frames().len(), 1);
        assert_eq!(out.can_frames()[0].id, 0x200);
        assert_eq!(out.can_frames()[0].data, [0u8; 8]);
    }

    #[test]
    fn onboard_dji_position_pid_damiao_dshot_extpwm_and_reboot() {
        use aim_ecat_protocol::devices::damiao::{
            DamiaoLimits, DamiaoMitCmd, DmControlType, DmMotorCmd,
        };
        use aim_ecat_protocol::devices::dji::{DjiMotorSlotConfig, PidParams};

        let tasks = [
            TaskKind::DjiMotor(DjiMotorTaskConfig {
                connection_lost_write_action: ConnectionLostAction::ResetToDefault,
                control_period: 1,
                can_packet_id: 0x200,
                can_inst: 1,
                motors: [
                    DjiMotorSlotConfig {
                        can_id: 0x201,
                        control_type: DjiControlType::SingleRoundPosition,
                        speed_pid: Some(PidParams {
                            kp: 5.0,
                            ki: 0.0,
                            kd: 0.0,
                            max_out: 10000.0,
                            max_iout: 0.0,
                        }),
                        angle_pid: Some(PidParams {
                            kp: 2.0,
                            ki: 0.0,
                            kd: 0.0,
                            max_out: 2000.0,
                            max_iout: 0.0,
                        }),
                    },
                    DjiMotorSlotConfig::default(),
                    DjiMotorSlotConfig::default(),
                    DjiMotorSlotConfig::default(),
                ],
            }),
            TaskKind::DmMotor(DmMotorTaskConfig {
                connection_lost_write_action: ConnectionLostAction::ResetToDefault,
                control_period: 1,
                can_id: 0x01,
                master_id: 0x11,
                can_inst: 2,
                control_type: DmControlType::Mit,
                limits: DamiaoLimits::default(),
            }),
            TaskKind::Dshot(DshotTaskConfig {
                connection_lost_write_action: ConnectionLostAction::ResetToDefault,
                dshot_id: 1,
                init_value: 48,
            }),
            TaskKind::ExternalPwm(ExternalPwmTaskConfig {
                connection_lost_write_action: ConnectionLostAction::ResetToDefault,
                uart_id: 3,
                pwm_period: 20000,
                channel_num: 4,
                init_value: 1500,
            }),
            TaskKind::SbusRc,
            TaskKind::Ms5837(Ms5837TaskConfig {
                i2c_id: 1,
                osr_id: aim_ecat_protocol::devices::sensors::Ms5837Osr::Osr2048,
            }),
        ];

        let mut arg_buf = [0u8; 256];
        let mut w = ByteWriter::new(&mut arg_buf);
        w.write_u8(tasks.len() as u8).unwrap();
        for t in &tasks {
            t.encode_sdo_entry(&mut w).unwrap();
        }
        let sdo_len = w.offset();

        let mut rt = UniversalSlaveRuntime::new(999001, AimModuleSpec::H750_UNIVERSAL);
        rt.set_sdo_len(sdo_len as u16).unwrap();

        let mut rx = [0u8; 81];
        let mut tx = [0u8; 81];
        let mut out = SlaveOutputs::new();

        for (i, &byte) in arg_buf[..sdo_len].iter().enumerate() {
            rx.fill(0);
            rx[0] = master_status::SENDING_ARGUMENTS;
            ArgTransferFrame::new((i + 1) as u16, byte)
                .encode(&mut rx[1..])
                .unwrap();
            rt.on_pdo_exchange(&rx, &mut tx, &mut out);
        }
        assert_eq!(rt.phase(), SlavePhase::ArgsReady);
        let prof = rt.peripheral_profile();
        assert_eq!(prof.rc_mode, Some(RcProtocolMode::Sbus));
        assert!(prof.can1_active && prof.can2_active);
        assert_eq!(
            prof.ms5837.unwrap().osr_id,
            aim_ecat_protocol::devices::sensors::Ms5837Osr::Osr2048
        );
        assert_eq!(rt.config_generation(), 1);

        // Transition to OP
        rx.fill(0);
        rx[0] = master_status::READY;
        rt.on_pdo_exchange(&rx, &mut tx, &mut out);
        assert!(rt.is_operational());

        // Inject DJI feedback at ecd=8182, rpm=0 -> target ecd=10 should produce positive wrap-around torque (+20*2*5 = +200)
        rt.on_can_rx(&CanFrame::standard(
            CanBusId::Can1,
            0x201,
            [0x1F, 0xF6, 0x00, 0x00, 0x00, 0x00, 30, 0], // ecd=8182
        ));
        // Inject MS5837 sample & SBUS frame
        rt.on_ms5837_sample(1, 2345, 10132);
        let mut sbus = [0u8; 25];
        sbus[0] = 0x0F;
        sbus[24] = 0x00;
        assert!(rt.on_sbus_rx(&sbus));

        // Build RxPDO: DJI target ecd=10 (off 0, 3B) + DM MIT enable (off 3, 9B) + DSHOT (off 12, 8B) + ExtPWM (off 20, 8B)
        rx.fill(0);
        rx[0] = 5;
        let mut dji_cmd = DjiMotorGroupCmd::default();
        dji_cmd.motors[0] = DjiMotorCmd { enable: 1, cmd: 10 };
        dji_cmd
            .encode_pdo(&mut rx[1..], 0, [true, false, false, false])
            .unwrap();
        let dm_cmd = DmMotorCmd::Mit(DamiaoMitCmd {
            enable: 1,
            pos_rad: 1.0,
            vel_rad_s: 0.0,
            kp: 10.0,
            kd: 1.0,
            torque_nm: 0.0,
        });
        dm_cmd
            .encode_pdo(&mut rx[1..], 3, &DamiaoLimits::default())
            .unwrap();
        DshotCmd {
            channels: [1046, 500, 0, 0],
        }
        .encode_pdo(&mut rx[1..], 12)
        .unwrap();
        let mut ext = ExternalPwmCmd {
            channel_num: 4,
            channels: [0; 16],
        };
        ext.channels[0..4].copy_from_slice(&[1100, 1500, 1900, 1500]);
        ext.encode_pdo(&mut rx[1..], 20).unwrap();

        // Cycle 1: DM motor rising edge emits DM_ENABLE_PAYLOAD (`0xFF..FC`)
        rt.on_pdo_exchange(&rx, &mut tx, &mut out);
        assert_eq!(out.can_frames().len(), 2);
        assert_eq!(out.can_frames()[0].id, 0x200);
        assert_eq!(
            i16::from_be_bytes([out.can_frames()[0].data[0], out.can_frames()[0].data[1]]),
            200
        );
        assert_eq!(out.can_frames()[1].id, 0x01);
        assert_eq!(out.can_frames()[1].data, crate::devices::DM_ENABLE_PAYLOAD);
        assert_eq!(
            out.dshot_frames()[0].packets[0],
            encode_dshot_packet(1046, false)
        );
        let mut uart_wire = [0u8; 32];
        let uart_len = out.ext_pwm_frames()[0].encode_uart_frame(&mut uart_wire);
        assert_eq!(uart_len, 5 + 4 * 2 + 1);
        assert_eq!(&uart_wire[0..3], &[0xAA, 0x55, 4]);

        // Cycle 2: DM motor now streams actual MIT payload (not enable frame)
        rx[0] = 6;
        rt.on_pdo_exchange(&rx, &mut tx, &mut out);
        assert_ne!(out.can_frames()[1].data, crate::devices::DM_ENABLE_PAYLOAD);

        // Master sends REQUEST_REBOOT (1) -> firmware resets and signals reboot_requested
        rx.fill(0);
        rx[0] = master_status::REQUEST_REBOOT;
        rt.on_pdo_exchange(&rx, &mut tx, &mut out);
        assert!(out.reboot_requested);
        assert_eq!(rt.phase(), SlavePhase::ReceivingArgs);
        assert_eq!(rt.task_count(), 0);
    }

    #[test]
    fn runtime_struct_stays_compact_with_dji_pool() {
        assert!(
            core::mem::size_of::<TaskRuntimeState>() <= 160,
            "TaskRuntimeState grew to {} B",
            core::mem::size_of::<TaskRuntimeState>()
        );
        assert!(
            core::mem::size_of::<UniversalSlaveRuntime>() <= 6144,
            "UniversalSlaveRuntime grew to {} B",
            core::mem::size_of::<UniversalSlaveRuntime>()
        );
    }
}
