//! `ecat-cli`: Phase 1 hardware bring-up & diagnostic CLI for STM32H750 + AX58100 slaves.
//!
//! Subcommands:
//! - `scan`:    Discover slaves on the EtherCAT bus
//! - `monitor`: Run 1kHz cyclic PDO exchange, print jitter & motor/IMU telemetry
//! - `jog`:     Safely jog a target motor with current limit and auto zero-torque stop

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use aim_ecat_master::{EcatMaster, MockBackend, RtConfig};
use aim_ecat_protocol::config::TopologyConfig;
use aim_ecat_protocol::devices::dji::{DjiMotorFeedback, encode_dji_group_cmd};
use aim_ecat_protocol::pdo::{CanSlot, SlaveRxPdo};
use clap::{Parser, Subcommand};
use tracing::info;

#[derive(Debug, Parser)]
#[command(name = "ecat-cli", version, about = "AIM EtherCAT Phase 1 hardware bring-up CLI")]
struct Cli {
    /// Path to topology YAML file (TaskEditor compatible).
    #[arg(short, long, default_value = "configs/topology/ax58100_bench.yaml")]
    config: PathBuf,

    /// Use mock loopback backend instead of real NIC (for host testing without hardware).
    #[arg(long, default_value_t = true)]
    mock: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Scan EtherCAT bus and list discovered STM32H750 + AX58100 slaves.
    Scan,

    /// Run cyclic PDO exchange (default 1 kHz), report cycle jitter and decode feedback.
    Monitor {
        /// Number of cycles to run (0 = run until Ctrl-C).
        #[arg(short = 'n', long, default_value_t = 1000)]
        cycles: u64,
    },

    /// Jog a DJI motor with bounded current for a fixed duration, then send zero-torque.
    Jog {
        /// Slave index on the EtherCAT chain.
        #[arg(long, default_value_t = 0)]
        slave: usize,

        /// CAN bus index on the slave (0 = CAN1, 1 = CAN2).
        #[arg(long, default_value_t = 0)]
        bus: u8,

        /// Motor slot in the DJI 4-motor group (0..=3).
        #[arg(long, default_value_t = 0)]
        motor_idx: usize,

        /// Commanded raw current (clamped to [-3000, 3000] for bench safety).
        #[arg(long, default_value_t = 500)]
        current: i16,

        /// Jog duration in milliseconds.
        #[arg(long, default_value_t = 500)]
        duration_ms: u64,
    },
}

fn load_topology(path: &PathBuf) -> TopologyConfig {
    match TopologyConfig::from_file(path) {
        Ok(cfg) => cfg,
        Err(err) => {
            info!(
                path = %path.display(),
                error = %err,
                "Config file not loaded, falling back to default 1kHz bench topology"
            );
            TopologyConfig {
                interface: "eth0".into(),
                cycle_us: 1000,
                watchdog_timeout_ms: 20,
                slaves: vec![],
            }
        }
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let topology = load_topology(&cli.config);
    let cycle_period = Duration::from_micros(topology.cycle_us);

    if !cli.mock {
        eprintln!("Real ethercrab NIC backend is not yet enabled; pass --mock for now.");
        std::process::exit(1);
    }

    RtConfig::default().apply_current_thread();

    let mut master = EcatMaster::new(topology.clone(), MockBackend::default());
    if let Err(err) = master.start() {
        eprintln!("Failed to start EtherCAT master: {err}");
        std::process::exit(1);
    }

    match cli.command {
        Commands::Scan => {
            println!(
                "EtherCAT bus scan complete on '{}' (cycle={}us, state={:?})",
                topology.interface,
                topology.cycle_us,
                master.state()
            );
            if topology.slaves.is_empty() {
                println!("  [0] mock_ax58100_slave (default loopback)");
            } else {
                for s in &topology.slaves {
                    println!(
                        "  [{}] {} (tasks={}, vendor={:?}, product={:?})",
                        s.position,
                        s.name,
                        s.tasks.len(),
                        s.vendor_id,
                        s.product_code
                    );
                }
            }
        }

        Commands::Monitor { cycles } => {
            let slave_count = topology.slaves.len().max(1);
            let mut next_tick = Instant::now();
            let mut i = 0u64;

            while cycles == 0 || i < cycles {
                let mut cmds = vec![SlaveRxPdo::safe_zero(0); slave_count];
                for c in &mut cmds {
                    c.control_word = 0x0001;
                }
                master.write_commands(cmds);
                if let Err(err) = master.step() {
                    eprintln!("Cycle {i} failed: {err}");
                    break;
                }

                if i % 200 == 0 {
                    let fb = master.read_feedback();
                    let first_motor = fb
                        .first()
                        .and_then(|s| s.can_rx.first())
                        .filter(|slot| slot.is_valid())
                        .map(|slot| DjiMotorFeedback::decode(&slot.data));
                    info!(
                        cycle = i,
                        avg_exec_us = master.jitter_stats().avg_exec().as_micros(),
                        max_exec_us = master.jitter_stats().max_exec().as_micros(),
                        overruns = master.jitter_stats().overruns(),
                        motor0 = ?first_motor,
                        "monitor tick"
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
                "Monitor finished: {} cycles, avg={:?}, max={:?}, overruns={}",
                master.jitter_stats().samples(),
                master.jitter_stats().avg_exec(),
                master.jitter_stats().max_exec(),
                master.jitter_stats().overruns()
            );
        }

        Commands::Jog {
            slave,
            bus,
            motor_idx,
            current,
            duration_ms,
        } => {
            let safe_current = current.clamp(-3000, 3000);
            let idx = motor_idx.min(3);
            let slave_count = topology.slaves.len().max(slave + 1);
            let total_cycles = (duration_ms * 1000) / topology.cycle_us.max(1);

            info!(
                slave,
                bus,
                motor_idx = idx,
                safe_current,
                duration_ms,
                "Starting motor jog"
            );

            let mut currents = [0i16; 4];
            currents[idx] = safe_current;
            let payload = encode_dji_group_cmd(currents);

            let mut next_tick = Instant::now();
            for _ in 0..total_cycles {
                let mut cmds = vec![SlaveRxPdo::safe_zero(0); slave_count];
                cmds[slave].control_word = 0x0001;
                cmds[slave].can_tx[0] = CanSlot::new(0x200, bus, payload);
                master.write_commands(cmds);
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

            // Always send explicit zero-torque frame on exit
            master.write_commands(vec![SlaveRxPdo::safe_zero(0); slave_count]);
            let _ = master.step();
            info!("Motor jog finished; zero-torque command sent");
        }
    }
}
