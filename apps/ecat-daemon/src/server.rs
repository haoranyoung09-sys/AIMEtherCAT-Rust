//! Decoupled real-time EtherCAT cyclic loop and `127.0.0.1`-only authenticated NDJSON IPC server.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use aim_bridge_ros2::{
    BRIDGE_PROTOCOL_VERSION, BridgeError, ClientMessage, Ros2BridgeRouter, ServerMessage,
};
use aim_ecat_master::{
    BusSnapshot, CyclicTimer, DoubleBuffer, EcatMaster, EcatState, MasterError, RtConfig,
    TransportBackend,
};
use aim_ecat_protocol::config::TopologyConfig;
use aim_ecat_protocol::devices::TaskCommand;
use thiserror::Error;
use tracing::{error, info, warn};

use crate::auth::AuthToken;

/// Maximum NDJSON line size accepted from a bridge client (64 KiB).
const MAX_LINE_BYTES: usize = 64 * 1024;
/// Maximum time allowed for a new client to send its initial `Auth` message.
const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
/// Bounded command channel depth between non-RT bridge threads and the 1 kHz RT thread.
const CMD_QUEUE_CAPACITY: usize = 256;
/// Maximum simultaneous connected bridge/debug clients.
const MAX_CLIENTS: usize = 16;

#[derive(Debug, Error)]
pub enum DaemonError {
    #[error("configuration validation error: {0}")]
    Config(String),
    #[error("ROS 2 bridge router error: {0}")]
    Bridge(#[from] BridgeError),
    #[error("EtherCAT master error: {0}")]
    Master(#[from] MasterError),
    #[error("network I/O error: {0}")]
    Io(#[from] io::Error),
}

/// Runtime parameters for [`EcatDaemon`].
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    /// Local loopback TCP port on `127.0.0.1` (`0` = OS-assigned ephemeral port, useful for tests).
    pub port: u16,
    /// Mandatory session token required before any manifest/telemetry/command exchange.
    pub auth_token: AuthToken,
    /// Keep watchdog kicked when no ROS 2 client is connected (read-only bench debugging).
    /// When `false` (default, safest for real robots), disconnecting ROS 2 lets the watchdog trip
    /// and safely zero all actuator outputs.
    pub auto_kick_watchdog: bool,
}

enum DaemonCommand {
    WriteTask {
        slave_pos: usize,
        task_index: usize,
        cmd: TaskCommand,
    },
    Heartbeat,
}

/// Running handle for a spawned `ecat-daemon` instance (RT loop + `127.0.0.1` server).
pub struct DaemonHandle {
    local_addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    rt_thread: Option<JoinHandle<()>>,
    accept_thread: Option<JoinHandle<()>>,
}

impl DaemonHandle {
    /// Bound local `127.0.0.1:<port>` address.
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Request graceful shutdown (zeroes all slave outputs and closes TCP listener).
    pub fn request_shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
    }

    /// Block until both the server accept loop and RT EtherCAT master thread have exited cleanly.
    pub fn join(mut self) {
        self.request_shutdown();
        if let Some(h) = self.accept_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.rt_thread.take() {
            let _ = h.join();
        }
    }
}

/// Start the RT EtherCAT cyclic thread and the `127.0.0.1`-only authenticated ROS 2 bridge server.
pub fn start_daemon<B: TransportBackend + 'static>(
    topology: TopologyConfig,
    backend: B,
    cfg: DaemonConfig,
) -> Result<DaemonHandle, DaemonError> {
    topology
        .validate()
        .map_err(|e| DaemonError::Config(e.to_string()))?;

    let router = Arc::new(Ros2BridgeRouter::from_topology(&topology)?);

    // Strictly lock listener to 127.0.0.1 (AGENTS.md Rule 3: never 0.0.0.0 or ::)
    let bind_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, cfg.port));
    let listener = TcpListener::bind(bind_addr)?;
    listener.set_nonblocking(true)?;
    let local_addr = listener.local_addr()?;
    assert!(
        local_addr.ip() == Ipv4Addr::LOCALHOST,
        "ecat-daemon must strictly bind to 127.0.0.1"
    );

    let mut master = EcatMaster::new(topology.clone(), backend);
    master.start()?;

    // Perform initial SDO argument handshake before exposing live OP telemetry
    let handshake_cycles = master.wait_until_ready(1000)?;
    info!(
        handshake_cycles,
        slaves = master.slaves().len(),
        "All EtherCAT slaves ready; starting 1 kHz cyclic thread"
    );

    let shared_snapshot = master.shared_snapshot();
    let shutdown = Arc::new(AtomicBool::new(false));
    let estop_requested = Arc::new(AtomicBool::new(false));
    let (cmd_tx, cmd_rx) = mpsc::sync_channel::<DaemonCommand>(CMD_QUEUE_CAPACITY);

    // 1. Dedicated real-time cyclic EtherCAT master thread
    let rt_shutdown = Arc::clone(&shutdown);
    let rt_estop = Arc::clone(&estop_requested);
    let rt_cpu = topology.rt_cpu;
    let cycle_period = Duration::from_micros(topology.cycle_us);
    let auto_kick = cfg.auto_kick_watchdog;

    let rt_thread = thread::Builder::new()
        .name("ecat-rt-loop".to_string())
        .spawn(move || {
            let rt_cfg = RtConfig {
                cpu_core: rt_cpu,
                ..Default::default()
            };
            rt_cfg.apply_current_thread();

            let mut timer = CyclicTimer::new(cycle_period);
            let mut health_divider = 0u32;
            let mut prev_wkc_dropped = false;

            while !rt_shutdown.load(Ordering::Acquire) {
                // Atomic lock-free EmergencyStop preempts all queued motor commands
                if rt_estop.swap(false, Ordering::AcqRel) {
                    while cmd_rx.try_recv().is_ok() {}
                    master.emergency_stop();
                } else {
                    // Drain bounded commands without blocking the RT loop
                    for _ in 0..128 {
                        match cmd_rx.try_recv() {
                            Ok(DaemonCommand::WriteTask {
                                slave_pos,
                                task_index,
                                cmd,
                            }) => {
                                if let Err(e) =
                                    master.write_task_command(slave_pos, task_index, &cmd)
                                {
                                    warn!(slave_pos, task_index, error = %e, "Failed to apply ROS 2 command");
                                }
                            }
                            Ok(DaemonCommand::Heartbeat) => {
                                master.kick_watchdog();
                            }
                            Err(mpsc::TryRecvError::Empty)
                            | Err(mpsc::TryRecvError::Disconnected) => break,
                        }
                    }
                }

                if auto_kick {
                    master.kick_watchdog();
                }

                if master.state() == EcatState::Op {
                    if let Err(e) = master.step() {
                        error!(error = %e, "EtherCAT cyclic step failed");
                    }

                    // Trigger recovery immediately on leading WKC-drop edge, then rate-limit
                    // probes to 5 Hz so an unplugged slave never hammers the 1 kHz bus.
                    let wkc_dropped = master.last_wkc() < master.expected_wkc();
                    let wkc_dropped_edge = wkc_dropped && !prev_wkc_dropped;
                    prev_wkc_dropped = wkc_dropped;

                    health_divider = health_divider.wrapping_add(1);
                    if (wkc_dropped_edge || health_divider.is_multiple_of(200))
                        && let Err(e) = master.check_health_and_recover()
                    {
                        warn!(error = %e, "EtherCAT health recovery error");
                    }
                }

                timer.wait_next();
            }

            if let Err(e) = master.shutdown() {
                error!(error = %e, "Failed to cleanly shut down EtherCAT master");
            }
            info!("EtherCAT RT cyclic thread exited safely");
        })?;

    // 2. Non-RT 127.0.0.1 authenticated bridge accept loop
    let accept_shutdown = Arc::clone(&shutdown);
    let accept_estop = Arc::clone(&estop_requested);
    let active_clients = Arc::new(AtomicUsize::new(0));
    let auth_token = cfg.auth_token;

    info!(
        listen_addr = %local_addr,
        publishers = router.manifest().publishers.len(),
        subscribers = router.manifest().subscribers.len(),
        "ecat-daemon ROS 2 bridge server listening on loopback 127.0.0.1 (auth required)"
    );

    let accept_thread = thread::Builder::new()
        .name("ecat-bridge-accept".to_string())
        .spawn(move || {
            while !accept_shutdown.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        let current = active_clients.load(Ordering::Acquire);
                        if current >= MAX_CLIENTS {
                            warn!(%peer, max = MAX_CLIENTS, "Rejecting client: max concurrent connections reached");
                            let _ = send_server_msg_raw(
                                &stream,
                                &ServerMessage::Error {
                                    message: "maximum concurrent bridge clients reached".into(),
                                },
                            );
                            continue;
                        }

                        active_clients.fetch_add(1, Ordering::AcqRel);
                        let client_counter = Arc::clone(&active_clients);
                        let client_router = Arc::clone(&router);
                        let client_snapshot = Arc::clone(&shared_snapshot);
                        let client_shutdown = Arc::clone(&accept_shutdown);
                        let client_estop = Arc::clone(&accept_estop);
                        let client_token = auth_token.clone();
                        let client_cmd_tx = cmd_tx.clone();

                        let _ = thread::Builder::new()
                            .name(format!("ecat-client-{}", peer.port()))
                            .spawn(move || {
                                handle_client(
                                    stream,
                                    peer,
                                    client_token,
                                    client_router,
                                    client_snapshot,
                                    client_cmd_tx,
                                    client_estop,
                                    client_shutdown,
                                );
                                client_counter.fetch_sub(1, Ordering::AcqRel);
                            });
                    }
                    Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(e) => {
                        if !accept_shutdown.load(Ordering::Acquire) {
                            warn!(error = %e, "Bridge accept error");
                            thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            }
            info!("ecat-daemon bridge accept thread stopped");
        })?;

    Ok(DaemonHandle {
        local_addr,
        shutdown,
        rt_thread: Some(rt_thread),
        accept_thread: Some(accept_thread),
    })
}

fn send_server_msg_raw(mut stream: &TcpStream, msg: &ServerMessage) -> io::Result<()> {
    let mut json = serde_json::to_string(msg)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    json.push('\n');
    stream.write_all(json.as_bytes())?;
    stream.flush()
}

fn send_server_msg(writer: &Mutex<TcpStream>, msg: &ServerMessage) -> io::Result<()> {
    let mut json = serde_json::to_string(msg)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    json.push('\n');
    let mut guard = writer
        .lock()
        .map_err(|_| io::Error::other("writer mutex poisoned"))?;
    guard.write_all(json.as_bytes())?;
    guard.flush()
}

/// Read one NDJSON line capped at `MAX_LINE_BYTES` to prevent unbounded allocation.
fn read_bounded_line<R: BufRead>(reader: &mut R, out: &mut String) -> io::Result<usize> {
    out.clear();
    let mut limited = reader.take((MAX_LINE_BYTES + 1) as u64);
    let n = limited.read_line(out)?;
    if n > MAX_LINE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "NDJSON message exceeds 64 KiB limit",
        ));
    }
    Ok(n)
}

#[allow(clippy::too_many_arguments)]
fn handle_client(
    stream: TcpStream,
    peer: SocketAddr,
    auth_token: AuthToken,
    router: Arc<Ros2BridgeRouter>,
    shared_snapshot: Arc<DoubleBuffer<BusSnapshot>>,
    cmd_tx: mpsc::SyncSender<DaemonCommand>,
    estop_requested: Arc<AtomicBool>,
    daemon_shutdown: Arc<AtomicBool>,
) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(AUTH_TIMEOUT));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let reader_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(e) => {
            warn!(%peer, error = %e, "Failed to clone client TCP stream");
            return;
        }
    };
    let writer = Arc::new(Mutex::new(stream));
    let mut reader = BufReader::new(reader_stream);
    let mut line = String::new();

    // 1. Mandatory authentication handshake (must be the very first message)
    let auth_ok = match read_bounded_line(&mut reader, &mut line) {
        Ok(0) => false,
        Ok(_) => match serde_json::from_str::<ClientMessage>(line.trim()) {
            Ok(ClientMessage::Auth { token }) if auth_token.verify(&token) => true,
            Ok(ClientMessage::Auth { .. }) => {
                warn!(%peer, "Rejected bridge client: invalid auth token");
                let _ = send_server_msg(
                    &writer,
                    &ServerMessage::AuthError {
                        message: "invalid authentication token".into(),
                    },
                );
                false
            }
            _ => {
                warn!(%peer, "Rejected bridge client: first message must be valid auth");
                let _ = send_server_msg(
                    &writer,
                    &ServerMessage::AuthError {
                        message: "authentication required as first message".into(),
                    },
                );
                false
            }
        },
        Err(e) => {
            warn!(%peer, error = %e, "Client auth handshake failed");
            let _ = send_server_msg(
                &writer,
                &ServerMessage::AuthError {
                    message: "authentication timeout or malformed frame".into(),
                },
            );
            false
        }
    };

    if !auth_ok {
        return;
    }

    if send_server_msg(
        &writer,
        &ServerMessage::AuthOk {
            protocol_version: BRIDGE_PROTOCOL_VERSION,
            manifest: router.manifest().clone(),
        },
    )
    .is_err()
    {
        return;
    }

    info!(%peer, "ROS 2 bridge client authenticated");

    // Use a short read timeout post-auth so daemon shutdown wakes the reader promptly
    let _ = reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(200)));

    let client_closed = Arc::new(AtomicBool::new(false));
    let telemetry_hz = Arc::new(AtomicU16::new(0));

    // 2. Spawn dedicated telemetry streaming thread for this client
    let tx_writer = Arc::clone(&writer);
    let tx_router = Arc::clone(&router);
    let tx_snapshot = Arc::clone(&shared_snapshot);
    let tx_closed = Arc::clone(&client_closed);
    let tx_shutdown = Arc::clone(&daemon_shutdown);
    let tx_hz = Arc::clone(&telemetry_hz);

    let telemetry_thread = thread::Builder::new()
        .name(format!("ecat-tx-{}", peer.port()))
        .spawn(move || {
            let mut last_cycle = u64::MAX;
            while !tx_closed.load(Ordering::Acquire) && !tx_shutdown.load(Ordering::Acquire) {
                let hz = tx_hz.load(Ordering::Acquire);
                if hz == 0 {
                    thread::sleep(Duration::from_millis(20));
                    continue;
                }
                let period = Duration::from_micros(1_000_000 / u64::from(hz));
                let start = Instant::now();

                let maybe_frame = tx_snapshot.read_with(|snap| {
                    if snap.cycle_count != last_cycle {
                        last_cycle = snap.cycle_count;
                        Some(tx_router.snapshot_to_telemetry(snap))
                    } else {
                        None
                    }
                });
                if let Some(frame) = maybe_frame
                    && send_server_msg(&tx_writer, &ServerMessage::Telemetry(frame)).is_err()
                {
                    tx_closed.store(true, Ordering::Release);
                    break;
                }

                let elapsed = start.elapsed();
                if period > elapsed {
                    thread::sleep(period - elapsed);
                }
            }
        });

    // 3. Process authenticated client messages
    while !client_closed.load(Ordering::Acquire) && !daemon_shutdown.load(Ordering::Acquire) {
        match read_bounded_line(&mut reader, &mut line) {
            Ok(0) => break,
            Ok(_) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match serde_json::from_str::<ClientMessage>(trimmed) {
                    Ok(ClientMessage::Subscribe { telemetry_hz: hz }) => {
                        let clamped = if hz == 0 { 0 } else { hz.clamp(1, 1000) };
                        telemetry_hz.store(clamped, Ordering::Release);
                        info!(%peer, telemetry_hz = clamped, "Updated client telemetry subscription");
                    }
                    Ok(ClientMessage::PublishCommand { topic, payload }) => {
                        match router.route_command(&topic, &payload) {
                            Ok((slave_pos, task_index, cmd)) => {
                                if cmd_tx
                                    .try_send(DaemonCommand::WriteTask {
                                        slave_pos,
                                        task_index,
                                        cmd,
                                    })
                                    .is_err()
                                {
                                    let _ = send_server_msg(
                                        &writer,
                                        &ServerMessage::CommandAck {
                                            topic,
                                            ok: false,
                                            error: Some("command queue full".into()),
                                        },
                                    );
                                }
                            }
                            Err(e) => {
                                let _ = send_server_msg(
                                    &writer,
                                    &ServerMessage::CommandAck {
                                        topic,
                                        ok: false,
                                        error: Some(e.to_string()),
                                    },
                                );
                            }
                        }
                    }
                    Ok(ClientMessage::Heartbeat) => {
                        let _ = cmd_tx.try_send(DaemonCommand::Heartbeat);
                    }
                    Ok(ClientMessage::EmergencyStop) => {
                        warn!(%peer, "Received EmergencyStop command from bridge client");
                        estop_requested.store(true, Ordering::Release);
                        let _ =
                            send_server_msg(&writer, &ServerMessage::EmergencyStopAck { ok: true });
                    }
                    Ok(ClientMessage::GetManifest) => {
                        let _ = send_server_msg(
                            &writer,
                            &ServerMessage::Manifest {
                                manifest: router.manifest().clone(),
                            },
                        );
                    }
                    Ok(ClientMessage::Ping) => {
                        let _ = send_server_msg(&writer, &ServerMessage::Pong);
                    }
                    Ok(ClientMessage::Auth { .. }) => {
                        let _ = send_server_msg(
                            &writer,
                            &ServerMessage::Error {
                                message: "already authenticated".into(),
                            },
                        );
                    }
                    Err(e) => {
                        let _ = send_server_msg(
                            &writer,
                            &ServerMessage::Error {
                                message: format!("malformed client message: {e}"),
                            },
                        );
                    }
                }
            }
            Err(ref e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) => {
                warn!(%peer, error = %e, "Bridge client read error; disconnecting");
                break;
            }
        }
    }

    client_closed.store(true, Ordering::Release);
    if let Ok(h) = telemetry_thread {
        let _ = h.join();
    }
    info!(%peer, "ROS 2 bridge client disconnected");
}

#[cfg(test)]
mod tests {
    use aim_bridge_ros2::{Ros2ReadPayload, Ros2WritePayload};
    use aim_ecat_master::MockBackend;

    use super::*;

    const BENCH_YAML: &str = include_str!("../../../configs/topology/ax58100_bench.yaml");

    fn send_json(stream: &mut TcpStream, msg: &ClientMessage) {
        let mut s = serde_json::to_string(msg).unwrap();
        s.push('\n');
        stream.write_all(s.as_bytes()).unwrap();
        stream.flush().unwrap();
    }

    fn recv_json(reader: &mut BufReader<TcpStream>) -> ServerMessage {
        let mut line = String::new();
        let n = reader.read_line(&mut line).unwrap();
        assert!(n > 0, "unexpected EOF from ecat-daemon");
        serde_json::from_str(line.trim()).unwrap()
    }

    #[test]
    fn daemon_enforces_loopback_auth_streams_telemetry_and_controls_motor() {
        let topo = TopologyConfig::from_yaml_str(BENCH_YAML).unwrap();
        let secret = "test-session-token-9f8e7d6c5b4a3210";
        let auth_token = AuthToken::from_secret(secret).unwrap();

        let daemon = start_daemon(
            topo,
            MockBackend::new(),
            DaemonConfig {
                port: 0,
                auth_token,
                auto_kick_watchdog: false,
            },
        )
        .unwrap();

        let addr = daemon.local_addr();
        assert_eq!(addr.ip(), Ipv4Addr::LOCALHOST);

        // 1. Unauthenticated command MUST be rejected
        {
            let mut s = TcpStream::connect(addr).unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            send_json(&mut s, &ClientMessage::EmergencyStop);
            match recv_json(&mut r) {
                ServerMessage::AuthError { .. } => {}
                other => panic!("expected AuthError, got {other:?}"),
            }
        }

        // 2. Wrong token MUST be rejected
        {
            let mut s = TcpStream::connect(addr).unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            send_json(
                &mut s,
                &ClientMessage::Auth {
                    token: "wrong-token-0000000000000000".into(),
                },
            );
            match recv_json(&mut r) {
                ServerMessage::AuthError { .. } => {}
                other => panic!("expected AuthError, got {other:?}"),
            }
        }

        // 3. Valid token -> subscribe -> drive DJI motor -> verify RPM -> EmergencyStop
        {
            let mut s = TcpStream::connect(addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());

            send_json(
                &mut s,
                &ClientMessage::Auth {
                    token: secret.into(),
                },
            );
            match recv_json(&mut r) {
                ServerMessage::AuthOk {
                    protocol_version,
                    manifest,
                } => {
                    assert_eq!(protocol_version, BRIDGE_PROTOCOL_VERSION);
                    assert_eq!(manifest.publishers.len(), 4);
                    assert_eq!(manifest.subscribers.len(), 1);
                }
                other => panic!("expected AuthOk, got {other:?}"),
            }

            send_json(&mut s, &ClientMessage::Subscribe { telemetry_hz: 100 });

            // Send DJI motor torque command repeatedly so watchdog stays kicked & physics spins up
            let cmd = ClientMessage::PublishCommand {
                topic: "/ecat/sn4587574/app1/write".into(),
                payload: Ros2WritePayload::WriteDjiMotor {
                    enable: [1, 0, 0, 0],
                    cmd: [1200, 0, 0, 0],
                },
            };

            let mut observed_rpm = 0i16;
            for _ in 0..25 {
                send_json(&mut s, &cmd);
                let msg = recv_json(&mut r);
                if let ServerMessage::Telemetry(frame) = msg {
                    assert!(frame.all_ready);
                    for t in frame.topics {
                        if t.topic == "/ecat/sn4587574/app1/read"
                            && let Ros2ReadPayload::ReadDjiMotor { online, rpm, .. } = t.payload
                            && online[0] == 1
                        {
                            observed_rpm = observed_rpm.max(rpm[0]);
                        }
                    }
                    if observed_rpm > 100 {
                        break;
                    }
                }
            }
            assert!(
                observed_rpm > 100,
                "expected DJI motor RPM > 100 via ROS 2 daemon bridge, got {observed_rpm}"
            );

            // Trigger EmergencyStop and confirm ack
            send_json(&mut s, &ClientMessage::EmergencyStop);
            let mut got_estop_ack = false;
            for _ in 0..10 {
                if let ServerMessage::EmergencyStopAck { ok: true } = recv_json(&mut r) {
                    got_estop_ack = true;
                    break;
                }
            }
            assert!(got_estop_ack, "expected EmergencyStopAck");
        }

        daemon.join();
    }

    #[test]
    fn emergency_stop_preempts_saturated_command_queue() {
        let topo = TopologyConfig::from_yaml_str(BENCH_YAML).unwrap();
        let secret = "estop-preempt-token-0123456789ab";
        let auth_token = AuthToken::from_secret(secret).unwrap();

        let daemon = start_daemon(
            topo,
            MockBackend::new(),
            DaemonConfig {
                port: 0,
                auth_token,
                auto_kick_watchdog: true,
            },
        )
        .unwrap();

        let mut s = TcpStream::connect(daemon.local_addr()).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut r = BufReader::new(s.try_clone().unwrap());

        send_json(
            &mut s,
            &ClientMessage::Auth {
                token: secret.into(),
            },
        );
        assert!(matches!(recv_json(&mut r), ServerMessage::AuthOk { .. }));

        // Saturate the bounded command queue with high-torque commands
        let cmd = ClientMessage::PublishCommand {
            topic: "/ecat/sn4587574/app1/write".into(),
            payload: Ros2WritePayload::WriteDjiMotor {
                enable: [1, 0, 0, 0],
                cmd: [2000, 0, 0, 0],
            },
        };
        for _ in 0..300 {
            send_json(&mut s, &cmd);
        }

        // Atomic EmergencyStop MUST succeed immediately without blocking on the full queue
        send_json(&mut s, &ClientMessage::EmergencyStop);
        let mut got_ack = false;
        for _ in 0..320 {
            if let ServerMessage::EmergencyStopAck { ok: true } = recv_json(&mut r) {
                got_ack = true;
                break;
            }
        }
        assert!(
            got_ack,
            "EmergencyStop must never block behind a full command queue"
        );

        daemon.join();
    }
}
