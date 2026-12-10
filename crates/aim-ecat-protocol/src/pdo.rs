//! RxPDO / TxPDO memory layouts aligned with STM32 EtherCAT slaves.
//!
//! Convention (EtherCAT standard):
//! - **RxPDO** (Master -> Slave): commands sent from IPC to STM32 slave.
//! - **TxPDO** (Slave -> Master): feedback returned from STM32 slave to IPC.

/// Maximum number of CAN slots multiplexed inside a single slave PDO frame.
pub const MAX_CAN_SLOTS_PER_SLAVE: usize = 8;

/// Error returned when decoding a raw PDO byte slice fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdoError {
    /// Input buffer length does not match expected PDO byte size.
    InvalidLength { expected: usize, actual: usize },
}

/// Compact CAN 2.0 frame slot carried inside EtherCAT PDOs (12 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CanSlot {
    /// Standard (11-bit) or extended (29-bit) CAN identifier.
    pub can_id: u16,
    /// Bit 0..3: DLC (0..=8); Bit 4: bus index (0=CAN1, 1=CAN2); Bit 7: valid flag.
    pub flags: u8,
    /// Reserved for alignment.
    pub _reserved: u8,
    /// Raw CAN payload bytes.
    pub data: [u8; 8],
}

impl CanSlot {
    pub const SIZE: usize = 12;

    #[inline]
    pub const fn new(can_id: u16, bus: u8, data: [u8; 8]) -> Self {
        let flags = 0x80 | ((bus & 0x01) << 4) | 8;
        Self {
            can_id,
            flags,
            _reserved: 0,
            data,
        }
    }

    #[inline]
    pub const fn is_valid(&self) -> bool {
        (self.flags & 0x80) != 0
    }

    #[inline]
    pub const fn bus(&self) -> u8 {
        (self.flags >> 4) & 0x01
    }

    #[inline]
    pub const fn dlc(&self) -> u8 {
        self.flags & 0x0F
    }

    pub fn encode(&self, out: &mut [u8; Self::SIZE]) {
        out[0..2].copy_from_slice(&self.can_id.to_le_bytes());
        out[2] = self.flags;
        out[3] = self._reserved;
        out[4..12].copy_from_slice(&self.data);
    }

    pub fn decode(raw: &[u8; Self::SIZE]) -> Self {
        let mut data = [0u8; 8];
        data.copy_from_slice(&raw[4..12]);
        Self {
            can_id: u16::from_le_bytes([raw[0], raw[1]]),
            flags: raw[2],
            _reserved: raw[3],
            data,
        }
    }
}

/// Master -> Slave RxPDO layout.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SlaveRxPdo {
    /// Monotonic master cycle sequence number (used by slave watchdog).
    pub seq: u16,
    /// Control word: bit 0 = enable outputs, bit 1 = clear fault.
    pub control_word: u16,
    /// CAN command slots to transmit on slave CAN buses.
    pub can_tx: [CanSlot; MAX_CAN_SLOTS_PER_SLAVE],
}

impl SlaveRxPdo {
    pub const SIZE: usize = 4 + MAX_CAN_SLOTS_PER_SLAVE * CanSlot::SIZE;

    /// Returns a safe zero-torque / disabled RxPDO command.
    pub const fn safe_zero(seq: u16) -> Self {
        Self {
            seq,
            control_word: 0,
            can_tx: [CanSlot {
                can_id: 0,
                flags: 0,
                _reserved: 0,
                data: [0; 8],
            }; MAX_CAN_SLOTS_PER_SLAVE],
        }
    }

    pub fn encode(&self, buf: &mut [u8]) -> Result<usize, PdoError> {
        if buf.len() < Self::SIZE {
            return Err(PdoError::InvalidLength {
                expected: Self::SIZE,
                actual: buf.len(),
            });
        }
        buf[0..2].copy_from_slice(&self.seq.to_le_bytes());
        buf[2..4].copy_from_slice(&self.control_word.to_le_bytes());
        for (i, slot) in self.can_tx.iter().enumerate() {
            let offset = 4 + i * CanSlot::SIZE;
            let mut tmp = [0u8; CanSlot::SIZE];
            slot.encode(&mut tmp);
            buf[offset..offset + CanSlot::SIZE].copy_from_slice(&tmp);
        }
        Ok(Self::SIZE)
    }

    pub fn decode(buf: &[u8]) -> Result<Self, PdoError> {
        if buf.len() < Self::SIZE {
            return Err(PdoError::InvalidLength {
                expected: Self::SIZE,
                actual: buf.len(),
            });
        }
        let seq = u16::from_le_bytes([buf[0], buf[1]]);
        let control_word = u16::from_le_bytes([buf[2], buf[3]]);
        let mut can_tx = [CanSlot::default(); MAX_CAN_SLOTS_PER_SLAVE];
        for (i, slot) in can_tx.iter_mut().enumerate() {
            let offset = 4 + i * CanSlot::SIZE;
            let mut tmp = [0u8; CanSlot::SIZE];
            tmp.copy_from_slice(&buf[offset..offset + CanSlot::SIZE]);
            *slot = CanSlot::decode(&tmp);
        }
        Ok(Self {
            seq,
            control_word,
            can_tx,
        })
    }
}

/// Slave -> Master TxPDO layout.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SlaveTxPdo {
    /// Echoed sequence number from the latest received RxPDO.
    pub ack_seq: u16,
    /// Slave status word: bit 0 = ready, bit 1 = fault, bit 2 = watchdog tripped.
    pub status_word: u16,
    /// Slave local timestamp in microseconds (wrapping).
    pub timestamp_us: u32,
    /// CAN feedback slots received on slave CAN buses.
    pub can_rx: [CanSlot; MAX_CAN_SLOTS_PER_SLAVE],
}

impl SlaveTxPdo {
    pub const SIZE: usize = 8 + MAX_CAN_SLOTS_PER_SLAVE * CanSlot::SIZE;

    pub fn encode(&self, buf: &mut [u8]) -> Result<usize, PdoError> {
        if buf.len() < Self::SIZE {
            return Err(PdoError::InvalidLength {
                expected: Self::SIZE,
                actual: buf.len(),
            });
        }
        buf[0..2].copy_from_slice(&self.ack_seq.to_le_bytes());
        buf[2..4].copy_from_slice(&self.status_word.to_le_bytes());
        buf[4..8].copy_from_slice(&self.timestamp_us.to_le_bytes());
        for (i, slot) in self.can_rx.iter().enumerate() {
            let offset = 8 + i * CanSlot::SIZE;
            let mut tmp = [0u8; CanSlot::SIZE];
            slot.encode(&mut tmp);
            buf[offset..offset + CanSlot::SIZE].copy_from_slice(&tmp);
        }
        Ok(Self::SIZE)
    }

    pub fn decode(buf: &[u8]) -> Result<Self, PdoError> {
        if buf.len() < Self::SIZE {
            return Err(PdoError::InvalidLength {
                expected: Self::SIZE,
                actual: buf.len(),
            });
        }
        let ack_seq = u16::from_le_bytes([buf[0], buf[1]]);
        let status_word = u16::from_le_bytes([buf[2], buf[3]]);
        let timestamp_us = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        let mut can_rx = [CanSlot::default(); MAX_CAN_SLOTS_PER_SLAVE];
        for (i, slot) in can_rx.iter_mut().enumerate() {
            let offset = 8 + i * CanSlot::SIZE;
            let mut tmp = [0u8; CanSlot::SIZE];
            tmp.copy_from_slice(&buf[offset..offset + CanSlot::SIZE]);
            *slot = CanSlot::decode(&tmp);
        }
        Ok(Self {
            ack_seq,
            status_word,
            timestamp_us,
            can_rx,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rx_pdo_roundtrip() {
        let mut pdo = SlaveRxPdo::safe_zero(42);
        pdo.control_word = 0x0001;
        pdo.can_tx[0] = CanSlot::new(0x200, 0, [1, 2, 3, 4, 5, 6, 7, 8]);

        let mut buf = [0u8; SlaveRxPdo::SIZE];
        let written = pdo.encode(&mut buf).unwrap();
        assert_eq!(written, SlaveRxPdo::SIZE);

        let decoded = SlaveRxPdo::decode(&buf).unwrap();
        assert_eq!(decoded, pdo);
    }

    #[test]
    fn tx_pdo_roundtrip() {
        let mut pdo = SlaveTxPdo {
            ack_seq: 42,
            status_word: 0x0001,
            timestamp_us: 123_456,
            ..Default::default()
        };
        pdo.can_rx[1] = CanSlot::new(0x201, 1, [0x10, 0x00, 0x00, 0x64, 0x01, 0x00, 35, 0]);

        let mut buf = [0u8; SlaveTxPdo::SIZE];
        pdo.encode(&mut buf).unwrap();
        let decoded = SlaveTxPdo::decode(&buf).unwrap();
        assert_eq!(decoded, pdo);
    }
}
