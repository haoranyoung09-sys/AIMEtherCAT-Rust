//! ASIX AX58100 / Beckhoff ET1100 ESC register addresses, bitmasks, and AL state definitions.

/// ESC Register addresses (ET1100 / AX58100 datasheet).
pub mod addr {
    pub const ESC_TYPE: u16 = 0x0000;
    pub const ESC_REVISION: u16 = 0x0001;
    pub const ESC_BUILD: u16 = 0x0002;
    pub const ESC_RAM_SIZE: u16 = 0x0006;

    pub const AL_CONTROL: u16 = 0x0120;
    pub const AL_STATUS: u16 = 0x0130;
    pub const AL_STATUS_CODE: u16 = 0x0134;
    pub const PDI_CONTROL: u16 = 0x0140;

    pub const AL_EVENT_MASK: u16 = 0x0204;
    pub const AL_EVENT_REQ: u16 = 0x0220;

    pub const WDOG_STATUS_PDI: u16 = 0x0440;

    pub const SM0_BASE: u16 = 0x0800; // Mailbox Out (Master -> Slave)
    pub const SM1_BASE: u16 = 0x0808; // Mailbox In  (Slave -> Master)
    pub const SM2_BASE: u16 = 0x0810; // Process Data Out (RxPDO, Master -> Slave)
    pub const SM3_BASE: u16 = 0x0818; // Process Data In  (TxPDO, Slave -> Master)

    pub const SM0_PDI_CTRL: u16 = 0x0807;
    pub const SM1_PDI_CTRL: u16 = 0x080F;
    pub const SM2_PDI_CTRL: u16 = 0x0817;
    pub const SM3_PDI_CTRL: u16 = 0x081F;

    /// Default AIM Universal Module SyncManager RAM offsets (matches SOES/ESI defaults).
    pub const DEFAULT_SM0_ADDR: u16 = 0x1000;
    pub const DEFAULT_SM0_LEN: u16 = 128;
    pub const DEFAULT_SM1_ADDR: u16 = 0x1080;
    pub const DEFAULT_SM1_LEN: u16 = 128;
    pub const DEFAULT_SM2_ADDR: u16 = 0x1100;
    pub const DEFAULT_SM3_ADDR: u16 = 0x1200;
}

/// AL Event Request register (`0x0220`) bitmasks.
pub mod al_event {
    pub const AL_CONTROL_EVENT: u16 = 0x0001;
    pub const DC_SYNC0_EVENT: u16 = 0x0004;
    pub const SM_CHANGE_EVENT: u16 = 0x0010;
    pub const SM0_EVENT: u16 = 0x0100;
    pub const SM1_EVENT: u16 = 0x0200;
    pub const SM2_EVENT: u16 = 0x0400;
    pub const SM3_EVENT: u16 = 0x0800;
}

/// Standard EtherCAT AL Status Error Codes (`0x0134`).
pub mod al_status_code {
    pub const NO_ERROR: u16 = 0x0000;
    pub const UNSPECIFIED_ERROR: u16 = 0x0001;
    pub const INVALID_REQUESTED_STATE_CHANGE: u16 = 0x0011;
    pub const UNKNOWN_REQUESTED_STATE: u16 = 0x0012;
    pub const BOOTSTRAP_NOT_SUPPORTED: u16 = 0x0013;
    pub const INVALID_MAILBOX_CONFIG_PREOP: u16 = 0x0016;
    pub const INVALID_SM_OUTPUT_CONFIG: u16 = 0x001D;
    pub const INVALID_SM_INPUT_CONFIG: u16 = 0x001E;
    pub const SM_WATCHDOG_EXPIRED: u16 = 0x001B;
}

/// EtherCAT Application Layer (AL) states (`AL Control` / `AL Status` bits `[3:0]`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum AlState {
    #[default]
    Init = 0x01,
    PreOp = 0x02,
    Boot = 0x03,
    SafeOp = 0x04,
    Op = 0x08,
}

impl AlState {
    pub const ERROR_BIT: u16 = 0x0010;

    #[inline]
    pub const fn from_al_reg(reg: u16) -> Option<Self> {
        match (reg & 0x000F) as u8 {
            0x01 => Some(Self::Init),
            0x02 => Some(Self::PreOp),
            0x03 => Some(Self::Boot),
            0x04 => Some(Self::SafeOp),
            0x08 => Some(Self::Op),
            _ => None,
        }
    }

    #[inline]
    pub const fn as_u16(self) -> u16 {
        self as u16
    }
}

/// Decoded 8-byte SyncManager descriptor (`0x0800 + n*8`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncManagerConfig {
    pub start_addr: u16,
    pub length: u16,
    pub control: u8,
    pub status: u8,
    pub activate: u8,
    pub pdi_control: u8,
}

impl SyncManagerConfig {
    /// Parse an 8-byte SyncManager register block read from the ESC.
    pub fn from_bytes(b: &[u8; 8]) -> Self {
        Self {
            start_addr: u16::from_le_bytes([b[0], b[1]]),
            length: u16::from_le_bytes([b[2], b[3]]),
            control: b[4],
            status: b[5],
            activate: b[6],
            pdi_control: b[7],
        }
    }

    /// Encode into an 8-byte SyncManager register block.
    pub fn to_bytes(&self) -> [u8; 8] {
        let a = self.start_addr.to_le_bytes();
        let l = self.length.to_le_bytes();
        [
            a[0],
            a[1],
            l[0],
            l[1],
            self.control,
            self.status,
            self.activate,
            self.pdi_control,
        ]
    }

    /// True when the SyncManager is enabled by the EtherCAT master (`activate & 0x01 != 0`).
    #[inline]
    pub const fn is_enabled(&self) -> bool {
        (self.activate & 0x01) != 0
    }

    /// True when the Mailbox Full status bit (`status & 0x08`) is set.
    #[inline]
    pub const fn is_mailbox_full(&self) -> bool {
        (self.status & 0x08) != 0
    }
}
