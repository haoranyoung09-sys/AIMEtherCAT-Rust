//! Low-latency binary IPC framing (`aim-bridge-ipc`) for local Rust/C++ process coupling.
//!
//! Frame layout (little-endian):
//! - `[0..4]`  Magic `b"AIMI"`
//! - `[4]`     Protocol version (`1`)
//! - `[5]`     Message kind (`IpcMsgKind`)
//! - `[6..8]`  Payload byte length (`u16`, max `4096`)
//! - `[8..8+N]` Payload bytes
//! - `[8+N..12+N]` IEEE 802.3 CRC-32 checksum over `[0..8+N]`

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};

use aim_ecat_protocol::devices::dji::{DjiMotorCmd, DjiMotorGroupCmd};
use aim_ecat_protocol::io::{ByteReader, ByteWriter};
use thiserror::Error;

pub const IPC_MAGIC: [u8; 4] = *b"AIMI";
pub const IPC_VERSION: u8 = 1;
pub const IPC_HEADER_LEN: usize = 8;
pub const IPC_CRC_LEN: usize = 4;
pub const IPC_MAX_PAYLOAD: usize = 4096;

#[derive(Debug, Error)]
pub enum IpcError {
    #[error("invalid IPC magic header")]
    BadMagic,
    #[error("unsupported IPC version {0}")]
    UnsupportedVersion(u8),
    #[error("unknown IPC message kind 0x{0:02X}")]
    UnknownKind(u8),
    #[error("IPC payload length {0} exceeds max {IPC_MAX_PAYLOAD}")]
    PayloadTooLarge(usize),
    #[error("IPC CRC-32 mismatch (expected 0x{expected:08X}, got 0x{actual:08X})")]
    CrcMismatch { expected: u32, actual: u32 },
    #[error("truncated IPC frame")]
    Truncated,
    #[error("non-loopback IPC bind/connect refused (must be 127.0.0.1)")]
    NonLoopbackRefused,
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

/// Binary IPC message kind discriminant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum IpcMsgKind {
    AuthToken = 0x01,
    AuthAck = 0x02,
    BusState = 0x10,
    DjiCommand = 0x20,
    EmergencyStop = 0x30,
    Heartbeat = 0x40,
}

impl IpcMsgKind {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x01 => Some(Self::AuthToken),
            0x02 => Some(Self::AuthAck),
            0x10 => Some(Self::BusState),
            0x20 => Some(Self::DjiCommand),
            0x30 => Some(Self::EmergencyStop),
            0x40 => Some(Self::Heartbeat),
            _ => None,
        }
    }
}

/// Decoded binary IPC frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpcFrame {
    pub kind: IpcMsgKind,
    pub payload: Vec<u8>,
}

/// Compact fixed-size DJI motor group command payload (`14` bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpcDjiCommand {
    pub slave_pos: u8,
    pub task_index: u8,
    pub cmd: DjiMotorGroupCmd,
}

impl IpcDjiCommand {
    pub const WIRE_LEN: usize = 2 + 4 * 3;

    pub fn encode(&self) -> [u8; Self::WIRE_LEN] {
        let mut buf = [0u8; Self::WIRE_LEN];
        let mut w = ByteWriter::new(&mut buf);
        let _ = w.write_u8(self.slave_pos);
        let _ = w.write_u8(self.task_index);
        for m in &self.cmd.motors {
            let _ = w.write_u8(m.enable);
            let _ = w.write_i16(m.cmd);
        }
        buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, IpcError> {
        if bytes.len() < Self::WIRE_LEN {
            return Err(IpcError::Truncated);
        }
        let mut r = ByteReader::new(bytes);
        let slave_pos = r.read_u8().map_err(|_| IpcError::Truncated)?;
        let task_index = r.read_u8().map_err(|_| IpcError::Truncated)?;
        let mut motors = [DjiMotorCmd::default(); 4];
        for m in &mut motors {
            m.enable = r.read_u8().map_err(|_| IpcError::Truncated)?;
            m.cmd = r.read_i16().map_err(|_| IpcError::Truncated)?;
        }
        Ok(Self {
            slave_pos,
            task_index,
            cmd: DjiMotorGroupCmd { motors },
        })
    }
}

/// Standard IEEE 802.3 CRC-32 (`0xEDB88320` reflected polynomial).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Encode an [`IpcFrame`] into a newly allocated CRC-protected byte buffer.
pub fn encode_frame(kind: IpcMsgKind, payload: &[u8]) -> Result<Vec<u8>, IpcError> {
    if payload.len() > IPC_MAX_PAYLOAD {
        return Err(IpcError::PayloadTooLarge(payload.len()));
    }
    let mut out = Vec::with_capacity(IPC_HEADER_LEN + payload.len() + IPC_CRC_LEN);
    out.extend_from_slice(&IPC_MAGIC);
    out.push(IPC_VERSION);
    out.push(kind as u8);
    out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    out.extend_from_slice(payload);
    let checksum = crc32(&out);
    out.extend_from_slice(&checksum.to_le_bytes());
    Ok(out)
}

/// Decode and CRC-verify an [`IpcFrame`] from a byte slice.
pub fn decode_frame(buf: &[u8]) -> Result<IpcFrame, IpcError> {
    if buf.len() < IPC_HEADER_LEN + IPC_CRC_LEN {
        return Err(IpcError::Truncated);
    }
    if buf[0..4] != IPC_MAGIC {
        return Err(IpcError::BadMagic);
    }
    if buf[4] != IPC_VERSION {
        return Err(IpcError::UnsupportedVersion(buf[4]));
    }
    let kind = IpcMsgKind::from_u8(buf[5]).ok_or(IpcError::UnknownKind(buf[5]))?;
    let payload_len = u16::from_le_bytes([buf[6], buf[7]]) as usize;
    if payload_len > IPC_MAX_PAYLOAD {
        return Err(IpcError::PayloadTooLarge(payload_len));
    }
    let total = IPC_HEADER_LEN + payload_len + IPC_CRC_LEN;
    if buf.len() < total {
        return Err(IpcError::Truncated);
    }
    let expected = crc32(&buf[..IPC_HEADER_LEN + payload_len]);
    let actual = u32::from_le_bytes([
        buf[IPC_HEADER_LEN + payload_len],
        buf[IPC_HEADER_LEN + payload_len + 1],
        buf[IPC_HEADER_LEN + payload_len + 2],
        buf[IPC_HEADER_LEN + payload_len + 3],
    ]);
    if expected != actual {
        return Err(IpcError::CrcMismatch { expected, actual });
    }
    Ok(IpcFrame {
        kind,
        payload: buf[IPC_HEADER_LEN..IPC_HEADER_LEN + payload_len].to_vec(),
    })
}

/// Write one CRC-protected frame onto any [`Write`] stream.
pub fn write_frame<W: Write>(w: &mut W, kind: IpcMsgKind, payload: &[u8]) -> Result<(), IpcError> {
    let raw = encode_frame(kind, payload)?;
    w.write_all(&raw)?;
    w.flush()?;
    Ok(())
}

/// Read and verify one CRC-protected frame from any [`Read`] stream.
pub fn read_frame<R: Read>(r: &mut R) -> Result<IpcFrame, IpcError> {
    let mut hdr = [0u8; IPC_HEADER_LEN];
    r.read_exact(&mut hdr)?;
    if hdr[0..4] != IPC_MAGIC {
        return Err(IpcError::BadMagic);
    }
    if hdr[4] != IPC_VERSION {
        return Err(IpcError::UnsupportedVersion(hdr[4]));
    }
    let kind = IpcMsgKind::from_u8(hdr[5]).ok_or(IpcError::UnknownKind(hdr[5]))?;
    let payload_len = u16::from_le_bytes([hdr[6], hdr[7]]) as usize;
    if payload_len > IPC_MAX_PAYLOAD {
        return Err(IpcError::PayloadTooLarge(payload_len));
    }
    let mut body = vec![0u8; payload_len + IPC_CRC_LEN];
    r.read_exact(&mut body)?;

    let mut full = Vec::with_capacity(IPC_HEADER_LEN + body.len());
    full.extend_from_slice(&hdr);
    full.extend_from_slice(&body);
    let frame = decode_frame(&full)?;
    debug_assert_eq!(frame.kind, kind);
    Ok(frame)
}

/// Strictly bind a loopback-only (`127.0.0.1`) IPC TCP listener (AGENTS.md Rule 3).
pub fn bind_loopback_ipc(port: u16) -> Result<TcpListener, IpcError> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    Ok(TcpListener::bind(addr)?)
}

/// Strictly connect to a loopback-only (`127.0.0.1`) IPC endpoint.
pub fn connect_loopback_ipc(addr: SocketAddr) -> Result<TcpStream, IpcError> {
    if addr.ip() != Ipv4Addr::LOCALHOST {
        return Err(IpcError::NonLoopbackRefused);
    }
    let s = TcpStream::connect(addr)?;
    let _ = s.set_nodelay(true);
    Ok(s)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn binary_ipc_frame_and_dji_cmd_roundtrip_and_crc_detect() {
        let mut cmd = DjiMotorGroupCmd::default();
        cmd.motors[0] = DjiMotorCmd {
            enable: 1,
            cmd: 1200,
        };
        cmd.motors[2] = DjiMotorCmd {
            enable: 1,
            cmd: -800,
        };
        let ipc_cmd = IpcDjiCommand {
            slave_pos: 0,
            task_index: 1,
            cmd,
        };
        let payload = ipc_cmd.encode();
        let mut wire = Vec::new();
        write_frame(&mut wire, IpcMsgKind::DjiCommand, &payload).unwrap();

        let mut cursor = Cursor::new(wire.clone());
        let decoded = read_frame(&mut cursor).unwrap();
        assert_eq!(decoded.kind, IpcMsgKind::DjiCommand);
        assert_eq!(IpcDjiCommand::decode(&decoded.payload).unwrap(), ipc_cmd);

        // Corrupt a payload byte -> CRC-32 MUST reject
        let mut bad = wire;
        bad[IPC_HEADER_LEN] ^= 0xFF;
        assert!(matches!(
            decode_frame(&bad),
            Err(IpcError::CrcMismatch { .. })
        ));
    }
}
