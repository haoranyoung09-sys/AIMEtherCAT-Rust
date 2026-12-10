//! EtherCAT cyclic master loop and state machine (designed for `ethercrab` integration).

use std::time::{Duration, Instant};

use aim_ecat_protocol::config::TopologyConfig;
use aim_ecat_protocol::pdo::{SlaveRxPdo, SlaveTxPdo};
use thiserror::Error;
use tracing::{info, warn};

use crate::realtime::JitterStats;
use crate::store::DoubleBuffer;
use crate::watchdog::Watchdog;

/// Standard EtherCAT Application Layer (AL) states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcatState {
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
    #[error("slave count mismatch: expected {expected}, found {found}")]
    SlaveCountMismatch { expected: usize, found: usize },
    #[error("master is not in operational state (current: {0:?})")]
    NotOperational(EcatState),
}

/// Snapshot exchanged between the master thread and upper control loops.
#[derive(Debug, Clone, Default)]
pub struct BusSnapshot {
    pub cycle_count: u64,
    pub state: Option<EcatState>,
    pub tx_pdos: Vec<SlaveTxPdo>,
    pub rx_pdos: Vec<SlaveRxPdo>,
}

/// Hardware transport abstraction (implemented by `MockBackend` and future `ethercrab` backend).
pub trait TransportBackend: Send {
    /// Discover and initialize slaves on the bus.
    fn init(&mut self, topology: &TopologyConfig) -> Result<usize, MasterError>;

    /// Exchange one cyclic PDO frame for all slaves (`rx` = Master->Slave, `tx` = Slave->Master).
    fn exchange(&mut self, rx: &[SlaveRxPdo], tx: &mut [SlaveTxPdo]) -> Result<(), MasterError>;
}

/// In-memory loopback backend for host development, simulation, and CI testing without hardware.
#[derive(Debug, Default)]
pub struct MockBackend {
    slave_count: usize,
    tick: u32,
}

impl TransportBackend for MockBackend {
    fn init(&mut self, topology: &TopologyConfig) -> Result<usize, MasterError> {
        self.slave_count = topology.slaves.len().max(1);
        info!(
            interface = %topology.interface,
            slaves = self.slave_count,
            "MockBackend initialized"
        );
        Ok(self.slave_count)
    }

    fn exchange(&mut self, rx: &[SlaveRxPdo], tx: &mut [SlaveTxPdo]) -> Result<(), MasterError> {
        self.tick = self.tick.wrapping_add(1000);
        for (r, t) in rx.iter().zip(tx.iter_mut()) {
            t.ack_seq = r.seq;
            t.status_word = if (r.control_word & 0x0001) != 0 { 0x0001 } else { 0x0000 };
            t.timestamp_us = self.tick;
        }
        Ok(())
    }
}

/// EtherCAT cyclic master coordinator.
pub struct EcatMaster<B: TransportBackend> {
    topology: TopologyConfig,
    backend: B,
    state: EcatState,
    cycle_seq: u16,
    cycle_count: u64,
    watchdog: Watchdog,
    jitter: JitterStats,
    rx_store: DoubleBuffer<Vec<SlaveRxPdo>>,
    tx_store: DoubleBuffer<Vec<SlaveTxPdo>>,
}

impl<B: TransportBackend> EcatMaster<B> {
    pub fn new(topology: TopologyConfig, backend: B) -> Self {
        let n = topology.slaves.len().max(1);
        let wd_timeout = Duration::from_millis(topology.watchdog_timeout_ms);
        Self {
            topology,
            backend,
            state: EcatState::Init,
            cycle_seq: 0,
            cycle_count: 0,
            watchdog: Watchdog::new(wd_timeout),
            jitter: JitterStats::new(Duration::from_micros(1000)),
            rx_store: DoubleBuffer::new(vec![SlaveRxPdo::default(); n]),
            tx_store: DoubleBuffer::new(vec![SlaveTxPdo::default(); n]),
        }
    }

    /// Initialize bus and transition through Init -> PreOp -> SafeOp -> Op.
    pub fn start(&mut self) -> Result<(), MasterError> {
        let count = self.backend.init(&self.topology)?;
        self.jitter = JitterStats::new(Duration::from_micros(self.topology.cycle_us));
        self.rx_store.write(vec![SlaveRxPdo::default(); count]);
        self.tx_store.write(vec![SlaveTxPdo::default(); count]);
        self.state = EcatState::Op;
        self.watchdog.kick(Instant::now());
        info!(slaves = count, cycle_us = self.topology.cycle_us, "EtherCAT master entered OP");
        Ok(())
    }

    /// Publish new control commands from the control thread (resets watchdog).
    pub fn write_commands(&self, commands: Vec<SlaveRxPdo>) {
        self.rx_store.write(commands);
        self.watchdog.kick(Instant::now());
    }

    /// Read latest slave feedback snapshot from the control thread.
    pub fn read_feedback(&self) -> Vec<SlaveTxPdo> {
        self.tx_store.read()
    }

    /// Execute a single deterministic EtherCAT cycle.
    pub fn step(&mut self) -> Result<(), MasterError> {
        if self.state != EcatState::Op {
            return Err(MasterError::NotOperational(self.state));
        }
        let now = Instant::now();
        self.cycle_seq = self.cycle_seq.wrapping_add(1);
        self.cycle_count += 1;

        let mut rx = self.rx_store.read();
        if self.watchdog.check(now).is_tripped() {
            warn!("Watchdog tripped! Enforcing zero-torque safe RxPDO on all slaves.");
            for pdo in &mut rx {
                *pdo = SlaveRxPdo::safe_zero(self.cycle_seq);
            }
        } else {
            for pdo in &mut rx {
                pdo.seq = self.cycle_seq;
            }
        }

        let mut tx = vec![SlaveTxPdo::default(); rx.len()];
        self.backend.exchange(&rx, &mut tx)?;
        self.tx_store.write(tx);
        self.jitter.record(now.elapsed());
        Ok(())
    }

    pub fn state(&self) -> EcatState {
        self.state
    }

    pub fn cycle_count(&self) -> u64 {
        self.cycle_count
    }

    pub fn jitter_stats(&self) -> &JitterStats {
        &self.jitter
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_master_cycle() {
        let topo = TopologyConfig {
            interface: "mock0".into(),
            cycle_us: 1000,
            watchdog_timeout_ms: 50,
            slaves: vec![],
        };
        let mut master = EcatMaster::new(topo, MockBackend::default());
        master.start().unwrap();
        assert_eq!(master.state(), EcatState::Op);

        let mut cmd = SlaveRxPdo::safe_zero(0);
        cmd.control_word = 1;
        master.write_commands(vec![cmd]);
        master.step().unwrap();

        let fb = master.read_feedback();
        assert_eq!(fb.len(), 1);
        assert_eq!(fb[0].ack_seq, 1);
        assert_eq!(fb[0].status_word, 1);
    }
}
