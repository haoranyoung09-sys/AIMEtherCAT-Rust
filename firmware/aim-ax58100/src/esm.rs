//! Pure `#![no_std]` EtherCAT State Machine (ESM) and cyclic PDI controller for AX58100.

use aim_ecat_protocol::pdo::{MAX_RX_PAYLOAD_LEN, MAX_TX_PAYLOAD_LEN};
use aim_slave_core::{SlaveOutputs, UniversalSlaveRuntime};

use crate::coe::{MIN_COE_SDO_FRAME_LEN, handle_coe_mailbox};
use crate::regs::{AlState, SyncManagerConfig, addr, al_event, al_status_code};
use crate::spi::{Ax58100Spi, EscSpiBus};

/// Maximum Mailbox frame size handled by SM0/SM1 (`128` bytes).
pub const MAX_MBX_SIZE: usize = 128;

/// Error returned by [`Ax58100Controller`] operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ax58100Error<E> {
    Spi(E),
    EscNotDetected(u8),
}

impl<E> From<E> for Ax58100Error<E> {
    fn from(value: E) -> Self {
        Self::Spi(value)
    }
}

/// Summary of events handled during one [`Ax58100Controller::poll`] call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EscPollResult {
    pub al_state: AlState,
    pub state_changed: bool,
    pub mailbox_handled: bool,
    pub pdo_exchanged: bool,
    pub watchdog_expired: bool,
}

/// Pure-Rust AX58100 EtherCAT Slave Controller (ESM + CoE Mailbox + Cyclic PDO).
pub struct Ax58100Controller<SPI> {
    esc: Ax58100Spi<SPI>,
    al_state: AlState,
    al_error: bool,
    sm0: SyncManagerConfig,
    sm1: SyncManagerConfig,
    sm2: SyncManagerConfig,
    sm3: SyncManagerConfig,
    mbx_rx_buf: [u8; MAX_MBX_SIZE],
    mbx_tx_buf: [u8; MAX_MBX_SIZE],
    rx_pdo_buf: [u8; 1 + MAX_RX_PAYLOAD_LEN],
    tx_pdo_buf: [u8; 1 + MAX_TX_PAYLOAD_LEN],
}

impl<SPI> Ax58100Controller<SPI> {
    /// Construct a new AX58100 controller over an `embedded-hal` SPI device.
    pub fn new(spi: SPI) -> Self {
        Self {
            esc: Ax58100Spi::new(spi),
            al_state: AlState::Init,
            al_error: false,
            sm0: SyncManagerConfig {
                start_addr: addr::DEFAULT_SM0_ADDR,
                length: addr::DEFAULT_SM0_LEN,
                ..Default::default()
            },
            sm1: SyncManagerConfig {
                start_addr: addr::DEFAULT_SM1_ADDR,
                length: addr::DEFAULT_SM1_LEN,
                ..Default::default()
            },
            sm2: SyncManagerConfig {
                start_addr: addr::DEFAULT_SM2_ADDR,
                length: 81,
                ..Default::default()
            },
            sm3: SyncManagerConfig {
                start_addr: addr::DEFAULT_SM3_ADDR,
                length: 81,
                ..Default::default()
            },
            mbx_rx_buf: [0u8; MAX_MBX_SIZE],
            mbx_tx_buf: [0u8; MAX_MBX_SIZE],
            rx_pdo_buf: [0u8; 1 + MAX_RX_PAYLOAD_LEN],
            tx_pdo_buf: [0u8; 1 + MAX_TX_PAYLOAD_LEN],
        }
    }

    #[inline]
    pub const fn al_state(&self) -> AlState {
        self.al_state
    }

    #[inline]
    pub fn esc(&self) -> &Ax58100Spi<SPI> {
        &self.esc
    }

    #[inline]
    pub fn esc_mut(&mut self) -> &mut Ax58100Spi<SPI> {
        &mut self.esc
    }
}

impl<SPI: EscSpiBus> Ax58100Controller<SPI> {
    /// Probe the AX58100 ESC over SPI and initialize AL Status to `INIT`.
    /// Returns `(esc_type, esc_revision, ram_size_kb)`.
    pub fn init(&mut self) -> Result<(u8, u8, u8), Ax58100Error<SPI::Error>> {
        let esc_type = self.esc.read_u8(addr::ESC_TYPE)?;
        if esc_type == 0x00 || esc_type == 0xFF {
            return Err(Ax58100Error::EscNotDetected(esc_type));
        }
        let esc_rev = self.esc.read_u8(addr::ESC_REVISION)?;
        let ram_kb = self.esc.read_u8(addr::ESC_RAM_SIZE)?;

        // Enable AL Control, SM0 (Mailbox Out), SM2 (RxPDO), and DC SYNC0 interrupts on IRQ pin
        let irq_mask = al_event::AL_CONTROL_EVENT
            | al_event::DC_SYNC0_EVENT
            | al_event::SM0_EVENT
            | al_event::SM2_EVENT;
        self.esc.write_u16(addr::AL_EVENT_MASK, irq_mask)?;

        self.al_state = AlState::Init;
        self.al_error = false;
        self.set_al_status(AlState::Init, false, al_status_code::NO_ERROR)?;
        Ok((esc_type, esc_rev, ram_kb))
    }

    /// Execute one non-blocking service cycle:
    /// 1. Process EtherCAT AL state transitions (`INIT` / `PRE-OP` / `SAFE-OP` / `OP`)
    /// 2. Service CoE SDO mailbox messages on SM0 -> SM1
    /// 3. Check PDI watchdog in `OP`
    /// 4. Exchange SM2 RxPDO / SM3 TxPDO with [`UniversalSlaveRuntime`]
    pub fn poll(
        &mut self,
        runtime: &mut UniversalSlaveRuntime,
        outputs: &mut SlaveOutputs,
    ) -> Result<EscPollResult, Ax58100Error<SPI::Error>> {
        outputs.clear();
        let mut res = EscPollResult {
            al_state: self.al_state,
            ..Default::default()
        };

        // 1. Check AL Control state transition requests
        let al_ctrl = self.esc.read_u16(addr::AL_CONTROL)?;
        if let Some(req_state) = AlState::from_al_reg(al_ctrl) {
            let error_ack = (al_ctrl & AlState::ERROR_BIT) != 0;
            if req_state != self.al_state || (self.al_error && error_ack) {
                self.handle_state_transition(req_state, error_ack, runtime, outputs)?;
                res.state_changed = true;
                res.al_state = self.al_state;
            }
        }

        // 2. Service CoE Mailbox (active in PRE-OP, SAFE-OP, OP)
        if matches!(
            self.al_state,
            AlState::PreOp | AlState::SafeOp | AlState::Op
        ) {
            let sm0_cfg = self.read_sm(addr::SM0_BASE)?;
            if sm0_cfg.is_enabled() && sm0_cfg.is_mailbox_full() {
                let sm1_cfg = self.read_sm(addr::SM1_BASE)?;
                // Only pop SM0 and write a reply when SM1 is free so we never overwrite an
                // unread mailbox reply waiting for the master.
                if sm1_cfg.is_enabled() && !sm1_cfg.is_mailbox_full() {
                    self.sm0 = sm0_cfg;
                    self.sm1 = sm1_cfg;
                    let read_len =
                        usize::from(self.sm0.length).clamp(MIN_COE_SDO_FRAME_LEN, MAX_MBX_SIZE);
                    self.esc
                        .read(self.sm0.start_addr, &mut self.mbx_rx_buf[..read_len])?;

                    if let Some(reply_len) = handle_coe_mailbox(
                        &self.mbx_rx_buf[..read_len],
                        &mut self.mbx_tx_buf[..MAX_MBX_SIZE],
                        runtime,
                    ) {
                        let write_len =
                            usize::from(self.sm1.length).clamp(MIN_COE_SDO_FRAME_LEN, MAX_MBX_SIZE);
                        if reply_len < write_len {
                            self.mbx_tx_buf[reply_len..write_len].fill(0);
                        }
                        self.esc
                            .write(self.sm1.start_addr, &self.mbx_tx_buf[..write_len])?;
                        res.mailbox_handled = true;
                    }
                }
            }
        }

        // 3. Process Data Watchdog check when in OP
        if self.al_state == AlState::Op {
            let wdog = self.esc.read_u16(addr::WDOG_STATUS_PDI)?;
            // ET1100 0x0440 bit 0: 1 = active/ok, 0 = Process Data watchdog expired
            if (wdog & 0x0001) == 0 {
                runtime.on_link_lost(outputs);
                self.al_state = AlState::SafeOp;
                self.al_error = true;
                self.set_al_status(AlState::SafeOp, true, al_status_code::SM_WATCHDOG_EXPIRED)?;
                res.al_state = self.al_state;
                res.state_changed = true;
                res.watchdog_expired = true;
                return Ok(res);
            }
        }

        // 4. Cyclic Process Data Exchange (SM2 -> runtime -> SM3), gated by SM2_EVENT so fallback
        // periodic polls never double-step PID loops on stale RxPDO data.
        if self.al_state == AlState::Op {
            let sm2_updated = (self.esc.last_al_event() & al_event::SM2_EVENT) != 0;
            if sm2_updated {
                let rx_len = runtime.spec().rx_wire_len();
                let tx_len = runtime.spec().tx_wire_len();

                if usize::from(self.sm2.length) >= rx_len {
                    self.esc
                        .read(self.sm2.start_addr, &mut self.rx_pdo_buf[..rx_len])?;
                }

                runtime.on_pdo_exchange(
                    &self.rx_pdo_buf[..rx_len],
                    &mut self.tx_pdo_buf[..tx_len],
                    outputs,
                );

                if usize::from(self.sm3.length) >= tx_len {
                    self.esc
                        .write(self.sm3.start_addr, &self.tx_pdo_buf[..tx_len])?;
                }
                res.pdo_exchanged = true;
            }
        } else if self.al_state == AlState::SafeOp {
            // In SAFE-OP, keep TxPDO initialized with current slave_status so master sees valid inputs
            let tx_len = runtime.spec().tx_wire_len();
            self.tx_pdo_buf[..tx_len].fill(0);
            self.tx_pdo_buf[0] = runtime.slave_status();
            if usize::from(self.sm3.length) >= tx_len {
                self.esc
                    .write(self.sm3.start_addr, &self.tx_pdo_buf[..tx_len])?;
            }
        }

        Ok(res)
    }

    fn handle_state_transition(
        &mut self,
        req: AlState,
        error_ack: bool,
        runtime: &mut UniversalSlaveRuntime,
        outputs: &mut SlaveOutputs,
    ) -> Result<(), Ax58100Error<SPI::Error>> {
        if req == AlState::Boot {
            self.al_error = true;
            self.set_al_status(self.al_state, true, al_status_code::BOOTSTRAP_NOT_SUPPORTED)?;
            return Ok(());
        }

        if error_ack {
            self.al_error = false;
        }

        match req {
            AlState::Init => {
                if self.al_state == AlState::Op {
                    runtime.on_link_lost(outputs);
                }
                runtime.reset_handshake();
                self.al_state = AlState::Init;
                self.al_error = false;
                self.set_al_status(AlState::Init, false, al_status_code::NO_ERROR)?;
            }
            AlState::PreOp => {
                if self.al_state == AlState::Op {
                    runtime.on_link_lost(outputs);
                }
                self.sm0 = self.read_sm(addr::SM0_BASE)?;
                self.sm1 = self.read_sm(addr::SM1_BASE)?;
                if self.sm0.length == 0 {
                    self.sm0.start_addr = addr::DEFAULT_SM0_ADDR;
                    self.sm0.length = addr::DEFAULT_SM0_LEN;
                }
                if self.sm1.length == 0 {
                    self.sm1.start_addr = addr::DEFAULT_SM1_ADDR;
                    self.sm1.length = addr::DEFAULT_SM1_LEN;
                }
                self.al_state = AlState::PreOp;
                self.al_error = false;
                self.set_al_status(AlState::PreOp, false, al_status_code::NO_ERROR)?;
            }
            AlState::SafeOp => {
                if self.al_state == AlState::Op {
                    runtime.on_link_lost(outputs);
                }
                self.sm2 = self.read_sm(addr::SM2_BASE)?;
                self.sm3 = self.read_sm(addr::SM3_BASE)?;
                if self.sm2.length == 0 {
                    self.sm2.start_addr = addr::DEFAULT_SM2_ADDR;
                    self.sm2.length = runtime.spec().rx_wire_len() as u16;
                }
                if self.sm3.length == 0 {
                    self.sm3.start_addr = addr::DEFAULT_SM3_ADDR;
                    self.sm3.length = runtime.spec().tx_wire_len() as u16;
                }
                self.al_state = AlState::SafeOp;
                self.al_error = false;
                self.set_al_status(AlState::SafeOp, false, al_status_code::NO_ERROR)?;
            }
            AlState::Op => {
                if self.al_state != AlState::SafeOp && self.al_state != AlState::Op {
                    self.al_error = true;
                    self.set_al_status(
                        self.al_state,
                        true,
                        al_status_code::INVALID_REQUESTED_STATE_CHANGE,
                    )?;
                    return Ok(());
                }
                self.al_state = AlState::Op;
                self.al_error = false;
                self.set_al_status(AlState::Op, false, al_status_code::NO_ERROR)?;
            }
            AlState::Boot => {}
        }
        Ok(())
    }

    fn read_sm(&mut self, base: u16) -> Result<SyncManagerConfig, Ax58100Error<SPI::Error>> {
        let mut raw = [0u8; 8];
        self.esc.read(base, &mut raw)?;
        Ok(SyncManagerConfig::from_bytes(&raw))
    }

    fn set_al_status(
        &mut self,
        state: AlState,
        error: bool,
        code: u16,
    ) -> Result<(), Ax58100Error<SPI::Error>> {
        self.esc.write_u16(addr::AL_STATUS_CODE, code)?;
        let val = state.as_u16() | if error { AlState::ERROR_BIT } else { 0 };
        self.esc.write_u16(addr::AL_STATUS, val)?;
        Ok(())
    }
}

#[cfg(all(test, feature = "sim"))]
mod tests {
    use aim_ecat_protocol::pdo::AimModuleSpec;

    use super::*;
    use crate::sim::SimulatedAx58100;

    #[test]
    fn poll_gates_pdo_on_sm2_event_and_respects_sm1_backpressure() {
        let spec = AimModuleSpec::H750_UNIVERSAL;
        let esc = SimulatedAx58100::new(spec.rx_wire_len(), spec.tx_wire_len());
        let mut ctrl = Ax58100Controller::new(esc);
        let mut rt = UniversalSlaveRuntime::new(4587574, spec);
        let mut out = SlaveOutputs::new();

        ctrl.init().unwrap();
        ctrl.esc_mut()
            .inner_mut()
            .master_request_state(AlState::PreOp);
        ctrl.poll(&mut rt, &mut out).unwrap();
        assert_eq!(ctrl.al_state(), AlState::PreOp);

        // First SDO request fills SM1; a second request while SM1 is still unread MUST NOT
        // overwrite SM1 until the master reads the first reply.
        ctrl.esc_mut()
            .inner_mut()
            .master_post_sdo_read(0x1018, 0x04);
        let r1 = ctrl.poll(&mut rt, &mut out).unwrap();
        assert!(r1.mailbox_handled);

        ctrl.esc_mut()
            .inner_mut()
            .master_post_sdo_read(0x100A, 0x00);
        let r2 = ctrl.poll(&mut rt, &mut out).unwrap();
        assert!(
            !r2.mailbox_handled,
            "must not overwrite unread SM1 mailbox reply"
        );

        let mut buf = [0u8; 8];
        let (_, n) = ctrl
            .esc_mut()
            .inner_mut()
            .master_read_sdo_response(&mut buf)
            .unwrap();
        assert_eq!(n, 4);
        assert_eq!(u32::from_le_bytes(buf[..4].try_into().unwrap()), 4587574);

        // Now SM1 is free, so the pending SM0 request (0x100A:00) is serviced on the next poll
        let r3 = ctrl.poll(&mut rt, &mut out).unwrap();
        assert!(r3.mailbox_handled);

        // Transition to SAFE-OP -> OP
        ctrl.esc_mut()
            .inner_mut()
            .master_request_state(AlState::SafeOp);
        ctrl.poll(&mut rt, &mut out).unwrap();
        ctrl.esc_mut().inner_mut().master_request_state(AlState::Op);
        let r_op = ctrl.poll(&mut rt, &mut out).unwrap();
        assert_eq!(ctrl.al_state(), AlState::Op);
        // No RxPDO written yet -> SM2_EVENT is clear, so fallback poll must not run on_pdo_exchange
        assert!(!r_op.pdo_exchanged);

        // Writing RxPDO sets SM2_EVENT -> next poll exchanges once, second poll without new RxPDO skips
        let rx = [0u8; 81];
        ctrl.esc_mut().inner_mut().master_write_rxpdo(&rx);
        let r_ex1 = ctrl.poll(&mut rt, &mut out).unwrap();
        assert!(r_ex1.pdo_exchanged);
        let r_ex2 = ctrl.poll(&mut rt, &mut out).unwrap();
        assert!(!r_ex2.pdo_exchanged);
    }
}
