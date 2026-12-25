//! Cycle-accurate in-memory AX58100 / ET1100 SPI ESC simulator (`embedded-hal::spi::SpiDevice`).
//!
//! Used to unit-test exact ET1100 SPI PDI command framing, SM0/SM1 CoE mailbox transfers,
//! ESM state transitions, PDI watchdogs, and end-to-end closed-loop communication between
//! `aim-ecat-master` and the real STM32 firmware stack (`aim-ax58100` + `aim-slave-core`).

use crate::coe::{MIN_COE_SDO_FRAME_LEN, build_sdo_download_request, build_sdo_upload_request};
use crate::regs::{AlState, SyncManagerConfig, addr, al_event};
use crate::spi::{EscSpiBus, SpiSegment, cmd};

/// Total simulated ESC register + DPRAM memory (`8 KB`, matching AX58100).
pub const ESC_RAM_BYTES: usize = 0x2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimSpiError;

/// Simulated ASIX AX58100 ESC chip presenting a real ET1100 SPI Slave PDI to the STM32 MCU
/// and master-side EtherCAT register/mailbox/PDO accessors to the EtherCAT master.
pub struct SimulatedAx58100 {
    mem: [u8; ESC_RAM_BYTES],
    mbx_counter: u8,
}

impl SimulatedAx58100 {
    /// Create a simulated AX58100 configured for the given RxPDO/TxPDO wire lengths.
    pub fn new(rx_wire_len: usize, tx_wire_len: usize) -> Self {
        let mut mem = [0u8; ESC_RAM_BYTES];
        // AX58100 / ET1100 identification registers
        mem[addr::ESC_TYPE as usize] = 0x11; // ET1100-compatible ESC
        mem[addr::ESC_REVISION as usize] = 0x02;
        mem[addr::ESC_RAM_SIZE as usize] = 8; // 8 KB DPRAM
        mem[addr::PDI_CONTROL as usize] = 0x80; // SPI Slave PDI

        // Process Data Watchdog initially active (bit 0 = 1)
        mem[addr::WDOG_STATUS_PDI as usize] = 0x01;

        let mut esc = Self {
            mem,
            mbx_counter: 1,
        };

        // Initialize SM0 (Mailbox Out), SM1 (Mailbox In), SM2 (RxPDO), SM3 (TxPDO)
        esc.write_sm(
            addr::SM0_BASE,
            SyncManagerConfig {
                start_addr: addr::DEFAULT_SM0_ADDR,
                length: addr::DEFAULT_SM0_LEN,
                control: 0x26, // Mailbox, Write, ECAT write
                status: 0x00,
                activate: 0x01,
                pdi_control: 0x00,
            },
        );
        esc.write_sm(
            addr::SM1_BASE,
            SyncManagerConfig {
                start_addr: addr::DEFAULT_SM1_ADDR,
                length: addr::DEFAULT_SM1_LEN,
                control: 0x22, // Mailbox, Read
                status: 0x00,
                activate: 0x01,
                pdi_control: 0x00,
            },
        );
        esc.write_sm(
            addr::SM2_BASE,
            SyncManagerConfig {
                start_addr: addr::DEFAULT_SM2_ADDR,
                length: rx_wire_len as u16,
                control: 0x64, // 3-buffer Process Data Out
                status: 0x00,
                activate: 0x01,
                pdi_control: 0x00,
            },
        );
        esc.write_sm(
            addr::SM3_BASE,
            SyncManagerConfig {
                start_addr: addr::DEFAULT_SM3_ADDR,
                length: tx_wire_len as u16,
                control: 0x20, // 3-buffer Process Data In
                status: 0x00,
                activate: 0x01,
                pdi_control: 0x00,
            },
        );
        esc
    }

    fn write_sm(&mut self, base: u16, cfg: SyncManagerConfig) {
        let b = cfg.to_bytes();
        let off = usize::from(base);
        self.mem[off..off + 8].copy_from_slice(&b);
    }

    /// Master writes AL Control (`0x0120`) to request a state transition.
    pub fn master_request_state(&mut self, state: AlState) {
        let off = usize::from(addr::AL_CONTROL);
        self.mem[off..off + 2].copy_from_slice(&state.as_u16().to_le_bytes());
        self.set_al_event_bit(al_event::AL_CONTROL_EVENT);
        // Refresh watchdog whenever master actively communicates
        self.mem[usize::from(addr::WDOG_STATUS_PDI)] = 0x01;
    }

    /// Master reads AL Status (`0x0130`).
    pub fn master_read_al_status(&self) -> u16 {
        let off = usize::from(addr::AL_STATUS);
        u16::from_le_bytes([self.mem[off], self.mem[off + 1]])
    }

    /// Master reads AL Status Code (`0x0134`).
    pub fn master_read_al_status_code(&self) -> u16 {
        let off = usize::from(addr::AL_STATUS_CODE);
        u16::from_le_bytes([self.mem[off], self.mem[off + 1]])
    }

    /// Master writes a CoE SDO Upload Request into SM0 Mailbox Out.
    pub fn master_post_sdo_read(&mut self, index: u16, subindex: u8) {
        let req = build_sdo_upload_request(index, subindex, self.mbx_counter);
        self.mbx_counter = (self.mbx_counter % 7) + 1;
        let start = usize::from(addr::DEFAULT_SM0_ADDR);
        self.mem[start..start + usize::from(addr::DEFAULT_SM0_LEN)].fill(0);
        self.mem[start..start + MIN_COE_SDO_FRAME_LEN].copy_from_slice(&req);
        // Set SM0 mailbox full flag (status bit 3)
        self.mem[usize::from(addr::SM0_BASE) + 5] |= 0x08;
        self.set_al_event_bit(al_event::SM0_EVENT);
    }

    /// Master writes a CoE SDO Expedited Download Request into SM0 Mailbox Out.
    pub fn master_post_sdo_write(&mut self, index: u16, subindex: u8, data: &[u8]) {
        let req = build_sdo_download_request(index, subindex, data, self.mbx_counter);
        self.mbx_counter = (self.mbx_counter % 7) + 1;
        let start = usize::from(addr::DEFAULT_SM0_ADDR);
        self.mem[start..start + usize::from(addr::DEFAULT_SM0_LEN)].fill(0);
        self.mem[start..start + MIN_COE_SDO_FRAME_LEN].copy_from_slice(&req);
        self.mem[usize::from(addr::SM0_BASE) + 5] |= 0x08;
        self.set_al_event_bit(al_event::SM0_EVENT);
    }

    /// Master reads the CoE SDO response from SM1 Mailbox In, returning `(sdo_cmd, payload_slice)`.
    pub fn master_read_sdo_response(&mut self, dst: &mut [u8]) -> Option<(u8, usize)> {
        let sm1_status = self.mem[usize::from(addr::SM1_BASE) + 5];
        if (sm1_status & 0x08) == 0 {
            return None;
        }
        let start = usize::from(addr::DEFAULT_SM1_ADDR);
        let cmd_byte = self.mem[start + 8];
        // Clear SM1 mailbox full after master reads it
        self.mem[usize::from(addr::SM1_BASE) + 5] &= !0x08;

        if cmd_byte == 0x80 {
            // SDO Abort
            return Some((cmd_byte, 0));
        }
        if (cmd_byte & 0xE0) == 0x40 {
            // Upload response
            if (cmd_byte & 0x02) != 0 {
                // Expedited
                let unused = ((cmd_byte >> 2) & 0x03) as usize;
                let len = (4usize.saturating_sub(unused)).min(dst.len());
                dst[..len].copy_from_slice(&self.mem[start + 12..start + 12 + len]);
                return Some((cmd_byte, len));
            } else {
                // Normal upload
                let total = u32::from_le_bytes([
                    self.mem[start + 12],
                    self.mem[start + 13],
                    self.mem[start + 14],
                    self.mem[start + 15],
                ]) as usize;
                let len = total.min(dst.len());
                dst[..len].copy_from_slice(&self.mem[start + 16..start + 16 + len]);
                return Some((cmd_byte, len));
            }
        }
        Some((cmd_byte, 0))
    }

    /// Master writes RxPDO bytes into SM2 DPRAM.
    pub fn master_write_rxpdo(&mut self, data: &[u8]) {
        let start = usize::from(addr::DEFAULT_SM2_ADDR);
        let len = data.len().min(ESC_RAM_BYTES - start);
        self.mem[start..start + len].copy_from_slice(&data[..len]);
        self.mem[usize::from(addr::WDOG_STATUS_PDI)] = 0x01;
        self.set_al_event_bit(al_event::SM2_EVENT);
    }

    /// Master reads TxPDO bytes from SM3 DPRAM.
    pub fn master_read_txpdo(&self, dst: &mut [u8]) {
        let start = usize::from(addr::DEFAULT_SM3_ADDR);
        let len = dst.len().min(ESC_RAM_BYTES - start);
        dst[..len].copy_from_slice(&self.mem[start..start + len]);
    }

    /// Simulate PDI Process Data Watchdog timeout (bit 0 of `0x0440` drops to 0).
    pub fn trigger_pdi_watchdog(&mut self) {
        self.mem[usize::from(addr::WDOG_STATUS_PDI)] = 0x00;
    }

    fn set_al_event_bit(&mut self, bit: u16) {
        let off = usize::from(addr::AL_EVENT_REQ);
        let cur = u16::from_le_bytes([self.mem[off], self.mem[off + 1]]);
        self.mem[off..off + 2].copy_from_slice(&(cur | bit).to_le_bytes());
    }

    fn clear_al_event_bit(&mut self, bit: u16) {
        let off = usize::from(addr::AL_EVENT_REQ);
        let cur = u16::from_le_bytes([self.mem[off], self.mem[off + 1]]);
        self.mem[off..off + 2].copy_from_slice(&(cur & !bit).to_le_bytes());
    }

    fn on_pdi_read_side_effects(&mut self, start: u16, end: u16) {
        let sm0_start = addr::DEFAULT_SM0_ADDR;
        let sm0_end = sm0_start + addr::DEFAULT_SM0_LEN;
        if start <= sm0_start && end >= sm0_end {
            // Reading the end of SM0 mailbox clears mailbox-full bit & SM0 event
            self.mem[usize::from(addr::SM0_BASE) + 5] &= !0x08;
            self.clear_al_event_bit(al_event::SM0_EVENT);
        }
        let sm2_start = u16::from_le_bytes([
            self.mem[usize::from(addr::SM2_BASE)],
            self.mem[usize::from(addr::SM2_BASE) + 1],
        ]);
        let sm2_len = u16::from_le_bytes([
            self.mem[usize::from(addr::SM2_BASE) + 2],
            self.mem[usize::from(addr::SM2_BASE) + 3],
        ]);
        if sm2_len > 0 && start <= sm2_start && end >= sm2_start + sm2_len {
            // Reading the end of SM2 clears SM2_EVENT just like ET1100/AX58100 hardware
            self.clear_al_event_bit(al_event::SM2_EVENT);
        }
        if start <= addr::AL_CONTROL && end > addr::AL_CONTROL {
            self.clear_al_event_bit(al_event::AL_CONTROL_EVENT);
        }
    }

    fn on_pdi_write_side_effects(&mut self, start: u16, end: u16) {
        let sm1_start = addr::DEFAULT_SM1_ADDR;
        let sm1_end = sm1_start + addr::DEFAULT_SM1_LEN;
        if start <= sm1_start && end >= sm1_end {
            // Writing SM1 mailbox sets mailbox-full bit for EtherCAT master
            self.mem[usize::from(addr::SM1_BASE) + 5] |= 0x08;
        }
    }
}

#[derive(Clone, Copy)]
enum SimSpiPhase {
    Hdr0,
    Hdr1 { b0: u8 },
    Hdr2 { b0: u8, b1: u8 },
    WaitState { addr: u16 },
    ReadData { addr: u16, start_addr: u16 },
    WriteData { addr: u16, start_addr: u16 },
}

impl EscSpiBus for SimulatedAx58100 {
    type Error = SimSpiError;

    fn transaction(&mut self, segments: &mut [SpiSegment<'_>]) -> Result<(), Self::Error> {
        let mut phase = SimSpiPhase::Hdr0;
        let al_ev = [
            self.mem[usize::from(addr::AL_EVENT_REQ)],
            self.mem[usize::from(addr::AL_EVENT_REQ) + 1],
        ];
        let mut rw_range: Option<(bool, u16, u16)> = None;

        for seg in segments.iter_mut() {
            match seg {
                SpiSegment::Write(tx) => {
                    for &byte in *tx {
                        let _ = self.step_spi_byte(byte, al_ev, &mut phase, &mut rw_range);
                    }
                }
                SpiSegment::Transfer(rx, tx) => {
                    for (r, &t) in rx.iter_mut().zip(tx.iter()) {
                        *r = self.step_spi_byte(t, al_ev, &mut phase, &mut rw_range);
                    }
                }
            }
        }

        if let Some((is_write, s, e)) = rw_range {
            if is_write {
                self.on_pdi_write_side_effects(s, e);
            } else {
                self.on_pdi_read_side_effects(s, e);
            }
        }

        Ok(())
    }
}

impl SimulatedAx58100 {
    fn step_spi_byte(
        &mut self,
        mosi: u8,
        al_ev: [u8; 2],
        phase: &mut SimSpiPhase,
        rw: &mut Option<(bool, u16, u16)>,
    ) -> u8 {
        match *phase {
            SimSpiPhase::Hdr0 => {
                *phase = SimSpiPhase::Hdr1 { b0: mosi };
                al_ev[0]
            }
            SimSpiPhase::Hdr1 { b0 } => {
                let c = mosi & 0x07;
                if c == cmd::ADDR_EXT {
                    *phase = SimSpiPhase::Hdr2 { b0, b1: mosi };
                } else {
                    let addr = (u16::from(b0) << 5) | u16::from(mosi >> 3);
                    *phase = match c {
                        cmd::READ_WS => SimSpiPhase::WaitState { addr },
                        cmd::READ => SimSpiPhase::ReadData {
                            addr,
                            start_addr: addr,
                        },
                        cmd::WRITE => SimSpiPhase::WriteData {
                            addr,
                            start_addr: addr,
                        },
                        _ => SimSpiPhase::Hdr0,
                    };
                }
                al_ev[1]
            }
            SimSpiPhase::Hdr2 { b0, b1 } => {
                let c = (mosi >> 2) & 0x07;
                let addr =
                    (u16::from(mosi & 0xE0) << 8) | (u16::from(b0) << 5) | u16::from(b1 >> 3);
                *phase = match c {
                    cmd::READ_WS => SimSpiPhase::WaitState { addr },
                    cmd::READ => SimSpiPhase::ReadData {
                        addr,
                        start_addr: addr,
                    },
                    cmd::WRITE => SimSpiPhase::WriteData {
                        addr,
                        start_addr: addr,
                    },
                    _ => SimSpiPhase::Hdr0,
                };
                0x00
            }
            SimSpiPhase::WaitState { addr } => {
                *phase = SimSpiPhase::ReadData {
                    addr,
                    start_addr: addr,
                };
                0x00
            }
            SimSpiPhase::ReadData { addr, start_addr } => {
                let idx = usize::from(addr);
                let val = self.mem.get(idx).copied().unwrap_or(0);
                let next = addr.wrapping_add(1);
                *rw = Some((false, start_addr, next));
                *phase = SimSpiPhase::ReadData {
                    addr: next,
                    start_addr,
                };
                val
            }
            SimSpiPhase::WriteData { addr, start_addr } => {
                let idx = usize::from(addr);
                if let Some(slot) = self.mem.get_mut(idx) {
                    *slot = mosi;
                }
                let next = addr.wrapping_add(1);
                *rw = Some((true, start_addr, next));
                *phase = SimSpiPhase::WriteData {
                    addr: next,
                    start_addr,
                };
                0x00
            }
        }
    }
}
