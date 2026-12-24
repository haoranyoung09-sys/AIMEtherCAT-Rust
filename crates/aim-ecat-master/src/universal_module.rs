//! AIM Universal Module slave state machine (`AimUniversalModule`),
//! faithfully mirroring `EcatV2_Master/src/soem_wrapper/src/device/aim_universal_module.cpp`.
//!
//! Lifecycle per slave:
//! 1. **PRE_OP -> SAFE_OP (`configure`)**:
//!    - Read 32-bit Serial Number via SDO `0x1018:04`
//!    - Read firmware revision via SDO `0x100A:00` and verify `>= spec.min_sw_rev`
//!    - Reject hot-reconnect if a different board SN connects at the same slot
//!    - Match `sn<N>` entry in `TopologyConfig`, compile `arg_buf`, write `sdo_len` to SDO `0x8000:00`
//! 2. **OP Argument Handshake (`MASTER_SENDING_ARGUMENTS`)**:
//!    - Transmit `arg_buf` byte-by-byte via `master_to_slave_buf[0..3]` (`[idx_lo, idx_hi, val]`)
//!    - Verify slave echo in `slave_to_master_buf[0..3]` before advancing `idx` (`1..=arg_buf_len`)
//!    - Once all args confirmed and `slave_status == SLAVE_READY`, write task `init_value()`s
//!      (or restore `master_to_slave_buf_backup` on hot-reconnect) and set `master_status = MASTER_READY`
//! 3. **OP Ready & RTT Latency Ping-Pong (`slave_status == SLAVE_CONFIRM_READY` -> `is_ready`)**:
//!    - Whenever `slave_status == master_status`, measure RTT latency in ms, increment `master_status`
//!      (`4..=250` wrapping to `5`), and decode all readable tasks into [`TaskSnapshot`]s.

use std::time::Instant;

use aim_ecat_protocol::config::{SlaveModuleConfig, TopologyConfig};
use aim_ecat_protocol::devices::{TaskCommand, TaskFeedback, TaskTypeId};
use aim_ecat_protocol::pdo::{
    AimModuleSpec, ArgTransferFrame, ConnectionLostAction, master_status, sdo, slave_status,
};
use tracing::{debug, error, info, warn};

use crate::backend::TransportBackend;
use crate::master::MasterError;
use crate::realtime::LatencyStats;

/// Decoded telemetry snapshot for a single task on a slave.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskSnapshot {
    pub app_name: String,
    pub type_id: TaskTypeId,
    pub pub_topic: Option<String>,
    pub feedback: TaskFeedback,
}

/// Snapshot of one AIM Universal Module slave published to control loops.
#[derive(Debug, Clone)]
pub struct SlaveSnapshot {
    pub index: u16,
    pub sn: u32,
    pub sw_rev: u32,
    pub model_name: String,
    pub is_configured: bool,
    pub is_arg_sent: bool,
    pub is_ready: bool,
    pub is_recover_rejected: bool,
    pub reconnected_times: u32,
    pub master_status: u8,
    pub slave_status: u8,
    pub latency_ms: f32,
    pub tasks: Vec<TaskSnapshot>,
}

/// Runtime state machine for one AIM Universal Module EtherCAT slave.
pub struct AimUniversalModule {
    index: u16,
    spec: AimModuleSpec,

    // Identity & firmware checks
    sn: u32,
    sw_rev: u32,
    is_sw_rev_check_passed: bool,
    is_ecat_conf_done: bool,
    is_recover_rejected: bool,
    is_ready: bool,

    // Task configuration & compiled SDO argument blob
    config: Option<SlaveModuleConfig>,
    arg_buf: Vec<u8>,
    sending_arg_buf_idx: u16,
    is_arg_sent: bool,

    // PDO buffers (excluding leading 1-byte status header)
    master_status: u8,
    master_to_slave_buf: Vec<u8>,
    master_to_slave_buf_backup: Vec<u8>,
    is_backup_valid: bool,

    slave_status: u8,
    slave_to_master_buf: Vec<u8>,

    // Telemetry & RTT latency tracking
    last_latency_send_time: Option<Instant>,
    latency_stats: LatencyStats,
    /// Pre-allocated feedback slots (one per readable task) updated in-place on 1 kHz cycles.
    latest_feedback: Vec<TaskSnapshot>,
    /// Indices into `config.tasks` corresponding 1:1 with `latest_feedback`.
    readable_task_indices: Vec<usize>,
    /// Tracks whether `on_connection_lost` has already been applied for the current disconnect.
    connection_lost_handled: bool,
    reconnected_times: u32,
}

impl AimUniversalModule {
    pub fn new(index: u16, spec: AimModuleSpec) -> Self {
        Self {
            index,
            spec,
            sn: 0,
            sw_rev: 0,
            is_sw_rev_check_passed: false,
            is_ecat_conf_done: false,
            is_recover_rejected: false,
            is_ready: false,
            config: None,
            arg_buf: Vec::new(),
            sending_arg_buf_idx: 1,
            is_arg_sent: false,
            master_status: 0,
            master_to_slave_buf: vec![0u8; spec.master_to_slave_buf_len],
            master_to_slave_buf_backup: Vec::new(),
            is_backup_valid: false,
            slave_status: slave_status::INITIALIZING,
            slave_to_master_buf: vec![0u8; spec.slave_to_master_buf_len],
            last_latency_send_time: None,
            latency_stats: LatencyStats::new(),
            latest_feedback: Vec::new(),
            readable_task_indices: Vec::new(),
            connection_lost_handled: false,
            reconnected_times: 0,
        }
    }

    pub fn index(&self) -> u16 {
        self.index
    }

    pub fn spec(&self) -> AimModuleSpec {
        self.spec
    }

    pub fn sn(&self) -> u32 {
        self.sn
    }

    pub fn sw_rev(&self) -> u32 {
        self.sw_rev
    }

    pub fn is_configured(&self) -> bool {
        self.is_ecat_conf_done && self.is_sw_rev_check_passed
    }

    pub fn is_arg_sent(&self) -> bool {
        self.is_arg_sent
    }

    pub fn is_ready(&self) -> bool {
        self.is_ready && self.slave_status >= slave_status::CONFIRM_READY
    }

    pub fn is_recover_rejected(&self) -> bool {
        self.is_recover_rejected
    }

    pub fn reconnected_times(&self) -> u32 {
        self.reconnected_times
    }

    pub fn latency_stats(&self) -> &LatencyStats {
        &self.latency_stats
    }

    pub fn config(&self) -> Option<&SlaveModuleConfig> {
        self.config.as_ref()
    }

    /// Perform PreOp -> SafeOp SDO identification, revision check, config matching,
    /// and write `sdo_len` to CoE object `0x8000:00`.
    pub fn configure<B: TransportBackend>(
        &mut self,
        backend: &mut B,
        topology: &TopologyConfig,
    ) -> Result<(), MasterError> {
        let old_sn = self.sn;

        // Read 32-bit Serial Number from 0x1018:04
        let mut sn_bytes = [0u8; 4];
        let n = backend.sdo_read(
            self.index,
            sdo::INDEX_IDENTITY,
            sdo::SUBINDEX_SERIAL_NUMBER,
            &mut sn_bytes,
        )?;
        if n < 4 {
            return Err(MasterError::Protocol(format!(
                "slave {} SDO 0x1018:04 returned only {n} bytes",
                self.index
            )));
        }
        let sn = u32::from_le_bytes(sn_bytes);

        // Read 3-byte ASCII Software Revision from 0x100A:00
        let mut rev_bytes = [0u8; 4];
        let rev_n = backend.sdo_read(
            self.index,
            sdo::INDEX_SW_VERSION,
            sdo::SUBINDEX_SW_VERSION,
            &mut rev_bytes[..3],
        )?;
        let rev_str = core::str::from_utf8(&rev_bytes[..rev_n])
            .unwrap_or("0")
            .trim_matches(|c: char| !c.is_ascii_digit());
        let sw_rev: u32 = rev_str.parse().unwrap_or(0);

        info!(
            slave_idx = self.index,
            sn,
            product_code = self.spec.product_code,
            model = self.spec.name,
            sw_rev,
            "Discovered AIM Universal Module"
        );

        // Reject hot-reconnection if a different physical board was plugged into this slot
        if old_sn != 0 && old_sn != sn {
            error!(
                slave_idx = self.index,
                expected_sn = old_sn,
                found_sn = sn,
                "Slave reconnected with different board SN; recovery rejected"
            );
            self.is_recover_rejected = true;
            return Err(MasterError::RecoveryRejected {
                slave_index: self.index,
                expected_sn: old_sn,
                found_sn: sn,
            });
        }

        self.sn = sn;
        self.sw_rev = sw_rev;
        self.is_recover_rejected = false;

        if sw_rev < self.spec.min_sw_rev {
            return Err(MasterError::FirmwareTooOld {
                slave_index: self.index,
                sn,
                found: sw_rev,
                minimum: self.spec.min_sw_rev,
            });
        }
        self.is_sw_rev_check_passed = true;

        // Match YAML config entry by Serial Number
        let slave_cfg = topology
            .find_slave_by_sn(sn)
            .ok_or(MasterError::MissingSlaveConfig {
                slave_index: self.index,
                sn,
            })?
            .clone();

        slave_cfg
            .validate(self.spec)
            .map_err(|e| MasterError::Config(e.to_string()))?;

        let compiled = slave_cfg
            .compile_arg_buf()
            .map_err(|e| MasterError::Config(e.to_string()))?;
        let sdo_len = u16::try_from(compiled.len()).map_err(|_| {
            MasterError::Protocol("compiled SDO argument buffer exceeds u16::MAX".into())
        })?;

        // Write sdo_len to CoE object 0x8000:00
        backend.sdo_write(
            self.index,
            sdo::INDEX_ARG_LEN,
            sdo::SUBINDEX_ARG_LEN,
            &sdo_len.to_le_bytes(),
        )?;

        self.arg_buf = compiled;
        self.sending_arg_buf_idx = 1;
        self.is_arg_sent = sdo_len == 0;
        self.master_status = if sdo_len == 0 {
            master_status::READY
        } else {
            master_status::SENDING_ARGUMENTS
        };

        // Pre-allocate feedback slots on first boot (or when config changes) to avoid
        // heap allocations inside the 1 kHz cyclic `process_pdo` hot path.
        if old_sn == 0 || self.readable_task_indices.is_empty() {
            self.readable_task_indices.clear();
            self.latest_feedback.clear();
            for (idx, task) in slave_cfg.tasks.iter().enumerate() {
                if let Some(empty) = task.kind.empty_feedback() {
                    self.readable_task_indices.push(idx);
                    self.latest_feedback.push(TaskSnapshot {
                        app_name: task.app_name.clone(),
                        type_id: task.kind.type_id(),
                        pub_topic: task.pub_topic.clone(),
                        feedback: empty,
                    });
                }
            }
        }
        self.config = Some(slave_cfg);
        self.connection_lost_handled = false;

        // Only zero PDO buffers on initial boot (preserve backup across hot-recovery)
        if old_sn == 0 {
            self.master_to_slave_buf.fill(0);
            self.slave_to_master_buf.fill(0);
        }

        self.is_ecat_conf_done = true;
        info!(
            slave_idx = self.index,
            sn = self.sn,
            sdo_len,
            tasks = self.config.as_ref().map_or(0, |c| c.tasks.len()),
            "SDO configured for AIM Universal Module"
        );
        Ok(())
    }

    /// Copy raw EtherCAT TxPDO bytes (`[slave_status, payload...]`) from transport into slave state.
    pub fn on_receive(&mut self, inputs: &[u8]) {
        if inputs.len() < self.spec.tx_wire_len() {
            return;
        }
        self.slave_status = inputs[0];
        self.slave_to_master_buf
            .copy_from_slice(&inputs[1..self.spec.tx_wire_len()]);
    }

    /// Execute one cyclic protocol step (argument handshake, ready transition, RTT & task decode).
    pub fn on_cycle(&mut self, now: Instant) {
        if self.slave_status == slave_status::CONFIRM_READY && !self.is_ready {
            info!(
                slave_idx = self.index,
                sn = self.sn,
                "Slave confirmed READY; entering cyclic OP telemetry"
            );
            self.is_ready = true;
            self.last_latency_send_time = Some(now);
        }

        if self.master_status == master_status::SENDING_ARGUMENTS && !self.is_arg_sent {
            self.send_arg_step();
        }

        if !self.is_ready && self.is_arg_sent && self.slave_status == slave_status::READY {
            if self.master_status != master_status::READY {
                if self.reconnected_times == 0 {
                    self.write_init_values();
                } else {
                    self.recover_master_to_slave_buf();
                    info!(
                        slave_idx = self.index,
                        sn = self.sn,
                        "Recovered master_to_slave PDO buffer after reconnect"
                    );
                }
                info!(
                    slave_idx = self.index,
                    sn = self.sn,
                    "Slave confirmed all SDO arguments received"
                );
            }
            self.master_status = master_status::READY;
        }

        if self.is_ready {
            self.process_pdo(now);
        }
    }

    /// Copy slave state (`[master_status, payload...]`) into raw EtherCAT RxPDO output frame.
    pub fn on_transmit(&self, outputs: &mut [u8]) {
        let len = self.spec.rx_wire_len();
        if outputs.len() < len {
            return;
        }
        outputs[0] = self.master_status;
        outputs[1..len].copy_from_slice(&self.master_to_slave_buf);
    }

    /// Apply a typed task command to `master_to_slave_buf` (ignored while arg handshake is active).
    pub fn write_task_command(
        &mut self,
        task_index: usize,
        cmd: &TaskCommand,
    ) -> Result<(), MasterError> {
        if !self.is_arg_sent {
            return Ok(());
        }
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| MasterError::Protocol("slave not configured".into()))?;
        let task = cfg.tasks.get(task_index).ok_or_else(|| {
            MasterError::Protocol(format!(
                "task index {task_index} out of bounds for slave sn{}",
                self.sn
            ))
        })?;
        task.kind
            .encode_command(
                cmd,
                &mut self.master_to_slave_buf,
                usize::from(task.pdowrite_offset),
            )
            .map_err(|e| MasterError::Protocol(e.to_string()))?;
        Ok(())
    }

    /// Override all writable tasks with safe initial/zero values (only after arg handshake completes).
    pub fn write_safe_outputs(&mut self) {
        if self.is_arg_sent {
            self.write_init_values();
        }
    }

    /// Handle connection loss: apply `ResetToDefault` policies and back up output buffer.
    ///
    /// Idempotent per disconnect episode (reset on successful `configure` / `pre_recover`).
    pub fn on_connection_lost(&mut self) {
        if self.connection_lost_handled {
            return;
        }
        self.connection_lost_handled = true;

        let Some(cfg) = self.config.as_ref() else {
            return;
        };

        for task in &cfg.tasks {
            if task.connection_lost_write_action == ConnectionLostAction::ResetToDefault {
                let _ = task.kind.write_init_value(
                    &mut self.master_to_slave_buf,
                    usize::from(task.pdowrite_offset),
                );
                warn!(
                    slave_idx = self.index,
                    sn = self.sn,
                    app = %task.app_name,
                    task = task.kind.type_id().name(),
                    "Connection lost: control command reset to init value"
                );
            }
        }

        for (&task_idx, snap) in self
            .readable_task_indices
            .iter()
            .zip(&mut self.latest_feedback)
        {
            if let Some(task) = cfg.tasks.get(task_idx)
                && task.connection_lost_read_action == ConnectionLostAction::ResetToDefault
                && let Some(empty) = task.kind.empty_feedback()
            {
                snap.feedback = empty;
            }
        }

        self.backup_master_to_slave_buf();
    }

    /// Returns whether `on_connection_lost` has already handled the current disconnect.
    pub fn is_connection_lost_handled(&self) -> bool {
        self.connection_lost_handled
    }

    /// Prepare slave state for argument retransmission when slave returns to `SAFE_OP -> OP`.
    pub fn pre_recover(&mut self) {
        if !self.is_backup_valid {
            self.backup_master_to_slave_buf();
        }
        self.connection_lost_handled = false;
        self.is_arg_sent = false;
        self.sending_arg_buf_idx = 1;
        self.reconnected_times = self.reconnected_times.saturating_add(1);
        self.master_status = if self.arg_buf.is_empty() {
            master_status::READY
        } else {
            master_status::SENDING_ARGUMENTS
        };
    }

    /// Reset ready state when slave drops to `INIT` or disappears from the bus.
    pub fn reset_state(&mut self) {
        self.is_ready = false;
        self.slave_status = slave_status::INITIALIZING;
    }

    /// Restore ready state when a momentarily lost slave is recovered without power cycle.
    pub fn recover_state(&mut self) {
        self.is_ready = true;
    }

    /// Build an immutable snapshot for upper-layer controllers / CLI.
    pub fn snapshot(&self) -> SlaveSnapshot {
        SlaveSnapshot {
            index: self.index,
            sn: self.sn,
            sw_rev: self.sw_rev,
            model_name: self.spec.name.to_string(),
            is_configured: self.is_configured(),
            is_arg_sent: self.is_arg_sent,
            is_ready: self.is_ready(),
            is_recover_rejected: self.is_recover_rejected,
            reconnected_times: self.reconnected_times,
            master_status: self.master_status,
            slave_status: self.slave_status,
            latency_ms: self.latency_stats.last_ms(),
            tasks: self.latest_feedback.clone(),
        }
    }

    /// Update an existing [`SlaveSnapshot`] in-place without reallocating `Vec`/`String`
    /// buffers on steady-state 1 kHz cycles.
    pub fn write_snapshot_into(&self, dst: &mut SlaveSnapshot) {
        dst.index = self.index;
        dst.sn = self.sn;
        dst.sw_rev = self.sw_rev;
        if dst.model_name != self.spec.name {
            dst.model_name.clear();
            dst.model_name.push_str(self.spec.name);
        }
        dst.is_configured = self.is_configured();
        dst.is_arg_sent = self.is_arg_sent;
        dst.is_ready = self.is_ready();
        dst.is_recover_rejected = self.is_recover_rejected;
        dst.reconnected_times = self.reconnected_times;
        dst.master_status = self.master_status;
        dst.slave_status = self.slave_status;
        dst.latency_ms = self.latency_stats.last_ms();

        let layout_matches = dst.tasks.len() == self.latest_feedback.len()
            && dst
                .tasks
                .iter()
                .zip(&self.latest_feedback)
                .all(|(a, b)| a.type_id == b.type_id && a.app_name == b.app_name);
        if layout_matches {
            for (d, s) in dst.tasks.iter_mut().zip(&self.latest_feedback) {
                d.feedback = s.feedback;
            }
        } else {
            dst.tasks.clone_from(&self.latest_feedback);
        }
    }

    fn send_arg_step(&mut self) {
        if let Ok(echo) = ArgTransferFrame::decode(&self.slave_to_master_buf) {
            let expected_byte = self
                .arg_buf
                .get(usize::from(self.sending_arg_buf_idx.saturating_sub(1)))
                .copied();
            if Some(echo.value) == expected_byte && echo.index == self.sending_arg_buf_idx {
                if usize::from(self.sending_arg_buf_idx) == self.arg_buf.len() {
                    info!(
                        slave_idx = self.index,
                        sn = self.sn,
                        bytes = self.arg_buf.len(),
                        "All SDO arguments confirmed by slave"
                    );
                    self.is_arg_sent = true;
                } else {
                    self.sending_arg_buf_idx += 1;
                }
            }
        }

        if !self.is_arg_sent {
            let byte = self.arg_buf[usize::from(self.sending_arg_buf_idx - 1)];
            debug!(
                slave_idx = self.index,
                idx = self.sending_arg_buf_idx,
                total = self.arg_buf.len(),
                byte,
                "Sending SDO arg byte"
            );
            let frame = ArgTransferFrame::new(self.sending_arg_buf_idx, byte);
            let _ = frame.encode(&mut self.master_to_slave_buf);
        }
    }

    fn process_pdo(&mut self, now: Instant) {
        if self.slave_status == self.master_status {
            self.is_backup_valid = false;
            if let Some(prev) = self.last_latency_send_time {
                let rtt_ms = now.saturating_duration_since(prev).as_secs_f32() * 1000.0;
                self.latency_stats.record_ms(rtt_ms);
            }
            self.last_latency_send_time = Some(now);
            self.master_status = master_status::next_rtt_seq(self.master_status);

            // In-place update of pre-allocated TaskSnapshot slots (zero heap allocation at 1 kHz)
            if let Some(cfg) = &self.config {
                for (&task_idx, snap) in self
                    .readable_task_indices
                    .iter()
                    .zip(&mut self.latest_feedback)
                {
                    if let Some(task) = cfg.tasks.get(task_idx)
                        && let Ok(Some(fb)) = task.kind.decode_feedback(
                            &self.slave_to_master_buf,
                            usize::from(task.pdoread_offset),
                        )
                    {
                        snap.feedback = fb;
                    }
                }
            }
        }
    }

    fn write_init_values(&mut self) {
        self.master_to_slave_buf.fill(0);
        if let Some(cfg) = &self.config {
            for task in &cfg.tasks {
                if task.kind.has_write() {
                    let _ = task.kind.write_init_value(
                        &mut self.master_to_slave_buf,
                        usize::from(task.pdowrite_offset),
                    );
                }
            }
        }
    }

    fn backup_master_to_slave_buf(&mut self) {
        self.master_to_slave_buf_backup = self.master_to_slave_buf.clone();
        self.is_backup_valid = true;
    }

    fn recover_master_to_slave_buf(&mut self) {
        if self.is_backup_valid
            && self.master_to_slave_buf_backup.len() == self.master_to_slave_buf.len()
        {
            self.master_to_slave_buf
                .copy_from_slice(&self.master_to_slave_buf_backup);
            self.is_backup_valid = false;
        } else {
            self.write_init_values();
        }
    }
}
