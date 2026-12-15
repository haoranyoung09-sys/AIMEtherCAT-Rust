//! `ecat-daemon`: Real-time 1 kHz EtherCAT master daemon exposing an authenticated,
//! `127.0.0.1`-only NDJSON bridge endpoint for ROS 2 (`aim_ecat_ros2_bridge`).

mod auth;
mod firmware_backend;
mod server;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use aim_ecat_master::MockBackend;
use aim_ecat_protocol::config::TopologyConfig;
use clap::{Parser, ValueEnum};
use tracing::{error, info};

use crate::auth::AuthToken;
use crate::firmware_backend::FirmwareSimBackend;
use crate::server::{DaemonConfig, start_daemon};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum BackendKind {
    /// Lightweight virtual slave physics simulator (`MockBackend`).
    Mock,
    /// Full pure-Rust STM32 firmware + AX58100 SPI/CoE simulator (`aim-ax58100` + `aim-slave-core`).
    FirmwareSim,
}

#[derive(Debug, Parser)]
#[command(
    name = "ecat-daemon",
    version,
    about = "Real-time EtherCAT master daemon with 127.0.0.1-only authenticated ROS 2 bridge"
)]
struct Cli {
    /// Path to TaskEditor-compatible topology YAML file.
    #[arg(short, long, default_value = "configs/topology/ax58100_bench.yaml")]
    config: PathBuf,

    /// Optional network interface override (e.g., `enp2s0`, `eth0`).
    #[arg(short = 'i', long)]
    interface: Option<String>,

    /// Loopback TCP port strictly bound on `127.0.0.1` (default `18750`).
    #[arg(short, long, default_value_t = 18750)]
    port: u16,

    /// Use virtual backend instead of real NIC (`--mock true|false`).
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    mock: bool,

    /// Transport simulator backend when `--mock true` (`mock` or `firmware-sim`).
    #[arg(long, value_enum, default_value_t = BackendKind::Mock)]
    backend: BackendKind,

    /// Environment variable name holding the mandatory session token (min 16 chars).
    #[arg(long, default_value = "AIM_ECAT_TOKEN")]
    token_env: String,

    /// Generate a fresh 256-bit OS-entropy ephemeral token and write it to this file
    /// (recommended path under `.run/`, e.g. `.run/ecat-daemon.token`).
    #[arg(long)]
    ephemeral_token_file: Option<PathBuf>,

    /// Keep the EtherCAT watchdog kicked even when no ROS 2 client is publishing commands
    /// (useful for read-only telemetry monitoring; keep false on real robots).
    #[arg(long, default_value_t = false)]
    auto_kick_watchdog: bool,
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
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
        eprintln!("Invalid topology config '{}': {err}", cli.config.display());
        std::process::exit(1);
    }

    let auth_token = if let Some(ref token_path) = cli.ephemeral_token_file {
        match AuthToken::generate_ephemeral(token_path) {
            Ok(tok) => {
                info!(path = %token_path.display(), "Generated ephemeral 256-bit auth token");
                tok
            }
            Err(err) => {
                eprintln!("Failed to generate ephemeral auth token: {err}");
                std::process::exit(1);
            }
        }
    } else {
        match AuthToken::from_env(&cli.token_env) {
            Ok(tok) => tok,
            Err(err) => {
                eprintln!(
                    "Authentication setup failed: {err}\n\
                     For security, ecat-daemon never allows unauthenticated control access.\n\
                     Provide a >=16-char secret via {} or pass --ephemeral-token-file .run/ecat-daemon.token",
                    cli.token_env
                );
                std::process::exit(1);
            }
        }
    };

    let daemon_cfg = DaemonConfig {
        port: cli.port,
        auth_token,
        auto_kick_watchdog: cli.auto_kick_watchdog,
    };

    let handle = if !cli.mock {
        #[cfg(target_os = "linux")]
        {
            match aim_ecat_master::open_linux_raw_nic(&topology.interface) {
                Ok(nic) => start_daemon(topology, nic, daemon_cfg),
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
                 On Windows/macOS, run with `--mock true --backend firmware-sim`."
            );
            std::process::exit(2);
        }
    } else {
        match cli.backend {
            BackendKind::Mock => start_daemon(topology, MockBackend::new(), daemon_cfg),
            BackendKind::FirmwareSim => {
                start_daemon(topology, FirmwareSimBackend::new(), daemon_cfg)
            }
        }
    };

    let handle = match handle {
        Ok(h) => h,
        Err(err) => {
            error!(error = %err, "Failed to start ecat-daemon");
            std::process::exit(1);
        }
    };

    info!(
        addr = %handle.local_addr(),
        backend = ?cli.backend,
        "ecat-daemon running (press Ctrl-C to stop safely)"
    );

    // Park main thread cleanly; OS termination / Ctrl-C will stop the process.
    // On platforms where we want clean shutdown from tests/embedded hosts, use `DaemonHandle::join`.
    let keep_running = Arc::new(AtomicBool::new(true));
    while keep_running.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(250));
    }
    handle.join();
}
