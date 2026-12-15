//! Pure-Rust ETG.1000 Layer-2 EtherCAT Master Transport (`RawNicBackend`).
//!
//! Implements standard EtherCAT Ethernet II (`EtherType = 0x88A4`) datagram framing,
//! bus enumeration (`BRD` / `APWR`), SII EEPROM identity discovery (`0x0502..0x050B`),
//! SyncManager SM0..SM3 configuration, CoE Mailbox SDO Upload/Download, AL state
//! transitions (`INIT -> PRE-OP -> SAFE-OP -> OP`), and cyclic SM2/SM3 PDO exchange.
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
/// Ethernet II header length (6B dst + 6B src + 2B ethertype).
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
}

/// Low-level Layer-2 Ethernet frame link (`send_and_recv` of raw `0x88A4` frames).
pub trait RawLink: Send {
    /// Local source MAC address placed into Ethernet II headers.
    fn src_mac(&self) -> [u8; 6];

    /// Interface display name (e.g., `enp2s0`).
    fn interface_name(&self) -> &str;

    /// Transmit one raw Ethernet II EtherCAT frame and receive the returning frame.
    fn send_and_recv(&mut self, tx_frame: &[u8], rx_buf: &mut [u8]) -> Result<usize, MasterError>;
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
    let dgram_len = ECAT_DGRAM_HEADER_LEN + payload.len() + ECAT_WKC_LEN;
    let raw_len = ETH_HEADER_LEN + ECAT_FRAME_HEADER_LEN + dgram_len;
    let total_len = raw_len.max(MIN_ETH_FRAME_LEN);
    if total_len > out_buf.len() || dgram_len > 0x07FF {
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

    // EtherCAT frame header: bits[10:0] = length, bits[15:12] = 0x1 (EtherCAT PDU)
    let ecat_hdr = ((dgram_len as u16) & 0x07FF) | (0x1 << 12);
    out_buf[14..16].copy_from_slice(&ecat_hdr.to_le_bytes());

    // Datagram header
    let d = 16;
    out_buf[d] = cmd as u8;
    out_buf[d + 1] = idx;
    out_buf[d + 2..d + 4].copy_from_slice(&adp.to_le_bytes());
    out_buf[d + 4..d + 6].copy_from_slice(&ado.to_le_bytes());
    let len_flags = (payload.len() as u16) & 0x07FF; // C=0, M=0
    out_buf[d + 6..d + 8].copy_from_slice(&len_flags.to_le_bytes());
    out_buf[d + 8..d + 10].copy_from_slice(&0u16.to_le_bytes()); // IRQ
    out_buf[d + 10..d + 10 + payload.len()].copy_from_slice(payload);
    // WKC starts at 0
    out_buf[d + 10 + payload.len()..d + 12 + payload.len()].copy_from_slice(&0u16.to_le_bytes());

    Ok(total_len)
}

/// Decoded single-datagram reply parsed from a returned Ethernet II EtherCAT frame.
#[derive(Debug, Clone)]
pub struct DecodedDatagram<'a> {
    pub cmd: u8,
    pub idx: u8,
    pub adp: u16,
    pub ado: u16,
    pub payload: &'a [u8],
    pub wkc: u16,
}

/// Decode a single-datagram Ethernet II EtherCAT (`0x88A4`) frame.
pub fn decode_single_datagram_frame(frame: &[u8]) -> Result<DecodedDatagram<'_>, MasterError> {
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
    let d = 16;
    let cmd = frame[d];
    let idx = frame[d + 1];
    let adp = u16::from_le_bytes([frame[d + 2], frame[d + 3]]);
    let ado = u16::from_le_bytes([frame[d + 4], frame[d + 5]]);
    let data_len = (u16::from_le_bytes([frame[d + 6], frame[d + 7]]) & 0x07FF) as usize;
    let wkc_off = d + 10 + data_len;
    if wkc_off + 2 > frame.len() {
        return Err(MasterError::Transport(
            "EtherCAT datagram payload truncated".into(),
        ));
    }
    let wkc = u16::from_le_bytes([frame[wkc_off], frame[wkc_off + 1]]);
    Ok(DecodedDatagram {
        cmd,
        idx,
        adp,
        ado,
        payload: &frame[d + 10..wkc_off],
        wkc,
    })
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

/// Real ETG.1000 EtherCAT Master transport backend operating over a Layer-2 [`RawLink`].
pub struct RawNicBackend<L: RawLink> {
    link: L,
    slaves: Vec<ConfiguredSlave>,
    tx_idx: u8,
    tx_buf: [u8; MAX_ETH_FRAME_LEN],
    rx_buf: [u8; MAX_ETH_FRAME_LEN],
}

impl<L: RawLink> RawNicBackend<L> {
    pub fn new(link: L) -> Self {
        Self {
            link,
            slaves: Vec::new(),
            tx_idx: 1,
            tx_buf: [0u8; MAX_ETH_FRAME_LEN],
            rx_buf: [0u8; MAX_ETH_FRAME_LEN],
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

    /// Execute one raw EtherCAT datagram roundtrip (`tx -> rx`), returning `(wkc, rx_payload)`.
    fn datagram(
        &mut self,
        cmd: EcatCmd,
        adp: u16,
        ado: u16,
        tx_payload: &[u8],
        rx_out: &mut [u8],
    ) -> Result<u16, MasterError> {
        let idx = self.next_idx();
        let src_mac = self.link.src_mac();
        let tx_len = encode_single_datagram_frame(
            src_mac,
            cmd,
            idx,
            adp,
            ado,
            tx_payload,
            &mut self.tx_buf,
        )?;
        let rx_len = self
            .link
            .send_and_recv(&self.tx_buf[..tx_len], &mut self.rx_buf)?;
        let decoded = decode_single_datagram_frame(&self.rx_buf[..rx_len])?;
        if decoded.idx != idx {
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
        let mut sink = [0u8; 8];
        self.datagram(EcatCmd::Apwr, auto_inc_addr, reg, data, &mut sink)
    }

    fn fprd(&mut self, station_addr: u16, reg: u16, out: &mut [u8]) -> Result<u16, MasterError> {
        let zeros = vec![0u8; out.len()];
        self.datagram(EcatCmd::Fprd, station_addr, reg, &zeros, out)
    }

    fn fpwr(&mut self, station_addr: u16, reg: u16, data: &[u8]) -> Result<u16, MasterError> {
        let mut sink = vec![0u8; data.len()];
        self.datagram(EcatCmd::Fpwr, station_addr, reg, data, &mut sink)
    }

    /// Read a 32-bit word pair from slave SII EEPROM at word address `word_addr` via ESC `0x0502..0x050B`.
    fn read_sii_u32(&mut self, station_addr: u16, word_addr: u16) -> Result<u32, MasterError> {
        // Trigger SII Read command (0x0100 in 0x0502, word_addr in 0x0504)
        let mut req = [0u8; 6];
        req[0..2].copy_from_slice(&0x0100u16.to_le_bytes());
        req[2..4].copy_from_slice(&word_addr.to_le_bytes());
        req[4..6].copy_from_slice(&0u16.to_le_bytes());
        self.fpwr(station_addr, esc_reg::SII_CONTROL_STATUS, &req)?;

        let deadline = Instant::now() + Duration::from_millis(50);
        loop {
            let mut status = [0u8; 2];
            self.fprd(station_addr, esc_reg::SII_CONTROL_STATUS, &mut status)?;
            let st = u16::from_le_bytes(status);
            if (st & 0x8000) == 0 {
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
        self.fprd(station_addr, esc_reg::SII_DATA, &mut data)?;
        Ok(u32::from_le_bytes(data))
    }

    fn configure_sync_managers(&mut self, slave: &ConfiguredSlave) -> Result<(), MasterError> {
        let make_sm = |start: u16, len: u16, ctrl: u8, activate: u8| -> [u8; 8] {
            let a = start.to_le_bytes();
            let l = len.to_le_bytes();
            [a[0], a[1], l[0], l[1], ctrl, 0x00, activate, 0x00]
        };
        let sm0 = make_sm(slave.sm0_addr, slave.sm0_len, 0x26, 0x01);
        let sm1 = make_sm(slave.sm1_addr, slave.sm1_len, 0x22, 0x01);
        let sm2 = make_sm(slave.sm2_addr, slave.sm2_len, 0x64, 0x01);
        let sm3 = make_sm(slave.sm3_addr, slave.sm3_len, 0x20, 0x01);

        self.fpwr(slave.station_addr, esc_reg::SM0_BASE, &sm0)?;
        self.fpwr(slave.station_addr, esc_reg::SM1_BASE, &sm1)?;
        self.fpwr(slave.station_addr, esc_reg::SM2_BASE, &sm2)?;
        self.fpwr(slave.station_addr, esc_reg::SM3_BASE, &sm3)?;
        Ok(())
    }

    fn find_slave_mut(&mut self, slave_index: u16) -> Result<&mut ConfiguredSlave, MasterError> {
        self.slaves
            .iter_mut()
            .find(|s| s.index == slave_index)
            .ok_or_else(|| {
                MasterError::Transport(format!("slave index {slave_index} not configured"))
            })
    }

    fn mbx_exchange(
        &mut self,
        slave_index: u16,
        sdo_req: &[u8],
    ) -> Result<Vec<u8>, MasterError> {
        let (station_addr, sm0_addr, sm0_len, sm1_addr, sm1_len, cnt) = {
            let s = self.find_slave_mut(slave_index)?;
            s.mbx_counter = (s.mbx_counter % 7) + 1;
            (
                s.station_addr,
                s.sm0_addr,
                usize::from(s.sm0_len),
                s.sm1_addr,
                usize::from(s.sm1_len),
                s.mbx_counter,
            )
        };

        let total_frame = 6 + 2 + sdo_req.len();
        if total_frame > sm0_len {
            return Err(MasterError::Transport(
                "CoE SDO request exceeds SM0 mailbox length".into(),
            ));
        }

        let mut mbx_out = vec![0u8; sm0_len];
        let coe_len = (2 + sdo_req.len()) as u16;
        mbx_out[0..2].copy_from_slice(&coe_len.to_le_bytes());
        mbx_out[2..4].copy_from_slice(&0u16.to_le_bytes());
        mbx_out[4] = 0;
        mbx_out[5] = 0x03 | ((cnt & 0x07) << 4); // CoE protocol + counter
        mbx_out[6..8].copy_from_slice(&(0x02u16 << 12).to_le_bytes()); // SDO Request
        mbx_out[8..8 + sdo_req.len()].copy_from_slice(sdo_req);

        let wkc = self.fpwr(station_addr, sm0_addr, &mbx_out)?;
        if wkc == 0 {
            return Err(MasterError::Transport(format!(
                "SM0 mailbox write failed (WKC=0) on slave {slave_index}"
            )));
        }

        // Poll SM1 status (`0x080D` bit 3 = Mailbox Full) until reply arrives
        let deadline = Instant::now() + Duration::from_millis(200);
        loop {
            let mut sm1_st = [0u8; 1];
            self.fprd(station_addr, esc_reg::SM1_STATUS, &mut sm1_st)?;
            if (sm1_st[0] & 0x08) != 0 {
                break;
            }
            if Instant::now() >= deadline {
                return Err(MasterError::Transport(format!(
                    "CoE SDO mailbox reply timeout on slave {slave_index}"
                )));
            }
            thread::sleep(Duration::from_micros(250));
        }

        let mut mbx_in = vec![0u8; sm1_len];
        let rwkc = self.fprd(station_addr, sm1_addr, &mut mbx_in)?;
        if rwkc == 0 {
            return Err(MasterError::Transport(format!(
                "SM1 mailbox read failed (WKC=0) on slave {slave_index}"
            )));
        }
        Ok(mbx_in)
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
        let slave_count = self.datagram(EcatCmd::Brd, 0x0000, esc_reg::TYPE, &[0u8], &mut type_byte)?;
        if slave_count == 0 {
            return Ok(Vec::new());
        }

        let mut discovered = Vec::with_capacity(usize::from(slave_count));
        for pos in 0..slave_count {
            let slave_index = pos + 1;
            let auto_inc_addr = 0u16.wrapping_sub(pos);
            let station_addr = 0x1000u16 + slave_index;

            // Assign configured station address
            self.apwr(auto_inc_addr, esc_reg::STATION_ADDR, &station_addr.to_le_bytes())?;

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

        let mbx_in = self.mbx_exchange(slave_index, &sdo_req)?;
        if mbx_in.len() < 16 {
            return Err(MasterError::Transport("truncated CoE SDO upload reply".into()));
        }
        let sdo_cmd = mbx_in[8];
        if sdo_cmd == 0x80 {
            let abort = u32::from_le_bytes([mbx_in[12], mbx_in[13], mbx_in[14], mbx_in[15]]);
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
            let data_len = 4usize.saturating_sub(unused).min(buf.len());
            buf[..data_len].copy_from_slice(&mbx_in[12..12 + data_len]);
            Ok(data_len)
        } else {
            let total_len =
                u32::from_le_bytes([mbx_in[12], mbx_in[13], mbx_in[14], mbx_in[15]]) as usize;
            let avail = mbx_in.len().saturating_sub(16);
            let data_len = total_len.min(avail).min(buf.len());
            buf[..data_len].copy_from_slice(&mbx_in[16..16 + data_len]);
            Ok(data_len)
        }
    }

    fn sdo_write(
        &mut self,
        slave_index: u16,
        index: u16,
        subindex: u8,
        data: &[u8],
    ) -> Result<(), MasterError> {
        let mut sdo_req = Vec::with_capacity(8 + data.len());
        if data.len() <= 4 {
            let unused = (4 - data.len()) as u8;
            // ccs=1 (0x20) | n=(unused<<2) | e=1 (0x02) | s=1 (0x01)
            sdo_req.push(0x23 | (unused << 2));
            sdo_req.extend_from_slice(&index.to_le_bytes());
            sdo_req.push(subindex);
            let mut pad = [0u8; 4];
            pad[..data.len()].copy_from_slice(data);
            sdo_req.extend_from_slice(&pad);
        } else {
            // Normal single-mailbox download
            sdo_req.push(0x21);
            sdo_req.extend_from_slice(&index.to_le_bytes());
            sdo_req.push(subindex);
            sdo_req.extend_from_slice(&(data.len() as u32).to_le_bytes());
            sdo_req.extend_from_slice(data);
        }

        let mbx_in = self.mbx_exchange(slave_index, &sdo_req)?;
        if mbx_in.len() < 16 {
            return Err(MasterError::Transport("truncated CoE SDO download reply".into()));
        }
        if mbx_in[8] == 0x80 {
            let abort = u32::from_le_bytes([mbx_in[12], mbx_in[13], mbx_in[14], mbx_in[15]]);
            return Err(MasterError::Transport(format!(
                "CoE SDO download abort 0x{abort:08X} at 0x{index:04X}:0x{subindex:02X}"
            )));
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
            let mut sink = [0u8; 2];
            self.datagram(
                EcatCmd::Bwr,
                0x0000,
                esc_reg::AL_CONTROL,
                &al_val.to_le_bytes(),
                &mut sink,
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
        let mut total_wkc = 0u16;
        let count = self.slaves.len();
        for i in 0..count {
            let (addr, sm2_addr, sm2_len, sm3_addr, sm3_len) = {
                let s = &self.slaves[i];
                (s.station_addr, s.sm2_addr, s.sm2_len, s.sm3_addr, s.sm3_len)
            };

            if let Some(out) = outputs.get(i) {
                let len = out.len().min(usize::from(sm2_len));
                if len > 0 {
                    total_wkc = total_wkc.saturating_add(self.fpwr(addr, sm2_addr, &out[..len])?);
                }
            }
            if let Some(inp) = inputs.get_mut(i) {
                let len = inp.len().min(usize::from(sm3_len));
                if len > 0 {
                    total_wkc =
                        total_wkc.saturating_add(self.fprd(addr, sm3_addr, &mut inp[..len])?);
                }
            }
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
    /// Open and bind a Linux Layer-2 `AF_PACKET` raw socket on `interface` (e.g. `"enp2s0"`).
    pub fn open(interface: &str) -> Result<Self, MasterError> {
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

        // 10 ms receive timeout so disconnected cables never hang the master thread
        let tv = libc::timeval {
            tv_sec: 0,
            tv_usec: 10_000,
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

    fn send_and_recv(&mut self, tx_frame: &[u8], rx_buf: &mut [u8]) -> Result<usize, MasterError> {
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
    use aim_ecat_protocol::pdo::{AIM_VENDOR_ID, AimModuleSpec, ArgTransferFrame, master_status, sdo, slave_status};

    use super::*;
    use crate::master::EcatMaster;

    /// In-memory ETG.1000 Layer-2 slave wire responder testing the ENTIRE `RawNicBackend`
    /// frame codec, SII EEPROM reader, CoE Mailbox SDO server, AL state machine, and PDO loop.
    struct LoopbackWireSlave {
        sn: u32,
        spec: AimModuleSpec,
        station_addr: u16,
        al_state: u16,
        sii_word_addr: u16,
        sm1_full: bool,
        mbx_in: [u8; 128],
        sdo_len: u16,
        arg_buf: Vec<u8>,
        rx_pdo: Vec<u8>,
        tx_pdo: Vec<u8>,
        ready: bool,
    }

    impl LoopbackWireSlave {
        fn new(sn: u32, spec: AimModuleSpec) -> Self {
            Self {
                sn,
                spec,
                station_addr: 0,
                al_state: 0x0001,
                sii_word_addr: 0,
                sm1_full: false,
                mbx_in: [0u8; 128],
                sdo_len: 0,
                arg_buf: Vec::new(),
                rx_pdo: vec![0u8; spec.rx_wire_len()],
                tx_pdo: vec![0u8; spec.tx_wire_len()],
                ready: false,
            }
        }

        fn handle_coe_req(&mut self, mbx_out: &[u8]) {
            let sdo_cmd = mbx_out[8];
            let ccs = (sdo_cmd >> 5) & 0x07;
            let index = u16::from_le_bytes([mbx_out[9], mbx_out[10]]);
            let subindex = mbx_out[11];
            self.mbx_in.fill(0);
            self.mbx_in[0..2].copy_from_slice(&10u16.to_le_bytes());
            self.mbx_in[5] = mbx_out[5];
            self.mbx_in[6..8].copy_from_slice(&(0x03u16 << 12).to_le_bytes());

            match (ccs, index, subindex) {
                (2, sdo::INDEX_IDENTITY, sdo::SUBINDEX_SERIAL_NUMBER) => {
                    self.mbx_in[8] = 0x43;
                    self.mbx_in[9..11].copy_from_slice(&index.to_le_bytes());
                    self.mbx_in[11] = subindex;
                    self.mbx_in[12..16].copy_from_slice(&self.sn.to_le_bytes());
                }
                (2, sdo::INDEX_SW_VERSION, sdo::SUBINDEX_SW_VERSION) => {
                    self.mbx_in[8] = 0x47; // 3 bytes
                    self.mbx_in[9..11].copy_from_slice(&index.to_le_bytes());
                    self.mbx_in[11] = subindex;
                    self.mbx_in[12..15].copy_from_slice(b"008");
                }
                (1, sdo::INDEX_ARG_LEN, sdo::SUBINDEX_ARG_LEN) => {
                    self.sdo_len = u16::from_le_bytes([mbx_out[12], mbx_out[13]]);
                    self.arg_buf = vec![0u8; usize::from(self.sdo_len)];
                    self.mbx_in[8] = 0x60;
                    self.mbx_in[9..11].copy_from_slice(&index.to_le_bytes());
                    self.mbx_in[11] = subindex;
                }
                _ => {
                    self.mbx_in[8] = 0x80;
                    self.mbx_in[9..11].copy_from_slice(&index.to_le_bytes());
                    self.mbx_in[11] = subindex;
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
        slave: LoopbackWireSlave,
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
            rx_buf[..tx_frame.len()].copy_from_slice(tx_frame);
            let dec = decode_single_datagram_frame(tx_frame)?;
            let d = 16;
            let data_off = d + 10;
            let data_len = dec.payload.len();
            let wkc_off = data_off + data_len;
            let mut wkc = 0u16;

            match dec.cmd {
                x if x == EcatCmd::Brd as u8 => {
                    if dec.ado == esc_reg::TYPE {
                        rx_buf[data_off] = 0x11; // AX58100/ET1100 ESC type
                        wkc = 1;
                    }
                }
                x if x == EcatCmd::Apwr as u8 => {
                    if dec.adp == 0 && dec.ado == esc_reg::STATION_ADDR && data_len >= 2 {
                        self.slave.station_addr = u16::from_le_bytes([dec.payload[0], dec.payload[1]]);
                        wkc = 1;
                    }
                }
                x if x == EcatCmd::Bwr as u8 => {
                    if dec.ado == esc_reg::AL_CONTROL && data_len >= 2 {
                        self.slave.al_state = u16::from_le_bytes([dec.payload[0], dec.payload[1]]);
                        wkc = 1;
                    }
                }
                x if x == EcatCmd::Fpwr as u8 && dec.adp == self.slave.station_addr => {
                    match dec.ado {
                        esc_reg::SII_CONTROL_STATUS if data_len >= 4 => {
                            self.slave.sii_word_addr =
                                u16::from_le_bytes([dec.payload[2], dec.payload[3]]);
                            wkc = 1;
                        }
                        esc_reg::AL_CONTROL if data_len >= 2 => {
                            self.slave.al_state =
                                u16::from_le_bytes([dec.payload[0], dec.payload[1]]);
                            wkc = 1;
                        }
                        esc_reg::SM0_BASE
                        | esc_reg::SM1_BASE
                        | esc_reg::SM2_BASE
                        | esc_reg::SM3_BASE => {
                            wkc = 1;
                        }
                        esc_reg::DEFAULT_SM0_ADDR => {
                            self.slave.handle_coe_req(dec.payload);
                            wkc = 1;
                        }
                        esc_reg::DEFAULT_SM2_ADDR => {
                            let n = data_len.min(self.slave.rx_pdo.len());
                            self.slave.rx_pdo[..n].copy_from_slice(&dec.payload[..n]);
                            self.slave.process_pdo();
                            wkc = 1;
                        }
                        _ => {}
                    }
                }
                x if x == EcatCmd::Fprd as u8 && dec.adp == self.slave.station_addr => {
                    match dec.ado {
                        esc_reg::SII_CONTROL_STATUS => {
                            rx_buf[data_off..data_off + 2].copy_from_slice(&0u16.to_le_bytes());
                            wkc = 1;
                        }
                        esc_reg::SII_DATA if data_len >= 4 => {
                            let val = match self.slave.sii_word_addr {
                                0x0008 => AIM_VENDOR_ID,
                                0x000A => self.slave.spec.product_code,
                                0x0018 => {
                                    u32::from(esc_reg::DEFAULT_SM0_ADDR)
                                        | (u32::from(esc_reg::DEFAULT_SM0_LEN) << 16)
                                }
                                0x001A => {
                                    u32::from(esc_reg::DEFAULT_SM1_ADDR)
                                        | (u32::from(esc_reg::DEFAULT_SM1_LEN) << 16)
                                }
                                _ => 0,
                            };
                            rx_buf[data_off..data_off + 4].copy_from_slice(&val.to_le_bytes());
                            wkc = 1;
                        }
                        esc_reg::AL_STATUS if data_len >= 2 => {
                            rx_buf[data_off..data_off + 2]
                                .copy_from_slice(&self.slave.al_state.to_le_bytes());
                            wkc = 1;
                        }
                        esc_reg::SM1_STATUS => {
                            rx_buf[data_off] = if self.slave.sm1_full { 0x08 } else { 0x00 };
                            wkc = 1;
                        }
                        esc_reg::DEFAULT_SM1_ADDR => {
                            let n = data_len.min(self.slave.mbx_in.len());
                            rx_buf[data_off..data_off + n].copy_from_slice(&self.slave.mbx_in[..n]);
                            self.slave.sm1_full = false;
                            wkc = 1;
                        }
                        esc_reg::DEFAULT_SM3_ADDR => {
                            let n = data_len.min(self.slave.tx_pdo.len());
                            rx_buf[data_off..data_off + n].copy_from_slice(&self.slave.tx_pdo[..n]);
                            wkc = 1;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }

            rx_buf[wkc_off..wkc_off + 2].copy_from_slice(&wkc.to_le_bytes());
            Ok(tx_frame.len())
        }
    }

    #[test]
    fn raw_nic_backend_full_etg1000_handshake_and_cyclic_op() {
        let yaml = include_str!("../../../configs/topology/ax58100_bench.yaml");
        let topo = TopologyConfig::from_yaml_str(yaml).unwrap();
        let expected_args = topo.slaves[0].compile_arg_buf().unwrap();

        let link = LoopbackEscLink {
            slave: LoopbackWireSlave::new(4587574, AimModuleSpec::H750_UNIVERSAL),
        };
        let backend = RawNicBackend::new(link);
        let mut master = EcatMaster::new(topo, backend);

        master.start().unwrap();
        assert_eq!(master.state(), EcatState::Op);

        let cycles = master.wait_until_ready(300).unwrap();
        assert!(cycles >= expected_args.len());
        assert!(master.all_slaves_ready());
        assert_eq!(master.last_wkc(), master.expected_wkc());
        assert_eq!(master.backend().link().slave.arg_buf, expected_args);

        for _ in 0..10 {
            master.kick_watchdog();
            master.step().unwrap();
        }
        assert!(master.slaves()[0].latency_stats().samples() > 0);

        master.shutdown().unwrap();
        assert_eq!(master.state(), EcatState::Init);
    }
}
