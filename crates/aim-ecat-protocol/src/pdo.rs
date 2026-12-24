//! Wire-level EtherCAT PDO framing, CoE SDO object dictionary addresses,
//! module specifications, and byte-by-byte argument handshake protocol
//! aligned with `AIMEtherCAT/EcatV2_Master` and `EcatV2_AX58100_H750_Universal`.
//!
//! Wire layout (Little-Endian):
//! - **Master -> Slave RxPDO (`outputs`)**: `1 + master_to_slave_buf_len` bytes (81 bytes)
//!   - Byte `0`: `master_status: u8` (`1`=RequestReboot, `2`=SendingArguments, `3`=Ready, `4..=250`=RTT ping seq)
//!   - Bytes `1..`: `master_to_slave_buf` (80 bytes)
//! - **Slave -> Master TxPDO (`inputs`)**: `1 + slave_to_master_buf_len` bytes (81 or 113 bytes)
//!   - Byte `0`: `slave_status: u8` (`1`=Initializing, `2`=Ready, `3`=ConfirmReady, `>=3`=RTT echo)
//!   - Bytes `1..`: `slave_to_master_buf` (80 bytes standard, 112 bytes Large PDO V.)

use core::fmt;

/// Official AIM EtherCAT EEPROM vendor ID (`aim::ecat::device::AIM_VENDOR_ID`).
pub const AIM_VENDOR_ID: u32 = 0x0000_0000;

/// Maximum RxPDO payload capacity (excluding 1-byte `master_status` header).
pub const MAX_RX_PAYLOAD_LEN: usize = 80;

/// Maximum TxPDO payload capacity (excluding 1-byte `slave_status` header, Large PDO V.).
pub const MAX_TX_PAYLOAD_LEN: usize = 112;

/// CoE SDO object dictionary addresses used by AIM Universal Modules.
pub mod sdo {
    /// Identity Object (`0x1018`), Subindex `0x04`: 32-bit Serial Number (`u32`, LE).
    pub const INDEX_IDENTITY: u16 = 0x1018;
    pub const SUBINDEX_SERIAL_NUMBER: u8 = 0x04;

    /// Manufacturer Software Version (`0x100A:00`): 3-byte ASCII string parsed as integer.
    pub const INDEX_SW_VERSION: u16 = 0x100A;
    pub const SUBINDEX_SW_VERSION: u8 = 0x00;

    /// AIM Argument Buffer Length (`0x8000:00`): `u16` LE total byte length of task args.
    pub const INDEX_ARG_LEN: u16 = 0x8000;
    pub const SUBINDEX_ARG_LEN: u8 = 0x00;
}

/// Official `slave2master` status byte values (`ec_slave[i].inputs[0]`).
pub mod slave_status {
    pub const INITIALIZING: u8 = 1;
    pub const READY: u8 = 2;
    pub const CONFIRM_READY: u8 = 3;
}

/// Official `master2slave` status byte values (`ec_slave[i].outputs[0]`).
pub mod master_status {
    pub const REQUEST_REBOOT: u8 = 1;
    pub const SENDING_ARGUMENTS: u8 = 2;
    pub const READY: u8 = 3;
    /// Maximum RTT sequence value before wrapping back to `RTT_SEQ_MIN`.
    pub const RTT_SEQ_MAX: u8 = 250;
    /// Wrap target (`MASTER_READY + 2`), matching `AimUniversalModule::process_pdo`.
    pub const RTT_SEQ_WRAP: u8 = READY + 2;

    /// Compute the next RTT sequence status byte during OP.
    #[inline]
    pub const fn next_rtt_seq(current: u8) -> u8 {
        if current >= RTT_SEQ_MAX {
            RTT_SEQ_WRAP
        } else {
            current + 1
        }
    }
}

/// Connection-lost action code shared between TaskEditor YAML, Master, and Slave firmware.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum ConnectionLostAction {
    /// No special action configured (`0x00`).
    #[default]
    None = 0x00,
    /// Retain last valid command or telemetry (`0x01`).
    KeepLast = 0x01,
    /// Reset outputs to `init_value` / publish zeroed telemetry (`0x02`).
    ResetToDefault = 0x02,
}

impl ConnectionLostAction {
    #[inline]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x00 => Some(Self::None),
            0x01 => Some(Self::KeepLast),
            0x02 => Some(Self::ResetToDefault),
            _ => None,
        }
    }

    #[inline]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Supported AIM Universal Module hardware/firmware variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum AimModuleKind {
    /// STM32H750 + AX58100 Universal Module (`product_code = 0x03`, 80B / 80B PDO).
    H750Universal = 0x03,
    /// STM32H750 + AX58100 Large PDO Variant (`product_code = 0x04`, 80B Rx / 112B Tx).
    H750UniversalLargePdo = 0x04,
    /// HPM6E80 Universal Module (`product_code = 0x05`, 80B / 80B PDO).
    Hpm6E80Universal = 0x05,
}

/// Hardware/firmware specification for an AIM Universal Module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AimModuleSpec {
    pub product_code: u32,
    pub name: &'static str,
    /// Master -> Slave payload length excluding 1-byte `master_status`.
    pub master_to_slave_buf_len: usize,
    /// Slave -> Master payload length excluding 1-byte `slave_status`.
    pub slave_to_master_buf_len: usize,
    /// Minimum required firmware software revision (from SDO `0x100A:00`).
    pub min_sw_rev: u32,
}

impl AimModuleSpec {
    pub const H750_UNIVERSAL: Self = Self {
        product_code: 0x03,
        name: "H750UniversalModule",
        master_to_slave_buf_len: 80,
        slave_to_master_buf_len: 80,
        min_sw_rev: 8,
    };

    pub const H750_UNIVERSAL_LARGE_PDO: Self = Self {
        product_code: 0x04,
        name: "H750UniversalModule (Large PDO V.)",
        master_to_slave_buf_len: 80,
        slave_to_master_buf_len: 112,
        min_sw_rev: 8,
    };

    pub const HPM6E80_UNIVERSAL: Self = Self {
        product_code: 0x05,
        name: "HPM6E80UniversalModule",
        master_to_slave_buf_len: 80,
        slave_to_master_buf_len: 80,
        min_sw_rev: 1,
    };

    /// Total wire RxPDO length (`1 + master_to_slave_buf_len`).
    #[inline]
    pub const fn rx_wire_len(&self) -> usize {
        1 + self.master_to_slave_buf_len
    }

    /// Total wire TxPDO length (`1 + slave_to_master_buf_len`).
    #[inline]
    pub const fn tx_wire_len(&self) -> usize {
        1 + self.slave_to_master_buf_len
    }

    /// Look up an official AIM Universal Module specification by `(vendor_id, product_code)`.
    pub const fn from_identity(vendor_id: u32, product_code: u32) -> Option<Self> {
        if vendor_id != AIM_VENDOR_ID {
            return None;
        }
        match product_code {
            0x03 => Some(Self::H750_UNIVERSAL),
            0x04 => Some(Self::H750_UNIVERSAL_LARGE_PDO),
            0x05 => Some(Self::HPM6E80_UNIVERSAL),
            _ => None,
        }
    }
}

impl AimModuleKind {
    #[inline]
    pub const fn spec(self) -> AimModuleSpec {
        match self {
            Self::H750Universal => AimModuleSpec::H750_UNIVERSAL,
            Self::H750UniversalLargePdo => AimModuleSpec::H750_UNIVERSAL_LARGE_PDO,
            Self::Hpm6E80Universal => AimModuleSpec::HPM6E80_UNIVERSAL,
        }
    }

    #[inline]
    pub const fn from_product_code(code: u32) -> Option<Self> {
        match code {
            0x03 => Some(Self::H750Universal),
            0x04 => Some(Self::H750UniversalLargePdo),
            0x05 => Some(Self::Hpm6E80Universal),
            _ => None,
        }
    }
}

/// Errors returned when encoding or decoding PDO/SDO byte buffers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdoError {
    /// Provided buffer is smaller than required for the operation.
    BufferTooShort { expected: usize, actual: usize },
    /// Task or module parameter value is out of valid protocol range.
    InvalidParameter(&'static str),
    /// Unknown task type identifier.
    UnknownTaskType(u8),
}

impl fmt::Display for PdoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BufferTooShort { expected, actual } => {
                write!(
                    f,
                    "PDO/SDO buffer too short: expected {expected} bytes, got {actual}"
                )
            }
            Self::InvalidParameter(msg) => write!(f, "invalid protocol parameter: {msg}"),
            Self::UnknownTaskType(id) => write!(f, "unknown AIM task type id: 0x{id:02X}"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for PdoError {}

/// Single-byte argument transfer frame exchanged in `buf[0..3]` during `MASTER_SENDING_ARGUMENTS`.
///
/// Protocol (`AimUniversalModule::send_arg`):
/// - `buf[0..2]` = `index` (`1..=arg_buf_len`, little-endian `u16`)
/// - `buf[2]`    = `value` (`arg_buf[index - 1]`)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArgTransferFrame {
    /// 1-based byte index into `arg_buf`.
    pub index: u16,
    /// Payload byte at `arg_buf[index - 1]`.
    pub value: u8,
}

impl ArgTransferFrame {
    pub const SIZE: usize = 3;

    #[inline]
    pub const fn new(index: u16, value: u8) -> Self {
        Self { index, value }
    }

    #[inline]
    pub fn encode(&self, payload: &mut [u8]) -> Result<(), PdoError> {
        if payload.len() < Self::SIZE {
            return Err(PdoError::BufferTooShort {
                expected: Self::SIZE,
                actual: payload.len(),
            });
        }
        let le = self.index.to_le_bytes();
        payload[0] = le[0];
        payload[1] = le[1];
        payload[2] = self.value;
        Ok(())
    }

    #[inline]
    pub fn decode(payload: &[u8]) -> Result<Self, PdoError> {
        if payload.len() < Self::SIZE {
            return Err(PdoError::BufferTooShort {
                expected: Self::SIZE,
                actual: payload.len(),
            });
        }
        Ok(Self {
            index: u16::from_le_bytes([payload[0], payload[1]]),
            value: payload[2],
        })
    }
}

/// Fixed-capacity `no_std` Master -> Slave RxPDO buffer (`status` + up to 80 payload bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UniversalRxPdo {
    pub master_status: u8,
    pub payload_len: usize,
    pub payload: [u8; MAX_RX_PAYLOAD_LEN],
}

impl Default for UniversalRxPdo {
    fn default() -> Self {
        Self::new(AimModuleSpec::H750_UNIVERSAL.master_to_slave_buf_len)
    }
}

impl UniversalRxPdo {
    #[inline]
    pub const fn new(payload_len: usize) -> Self {
        let len = if payload_len > MAX_RX_PAYLOAD_LEN {
            MAX_RX_PAYLOAD_LEN
        } else {
            payload_len
        };
        Self {
            master_status: 0,
            payload_len: len,
            payload: [0u8; MAX_RX_PAYLOAD_LEN],
        }
    }

    #[inline]
    pub const fn wire_len(&self) -> usize {
        1 + self.payload_len
    }

    #[inline]
    pub fn data(&self) -> &[u8] {
        &self.payload[..self.payload_len]
    }

    #[inline]
    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.payload[..self.payload_len]
    }

    #[inline]
    pub fn clear_payload(&mut self) {
        self.payload[..self.payload_len].fill(0);
    }

    pub fn encode(&self, wire: &mut [u8]) -> Result<usize, PdoError> {
        let len = self.wire_len();
        if wire.len() < len {
            return Err(PdoError::BufferTooShort {
                expected: len,
                actual: wire.len(),
            });
        }
        wire[0] = self.master_status;
        wire[1..len].copy_from_slice(&self.payload[..self.payload_len]);
        Ok(len)
    }

    pub fn decode(wire: &[u8], payload_len: usize) -> Result<Self, PdoError> {
        if payload_len > MAX_RX_PAYLOAD_LEN {
            return Err(PdoError::InvalidParameter(
                "rx payload_len exceeds MAX_RX_PAYLOAD_LEN",
            ));
        }
        let len = 1 + payload_len;
        if wire.len() < len {
            return Err(PdoError::BufferTooShort {
                expected: len,
                actual: wire.len(),
            });
        }
        let mut pdo = Self::new(payload_len);
        pdo.master_status = wire[0];
        pdo.payload[..payload_len].copy_from_slice(&wire[1..len]);
        Ok(pdo)
    }
}

/// Fixed-capacity `no_std` Slave -> Master TxPDO buffer (`status` + up to 112 payload bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UniversalTxPdo {
    pub slave_status: u8,
    pub payload_len: usize,
    pub payload: [u8; MAX_TX_PAYLOAD_LEN],
}

impl Default for UniversalTxPdo {
    fn default() -> Self {
        Self::new(AimModuleSpec::H750_UNIVERSAL.slave_to_master_buf_len)
    }
}

impl UniversalTxPdo {
    #[inline]
    pub const fn new(payload_len: usize) -> Self {
        let len = if payload_len > MAX_TX_PAYLOAD_LEN {
            MAX_TX_PAYLOAD_LEN
        } else {
            payload_len
        };
        Self {
            slave_status: slave_status::INITIALIZING,
            payload_len: len,
            payload: [0u8; MAX_TX_PAYLOAD_LEN],
        }
    }

    #[inline]
    pub const fn wire_len(&self) -> usize {
        1 + self.payload_len
    }

    #[inline]
    pub fn data(&self) -> &[u8] {
        &self.payload[..self.payload_len]
    }

    #[inline]
    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.payload[..self.payload_len]
    }

    pub fn encode(&self, wire: &mut [u8]) -> Result<usize, PdoError> {
        let len = self.wire_len();
        if wire.len() < len {
            return Err(PdoError::BufferTooShort {
                expected: len,
                actual: wire.len(),
            });
        }
        wire[0] = self.slave_status;
        wire[1..len].copy_from_slice(&self.payload[..self.payload_len]);
        Ok(len)
    }

    pub fn decode(wire: &[u8], payload_len: usize) -> Result<Self, PdoError> {
        if payload_len > MAX_TX_PAYLOAD_LEN {
            return Err(PdoError::InvalidParameter(
                "tx payload_len exceeds MAX_TX_PAYLOAD_LEN",
            ));
        }
        let len = 1 + payload_len;
        if wire.len() < len {
            return Err(PdoError::BufferTooShort {
                expected: len,
                actual: wire.len(),
            });
        }
        let mut pdo = Self::new(payload_len);
        pdo.slave_status = wire[0];
        pdo.payload[..payload_len].copy_from_slice(&wire[1..len]);
        Ok(pdo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rx_tx_wire_roundtrip() {
        let mut rx = UniversalRxPdo::new(80);
        rx.master_status = master_status::SENDING_ARGUMENTS;
        ArgTransferFrame::new(0x0102, 0xAB)
            .encode(rx.data_mut())
            .unwrap();

        let mut wire = [0u8; 81];
        assert_eq!(rx.encode(&mut wire).unwrap(), 81);
        assert_eq!(wire[0], master_status::SENDING_ARGUMENTS);
        assert_eq!(&wire[1..4], &[0x02, 0x01, 0xAB]);

        let decoded_rx = UniversalRxPdo::decode(&wire, 80).unwrap();
        assert_eq!(decoded_rx, rx);
        assert_eq!(
            ArgTransferFrame::decode(decoded_rx.data()).unwrap(),
            ArgTransferFrame::new(0x0102, 0xAB)
        );

        let mut tx = UniversalTxPdo::new(112);
        tx.slave_status = slave_status::CONFIRM_READY;
        tx.data_mut()[111] = 0x5A;
        let mut tx_wire = [0u8; 113];
        assert_eq!(tx.encode(&mut tx_wire).unwrap(), 113);
        let decoded_tx = UniversalTxPdo::decode(&tx_wire, 112).unwrap();
        assert_eq!(decoded_tx, tx);
    }

    #[test]
    fn rtt_sequence_wraps_like_upstream() {
        assert_eq!(master_status::next_rtt_seq(3), 4);
        assert_eq!(master_status::next_rtt_seq(249), 250);
        assert_eq!(master_status::next_rtt_seq(250), 5);
    }
}
