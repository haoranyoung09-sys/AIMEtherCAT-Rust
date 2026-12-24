//! Pure-Rust ETG.1000 Layer-2 EtherCAT Master Transport (`RawNicBackend`).
//!
//! Implements standard EtherCAT Ethernet II (`EtherType = 0x88A4`) datagram framing
//! (both single-datagram and multi-datagram batching with the `M` more-follows bit),
//! bus enumeration (`BRD` / `APWR`), SII EEPROM identity discovery (`0x0500..0x050B`),
//! SyncManager SM0..SM3 configuration, CoE Mailbox expedited/normal/segmented SDO
//! Upload/Download, AL state transitions (`INIT -> PRE-OP -> SAFE-OP -> OP`), and
//! zero-allocation cyclic SM2/SM3 PDO exchange.
//!
//! - On **Linux**, [`LinuxRawSocketLink`] opens a real `AF_PACKET` + `SOCK_RAW` socket
//!   bound to the configured EtherCAT NIC (e.g., `enp2s0`).
//! - On **all platforms**, [`RawNicBackend<L>`] is generic over [`RawLink`] so the entire
//!   ETG.1000 wire state machine is unit-tested in-memory without root or hardware.

use std::thread;
use std::time::{Duration, Instant};

use aim_ecat_protocol::config::TopologyConfig;
use aim_ecat_protocol::pdo::AimModuleSpec;
use tracing::{debug, info, warn};

use crate::backend::{DiscoveredSlave, TransportBackend};
use crate::master::{EcatState, MasterError};

/// EtherCAT Ethernet II EtherType (`0x88A4`).
pub const ETH_P_ECAT: u16 = 0x88A4;
/// Ethernet II header length (6B dst + 6B src + 2B EtherType).
pub const ETH_HEADER_LEN: usize = 14;
/// EtherCAT frame header length (2B length + type).
pub const ECAT_FRAME_HEADER_LEN: usize = 2;
/// EtherCAT datagram header length (10B).
pub const ECAT_DGRAM_HEADER_LEN: usize = 10;
/// EtherCAT datagram trailing Working Counter length (2B).
pub const ECAT_WKC_LEN: usize = 2;
/// Minimum Ethernet II frame length (excluding FCS).
pub const MIN_ETH_FRAME_LEN: usize = 60;
/// Maximum standard Ethernet II frame length (excluding FCS).
pub const MAX_ETH_FRAME_LEN: usize = 1514;
/// Maximum EtherCAT PDU bytes inside a standard 1514-byte Ethernet II frame.
pub const MAX_ECAT_PDU_LEN: usize = MAX_ETH_FRAME_LEN - ETH_HEADER_LEN - ECAT_FRAME_HEADER_LEN;
/// Maximum datagrams packed into a single cyclic batch frame.
pub const MAX_BATCH_DATAGRAMS: usize = 32;
/// Maximum CoE mailbox buffer length supported by `RawNicBackend`.
pub const MAX_MBX_LEN: usize = 512;
/// Default Linux `AF_PACKET` receive timeout in microseconds (1.5 ms for 1 kHz RT loops).
pub const DEFAULT_RECV_TIMEOUT_US: u64 = 1_500;

/// Standard ETG.1000 EtherCAT command codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum EcatCmd {
    /// Auto-Increment Physical Read (`0x01`).
    Aprd = 0x01,
    /// Auto-Increment Physical Write (`0x02`).
    Apwr = 0x02,
    /// Configured-Address Physical Read (`0x04`).
    Fprd = 0x04,
    /// Configured-Address Physical Write (`0x05`).
    Fpwr = 0x05,
    /// Broadcast Read (`0x07`).
    Brd = 0x07,
    /// Broadcast Write (`0x08`).
    Bwr = 0x08,
    /// Logical Read/Write (`0x0C`).
    Lrw = 0x0C,
}

/// ESC register addresses used during ETG.1000 master bring-up and cyclic operation.
pub mod esc_reg {
    pub const TYPE: u16 = 0x0000;
    pub const STATION_ADDR: u16 = 0x0010;
    pub const AL_CONTROL: u16 = 0x0120;
    pub const AL_STATUS: u16 = 0x0130;
    pub const AL_STATUS_CODE: u16 = 0x0134;
    pub const SII_PDI_CONTROL: u16 = 0x0500;
    pub const SII_CONTROL_STATUS: u16 = 0x0502;
    pub const SII_ADDR: u16 = 0x0504;
    pub const SII_DATA: u16 = 0x0508;
    pub const SM0_BASE: u16 = 0x0800;
    pub const SM1_BASE: u16 = 0x0808;
    pub const SM1_STATUS: u16 = 0x080D;
    pub const SM2_BASE: u16 = 0x0810;
    pub const SM3_BASE: u16 = 0x0818;

    pub const DEFAULT_SM0_ADDR: u16 = 0x1000;
    pub const DEFAULT_SM0_LEN: u16 = 128;
    pub const DEFAULT_SM1_ADDR: u16 = 0x1080;
    pub const DEFAULT_SM1_LEN: u16 = 128;
    pub const DEFAULT_SM2_ADDR: u16 = 0x1100;
    pub const DEFAULT_SM3_ADDR: u16 = 0x1200;

    /// SII Control/Status busy flag (bit 15).
    pub const SII_STATUS_BUSY: u16 = 0x8000;
    /// SII Control/Status error flags: checksum (bit 11), ack/command (bit 13), write (bit 14).
    pub const SII_STATUS_ERR_MASK: u16 = 0x6800;
}

/// Low-level Layer-2 Ethernet frame link (`send_and_recv` of raw `0x88A4` frames).
pub trait RawLink: Send {
    /// Local source MAC address placed into Ethernet II headers.
    fn src_mac(&self) -> [u8; 6];

    /// Interface display name (e.g., `enp2s0`).
    fn interface_name(&self) -> &str;

    /// Transmit one raw Ethernet II EtherCAT frame and receive the returning frame.
    fn send_and_recv(&mut self, tx_frame: &[u8], rx_buf: &mut [u8]) -> Result<usize, MasterError>;

    /// Drain any stale incoming frames buffered in the NIC socket without blocking.
    fn drain_stale_frames(&mut self) {}
}

/// Specification for one EtherCAT datagram inside a single- or multi-datagram frame.
#[derive(Debug, Clone, Copy)]
pub struct DatagramSpec<'a> {
    pub cmd: EcatCmd,
    pub idx: u8,
    pub adp: u16,
    pub ado: u16,
    /// Optional TX payload (`None` zero-fills `payload_len` bytes, avoiding scratch buffers for reads).
    pub payload: Option<&'a [u8]>,
    pub payload_len: usize,
}

/// Encode a single-datagram Ethernet II EtherCAT (`0x88A4`) frame into `out_buf`.
///
/// Returns the total frame byte length (padded to at least 60 bytes per IEEE 802.3).
pub fn encode_single_datagram_frame(
    src_mac: [u8; 6],
    cmd: EcatCmd,
    idx: u8,
    adp: u16,
    ado: u16,
    payload: &[u8],
    out_buf: &mut [u8],
) -> Result<usize, MasterError> {
    let spec = [DatagramSpec {
        cmd,
        idx,
        adp,
        ado,
        payload: Some(payload),
        payload_len: payload.len(),
    }];
    encode_multi_datagram_frame(src_mac, &spec, out_buf)
}

/// Encode one or more EtherCAT datagrams into a single Ethernet II (`0x88A4`) frame
/// using the ETG.1000 `M` (more datagrams follow) flag bit (`0x8000`).
pub fn encode_multi_datagram_frame(
    src_mac: [u8; 6],
    specs: &[DatagramSpec<'_>],
    out_buf: &mut [u8],
) -> Result<usize, MasterError> {
    if specs.is_empty() {
        return Err(MasterError::Transport(
            "cannot encode empty EtherCAT datagram batch".into(),
        ));
    }

    let mut pdu_len = 0usize;
    for spec in specs {
        if spec.payload_len > 0x07FF {
            return Err(MasterError::Transport(format!(
                "EtherCAT datagram payload {} exceeds 11-bit max",
                spec.payload_len
            )));
        }
        if let Some(p) = spec.payload
            && p.len() < spec.payload_len
        {
            return Err(MasterError::Transport(
                "EtherCAT datagram payload slice shorter than payload_len".into(),
            ));
        }
        pdu_len += ECAT_DGRAM_HEADER_LEN + spec.payload_len + ECAT_WKC_LEN;
    }

    if pdu_len > MAX_ECAT_PDU_LEN || pdu_len > 0x07FF {
        return Err(MasterError::Transport(format!(
            "EtherCAT PDU length {pdu_len} exceeds Ethernet MTU limit"
        )));
    }

    let raw_len = ETH_HEADER_LEN + ECAT_FRAME_HEADER_LEN + pdu_len;
    let total_len = raw_len.max(MIN_ETH_FRAME_LEN);
    if total_len > out_buf.len() {
        return Err(MasterError::Transport(format!(
            "EtherCAT frame length {total_len} exceeds buffer {}",
            out_buf.len()
        )));
    }

    out_buf[..total_len].fill(0);
    // Destination MAC: broadcast FF:FF:FF:FF:FF:FF (standard ETG.1000)
    out_buf[0..6].fill(0xFF);
    out_buf[6..12].copy_from_slice(&src_mac);
    out_buf[12..14].copy_from_slice(&ETH_P_ECAT.to_be_bytes());

    // EtherCAT frame header: bits[10:0] = total PDU length, bits[15:12] = 0x1 (EtherCAT PDU)
    let ecat_hdr = ((pdu_len as u16) & 0x07FF) | (0x1 << 12);
    out_buf[14..16].copy_from_slice(&ecat_hdr.to_le_bytes());

    let mut off = ETH_HEADER_LEN + ECAT_FRAME_HEADER_LEN;
    let last_idx = specs.len() - 1;
    for (i, spec) in specs.iter().enumerate() {
        let more_bit = if i < last_idx { 0x8000u16 } else { 0u16 };
        out_buf[off] = spec.cmd as u8;
        out_buf[off + 1] = spec.idx;
        out_buf[off + 2..off + 4].copy_from_slice(&spec.adp.to_le_bytes());
        out_buf[off + 4..off + 6].copy_from_slice(&spec.ado.to_le_bytes());
        let len_flags = ((spec.payload_len as u16) & 0x07FF) | more_bit;
        out_buf[off + 6..off + 8].copy_from_slice(&len_flags.to_le_bytes());
        // IRQ = 0 (already zeroed)
        if let Some(payload) = spec.payload {
            out_buf[off + 10..off + 10 + spec.payload_len]
                .copy_from_slice(&payload[..spec.payload_len]);
        }
        // WKC starts at 0 (already zeroed)
        off += ECAT_DGRAM_HEADER_LEN + spec.payload_len + ECAT_WKC_LEN;
    }

    Ok(total_len)
}

/// Decoded datagram reply parsed from a returned Ethernet II EtherCAT frame.
#[derive(Debug, Clone, Copy)]
pub struct DecodedDatagram<'a> {
    pub cmd: u8,
    pub idx: u8,
    pub adp: u16,
    pub ado: u16,
    pub payload: &'a [u8],
    pub wkc: u16,
}

/// Decode all datagrams from an Ethernet II EtherCAT (`0x88A4`) frame into a fixed caller slice
/// without heap allocations. Returns the number of decoded datagrams.
pub fn decode_multi_datagram_frame_into<'a>(
    frame: &'a [u8],
    out: &mut [Option<DecodedDatagram<'a>>],
) -> Result<usize, MasterError> {
    if frame.len() < ETH_HEADER_LEN + ECAT_FRAME_HEADER_LEN + ECAT_DGRAM_HEADER_LEN + ECAT_WKC_LEN {
        return Err(MasterError::Transport(format!(
            "EtherCAT frame too short: {} bytes",
            frame.len()
        )));
    }
    let ethertype = u16::from_be_bytes([frame[12], frame[13]]);
    if ethertype != ETH_P_ECAT {
        return Err(MasterError::Transport(format!(
            "unexpected EtherType 0x{ethertype:04X} (expected 0x88A4)"
        )));
    }
    let ecat_hdr = u16::from_le_bytes([frame[14], frame[15]]);
    let ecat_type = (ecat_hdr >> 12) & 0x0F;
    if ecat_type != 0x1 {
        return Err(MasterError::Transport(format!(
            "unsupported EtherCAT PDU type 0x{ecat_type:X}"
        )));
    }
    let pdu_len = (ecat_hdr & 0x07FF) as usize;
    let pdu_end = ETH_HEADER_LEN + ECAT_FRAME_HEADER_LEN + pdu_len;
    if pdu_end > frame.len() {
        return Err(MasterError::Transport(format!(
            "EtherCAT PDU length {pdu_len} exceeds received frame size {}",
            frame.len()
        )));
    }

    let mut off = ETH_HEADER_LEN + ECAT_FRAME_HEADER_LEN;
    let mut count = 0usize;
    loop {
        if off + ECAT_DGRAM_HEADER_LEN + ECAT_WKC_LEN > pdu_end {
            return Err(MasterError::Transport(
                "EtherCAT datagram header truncated".into(),
            ));
        }
        if count >= out.len() {
            return Err(MasterError::Transport(format!(
                "EtherCAT frame exceeds decoder capacity of {} datagrams",
                out.len()
            )));
        }
        let cmd = frame[off];
        let idx = frame[off + 1];
        let adp = u16::from_le_bytes([frame[off + 2], frame[off + 3]]);
        let ado = u16::from_le_bytes([frame[off + 4], frame[off + 5]]);
        let len_flags = u16::from_le_bytes([frame[off + 6], frame[off + 7]]);
        let data_len = (len_flags & 0x07FF) as usize;
        let more = (len_flags & 0x8000) != 0;
        let wkc_off = off + ECAT_DGRAM_HEADER_LEN + data_len;
        if wkc_off + ECAT_WKC_LEN > pdu_end {
            return Err(MasterError::Transport(
                "EtherCAT datagram payload truncated".into(),
            ));
        }
        let wkc = u16::from_le_bytes([frame[wkc_off], frame[wkc_off + 1]]);
        out[count] = Some(DecodedDatagram {
            cmd,
            idx,
            adp,
            ado,
            payload: &frame[off + ECAT_DGRAM_HEADER_LEN..wkc_off],
            wkc,
        });
        count += 1;
        off = wkc_off + ECAT_WKC_LEN;
        if !more {
            break;
        }
    }

    Ok(count)
}

/// Decode a single-datagram Ethernet II EtherCAT (`0x88A4`) frame.
pub fn decode_single_datagram_frame(frame: &[u8]) -> Result<DecodedDatagram<'_>, MasterError> {
    let mut slot = [None; 1];
    let n = decode_multi_datagram_frame_into(frame, &mut slot)?;
    if n == 0 {
        return Err(MasterError::Transport("empty EtherCAT frame".into()));
    }
    slot[0].ok_or_else(|| MasterError::Transport("missing decoded datagram".into()))
}

#[derive(Debug, Clone)]
struct ConfiguredSlave {
    index: u16,
    station_addr: u16,
    sm0_addr: u16,
    sm0_len: u16,
    sm1_addr: u16,
    sm1_len: u16,
    sm2_addr: u16,
    sm2_len: u16,
    sm3_addr: u16,
    sm3_len: u16,
    mbx_counter: u8,
}

#[derive(Debug, Clone, Copy)]
struct BatchOpMeta {
    slave_pos: usize,
    is_read: bool,
    expected_idx: u8,
    read_len: usize,
}

/// Real ETG.1000 EtherCAT Master transport backend operating over a Layer-2 [`RawLink`].
pub struct RawNicBackend<L: RawLink> {
    link: L,
    slaves: Vec<ConfiguredSlave>,
    tx_idx: u8,
    tx_buf: [u8; MAX_ETH_FRAME_LEN],
    rx_buf: [u8; MAX_ETH_FRAME_LEN],
    mbx_tx_buf: [u8; MAX_MBX_LEN],
    mbx_rx_buf: [u8; MAX_MBX_LEN],
}

impl<L: RawLink> RawNicBackend<L> {
    pub fn new(link: L) -> Self {
        Self {
            link,
            slaves: Vec::new(),
            tx_idx: 1,
            tx_buf: [0u8; MAX_ETH_FRAME_LEN],
            rx_buf: [0u8; MAX_ETH_FRAME_LEN],
            mbx_tx_buf: [0u8; MAX_MBX_LEN],
            mbx_rx_buf: [0u8; MAX_MBX_LEN],
        }
    }

    pub fn link(&self) -> &L {
        &self.link
    }

    pub fn link_mut(&mut self) -> &mut L {
        &mut self.link
    }

    fn next_idx(&mut self) -> u8 {
        let idx = self.tx_idx;
        self.tx_idx = self.tx_idx.wrapping_add(1);
        if self.tx_idx == 0 {
            self.tx_idx = 1;
        }
        idx
    }

    /// Execute one zero-allocation EtherCAT datagram roundtrip (`tx -> rx`), returning `wkc`.
    fn datagram_raw(
        &mut self,
        cmd: EcatCmd,
        adp: u16,
        ado: u16,
        tx_payload: Option<&[u8]>,
        payload_len: usize,
        rx_out: &mut [u8],
    ) -> Result<u16, MasterError> {
        let idx = self.next_idx();
        let src_mac = self.link.src_mac();
        let spec = [DatagramSpec {
            cmd,
            idx,
            adp,
            ado,
            payload: tx_payload,
            payload_len,
        }];
        let tx_len = encode_multi_datagram_frame(src_mac, &spec, &mut self.tx_buf)?;
        let rx_len = self
            .link
            .send_and_recv(&self.tx_buf[..tx_len], &mut self.rx_buf)?;
        let decoded = decode_single_datagram_frame(&self.rx_buf[..rx_len])?;
        if decoded.idx != idx {
            self.link.drain_stale_frames();
            return Err(MasterError::Transport(format!(
                "EtherCAT datagram index mismatch: sent {idx}, received {}",
                decoded.idx
            )));
        }
        let copy_len = rx_out.len().min(decoded.payload.len());
        rx_out[..copy_len].copy_from_slice(&decoded.payload[..copy_len]);
        Ok(decoded.wkc)
    }

    fn apwr(&mut self, auto_inc_addr: u16, reg: u16, data: &[u8]) -> Result<u16, MasterError> {
        self.datagram_raw(
            EcatCmd::Apwr,
            auto_inc_addr,
            reg,
            Some(data),
            data.len(),
            &mut [],
        )
    }

    fn fprd(&mut self, station_addr: u16, reg: u16, out: &mut [u8]) -> Result<u16, MasterError> {
        self.datagram_raw(EcatCmd::Fprd, station_addr, reg, None, out.len(), out)
    }

    fn fpwr(&mut self, station_addr: u16, reg: u16, data: &[u8]) -> Result<u16, MasterError> {
        self.datagram_raw(
            EcatCmd::Fpwr,
            station_addr,
            reg,
            Some(data),
            data.len(),
            &mut [],
        )
    }

    /// Read a 32-bit word pair from slave SII EEPROM at word address `word_addr` via ESC `0x0502..0x050B`.
    fn read_sii_u32(&mut self, station_addr: u16, word_addr: u16) -> Result<u32, MasterError> {
        // Trigger SII Read command (0x0100 in 0x0502, word_addr in 0x0504)
        let mut req = [0u8; 6];
        req[0..2].copy_from_slice(&0x0100u16.to_le_bytes());
        req[2..4].copy_from_slice(&word_addr.to_le_bytes());
        req[4..6].copy_from_slice(&0u16.to_le_bytes());
        let wkc = self.fpwr(station_addr, esc_reg::SII_CONTROL_STATUS, &req)?;
        if wkc == 0 {
            return Err(MasterError::Transport(format!(
                "SII read command failed (WKC=0) on station 0x{station_addr:04X}"
            )));
        }

        let deadline = Instant::now() + Duration::from_millis(50);
        loop {
            let mut status = [0u8; 2];
            let poll_wkc = self.fprd(station_addr, esc_reg::SII_CONTROL_STATUS, &mut status)?;
            if poll_wkc == 0 {
                return Err(MasterError::Transport(format!(
                    "SII status poll failed (WKC=0) on station 0x{station_addr:04X}"
                )));
            }
            let st = u16::from_le_bytes(status);
            if (st & esc_reg::SII_STATUS_BUSY) == 0 {
                if (st & esc_reg::SII_STATUS_ERR_MASK) != 0 {
                    return Err(MasterError::Transport(format!(
                        "SII EEPROM error 0x{st:04X} on station 0x{station_addr:04X} word 0x{word_addr:04X}"
                    )));
                }
                break;
            }
            if Instant::now() >= deadline {
                return Err(MasterError::Transport(format!(
                    "SII EEPROM read timeout on station 0x{station_addr:04X} word 0x{word_addr:04X}"
                )));
            }
            thread::sleep(Duration::from_micros(200));
        }

        let mut data = [0u8; 4];
        let data_wkc = self.fprd(station_addr, esc_reg::SII_DATA, &mut data)?;
        if data_wkc == 0 {
            return Err(MasterError::Transport(format!(
                "SII data read failed (WKC=0) on station 0x{station_addr:04X}"
            )));
        }
        Ok(u32::from_le_bytes(data))
    }

    fn configure_sync_managers(&mut self, slave: &ConfiguredSlave) -> Result<(), MasterError> {
        let make_sm = |start: u16, len: u16, ctrl: u8, activate: u8| -> [u8; 8] {
            let a = start.to_le_bytes();
            let l = len.to_le_bytes();
            [a[0], a[1], l[0], l[1], ctrl, 0x00, activate, 0x00]
        };
        let sm_regs = [
            (
                esc_reg::SM0_BASE,
                make_sm(slave.sm0_addr, slave.sm0_len, 0x26, 0x01),
            ),
            (
                esc_reg::SM1_BASE,
                make_sm(slave.sm1_addr, slave.sm1_len, 0x22, 0x01),
            ),
            (
                esc_reg::SM2_BASE,
                make_sm(slave.sm2_addr, slave.sm2_len, 0x64, 0x01),
            ),
            (
                esc_reg::SM3_BASE,
                make_sm(slave.sm3_addr, slave.sm3_len, 0x20, 0x01),
            ),
        ];

        for (reg, cfg) in sm_regs {
            let wkc = self.fpwr(slave.station_addr, reg, &cfg)?;
            if wkc == 0 {
                return Err(MasterError::Transport(format!(
                    "SyncManager write failed (WKC=0) at 0x{reg:04X} on station 0x{:04X}",
                    slave.station_addr
                )));
            }
        }
        Ok(())
    }

    fn slave_mbx_params(
        &mut self,
        slave_index: u16,
    ) -> Result<(u16, u16, usize, u16, usize, u8), MasterError> {
        let s = self
            .slaves
            .iter_mut()
            .find(|s| s.index == slave_index)
            .ok_or_else(|| {
                MasterError::Transport(format!("slave index {slave_index} not configured"))
            })?;
        s.mbx_counter = (s.mbx_counter % 7) + 1;
        Ok((
            s.station_addr,
            s.sm0_addr,
            usize::from(s.sm0_len).min(MAX_MBX_LEN),
            s.sm1_addr,
            usize::from(s.sm1_len).min(MAX_MBX_LEN),
            s.mbx_counter,
        ))
    }

    /// Perform one CoE SDO mailbox exchange using pre-allocated scratch buffers.
    /// Returns the number of valid SM1 bytes placed into `self.mbx_rx_buf[..len]`.
    fn mbx_exchange_into(
        &mut self,
        slave_index: u16,
        sdo_req: &[u8],
    ) -> Result<usize, MasterError> {
        let (station_addr, sm0_addr, sm0_len, sm1_addr, sm1_len, cnt) =
            self.slave_mbx_params(slave_index)?;

        let total_frame = 6 + 2 + sdo_req.len();
        if total_frame > sm0_len || sm0_len < 16 || sm1_len < 16 {
            return Err(MasterError::Transport(
                "CoE SDO request exceeds SM0 mailbox length".into(),
            ));
        }

        self.mbx_tx_buf[..sm0_len].fill(0);
        let coe_len = (2 + sdo_req.len()) as u16;
        self.mbx_tx_buf[0..2].copy_from_slice(&coe_len.to_le_bytes());
        self.mbx_tx_buf[5] = 0x03 | ((cnt & 0x07) << 4); // CoE protocol + counter
        self.mbx_tx_buf[6..8].copy_from_slice(&(0x02u16 << 12).to_le_bytes()); // SDO Request
        self.mbx_tx_buf[8..8 + sdo_req.len()].copy_from_slice(sdo_req);

        // Copy out stack/slice view via datagram_raw without borrowing self twice
        let mut tx_copy = [0u8; MAX_MBX_LEN];
        tx_copy[..sm0_len].copy_from_slice(&self.mbx_tx_buf[..sm0_len]);
        let wkc = self.fpwr(station_addr, sm0_addr, &tx_copy[..sm0_len])?;
        if wkc == 0 {
            return Err(MasterError::Transport(format!(
                "SM0 mailbox write failed (WKC=0) on slave {slave_index}"
            )));
        }

        // Poll SM1 status (`0x080D` bit 3 = Mailbox Full) until reply arrives
        let deadline = Instant::now() + Duration::from_millis(200);
        loop {
            let mut sm1_st = [0u8; 1];
            let st_wkc = self.fprd(station_addr, esc_reg::SM1_STATUS, &mut sm1_st)?;
            if st_wkc > 0 && (sm1_st[0] & 0x08) != 0 {
                break;
            }
            if Instant::now() >= deadline {
                return Err(MasterError::Transport(format!(
                    "CoE SDO mailbox reply timeout on slave {slave_index}"
                )));
            }
            thread::sleep(Duration::from_micros(250));
        }

        let mut rx_copy = [0u8; MAX_MBX_LEN];
        let rwkc = self.fprd(station_addr, sm1_addr, &mut rx_copy[..sm1_len])?;
        if rwkc == 0 {
            return Err(MasterError::Transport(format!(
                "SM1 mailbox read failed (WKC=0) on slave {slave_index}"
            )));
        }
        self.mbx_rx_buf[..sm1_len].copy_from_slice(&rx_copy[..sm1_len]);
        Ok(sm1_len)
    }

    fn flush_cyclic_batch(
        &mut self,
        specs: &[DatagramSpec<'_>],
        metas: &[BatchOpMeta],
        inputs: &mut [Vec<u8>],
    ) -> Result<u16, MasterError> {
        let src_mac = self.link.src_mac();
        let tx_len = encode_multi_datagram_frame(src_mac, specs, &mut self.tx_buf)?;
        let rx_len = self
            .link
            .send_and_recv(&self.tx_buf[..tx_len], &mut self.rx_buf)?;

        let mut decoded = [None; MAX_BATCH_DATAGRAMS];
        let count = decode_multi_datagram_frame_into(&self.rx_buf[..rx_len], &mut decoded)?;
        if count != metas.len() {
            self.link.drain_stale_frames();
            return Err(MasterError::Transport(format!(
                "EtherCAT batch datagram count mismatch: sent {}, received {count}",
                metas.len()
            )));
        }

        let mut batch_wkc = 0u16;
        for (i, meta) in metas.iter().enumerate() {
            let d = decoded[i].ok_or_else(|| {
                MasterError::Transport("missing decoded datagram in cyclic batch".into())
            })?;
            if d.idx != meta.expected_idx {
                self.link.drain_stale_frames();
                return Err(MasterError::Transport(format!(
                    "EtherCAT cyclic batch index mismatch: sent {}, received {}",
                    meta.expected_idx, d.idx
                )));
            }
            if meta.is_read
                && let Some(inp) = inputs.get_mut(meta.slave_pos)
            {
                let copy_len = meta.read_len.min(d.payload.len()).min(inp.len());
                inp[..copy_len].copy_from_slice(&d.payload[..copy_len]);
            }
            batch_wkc = batch_wkc.saturating_add(d.wkc);
        }

        Ok(batch_wkc)
    }

    fn to_al_u16(state: EcatState) -> u16 {
        match state {
            EcatState::Init | EcatState::None | EcatState::Fault => 0x0001,
            EcatState::PreOp => 0x0002,
            EcatState::SafeOp => 0x0004,
            EcatState::Op => 0x0008,
        }
    }

    fn from_al_u16(raw: u16) -> EcatState {
        if (raw & 0x0010) != 0 {
            return EcatState::Fault;
        }
        match raw & 0x000F {
            0x01 => EcatState::Init,
            0x02 => EcatState::PreOp,
            0x04 => EcatState::SafeOp,
            0x08 => EcatState::Op,
            _ => EcatState::None,
        }
    }
}

impl<L: RawLink> TransportBackend for RawNicBackend<L> {
    fn scan(&mut self, _topology: &TopologyConfig) -> Result<Vec<DiscoveredSlave>, MasterError> {
        self.slaves.clear();

        // 1. Broadcast Read on ESC Type (`0x0000`) -> WKC equals number of slaves on bus
        let mut type_byte = [0u8; 1];
        let slave_count =
            self.datagram_raw(EcatCmd::Brd, 0x0000, esc_reg::TYPE, None, 1, &mut type_byte)?;
        if slave_count == 0 {
            return Ok(Vec::new());
        }

        let mut discovered = Vec::with_capacity(usize::from(slave_count));
        for pos in 0..slave_count {
            let slave_index = pos + 1;
            let auto_inc_addr = 0u16.wrapping_sub(pos);
            let station_addr = 0x1000u16 + slave_index;

            // Assign configured station address and verify WKC == 1
            let apwr_wkc = self.apwr(
                auto_inc_addr,
                esc_reg::STATION_ADDR,
                &station_addr.to_le_bytes(),
            )?;
            if apwr_wkc != 1 {
                return Err(MasterError::Transport(format!(
                    "failed to assign station address 0x{station_addr:04X} to slave {slave_index} (WKC={apwr_wkc})"
                )));
            }

            // Read identity from SII EEPROM (words 0x0008 = Vendor ID, 0x000A = Product Code)
            let vendor_id = self.read_sii_u32(station_addr, 0x0008)?;
            let product_code = self.read_sii_u32(station_addr, 0x000A)?;

            // Read SM0 / SM1 mailbox config from SII words 0x0018..0x001B (fallback to AIM defaults)
            let sm0_pair = self.read_sii_u32(station_addr, 0x0018).unwrap_or(0);
            let sm1_pair = self.read_sii_u32(station_addr, 0x001A).unwrap_or(0);
            let sm0_addr = match (sm0_pair & 0xFFFF) as u16 {
                0 | 0xFFFF => esc_reg::DEFAULT_SM0_ADDR,
                v => v,
            };
            let sm0_len = match (sm0_pair >> 16) as u16 {
                0 | 0xFFFF => esc_reg::DEFAULT_SM0_LEN,
                v => v,
            };
            let sm1_addr = match (sm1_pair & 0xFFFF) as u16 {
                0 | 0xFFFF => esc_reg::DEFAULT_SM1_ADDR,
                v => v,
            };
            let sm1_len = match (sm1_pair >> 16) as u16 {
                0 | 0xFFFF => esc_reg::DEFAULT_SM1_LEN,
                v => v,
            };

            let spec = AimModuleSpec::from_identity(vendor_id, product_code)
                .unwrap_or(AimModuleSpec::H750_UNIVERSAL);

            let cfg_slave = ConfiguredSlave {
                index: slave_index,
                station_addr,
                sm0_addr,
                sm0_len,
                sm1_addr,
                sm1_len,
                sm2_addr: esc_reg::DEFAULT_SM2_ADDR,
                sm2_len: spec.rx_wire_len() as u16,
                sm3_addr: esc_reg::DEFAULT_SM3_ADDR,
                sm3_len: spec.tx_wire_len() as u16,
                mbx_counter: 0,
            };
            self.configure_sync_managers(&cfg_slave)?;
            self.slaves.push(cfg_slave);

            discovered.push(DiscoveredSlave {
                index: slave_index,
                vendor_id,
                product_code,
                name: spec.name.to_string(),
            });
        }

        info!(
            interface = self.link.interface_name(),
            slaves = discovered.len(),
            "RawNicBackend enumerated EtherCAT bus via ETG.1000 Layer-2 frames"
        );
        Ok(discovered)
    }

    fn sdo_read(
        &mut self,
        slave_index: u16,
        index: u16,
        subindex: u8,
        buf: &mut [u8],
    ) -> Result<usize, MasterError> {
        // SDO Initiate Upload Request: ccs=2 (0x40)
        let mut sdo_req = [0u8; 8];
        sdo_req[0] = 0x40;
        sdo_req[1..3].copy_from_slice(&index.to_le_bytes());
        sdo_req[3] = subindex;

        let sm1_len = self.mbx_exchange_into(slave_index, &sdo_req)?;
        if sm1_len < 16 {
            return Err(MasterError::Transport(
                "truncated CoE SDO upload reply".into(),
            ));
        }
        let sdo_cmd = self.mbx_rx_buf[8];
        if sdo_cmd == 0x80 {
            let abort = u32::from_le_bytes([
                self.mbx_rx_buf[12],
                self.mbx_rx_buf[13],
                self.mbx_rx_buf[14],
                self.mbx_rx_buf[15],
            ]);
            return Err(MasterError::Transport(format!(
                "CoE SDO upload abort 0x{abort:08X} at 0x{index:04X}:0x{subindex:02X}"
            )));
        }

        let expedited = (sdo_cmd & 0x02) != 0;
        let size_indicated = (sdo_cmd & 0x01) != 0;
        if expedited {
            let unused = if size_indicated {
                ((sdo_cmd >> 2) & 0x03) as usize
            } else {
                0
            };
            let data_len = 4usize.saturating_sub(unused);
            if data_len > buf.len() {
                return Err(MasterError::Transport(format!(
                    "CoE SDO upload buffer too small: need {data_len} bytes, got {}",
                    buf.len()
                )));
            }
            buf[..data_len].copy_from_slice(&self.mbx_rx_buf[12..12 + data_len]);
            return Ok(data_len);
        }

        // Normal or segmented upload response
        let total_len = if size_indicated {
            u32::from_le_bytes([
                self.mbx_rx_buf[12],
                self.mbx_rx_buf[13],
                self.mbx_rx_buf[14],
                self.mbx_rx_buf[15],
            ]) as usize
        } else {
            buf.len()
        };
        if size_indicated && total_len > buf.len() {
            return Err(MasterError::Transport(format!(
                "CoE SDO upload length {total_len} exceeds caller buffer {}",
                buf.len()
            )));
        }

        let mbx_data_len = u16::from_le_bytes([self.mbx_rx_buf[0], self.mbx_rx_buf[1]]) as usize;
        // Mailboxes using standard CoE header report 2 (CoE) + 8 (SDO init hdr) + inline payload
        let max_inline = sm1_len.saturating_sub(16);
        let inline_len = if mbx_data_len > 10 {
            (mbx_data_len - 10).min(max_inline)
        } else {
            0
        };
        let first_copy = inline_len.min(total_len);
        if first_copy > buf.len() {
            return Err(MasterError::Transport(
                "CoE SDO upload inline payload exceeds caller buffer".into(),
            ));
        }
        buf[..first_copy].copy_from_slice(&self.mbx_rx_buf[16..16 + first_copy]);
        let mut copied = first_copy;

        if size_indicated && copied >= total_len {
            return Ok(copied);
        }
        if !size_indicated && inline_len > 0 {
            return Ok(copied);
        }

        // ETG.1000.6 Segmented SDO Upload loop (`ccs = 3`: 0x60 | (toggle << 4))
        let mut toggle = 0u8;
        for _ in 0..256 {
            let mut seg_req = [0u8; 8];
            seg_req[0] = 0x60 | (toggle << 4);
            let seg_sm1 = self.mbx_exchange_into(slave_index, &seg_req)?;
            if seg_sm1 < 10 {
                return Err(MasterError::Transport(
                    "truncated CoE SDO upload segment reply".into(),
                ));
            }
            let seg_cmd = self.mbx_rx_buf[8];
            if seg_cmd == 0x80 {
                let abort = u32::from_le_bytes([
                    self.mbx_rx_buf[12],
                    self.mbx_rx_buf[13],
                    self.mbx_rx_buf[14],
                    self.mbx_rx_buf[15],
                ]);
                return Err(MasterError::Transport(format!(
                    "CoE SDO upload segment abort 0x{abort:08X} at 0x{index:04X}:0x{subindex:02X}"
                )));
            }
            if ((seg_cmd >> 4) & 0x01) != toggle {
                return Err(MasterError::Transport(
                    "CoE SDO upload segment toggle bit mismatch".into(),
                ));
            }

            let seg_mbx_len = u16::from_le_bytes([self.mbx_rx_buf[0], self.mbx_rx_buf[1]]) as usize;
            let raw_seg_len = seg_mbx_len.saturating_sub(3).min(seg_sm1.saturating_sub(9));
            let unused = if raw_seg_len <= 7 {
                ((seg_cmd >> 1) & 0x07) as usize
            } else {
                0
            };
            let valid_len = raw_seg_len.saturating_sub(unused);
            if copied + valid_len > buf.len() {
                return Err(MasterError::Transport(format!(
                    "CoE SDO segmented upload exceeded buffer capacity {}",
                    buf.len()
                )));
            }
            buf[copied..copied + valid_len].copy_from_slice(&self.mbx_rx_buf[9..9 + valid_len]);
            copied += valid_len;

            let is_last = (seg_cmd & 0x01) != 0;
            toggle ^= 1;
            if is_last || (size_indicated && copied >= total_len) {
                return Ok(copied);
            }
        }

        Err(MasterError::Transport(format!(
            "CoE SDO segmented upload exceeded max segments at 0x{index:04X}:0x{subindex:02X}"
        )))
    }

    fn sdo_write(
        &mut self,
        slave_index: u16,
        index: u16,
        subindex: u8,
        data: &[u8],
    ) -> Result<(), MasterError> {
        let sm0_len = self
            .slaves
            .iter()
            .find(|s| s.index == slave_index)
            .map(|s| usize::from(s.sm0_len).min(MAX_MBX_LEN))
            .ok_or_else(|| {
                MasterError::Transport(format!("slave index {slave_index} not configured"))
            })?;

        if data.len() <= 4 {
            // Expedited SDO download (`ccs=1 | n | e=1 | s=1`)
            let unused = (4 - data.len()) as u8;
            let mut sdo_req = [0u8; 8];
            sdo_req[0] = 0x23 | (unused << 2);
            sdo_req[1..3].copy_from_slice(&index.to_le_bytes());
            sdo_req[3] = subindex;
            sdo_req[4..4 + data.len()].copy_from_slice(data);

            let sm1_len = self.mbx_exchange_into(slave_index, &sdo_req)?;
            if sm1_len < 16 {
                return Err(MasterError::Transport(
                    "truncated CoE SDO download reply".into(),
                ));
            }
            if self.mbx_rx_buf[8] == 0x80 {
                let abort = u32::from_le_bytes([
                    self.mbx_rx_buf[12],
                    self.mbx_rx_buf[13],
                    self.mbx_rx_buf[14],
                    self.mbx_rx_buf[15],
                ]);
                return Err(MasterError::Transport(format!(
                    "CoE SDO download abort 0x{abort:08X} at 0x{index:04X}:0x{subindex:02X}"
                )));
            }
            return Ok(());
        }

        let max_inline = sm0_len.saturating_sub(16);
        let inline_len = if data.len() <= max_inline {
            data.len()
        } else {
            // Segmented download: send initiate header (`0x21`, 8 bytes) then data segments
            0
        };

        let mut init_req = [0u8; MAX_MBX_LEN];
        init_req[0] = 0x21; // ccs=1, e=0, s=1
        init_req[1..3].copy_from_slice(&index.to_le_bytes());
        init_req[3] = subindex;
        init_req[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
        if inline_len > 0 {
            init_req[8..8 + inline_len].copy_from_slice(&data[..inline_len]);
        }

        let sm1_len = self.mbx_exchange_into(slave_index, &init_req[..8 + inline_len])?;
        if sm1_len < 16 {
            return Err(MasterError::Transport(
                "truncated CoE SDO download initiate reply".into(),
            ));
        }
        if self.mbx_rx_buf[8] == 0x80 {
            let abort = u32::from_le_bytes([
                self.mbx_rx_buf[12],
                self.mbx_rx_buf[13],
                self.mbx_rx_buf[14],
                self.mbx_rx_buf[15],
            ]);
            return Err(MasterError::Transport(format!(
                "CoE SDO download abort 0x{abort:08X} at 0x{index:04X}:0x{subindex:02X}"
            )));
        }

        if inline_len == data.len() {
            return Ok(());
        }

        // ETG.1000.6 Segmented SDO Download loop (`ccs = 0`)
        let max_seg_data = sm0_len.saturating_sub(9).max(7);
        let mut offset = 0usize;
        let mut toggle = 0u8;
        while offset < data.len() {
            let remaining = data.len() - offset;
            let chunk = remaining.min(max_seg_data);
            let is_last = offset + chunk == data.len();
            let wire_data_len = chunk.max(7);
            let unused = if chunk < 7 { (7 - chunk) as u8 } else { 0u8 };

            let mut seg_req = [0u8; MAX_MBX_LEN];
            seg_req[0] = (toggle << 4) | ((unused & 0x07) << 1) | u8::from(is_last);
            seg_req[1..1 + chunk].copy_from_slice(&data[offset..offset + chunk]);

            let seg_sm1 = self.mbx_exchange_into(slave_index, &seg_req[..1 + wire_data_len])?;
            if seg_sm1 < 10 {
                return Err(MasterError::Transport(
                    "truncated CoE SDO download segment reply".into(),
                ));
            }
            let resp_cmd = self.mbx_rx_buf[8];
            if resp_cmd == 0x80 {
                let abort = u32::from_le_bytes([
                    self.mbx_rx_buf[12],
                    self.mbx_rx_buf[13],
                    self.mbx_rx_buf[14],
                    self.mbx_rx_buf[15],
                ]);
                return Err(MasterError::Transport(format!(
                    "CoE SDO download segment abort 0x{abort:08X} at 0x{index:04X}:0x{subindex:02X}"
                )));
            }
            if ((resp_cmd >> 4) & 0x01) != toggle {
                return Err(MasterError::Transport(
                    "CoE SDO download segment toggle bit mismatch".into(),
                ));
            }

            offset += chunk;
            toggle ^= 1;
        }

        Ok(())
    }

    fn request_state(&mut self, slave_index: u16, state: EcatState) -> Result<(), MasterError> {
        let al_val = Self::to_al_u16(state);
        let target_addrs: Vec<u16> = self
            .slaves
            .iter()
            .filter(|s| slave_index == 0 || s.index == slave_index)
            .map(|s| s.station_addr)
            .collect();

        if slave_index == 0 {
            let bytes = al_val.to_le_bytes();
            self.datagram_raw(
                EcatCmd::Bwr,
                0x0000,
                esc_reg::AL_CONTROL,
                Some(&bytes),
                2,
                &mut [],
            )?;
        } else {
            for &addr in &target_addrs {
                self.fpwr(addr, esc_reg::AL_CONTROL, &al_val.to_le_bytes())?;
            }
        }

        let deadline = Instant::now() + Duration::from_millis(500);
        for &addr in &target_addrs {
            loop {
                let mut st_bytes = [0u8; 2];
                let wkc = self.fprd(addr, esc_reg::AL_STATUS, &mut st_bytes)?;
                if wkc > 0 {
                    let raw = u16::from_le_bytes(st_bytes);
                    if (raw & 0x0010) != 0 {
                        let mut code = [0u8; 2];
                        let _ = self.fprd(addr, esc_reg::AL_STATUS_CODE, &mut code);
                        let err_code = u16::from_le_bytes(code);
                        warn!(
                            station = format!("0x{addr:04X}"),
                            al_status = format!("0x{raw:04X}"),
                            al_status_code = format!("0x{err_code:04X}"),
                            "Slave reported AL error during state transition"
                        );
                        return Err(MasterError::Transport(format!(
                            "slave 0x{addr:04X} rejected state {state:?} (AL code 0x{err_code:04X})"
                        )));
                    }
                    if Self::from_al_u16(raw) == state {
                        break;
                    }
                }
                if Instant::now() >= deadline {
                    return Err(MasterError::Transport(format!(
                        "timeout waiting for slave 0x{addr:04X} to enter {state:?}"
                    )));
                }
                thread::sleep(Duration::from_millis(1));
            }
        }
        debug!(slave_index, ?state, "EtherCAT AL state transition complete");
        Ok(())
    }

    fn read_state(&mut self, slave_index: u16) -> Result<EcatState, MasterError> {
        let addr = self
            .slaves
            .iter()
            .find(|s| s.index == slave_index)
            .ok_or_else(|| MasterError::Transport("slave not found".into()))?
            .station_addr;
        let mut st_bytes = [0u8; 2];
        let wkc = self.fprd(addr, esc_reg::AL_STATUS, &mut st_bytes)?;
        if wkc == 0 {
            return Ok(EcatState::None);
        }
        Ok(Self::from_al_u16(u16::from_le_bytes(st_bytes)))
    }

    fn exchange(
        &mut self,
        outputs: &[Vec<u8>],
        inputs: &mut [Vec<u8>],
    ) -> Result<u16, MasterError> {
        let count = self.slaves.len();
        if count == 0 {
            return Ok(0);
        }

        // Zero-allocation multi-datagram batching: packs SM2 FPWR + SM3 FPRD for all slaves
        // into the minimum number of Ethernet II frames (typically 1 single frame per 1 kHz cycle).
        let dummy_spec = DatagramSpec {
            cmd: EcatCmd::Fprd,
            idx: 0,
            adp: 0,
            ado: 0,
            payload: None,
            payload_len: 0,
        };
        let dummy_meta = BatchOpMeta {
            slave_pos: 0,
            is_read: false,
            expected_idx: 0,
            read_len: 0,
        };

        let mut specs = [dummy_spec; MAX_BATCH_DATAGRAMS];
        let mut metas = [dummy_meta; MAX_BATCH_DATAGRAMS];
        let mut batch_len = 0usize;
        let mut batch_pdu_bytes = 0usize;
        let mut total_wkc = 0u16;

        for i in 0..count {
            let (addr, sm2_addr, sm2_len, sm3_addr, sm3_len) = {
                let s = &self.slaves[i];
                (s.station_addr, s.sm2_addr, s.sm2_len, s.sm3_addr, s.sm3_len)
            };

            // Queue SM2 RxPDO write (FPWR)
            if let Some(out) = outputs.get(i) {
                let len = out.len().min(usize::from(sm2_len));
                if len > 0 {
                    let dgram_bytes = ECAT_DGRAM_HEADER_LEN + len + ECAT_WKC_LEN;
                    if batch_len > 0
                        && (batch_len >= MAX_BATCH_DATAGRAMS
                            || batch_pdu_bytes + dgram_bytes > MAX_ECAT_PDU_LEN)
                    {
                        total_wkc = total_wkc.saturating_add(self.flush_cyclic_batch(
                            &specs[..batch_len],
                            &metas[..batch_len],
                            inputs,
                        )?);
                        batch_len = 0;
                        batch_pdu_bytes = 0;
                    }
                    let idx = self.next_idx();
                    specs[batch_len] = DatagramSpec {
                        cmd: EcatCmd::Fpwr,
                        idx,
                        adp: addr,
                        ado: sm2_addr,
                        payload: Some(&out[..len]),
                        payload_len: len,
                    };
                    metas[batch_len] = BatchOpMeta {
                        slave_pos: i,
                        is_read: false,
                        expected_idx: idx,
                        read_len: 0,
                    };
                    batch_len += 1;
                    batch_pdu_bytes += dgram_bytes;
                }
            }

            // Queue SM3 TxPDO read (FPRD)
            let read_len = inputs
                .get(i)
                .map_or(0, |inp| inp.len().min(usize::from(sm3_len)));
            if read_len > 0 {
                let dgram_bytes = ECAT_DGRAM_HEADER_LEN + read_len + ECAT_WKC_LEN;
                if batch_len > 0
                    && (batch_len >= MAX_BATCH_DATAGRAMS
                        || batch_pdu_bytes + dgram_bytes > MAX_ECAT_PDU_LEN)
                {
                    total_wkc = total_wkc.saturating_add(self.flush_cyclic_batch(
                        &specs[..batch_len],
                        &metas[..batch_len],
                        inputs,
                    )?);
                    batch_len = 0;
                    batch_pdu_bytes = 0;
                }
                let idx = self.next_idx();
                specs[batch_len] = DatagramSpec {
                    cmd: EcatCmd::Fprd,
                    idx,
                    adp: addr,
                    ado: sm3_addr,
                    payload: None,
                    payload_len: read_len,
                };
                metas[batch_len] = BatchOpMeta {
                    slave_pos: i,
                    is_read: true,
                    expected_idx: idx,
                    read_len,
                };
                batch_len += 1;
                batch_pdu_bytes += dgram_bytes;
            }
        }

        if batch_len > 0 {
            total_wkc = total_wkc.saturating_add(self.flush_cyclic_batch(
                &specs[..batch_len],
                &metas[..batch_len],
                inputs,
            )?);
        }

        Ok(total_wkc)
    }

    fn expected_wkc(&self) -> u16 {
        // 1 FPWR (SM2 RxPDO) + 1 FPRD (SM3 TxPDO) per slave = 2 per slave
        (self.slaves.len() as u16) * 2
    }
}

/// Real Linux `AF_PACKET` (`SOCK_RAW`, `ETH_P_ECAT = 0x88A4`) raw Ethernet link.
///
/// Requires `CAP_NET_RAW` (e.g. `sudo setcap 'cap_net_raw,cap_sys_nice,cap_ipc_lock+ep' ...`).
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
pub struct LinuxRawSocketLink {
    fd: libc::c_int,
    if_index: libc::c_int,
    src_mac: [u8; 6],
    interface: String,
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
impl LinuxRawSocketLink {
    /// Open and bind a Linux Layer-2 `AF_PACKET` raw socket on `interface` (e.g. `"enp2s0"`)
    /// with the default real-time receive timeout (`1.5 ms`).
    pub fn open(interface: &str) -> Result<Self, MasterError> {
        Self::open_with_timeout(interface, Duration::from_micros(DEFAULT_RECV_TIMEOUT_US))
    }

    /// Open and bind a Linux Layer-2 `AF_PACKET` raw socket with an explicit receive timeout.
    pub fn open_with_timeout(interface: &str, recv_timeout: Duration) -> Result<Self, MasterError> {
        use std::ffi::CString;

        let c_iface = CString::new(interface)
            .map_err(|_| MasterError::Transport("invalid interface name".into()))?;
        let if_index = unsafe { libc::if_nametoindex(c_iface.as_ptr()) } as libc::c_int;
        if if_index == 0 {
            return Err(MasterError::Transport(format!(
                "network interface '{interface}' not found"
            )));
        }

        let proto = ETH_P_ECAT.to_be() as libc::c_int;
        let fd = unsafe { libc::socket(libc::AF_PACKET, libc::SOCK_RAW, proto) };
        if fd < 0 {
            return Err(MasterError::Transport(format!(
                "failed to open AF_PACKET raw socket (need CAP_NET_RAW): {}",
                std::io::Error::last_os_error()
            )));
        }

        // Read interface MAC address via SIOCGIFHWADDR
        let mut ifr: libc::ifreq = unsafe { std::mem::zeroed() };
        let name_bytes = interface.as_bytes();
        let copy_len = name_bytes.len().min(libc::IFNAMSIZ - 1);
        for i in 0..copy_len {
            ifr.ifr_name[i] = name_bytes[i] as libc::c_char;
        }
        let mut src_mac = [0x02, 0x00, 0x00, 0x00, 0x00, 0x01];
        let ioctl_rc = unsafe { libc::ioctl(fd, libc::SIOCGIFHWADDR as _, &mut ifr) };
        if ioctl_rc == 0 {
            unsafe {
                for i in 0..6 {
                    src_mac[i] = ifr.ifr_ifru.ifru_hwaddr.sa_data[i] as u8;
                }
            }
        }

        // Bind socket strictly to this EtherCAT interface
        let mut sll: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
        sll.sll_family = libc::AF_PACKET as u16;
        sll.sll_protocol = ETH_P_ECAT.to_be();
        sll.sll_ifindex = if_index;
        let bind_rc = unsafe {
            libc::bind(
                fd,
                (&sll as *const libc::sockaddr_ll).cast::<libc::sockaddr>(),
                std::mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t,
            )
        };
        if bind_rc < 0 {
            let err = std::io::Error::last_os_error();
            unsafe { libc::close(fd) };
            return Err(MasterError::Transport(format!(
                "failed to bind AF_PACKET socket to '{interface}': {err}"
            )));
        }

        let clamped_us = recv_timeout.as_micros().clamp(200, 100_000) as libc::suseconds_t;
        let tv = libc::timeval {
            tv_sec: 0,
            tv_usec: clamped_us,
        };
        unsafe {
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_RCVTIMEO,
                (&tv as *const libc::timeval).cast(),
                std::mem::size_of::<libc::timeval>() as libc::socklen_t,
            );
        }

        info!(
            interface,
            if_index,
            recv_timeout_us = clamped_us,
            mac = format!(
                "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                src_mac[0], src_mac[1], src_mac[2], src_mac[3], src_mac[4], src_mac[5]
            ),
            "Opened Linux AF_PACKET raw EtherCAT socket"
        );

        Ok(Self {
            fd,
            if_index,
            src_mac,
            interface: interface.to_string(),
        })
    }
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
impl Drop for LinuxRawSocketLink {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.fd);
        }
    }
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
impl RawLink for LinuxRawSocketLink {
    fn src_mac(&self) -> [u8; 6] {
        self.src_mac
    }

    fn interface_name(&self) -> &str {
        &self.interface
    }

    fn drain_stale_frames(&mut self) {
        let mut discard = [0u8; 64];
        for _ in 0..16 {
            let n = unsafe {
                libc::recv(
                    self.fd,
                    discard.as_mut_ptr().cast(),
                    discard.len(),
                    libc::MSG_DONTWAIT,
                )
            };
            if n <= 0 {
                break;
            }
        }
    }

    fn send_and_recv(&mut self, tx_frame: &[u8], rx_buf: &mut [u8]) -> Result<usize, MasterError> {
        // Clear any late frame from a previously timed-out cycle before transmitting
        self.drain_stale_frames();

        let mut sll: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
        sll.sll_family = libc::AF_PACKET as u16;
        sll.sll_protocol = ETH_P_ECAT.to_be();
        sll.sll_ifindex = self.if_index;
        sll.sll_halen = 6;
        sll.sll_addr[..6].fill(0xFF);

        let sent = unsafe {
            libc::sendto(
                self.fd,
                tx_frame.as_ptr().cast(),
                tx_frame.len(),
                0,
                (&sll as *const libc::sockaddr_ll).cast::<libc::sockaddr>(),
                std::mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t,
            )
        };
        if sent < 0 || sent as usize != tx_frame.len() {
            return Err(MasterError::Transport(format!(
                "EtherCAT raw sendto failed on '{}': {}",
                self.interface,
                std::io::Error::last_os_error()
            )));
        }

        // Wait for returning EtherCAT frame (skip outgoing copy if kernel loops it back)
        for _ in 0..8 {
            let mut from: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
            let mut from_len = std::mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t;
            let n = unsafe {
                libc::recvfrom(
                    self.fd,
                    rx_buf.as_mut_ptr().cast(),
                    rx_buf.len(),
                    0,
                    (&mut from as *mut libc::sockaddr_ll).cast::<libc::sockaddr>(),
                    &mut from_len,
                )
            };
            if n < 0 {
                return Err(MasterError::Transport(format!(
                    "EtherCAT raw recvfrom timeout/error on '{}': {}",
                    self.interface,
                    std::io::Error::last_os_error()
                )));
            }
            if from.sll_pkttype == libc::PACKET_OUTGOING {
                continue;
            }
            return Ok(n as usize);
        }
        Err(MasterError::Transport(
            "no incoming EtherCAT frame received after retries".into(),
        ))
    }
}

/// Convenience helper opening a Linux `RawNicBackend<LinuxRawSocketLink>` for `interface`.
#[cfg(target_os = "linux")]
pub fn open_linux_raw_nic(
    interface: &str,
) -> Result<RawNicBackend<LinuxRawSocketLink>, MasterError> {
    let link = LinuxRawSocketLink::open(interface)?;
    Ok(RawNicBackend::new(link))
}

#[cfg(test)]
mod tests {
    use aim_ecat_protocol::config::TopologyConfig;
    use aim_ecat_protocol::pdo::{
        AIM_VENDOR_ID, AimModuleSpec, ArgTransferFrame, master_status, sdo, slave_status,
    };

    use super::*;
    use crate::master::EcatMaster;

    /// In-memory ETG.1000 Layer-2 slave wire responder testing single- and multi-datagram
    /// frame codecs, SII EEPROM reader, expedited + segmented CoE SDO server, AL ESM, and PDO loop.
    struct LoopbackWireSlave {
        sn: u32,
        spec: AimModuleSpec,
        station_addr: u16,
        al_state: u16,
        sii_word_addr: u16,
        sii_inject_error: bool,
        sm0_len: u16,
        sm1_len: u16,
        sm1_full: bool,
        mbx_in: [u8; 128],
        sdo_len: u16,
        arg_buf: Vec<u8>,
        rx_pdo: Vec<u8>,
        tx_pdo: Vec<u8>,
        ready: bool,
        // Segmented SDO test storage (index 0x9000:00)
        blob: Vec<u8>,
        dl_expected: usize,
        dl_toggle: u8,
        ul_offset: usize,
        ul_toggle: u8,
    }

    impl LoopbackWireSlave {
        fn new(sn: u32, spec: AimModuleSpec) -> Self {
            Self {
                sn,
                spec,
                station_addr: 0,
                al_state: 0x0001,
                sii_word_addr: 0,
                sii_inject_error: false,
                sm0_len: esc_reg::DEFAULT_SM0_LEN,
                sm1_len: esc_reg::DEFAULT_SM1_LEN,
                sm1_full: false,
                mbx_in: [0u8; 128],
                sdo_len: 0,
                arg_buf: Vec::new(),
                rx_pdo: vec![0u8; spec.rx_wire_len()],
                tx_pdo: vec![0u8; spec.tx_wire_len()],
                ready: false,
                blob: Vec::new(),
                dl_expected: 0,
                dl_toggle: 0,
                ul_offset: 0,
                ul_toggle: 0,
            }
        }

        fn handle_coe_req(&mut self, mbx_out: &[u8]) {
            let mbx_len = u16::from_le_bytes([mbx_out[0], mbx_out[1]]) as usize;
            let sdo_cmd = mbx_out[8];
            let ccs = (sdo_cmd >> 5) & 0x07;
            let index = u16::from_le_bytes([mbx_out[9], mbx_out[10]]);
            let subindex = mbx_out[11];
            self.mbx_in.fill(0);
            self.mbx_in[0..2].copy_from_slice(&10u16.to_le_bytes());
            self.mbx_in[5] = mbx_out[5];
            self.mbx_in[6..8].copy_from_slice(&(0x03u16 << 12).to_le_bytes());

            match ccs {
                // Download SDO Segment Request (ccs=0)
                0 => {
                    let toggle = (sdo_cmd >> 4) & 0x01;
                    let raw_len = mbx_len
                        .saturating_sub(3)
                        .min(mbx_out.len().saturating_sub(9));
                    let unused = if raw_len <= 7 {
                        ((sdo_cmd >> 1) & 0x07) as usize
                    } else {
                        0
                    };
                    let valid = raw_len.saturating_sub(unused);
                    if toggle != self.dl_toggle {
                        self.mbx_in[8] = 0x80;
                    } else {
                        self.blob.extend_from_slice(&mbx_out[9..9 + valid]);
                        self.mbx_in[8] = 0x20 | (toggle << 4);
                        self.dl_toggle ^= 1;
                    }
                }
                // Initiate SDO Download Request (ccs=1)
                1 => match (index, subindex) {
                    (sdo::INDEX_ARG_LEN, sdo::SUBINDEX_ARG_LEN) => {
                        self.sdo_len = u16::from_le_bytes([mbx_out[12], mbx_out[13]]);
                        self.arg_buf = vec![0u8; usize::from(self.sdo_len)];
                        self.mbx_in[8] = 0x60;
                        self.mbx_in[9..11].copy_from_slice(&index.to_le_bytes());
                        self.mbx_in[11] = subindex;
                    }
                    (0x9000, 0x00) => {
                        self.dl_expected = u32::from_le_bytes([
                            mbx_out[12],
                            mbx_out[13],
                            mbx_out[14],
                            mbx_out[15],
                        ]) as usize;
                        self.blob.clear();
                        let inline = mbx_len
                            .saturating_sub(10)
                            .min(mbx_out.len().saturating_sub(16));
                        if inline > 0 {
                            self.blob.extend_from_slice(&mbx_out[16..16 + inline]);
                        }
                        self.dl_toggle = 0;
                        self.mbx_in[8] = 0x60;
                        self.mbx_in[9..11].copy_from_slice(&index.to_le_bytes());
                        self.mbx_in[11] = subindex;
                    }
                    _ => {
                        self.mbx_in[8] = 0x80;
                        self.mbx_in[9..11].copy_from_slice(&index.to_le_bytes());
                        self.mbx_in[11] = subindex;
                    }
                },
                // Initiate SDO Upload Request (ccs=2)
                2 => match (index, subindex) {
                    (sdo::INDEX_IDENTITY, sdo::SUBINDEX_SERIAL_NUMBER) => {
                        self.mbx_in[8] = 0x43;
                        self.mbx_in[9..11].copy_from_slice(&index.to_le_bytes());
                        self.mbx_in[11] = subindex;
                        self.mbx_in[12..16].copy_from_slice(&self.sn.to_le_bytes());
                    }
                    (sdo::INDEX_SW_VERSION, sdo::SUBINDEX_SW_VERSION) => {
                        self.mbx_in[8] = 0x47; // 3 bytes
                        self.mbx_in[9..11].copy_from_slice(&index.to_le_bytes());
                        self.mbx_in[11] = subindex;
                        self.mbx_in[12..15].copy_from_slice(b"008");
                    }
                    (0x9000, 0x00) => {
                        // Respond with non-expedited initiate (0 inline bytes, segmented follow-up)
                        self.ul_offset = 0;
                        self.ul_toggle = 0;
                        self.mbx_in[0..2].copy_from_slice(&10u16.to_le_bytes());
                        self.mbx_in[8] = 0x41; // scs=2, e=0, s=1
                        self.mbx_in[9..11].copy_from_slice(&index.to_le_bytes());
                        self.mbx_in[11] = subindex;
                        self.mbx_in[12..16]
                            .copy_from_slice(&(self.blob.len() as u32).to_le_bytes());
                    }
                    _ => {
                        self.mbx_in[8] = 0x80;
                        self.mbx_in[9..11].copy_from_slice(&index.to_le_bytes());
                        self.mbx_in[11] = subindex;
                    }
                },
                // Upload SDO Segment Request (ccs=3)
                3 => {
                    let toggle = (sdo_cmd >> 4) & 0x01;
                    if toggle != self.ul_toggle {
                        self.mbx_in[8] = 0x80;
                    } else {
                        let max_seg = usize::from(self.sm1_len).saturating_sub(9).max(7);
                        let rem = self.blob.len().saturating_sub(self.ul_offset);
                        let chunk = rem.min(max_seg);
                        let is_last = self.ul_offset + chunk >= self.blob.len();
                        let wire_data_len = chunk.max(7);
                        let unused = if chunk < 7 { (7 - chunk) as u8 } else { 0 };
                        self.mbx_in[0..2]
                            .copy_from_slice(&((3 + wire_data_len) as u16).to_le_bytes());
                        self.mbx_in[8] = (toggle << 4) | ((unused & 0x07) << 1) | u8::from(is_last);
                        self.mbx_in[9..9 + chunk]
                            .copy_from_slice(&self.blob[self.ul_offset..self.ul_offset + chunk]);
                        self.ul_offset += chunk;
                        self.ul_toggle ^= 1;
                    }
                }
                _ => {
                    self.mbx_in[8] = 0x80;
                }
            }
            self.sm1_full = true;
        }

        fn process_pdo(&mut self) {
            let m_st = self.rx_pdo[0];
            if m_st == master_status::SENDING_ARGUMENTS {
                if let Ok(frame) = ArgTransferFrame::decode(&self.rx_pdo[1..]) {
                    let pos = usize::from(frame.index.saturating_sub(1));
                    if pos < self.arg_buf.len() {
                        self.arg_buf[pos] = frame.value;
                    }
                    let _ = frame.encode(&mut self.tx_pdo[1..]);
                    if usize::from(frame.index) >= self.arg_buf.len() {
                        self.tx_pdo[0] = slave_status::READY;
                    } else {
                        self.tx_pdo[0] = slave_status::INITIALIZING;
                    }
                }
            } else if m_st == master_status::READY && !self.ready {
                self.ready = true;
                self.tx_pdo[0] = slave_status::CONFIRM_READY;
            } else if self.ready {
                self.tx_pdo[0] = m_st;
            }
        }
    }

    struct LoopbackEscLink {
        slaves: Vec<LoopbackWireSlave>,
        frames_sent: usize,
    }

    impl LoopbackEscLink {
        fn single(slave: LoopbackWireSlave) -> Self {
            Self {
                slaves: vec![slave],
                frames_sent: 0,
            }
        }

        fn multi(slaves: Vec<LoopbackWireSlave>) -> Self {
            Self {
                slaves,
                frames_sent: 0,
            }
        }
    }

    impl RawLink for LoopbackEscLink {
        fn src_mac(&self) -> [u8; 6] {
            [0x02, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE]
        }

        fn interface_name(&self) -> &str {
            "loopback-ecat0"
        }

        fn send_and_recv(
            &mut self,
            tx_frame: &[u8],
            rx_buf: &mut [u8],
        ) -> Result<usize, MasterError> {
            self.frames_sent += 1;
            rx_buf[..tx_frame.len()].copy_from_slice(tx_frame);

            let ecat_hdr = u16::from_le_bytes([tx_frame[14], tx_frame[15]]);
            let pdu_len = (ecat_hdr & 0x07FF) as usize;
            let pdu_end = ETH_HEADER_LEN + ECAT_FRAME_HEADER_LEN + pdu_len;

            let mut off = ETH_HEADER_LEN + ECAT_FRAME_HEADER_LEN;
            while off + ECAT_DGRAM_HEADER_LEN + ECAT_WKC_LEN <= pdu_end {
                let cmd = tx_frame[off];
                let adp = u16::from_le_bytes([tx_frame[off + 2], tx_frame[off + 3]]);
                let ado = u16::from_le_bytes([tx_frame[off + 4], tx_frame[off + 5]]);
                let len_flags = u16::from_le_bytes([tx_frame[off + 6], tx_frame[off + 7]]);
                let data_len = (len_flags & 0x07FF) as usize;
                let more = (len_flags & 0x8000) != 0;
                let data_off = off + ECAT_DGRAM_HEADER_LEN;
                let wkc_off = data_off + data_len;
                let payload = &tx_frame[data_off..wkc_off];
                let mut wkc = 0u16;

                match cmd {
                    x if x == EcatCmd::Brd as u8 => {
                        if ado == esc_reg::TYPE && !self.slaves.is_empty() {
                            rx_buf[data_off] = 0x11;
                            wkc = self.slaves.len() as u16;
                        }
                    }
                    x if x == EcatCmd::Apwr as u8 => {
                        let pos = (0u16.wrapping_sub(adp)) as usize;
                        if let Some(sl) = self.slaves.get_mut(pos)
                            && ado == esc_reg::STATION_ADDR
                            && data_len >= 2
                        {
                            sl.station_addr = u16::from_le_bytes([payload[0], payload[1]]);
                            wkc = 1;
                        }
                    }
                    x if x == EcatCmd::Bwr as u8 => {
                        if ado == esc_reg::AL_CONTROL && data_len >= 2 {
                            let st = u16::from_le_bytes([payload[0], payload[1]]);
                            for sl in &mut self.slaves {
                                sl.al_state = st;
                                wkc += 1;
                            }
                        }
                    }
                    x if x == EcatCmd::Fpwr as u8 => {
                        if let Some(sl) = self.slaves.iter_mut().find(|s| s.station_addr == adp) {
                            match ado {
                                esc_reg::SII_CONTROL_STATUS if data_len >= 4 => {
                                    sl.sii_word_addr = u16::from_le_bytes([payload[2], payload[3]]);
                                    wkc = 1;
                                }
                                esc_reg::AL_CONTROL if data_len >= 2 => {
                                    sl.al_state = u16::from_le_bytes([payload[0], payload[1]]);
                                    wkc = 1;
                                }
                                esc_reg::SM0_BASE
                                | esc_reg::SM1_BASE
                                | esc_reg::SM2_BASE
                                | esc_reg::SM3_BASE => {
                                    wkc = 1;
                                }
                                esc_reg::DEFAULT_SM0_ADDR => {
                                    sl.handle_coe_req(payload);
                                    wkc = 1;
                                }
                                esc_reg::DEFAULT_SM2_ADDR => {
                                    let n = data_len.min(sl.rx_pdo.len());
                                    sl.rx_pdo[..n].copy_from_slice(&payload[..n]);
                                    sl.process_pdo();
                                    wkc = 1;
                                }
                                _ => {}
                            }
                        }
                    }
                    x if x == EcatCmd::Fprd as u8 => {
                        if let Some(sl) = self.slaves.iter_mut().find(|s| s.station_addr == adp) {
                            match ado {
                                esc_reg::SII_CONTROL_STATUS => {
                                    let st = if sl.sii_inject_error { 0x2000u16 } else { 0u16 };
                                    rx_buf[data_off..data_off + 2]
                                        .copy_from_slice(&st.to_le_bytes());
                                    wkc = 1;
                                }
                                esc_reg::SII_DATA if data_len >= 4 => {
                                    let val = match sl.sii_word_addr {
                                        0x0008 => AIM_VENDOR_ID,
                                        0x000A => sl.spec.product_code,
                                        0x0018 => {
                                            u32::from(esc_reg::DEFAULT_SM0_ADDR)
                                                | (u32::from(sl.sm0_len) << 16)
                                        }
                                        0x001A => {
                                            u32::from(esc_reg::DEFAULT_SM1_ADDR)
                                                | (u32::from(sl.sm1_len) << 16)
                                        }
                                        _ => 0,
                                    };
                                    rx_buf[data_off..data_off + 4]
                                        .copy_from_slice(&val.to_le_bytes());
                                    wkc = 1;
                                }
                                esc_reg::AL_STATUS if data_len >= 2 => {
                                    rx_buf[data_off..data_off + 2]
                                        .copy_from_slice(&sl.al_state.to_le_bytes());
                                    wkc = 1;
                                }
                                esc_reg::SM1_STATUS => {
                                    rx_buf[data_off] = if sl.sm1_full { 0x08 } else { 0x00 };
                                    wkc = 1;
                                }
                                esc_reg::DEFAULT_SM1_ADDR => {
                                    let n = data_len.min(sl.mbx_in.len());
                                    rx_buf[data_off..data_off + n].copy_from_slice(&sl.mbx_in[..n]);
                                    sl.sm1_full = false;
                                    wkc = 1;
                                }
                                esc_reg::DEFAULT_SM3_ADDR => {
                                    let n = data_len.min(sl.tx_pdo.len());
                                    rx_buf[data_off..data_off + n].copy_from_slice(&sl.tx_pdo[..n]);
                                    wkc = 1;
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }

                rx_buf[wkc_off..wkc_off + 2].copy_from_slice(&wkc.to_le_bytes());
                off = wkc_off + ECAT_WKC_LEN;
                if !more {
                    break;
                }
            }

            Ok(tx_frame.len())
        }
    }

    #[test]
    fn raw_nic_backend_full_etg1000_handshake_and_cyclic_op() {
        let yaml = include_str!("../../../configs/topology/ax58100_bench.yaml");
        let topo = TopologyConfig::from_yaml_str(yaml).unwrap();
        let expected_args = topo.slaves[0].compile_arg_buf().unwrap();

        let link = LoopbackEscLink::single(LoopbackWireSlave::new(
            4587574,
            AimModuleSpec::H750_UNIVERSAL,
        ));
        let backend = RawNicBackend::new(link);
        let mut master = EcatMaster::new(topo, backend);

        master.start().unwrap();
        assert_eq!(master.state(), EcatState::Op);

        let cycles = master.wait_until_ready(300).unwrap();
        assert!(cycles >= expected_args.len());
        assert!(master.all_slaves_ready());
        assert_eq!(master.last_wkc(), master.expected_wkc());
        assert_eq!(master.backend().link().slaves[0].arg_buf, expected_args);

        let frames_before = master.backend().link().frames_sent;
        for _ in 0..10 {
            master.kick_watchdog();
            master.step().unwrap();
        }
        // Single-frame multi-datagram batching sends exactly 1 Ethernet frame per cycle!
        assert_eq!(master.backend().link().frames_sent - frames_before, 10);
        assert!(master.slaves()[0].latency_stats().samples() > 0);

        master.shutdown().unwrap();
        assert_eq!(master.state(), EcatState::Init);
    }

    #[test]
    fn multi_slave_exchange_packs_into_single_ethernet_frame() {
        let topo = TopologyConfig::from_yaml_str(include_str!(
            "../../../configs/topology/ax58100_bench.yaml"
        ))
        .unwrap();
        let link = LoopbackEscLink::multi(vec![
            LoopbackWireSlave::new(1001, AimModuleSpec::H750_UNIVERSAL),
            LoopbackWireSlave::new(1002, AimModuleSpec::H750_UNIVERSAL_LARGE_PDO),
        ]);
        let mut backend = RawNicBackend::new(link);
        let discovered = backend.scan(&topo).unwrap();
        assert_eq!(discovered.len(), 2);

        let outputs = vec![vec![0xAAu8; 81], vec![0x55u8; 81]];
        let mut inputs = vec![vec![0u8; 81], vec![0u8; 113]];

        let frames_before = backend.link().frames_sent;
        let wkc = backend.exchange(&outputs, &mut inputs).unwrap();
        assert_eq!(wkc, 4);
        // Both slaves' SM2 FPWR + SM3 FPRD (4 datagrams total) fit in 1 single Ethernet II frame
        assert_eq!(backend.link().frames_sent - frames_before, 1);
        assert_eq!(backend.link().slaves[0].rx_pdo[0], 0xAA);
        assert_eq!(backend.link().slaves[1].rx_pdo[0], 0x55);
    }

    #[test]
    fn segmented_sdo_download_and_upload_roundtrip() {
        let topo = TopologyConfig::from_yaml_str(include_str!(
            "../../../configs/topology/ax58100_bench.yaml"
        ))
        .unwrap();
        let mut slave = LoopbackWireSlave::new(4587574, AimModuleSpec::H750_UNIVERSAL);
        slave.sm0_len = 64;
        slave.sm1_len = 64;

        let mut backend = RawNicBackend::new(LoopbackEscLink::single(slave));
        backend.scan(&topo).unwrap();

        let payload: Vec<u8> = (0u8..220)
            .map(|i| i.wrapping_mul(7).wrapping_add(3))
            .collect();
        backend.sdo_write(1, 0x9000, 0x00, &payload).unwrap();
        assert_eq!(backend.link().slaves[0].blob, payload);

        let mut read_back = vec![0u8; 256];
        let n = backend.sdo_read(1, 0x9000, 0x00, &mut read_back).unwrap();
        assert_eq!(n, payload.len());
        assert_eq!(&read_back[..n], payload.as_slice());

        // Caller buffer smaller than SDO object MUST fail instead of silently truncating
        let mut too_small = [0u8; 32];
        assert!(backend.sdo_read(1, 0x9000, 0x00, &mut too_small).is_err());
    }

    #[test]
    fn sii_eeprom_error_status_is_rejected() {
        let topo = TopologyConfig::from_yaml_str(include_str!(
            "../../../configs/topology/ax58100_bench.yaml"
        ))
        .unwrap();
        let mut slave = LoopbackWireSlave::new(4587574, AimModuleSpec::H750_UNIVERSAL);
        slave.sii_inject_error = true;
        let mut backend = RawNicBackend::new(LoopbackEscLink::single(slave));
        assert!(backend.scan(&topo).is_err());
    }
}
