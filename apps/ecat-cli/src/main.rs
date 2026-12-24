//! `ecat-cli`: Hardware bring-up, TaskEditor config validator, and diagnostic CLI
//! for AIMEtherCAT Universal Modules (STM32H750 / STM32H723 / HPM6E80 + AX58100).
//!
//! Subcommands:
//! - `validate`: Validate a TaskEditor `config.yaml` (SDO lengths, PDO bounds, overlaps)
//! - `dump-sdo`: Print compiled SDO `arg_buf` hex bytes for each slave
//! - `scan`:       Discover slaves, read SN (`0x1018:04`) & SW rev (`0x100A:00`), match config
//! - `monitor`:    Run SDO handshake + 1 kHz cyclic PDO exchange, report RTT, jitter & telemetry
//! - `jog`:        Safely jog a configured DJI / DM / LK / DD motor with bounded output
//! - `export-sii`: Generate a ready-to-flash ETG.1000 AX58100 SII EEPROM binary image

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use aim_ax58100::sii::{generate_ax58100_sii, sii_crc8_valid};
use aim_ecat_master::backend::TransportBackend;
use aim_ecat_master::{EcatMaster, FirmwareSimBackend, MockBackend, RtConfig};
use aim_ecat_protocol::config::TopologyConfig;
use aim_ecat_protocol::devices::damiao::{DamiaoMitCmd, DmControlType, DmMotorCmd};
use aim_ecat_protocol::devices::dd_motor::{DdMotorCmd, DdMotorGroupCmd};
use aim_ecat_protocol::devices::dji::{DjiMotorCmd, DjiMotorGroupCmd};
use aim_ecat_protocol::devices::lk_motor::{LkControlType, LkMotorCmd, LkMotorFeedback};
use aim_ecat_protocol::devices::{TaskCommand, TaskFeedback, TaskKind};
use aim_ecat_protocol::pdo::AimModuleSpec;
use clap::{Parser, Subcommand, ValueEnum};
use tracing::info;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum BackendKind {
    /// Lightweight virtual slave physics simulator (`MockBackend`).
    Mock,
    /// Full pure-Rust STM32 firmware + AX58100 SPI/CoE stack simulator (`aim-ax58100` + `aim-slave-core`).
    FirmwareSim,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum SiiModuleKind {
    /// STM32H750 / H723 Universal Module (`0x03`, 80B Rx / 80B Tx).
    H750,
    /// STM32H750 / H723 Universal Large PDO (`0x04`, 80B Rx / 112B Tx).
    H750Large,
    /// HPM6E80 Universal Module (`0x05`, 80B Rx / 80B Tx).
    Hpm6e80,
}

#[derive(Debug, Parser)]
#[command(
    name = "ecat-cli",
    version,
    about = "AIMEtherCAT-Rust hardware bring-up, TaskEditor validator, and diagnostic CLI"
)]
struct Cli {
    /// Path to TaskEditor-compatible topology YAML file.
    #[arg(short, long, default_value = "configs/topology/ax58100_bench.yaml")]
    config: PathBuf,

    /// Optional network interface override (e.g., `enp2s0`, `eth0`).
    #[arg(short = 'i', long)]
    interface: Option<String>,

    /// Use virtual backend instead of real NIC (`--mock true|false`).
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    mock: bool,

    /// Transport simulator backend when `--mock true` (`mock` or `firmware-sim`).
    #[arg(long, value_enum, default_value_t = BackendKind::Mock)]
    backend: BackendKind,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Validate a TaskEditor config.yaml (SDO byte lengths, PDO bounds, and overlap checks).
    Validate,

    /// Compile and dump the exact hex SDO argument buffer (`arg_buf`) for each slave.
    DumpSdo,

    /// Generate a verified 512-byte ETG.1000 AX58100 SII EEPROM binary image (`.bin`).
    ExportSii {
        /// Target AIM Universal Module hardware variant.
        #[arg(long, value_enum, default_value_t = SiiModuleKind::H750)]
        module: SiiModuleKind,

        /// 32-bit hardware Serial Number written into SII word `0x000E..0x000F`.
        #[arg(long, default_value_t = 4587574)]
        sn: u32,

        /// Output path for the `.bin` EEPROM image (omit to print summary & hex header only).
        #[arg(short, long)]
        out: Option<PathBuf>,
    },

    /// Scan EtherCAT bus, identify AIM Universal Modules via SDO 0x1018:04 & 0x100A:00.
    Scan,

    /// Run SDO handshake + cyclic PDO exchange (default 1 kHz), report RTT, jitter & telemetry.
    Monitor {
        /// Number of OP cycles to run after handshake completes (0 = run indefinitely).
        #[arg(short = 'n', long, default_value_t = 500)]
        cycles: u64,

        /// Print telemetry every N cycles.
        #[arg(long, default_value_t = 100)]
        print_every: u64,
    },

    /// Safely jog a configured motor task (DJI / DM / LK / DD) with bounded output and zero-stop.
    Jog {
        /// 0-based slave index in config/bus order.
        #[arg(long, default_value_t = 0)]
        slave: usize,

        /// 0-based task index inside the slave's `tasks` list (e.g. 0 = `app_1`).
        #[arg(long, default_value_t = 0)]
        task: usize,

        /// Motor slot inside a 4-motor group (0..=3, used for DJI / DD / LK broadcast).
        #[arg(long, default_value_t = 0)]
        motor_idx: usize,

        /// Bounded raw command (DJI/DD/LK current clamped to [-3000, 3000]; DM speed/torque scaled).
        #[arg(long, default_value_t = 500)]
        value: i16,

        /// Jog duration in milliseconds.
        #[arg(long, default_value_t = 300)]
        duration_ms: u64,
    },
}

fn load_topology(path: &PathBuf, iface_override: Option<String>) -> TopologyConfig {
    let mut cfg = match TopologyConfig::from_file(path) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("Failed to load config '{}': {err}", path.display());
            std::process::exit(1);
        }
    };
    if let Some(iface) = iface_override {
        cfg.interface = iface;
    }
    cfg
}

fn format_feedback(fb: &TaskFeedback) -> String {
    match fb {
        TaskFeedback::DjiMotor(g) => {
            let parts: Vec<String> = g
                .motors
                .iter()
                .enumerate()
                .filter(|(_, m)| m.online != 0)
                .map(|(i, m)| {
                    format!(
                        "M{}(ecd={},rpm={},cur={},T={}C)",
                        i + 1,
                        m.ecd,
                        m.rpm,
                        m.current,
                        m.temperature
                    )
                })
                .collect();
            if parts.is_empty() {
                "DJI[offline]".into()
            } else {
                format!("DJI[{}]", parts.join(", "))
            }
        }
        TaskFeedback::DmMotor(m) => format!(
            "DM[on={},st={:?},pos={:.3},vel={:.2},tau={:.2},T={}/{}C]",
            m.online, m.state, m.pos_rad, m.vel_rad_s, m.torque_nm, m.temp_mos_c, m.temp_rotor_c
        ),
        TaskFeedback::LkMotor(lk) => match lk {
            LkMotorFeedback::Single(m) => format!(
                "LK[on={},en={},cur={},spd={},ecd={},T={}C]",
                m.online, m.enabled, m.current, m.speed, m.encoder, m.temperature
            ),
            LkMotorFeedback::Multi(g) => {
                let parts: Vec<String> = g
                    .motors
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| m.online != 0)
                    .map(|(i, m)| {
                        format!(
                            "M{}(cur={},spd={},ecd={},T={}C)",
                            i + 1,
                            m.current,
                            m.speed,
                            m.encoder,
                            m.temperature
                        )
                    })
                    .collect();
                if parts.is_empty() {
                    "LK[offline]".into()
                } else {
                    format!("LK[{}]", parts.join(", "))
                }
            }
        },
        TaskFeedback::DdMotor(g) => {
            let parts: Vec<String> = g
                .motors
                .iter()
                .enumerate()
                .filter(|(_, m)| m.online != 0)
                .map(|(i, m)| {
                    format!(
                        "M{}(ecd={},rpm={},cur={},mode={})",
                        i + 1,
                        m.ecd,
                        m.rpm,
                        m.current,
                        m.mode
                    )
                })
                .collect();
            format!("DD[{}]", parts.join(", "))
        }
        TaskFeedback::HipnucImu(imu) => format!(
            "IMU[q=({:.3},{:.3},{:.3},{:.3}),a=({:.2},{:.2},{:.2}),g=({:.3},{:.3},{:.3})]",
            imu.quat[0],
            imu.quat[1],
            imu.quat[2],
            imu.quat[3],
            imu.accel[0],
            imu.accel[1],
            imu.accel[2],
            imu.gyro[0],
            imu.gyro[1],
            imu.gyro[2]
        ),
        TaskFeedback::DjiRc(rc) => format!(
            "DJIRC[on={},L=({:.2},{:.2}),R=({:.2},{:.2}),sw=({:?},{:?})]",
            rc.online,
            rc.left_x,
            rc.left_y,
            rc.right_x,
            rc.right_y,
            rc.left_switch,
            rc.right_switch
        ),
        TaskFeedback::SbusRc(rc) => format!(
            "SBUS[on={},ch0..4={:?},fs={}]",
            rc.online,
            &rc.channels[..4],
            rc.fail_safe
        ),
        TaskFeedback::Vt13Rc(rc) => format!(
            "VT13[on={},L=({:.2},{:.2}),R=({:.2},{:.2})]",
            rc.online, rc.left_x, rc.left_y, rc.right_x, rc.right_y
        ),
        TaskFeedback::SuperCap(c) => format!(
            "SuperCap[on={},st={:?},rem={}%,V={}V,P={}W]",
            c.online, c.cap_status, c.cap_remain_percentage, c.battery_voltage, c.chassis_power
        ),
        TaskFeedback::CanPmu(p) => format!(
            "PMU[on={},V={:.2}V,I={:.2}A,T={:.1}C]",
            p.online, p.voltage_v, p.current_a, p.temperature_c
        ),
        TaskFeedback::Ms5837(m) => format!(
            "MS5837[on={},T={:.2}C,P={:.1}mbar]",
            m.online, m.temperature_c, m.pressure_mbar
        ),
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_max_level(aim_ecat_master::parse_rust_log_level())
        .init();

    let cli = Cli::parse();

    if let Commands::ExportSii { module, sn, out } = cli.command {
        let spec = match module {
            SiiModuleKind::H750 => AimModuleSpec::H750_UNIVERSAL,
            SiiModuleKind::H750Large => AimModuleSpec::H750_UNIVERSAL_LARGE_PDO,
            SiiModuleKind::Hpm6e80 => AimModuleSpec::HPM6E80_UNIVERSAL,
        };
        let img = generate_ax58100_sii(spec, sn);
        assert!(sii_crc8_valid(&img), "generated SII CRC-8 check failed");
        println!(
            "Generated AX58100 SII EEPROM image: {} (product=0x{:02X}, sn={}, {} bytes, CRC-8=0x{:02X} OK)",
            spec.name,
            spec.product_code,
            sn,
            img.len(),
            img[14]
        );
        if let Some(path) = out {
            if let Err(err) = std::fs::write(&path, img) {
                eprintln!("Failed to write SII image '{}': {err}", path.display());
                std::process::exit(1);
            }
            println!("Saved SII EEPROM binary to '{}'.", path.display());
        } else {
            for (row, chunk) in img[..64].chunks(16).enumerate() {
                let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02X}")).collect();
                println!("  {:04X}: {}", row * 16, hex.join(" "));
            }
        }
        return;
    }

    let topology = load_topology(&cli.config, cli.interface);

    // Offline commands that do not require an EtherCAT transport backend
    match cli.command {
        Commands::Validate => {
            println!(
                "Validating '{}' (interface='{}', cycle={}us, slaves={})",
                cli.config.display(),
                topology.interface,
                topology.cycle_us,
                topology.slaves.len()
            );
            if let Err(err) = topology.validate() {
                eprintln!("VALIDATION FAILED: {err}");
                std::process::exit(1);
            }
            for s in &topology.slaves {
                let spec = s.module_kind.spec();
                println!(
                    "  [OK] sn{} ({}, sdo_len={}B, TxPDO={}/{}B, RxPDO={}/{}B, tasks={})",
                    s.sn,
                    spec.name,
                    s.sdo_len,
                    s.total_pdo_read_bytes(),
                    spec.slave_to_master_buf_len,
                    s.total_pdo_write_bytes(),
                    spec.master_to_slave_buf_len,
                    s.tasks.len()
                );
                for t in &s.tasks {
                    println!(
                        "       - {}: {} (type=0x{:02X}, rx_off={} len={}, tx_off={} len={})",
                        t.app_name,
                        t.kind.type_id().name(),
                        t.kind.type_id() as u8,
                        t.pdowrite_offset,
                        t.kind.pdo_write_len(),
                        t.pdoread_offset,
                        t.kind.pdo_read_len()
                    );
                }
            }
            println!("Validation passed.");
            return;
        }
        Commands::DumpSdo => {
            for s in &topology.slaves {
                let bytes = match s.compile_arg_buf() {
                    Ok(b) => b,
                    Err(e) => {
                        eprintln!("Failed to compile SDO args for sn{}: {e}", s.sn);
                        std::process::exit(1);
                    }
                };
                println!(
                    "sn{} (declared sdo_len={}, compiled={} bytes):",
                    s.sn,
                    s.sdo_len,
                    bytes.len()
                );
                for (row, chunk) in bytes.chunks(16).enumerate() {
                    let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02X}")).collect();
                    println!("  {:04X}: {}", row * 16, hex.join(" "));
                }
            }
            return;
        }
        _ => {}
    }

    let rt = RtConfig {
        cpu_core: topology.rt_cpu.or(Some(2)),
        ..RtConfig::default()
    };
    rt.apply_current_thread();

    if !cli.mock {
        #[cfg(target_os = "linux")]
        {
            match aim_ecat_master::open_linux_raw_nic(&topology.interface) {
                Ok(nic) => {
                    run_with_backend(topology, nic, cli.command);
                    return;
                }
                Err(err) => {
                    eprintln!(
                        "Failed to open Linux raw EtherCAT NIC '{}': {err}",
                        topology.interface
                    );
                    std::process::exit(1);
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            eprintln!(
                "Real Linux AF_PACKET EtherCAT NIC (`--mock false`) is only available on Linux.\n\
                 On Windows/macOS, pass `--mock true --backend firmware-sim` for full Rust STM32+AX58100 simulation."
            );
            std::process::exit(2);
        }
    }

    match cli.backend {
        BackendKind::Mock => run_with_backend(topology, MockBackend::new(), cli.command),
        BackendKind::FirmwareSim => {
            run_with_backend(topology, FirmwareSimBackend::new(), cli.command)
        }
    }
}

fn run_with_backend<B: TransportBackend>(topology: TopologyConfig, backend: B, command: Commands) {
    let cycle_period = Duration::from_micros(topology.cycle_us);
    let mut master = EcatMaster::new(topology.clone(), backend);
    if let Err(err) = master.start() {
        eprintln!("Failed to start EtherCAT master: {err}");
        std::process::exit(1);
    }

    match command {
        Commands::Scan => {
            println!(
                "EtherCAT scan complete on '{}' (cycle={}us, state={:?}, expected_wkc={})",
                topology.interface,
                topology.cycle_us,
                master.state(),
                master.expected_wkc()
            );
            for s in master.slaves() {
                let spec = s.spec();
                println!(
                    "  [idx={}] sn{} | {} (product=0x{:02X}, sw_rev={}, min_rev={}, PDO={}/{}B, tasks={})",
                    s.index(),
                    s.sn(),
                    spec.name,
                    spec.product_code,
                    s.sw_rev(),
                    spec.min_sw_rev,
                    spec.slave_to_master_buf_len,
                    spec.master_to_slave_buf_len,
                    s.config().map_or(0, |c| c.tasks.len())
                );
            }
            let _ = master.shutdown();
        }

        Commands::Monitor {
            cycles,
            print_every,
        } => {
            match master.wait_until_ready(2000) {
                Ok(n) => {
                    println!("All slaves reached SLAVE_CONFIRM_READY in {n} handshake cycles.")
                }
                Err(err) => {
                    eprintln!("Handshake failed: {err}");
                    let _ = master.shutdown();
                    std::process::exit(1);
                }
            }

            let print_stride = print_every.max(1);
            let mut next_tick = Instant::now();
            let mut i = 0u64;

            while cycles == 0 || i < cycles {
                master.kick_watchdog();
                if let Err(err) = master.step() {
                    eprintln!("Cycle {i} failed: {err}");
                    break;
                }
                if i.is_multiple_of(100)
                    && let Err(err) = master.check_health_and_recover()
                {
                    eprintln!("Health check error at cycle {i}: {err}");
                }

                if i.is_multiple_of(print_stride) {
                    let snap = master.read_snapshot();
                    let telemetry: Vec<String> = snap
                        .slaves
                        .iter()
                        .map(|sl| {
                            let tasks_str: Vec<String> = sl
                                .tasks
                                .iter()
                                .map(|t| format!("{}={}", t.app_name, format_feedback(&t.feedback)))
                                .collect();
                            format!(
                                "sn{}(rtt={:.3}ms): {}",
                                sl.sn,
                                sl.latency_ms,
                                tasks_str.join(" | ")
                            )
                        })
                        .collect();
                    info!(
                        cycle = i,
                        wkc = format!("{}/{}", snap.wkc, snap.expected_wkc),
                        avg_us = master.jitter_stats().avg_exec().as_micros(),
                        max_us = master.jitter_stats().max_exec().as_micros(),
                        "monitor | {}",
                        telemetry.join(" ; ")
                    );
                }

                i += 1;
                next_tick += cycle_period;
                let now = Instant::now();
                if next_tick > now {
                    thread::sleep(next_tick - now);
                }
            }

            println!(
                "Monitor finished: {} total cycles, exec avg={:?}, max={:?}, overruns={}",
                master.jitter_stats().samples(),
                master.jitter_stats().avg_exec(),
                master.jitter_stats().max_exec(),
                master.jitter_stats().overruns()
            );
            for s in master.slaves() {
                let lat = s.latency_stats();
                println!(
                    "  sn{} RTT latency: samples={}, avg={:.3}ms, min={:.3}ms, max={:.3}ms",
                    s.sn(),
                    lat.samples(),
                    lat.avg_ms(),
                    lat.min_ms(),
                    lat.max_ms()
                );
            }
            let _ = master.shutdown();
        }

        Commands::Jog {
            slave,
            task,
            motor_idx,
            value,
            duration_ms,
        } => {
            if let Err(err) = master.wait_until_ready(2000) {
                eprintln!("Handshake failed before jog: {err}");
                let _ = master.shutdown();
                std::process::exit(1);
            }

            let task_kind = master
                .slaves()
                .get(slave)
                .and_then(|s| s.config())
                .and_then(|c| c.tasks.get(task))
                .map(|t| t.kind);

            let Some(kind) = task_kind else {
                eprintln!("Invalid slave={slave} or task={task} index.");
                let _ = master.shutdown();
                std::process::exit(1);
            };

            let safe_val = value.clamp(-3000, 3000);
            let slot = motor_idx.min(3);
            let cmd = match kind {
                TaskKind::DjiMotor(_) => {
                    let mut g = DjiMotorGroupCmd::default();
                    g.motors[slot] = DjiMotorCmd {
                        enable: 1,
                        cmd: safe_val,
                    };
                    TaskCommand::DjiMotor(g)
                }
                TaskKind::DdMotor(_) => {
                    let mut g = DdMotorGroupCmd::default();
                    g.motors[slot] = DdMotorCmd {
                        enable: 1,
                        cmd: safe_val,
                    };
                    TaskCommand::DdMotor(g)
                }
                TaskKind::DmMotor(c) => {
                    let scaled = (safe_val as f32) / 1000.0;
                    let dm_cmd = match c.control_type {
                        DmControlType::Mit => DmMotorCmd::Mit(DamiaoMitCmd {
                            enable: 1,
                            pos_rad: 0.0,
                            vel_rad_s: scaled,
                            kp: 0.0,
                            kd: 1.0,
                            torque_nm: scaled.clamp(-2.0, 2.0),
                        }),
                        DmControlType::PositionWithSpeedLimit => {
                            DmMotorCmd::PositionWithSpeedLimit {
                                enable: 1,
                                position: scaled,
                                speed: 2.0,
                            }
                        }
                        DmControlType::Speed => DmMotorCmd::Speed {
                            enable: 1,
                            speed: scaled,
                        },
                    };
                    TaskCommand::DmMotor(dm_cmd)
                }
                TaskKind::LkMotor(c) => {
                    let lk_cmd = match c.control_type {
                        LkControlType::BroadcastCurrent => {
                            let mut currents = [0i16; 4];
                            currents[slot] = safe_val;
                            LkMotorCmd::BroadcastCurrent { currents }
                        }
                        LkControlType::OpenloopCurrent => LkMotorCmd::OpenloopCurrent {
                            enable: 1,
                            torque: safe_val,
                        },
                        LkControlType::Torque => LkMotorCmd::Torque {
                            enable: 1,
                            torque: safe_val,
                        },
                        LkControlType::SpeedWithTorqueLimit => LkMotorCmd::SpeedWithTorqueLimit {
                            enable: 1,
                            torque_limit: 500,
                            speed: i32::from(safe_val) * 10,
                        },
                        _ => {
                            eprintln!("Jog only supports current/torque/speed LK control modes.");
                            let _ = master.shutdown();
                            std::process::exit(1);
                        }
                    };
                    TaskCommand::LkMotor(lk_cmd)
                }
                other => {
                    eprintln!(
                        "Task {} ({}) is not a jog-capable motor task.",
                        task,
                        other.type_id().name()
                    );
                    let _ = master.shutdown();
                    std::process::exit(1);
                }
            };

            let total_cycles = if duration_ms == 0 {
                0
            } else {
                ((duration_ms * 1000) / topology.cycle_us.max(1)).max(1)
            };
            info!(
                slave,
                task,
                kind = kind.type_id().name(),
                motor_idx = slot,
                safe_val,
                duration_ms,
                "Starting bounded motor jog"
            );

            let mut next_tick = Instant::now();
            for _ in 0..total_cycles {
                if let Err(err) = master.write_task_command(slave, task, &cmd) {
                    eprintln!("Write command error: {err}");
                    break;
                }
                if let Err(err) = master.step() {
                    eprintln!("Jog cycle error: {err}");
                    break;
                }
                next_tick += cycle_period;
                let now = Instant::now();
                if next_tick > now {
                    thread::sleep(next_tick - now);
                }
            }

            if let Some(snap) = master.read_snapshot().slaves.get(slave) {
                for t in &snap.tasks {
                    println!(
                        "Final feedback {}: {}",
                        t.app_name,
                        format_feedback(&t.feedback)
                    );
                }
            }

            let _ = master.shutdown();
            info!("Motor jog finished; safe zero outputs sent and slaves returned to INIT");
        }

        Commands::Validate | Commands::DumpSdo | Commands::ExportSii { .. } => unreachable!(),
    }
}
