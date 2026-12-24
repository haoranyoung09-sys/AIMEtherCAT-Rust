//! Pure-Rust RoboMaster Infantry closed-loop control application (`robot-infantry`).
//!
//! Runs a deterministic 1 kHz control loop directly over `aim-ecat-master` + `aim-ctrl-core`
//! with zero ROS 2 overhead (can run against `MockBackend` or real Linux `RawNicBackend`).

mod fsm;
mod modules;

use std::path::PathBuf;
use std::time::Duration;

use aim_ctrl_core::{ChassisFeedback, ChassisTwist, GimbalFeedback, RcControlInput};
use aim_ecat_master::{CyclicTimer, EcatMaster, MockBackend, RtConfig, TransportBackend};
use aim_ecat_protocol::config::TopologyConfig;
use aim_ecat_protocol::devices::dji::{DjiMotorCmd, DjiMotorGroupCmd};
use aim_ecat_protocol::devices::rc::RcSwitch;
use aim_ecat_protocol::devices::{TaskCommand, TaskFeedback};
use clap::Parser;
use fsm::{InfantryFsm, RobotMode};
use modules::chassis::ChassisModule;
use modules::gimbal::GimbalModule;
use tracing::info;

#[derive(Debug, Parser)]
#[command(
    name = "robot-infantry",
    version,
    about = "Pure-Rust RoboMaster Infantry closed-loop controller on AIMEtherCAT-Rust"
)]
struct Cli {
    /// Path to TaskEditor topology YAML.
    #[arg(short, long, default_value = "configs/topology/ax58100_bench.yaml")]
    config: PathBuf,

    /// Optional Linux network interface override (e.g., `enp2s0`).
    #[arg(short = 'i', long)]
    interface: Option<String>,

    /// Use virtual `MockBackend` (`true`) or real Linux raw EtherCAT NIC (`false`).
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    mock: bool,

    /// Number of 1 kHz control cycles to run (`0` = run indefinitely).
    #[arg(short = 'n', long, default_value_t = 300)]
    cycles: u64,

    /// Simulate operator enabling ManualChassisFollow (`vx=0.8 m/s`) during bench testing.
    #[arg(long, default_value_t = false)]
    demo_drive: bool,
}

fn run_control_loop<B: TransportBackend>(
    topology: TopologyConfig,
    backend: B,
    cycles: u64,
    demo_drive: bool,
) {
    let dt_s = topology.cycle_us as f32 * 1e-6;
    let cycle_period = Duration::from_micros(topology.cycle_us);

    let mut master = EcatMaster::new(topology, backend);
    if let Err(err) = master.start() {
        eprintln!("Failed to start EtherCAT master: {err}");
        std::process::exit(1);
    }
    let handshake = match master.wait_until_ready(1000) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Slave handshake failed: {err}");
            let _ = master.shutdown();
            std::process::exit(1);
        }
    };
    info!(handshake_cycles = handshake, "Infantry EtherCAT bus READY");

    let mut fsm = InfantryFsm::new();
    let mut chassis = ChassisModule::new();
    let mut gimbal = GimbalModule::new();

    // Locate first DJI motor task (if present) for chassis output mapping
    let chassis_task_target: Option<(usize, usize)> = master
        .topology()
        .slaves
        .iter()
        .enumerate()
        .find_map(|(sp, s)| {
            s.tasks
                .iter()
                .enumerate()
                .find(|(_, t)| matches!(t.kind, aim_ecat_protocol::devices::TaskKind::DjiMotor(_)))
                .map(|(ti, _)| (sp, ti))
        });

    let mut step = 0u64;
    let mut timer = CyclicTimer::new(cycle_period);

    loop {
        if aim_ecat_master::shutdown_requested() || (cycles > 0 && step >= cycles) {
            break;
        }
        step += 1;

        let mut rc = RcControlInput::default();
        let mut chassis_fb = ChassisFeedback::default();
        let mut gimbal_fb = GimbalFeedback::default();
        let mut supercap_fb = None;
        let mut bus_ok = false;
        let mut snap_wkc = 0u16;
        let mut snap_expected_wkc = 0u16;

        master.read_snapshot_with(|snap| {
            bus_ok = snap.all_ready && snap.wkc >= snap.expected_wkc;
            snap_wkc = snap.wkc;
            snap_expected_wkc = snap.expected_wkc;
            for slave in &snap.slaves {
                for t in &slave.tasks {
                    if let TaskFeedback::SuperCap(cap) = &t.feedback {
                        supercap_fb = Some(*cap);
                    }
                }
            }
            let mut matched_chassis_dji = false;
            for slave in &snap.slaves {
                for t in &slave.tasks {
                    match &t.feedback {
                        TaskFeedback::DjiRc(frame) => rc = RcControlInput::from(frame),
                        TaskFeedback::HipnucImu(imu) => gimbal_fb = GimbalFeedback::from_imu(imu),
                        TaskFeedback::DjiMotor(dji) if !matched_chassis_dji => {
                            matched_chassis_dji = true;
                            chassis_fb = ChassisFeedback::from_protocol(dji, supercap_fb.as_ref());
                        }
                        _ => {}
                    }
                }
            }
        });

        if demo_drive {
            rc.online = true;
            rc.right_switch = RcSwitch::Mid;
            rc.vx_norm = 0.5;
            rc.yaw_norm = 0.2;
        }

        let mode = fsm.update(bus_ok, &rc);
        let enabled = fsm.is_actuators_enabled();

        let twist = match mode {
            RobotMode::ManualChassisFollow => ChassisTwist {
                vx: rc.vx_norm * 2.5,
                vy: rc.vy_norm * 2.0,
                wz: rc.yaw_norm * 3.0,
            },
            RobotMode::SpinTop => ChassisTwist {
                vx: rc.vx_norm * 2.0,
                vy: rc.vy_norm * 1.5,
                wz: 6.0,
            },
            _ => ChassisTwist::default(),
        };

        let wheel_currents = chassis.update(enabled, twist, &chassis_fb, dt_s);
        let (yaw_eff, pitch_eff) = gimbal.update(
            enabled,
            rc.yaw_norm * 3.0,
            rc.pitch_norm * 2.0,
            &gimbal_fb,
            dt_s,
        );

        if let Some((sp, ti)) = chassis_task_target {
            let cmd = DjiMotorGroupCmd {
                motors: std::array::from_fn(|i| DjiMotorCmd {
                    enable: u8::from(enabled),
                    cmd: wheel_currents[i],
                }),
            };
            let _ = master.write_task_command(sp, ti, &TaskCommand::DjiMotor(cmd));
        } else {
            master.kick_watchdog();
        }

        if let Err(err) = master.step() {
            eprintln!("Cyclic step failed: {err}");
            break;
        }
        if step.is_multiple_of(100) {
            if step.is_multiple_of(200) || master.last_wkc() < master.expected_wkc() {
                let _ = master.check_health_and_recover();
            }
            println!(
                "[cycle={step:4}] mode={mode:?} wkc={snap_wkc}/{snap_expected_wkc} wheel_cmd={wheel_currents:?} wheel_rpm={:?} gimbal_out=({yaw_eff},{pitch_eff})",
                chassis_fb.wheel_rpm.map(|v| v as i32)
            );
        }

        timer.wait_next();
    }

    let _ = master.shutdown();
    println!("robot-infantry stopped cleanly after {step} cycles.");
}

fn main() {
    tracing_subscriber::fmt()
        .with_max_level(aim_ecat_master::parse_rust_log_level())
        .init();

    let cli = Cli::parse();
    let mut topology = match TopologyConfig::from_file(&cli.config) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("Failed to load config '{}': {err}", cli.config.display());
            std::process::exit(1);
        }
    };
    if let Some(iface) = cli.interface {
        topology.interface = iface;
    }
    if let Err(err) = topology.validate() {
        eprintln!("Invalid topology config: {err}");
        std::process::exit(1);
    }

    aim_ecat_master::install_shutdown_handler();

    let rt = RtConfig {
        cpu_core: topology.rt_cpu.or(Some(2)),
        ..Default::default()
    };
    rt.apply_current_thread();

    if !cli.mock {
        #[cfg(target_os = "linux")]
        {
            match aim_ecat_master::open_linux_raw_nic(&topology.interface) {
                Ok(nic) => {
                    run_control_loop(topology, nic, cli.cycles, cli.demo_drive);
                    return;
                }
                Err(err) => {
                    eprintln!(
                        "Failed to open Linux raw NIC '{}': {err}",
                        topology.interface
                    );
                    std::process::exit(1);
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            eprintln!("Real Linux AF_PACKET NIC (`--mock false`) is only supported on Linux.");
            std::process::exit(2);
        }
    }

    run_control_loop(topology, MockBackend::new(), cli.cycles, cli.demo_drive);
}
