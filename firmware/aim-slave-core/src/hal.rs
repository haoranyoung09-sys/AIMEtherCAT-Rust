//! Hardware-independent peripheral frame types and fixed-capacity output buffers (`#![no_std]`).

use aim_ecat_protocol::devices::pwm::MAX_EXTERNAL_PWM_CHANNELS;

/// Maximum CAN frames emitted in a single 1 kHz slave cycle.
pub const MAX_CAN_TX_PER_CYCLE: usize = 24;

/// Maximum OnBoard PWM port outputs emitted per cycle.
pub const MAX_PWM_OUT_PER_CYCLE: usize = 4;

/// Maximum DSHOT600 port outputs emitted per cycle.
pub const MAX_DSHOT_OUT_PER_CYCLE: usize = 4;

/// Maximum External UART PWM outputs emitted per cycle.
pub const MAX_EXT_PWM_OUT_PER_CYCLE: usize = 4;

/// STM32H7 FDCAN peripheral instance (1-based, matching `sdowrite_can_inst`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CanBusId {
    #[default]
    Can1 = 1,
    Can2 = 2,
    Can3 = 3,
}

impl CanBusId {
    #[inline]
    pub const fn from_inst(inst: u8) -> Self {
        match inst {
            2 => Self::Can2,
            3 => Self::Can3,
            _ => Self::Can1,
        }
    }
}

/// Classic CAN 2.0A/2.0B frame (up to 8 bytes payload) exchanged with STM32 FDCAN.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CanFrame {
    pub bus: CanBusId,
    pub id: u32,
    pub extended: bool,
    pub len: u8,
    pub data: [u8; 8],
}

impl CanFrame {
    #[inline]
    pub const fn standard(bus: CanBusId, id: u32, data: [u8; 8]) -> Self {
        Self {
            bus,
            id,
            extended: false,
            len: 8,
            data,
        }
    }

    #[inline]
    pub const fn standard_len(bus: CanBusId, id: u32, len: u8, data: [u8; 8]) -> Self {
        Self {
            bus,
            id,
            extended: false,
            len,
            data,
        }
    }

    #[inline]
    pub const fn extended(bus: CanBusId, id: u32, len: u8, data: [u8; 8]) -> Self {
        Self {
            bus,
            id,
            extended: true,
            len,
            data,
        }
    }
}

/// 4-channel OnBoard Timer PWM output update.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PwmOutputFrame {
    pub port_id: u8,
    pub pwm_period_us: u16,
    pub channels: [u16; 4],
}

/// 4-channel pre-encoded DSHOT600 output update (16-bit frame with CRC per channel).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DshotOutputFrame {
    pub dshot_id: u8,
    pub raw_throttles: [u16; 4],
    pub packets: [u16; 4],
}

/// External UART 16-channel PWM servo controller output update.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExternalPwmOutputFrame {
    pub uart_id: u8,
    pub pwm_period_us: u16,
    pub channel_num: u8,
    pub channels: [u16; MAX_EXTERNAL_PWM_CHANNELS],
}

impl ExternalPwmOutputFrame {
    /// Encode a framed binary packet (`[0xAA, 0x55, ch_num, period_lo, period_hi, ch_0..N_le, xor_crc]`)
    /// for transmission over STM32 UART DMA. Returns total bytes written.
    pub fn encode_uart_frame(&self, dst: &mut [u8]) -> usize {
        let count = (self.channel_num as usize).min(MAX_EXTERNAL_PWM_CHANNELS);
        let total = 5 + count * 2 + 1;
        if dst.len() < total {
            return 0;
        }
        dst[0] = 0xAA;
        dst[1] = 0x55;
        dst[2] = count as u8;
        let per = self.pwm_period_us.to_le_bytes();
        dst[3] = per[0];
        dst[4] = per[1];
        let mut crc = dst[2] ^ dst[3] ^ dst[4];
        for i in 0..count {
            let b = self.channels[i].to_le_bytes();
            let off = 5 + i * 2;
            dst[off] = b[0];
            dst[off + 1] = b[1];
            crc ^= b[0] ^ b[1];
        }
        dst[5 + count * 2] = crc;
        total
    }
}

/// Fixed-capacity collection of hardware actions emitted by one cycle of [`crate::UniversalSlaveRuntime`].
#[derive(Debug, Clone)]
pub struct SlaveOutputs {
    can_tx: [CanFrame; MAX_CAN_TX_PER_CYCLE],
    can_tx_len: usize,
    pwm_out: [PwmOutputFrame; MAX_PWM_OUT_PER_CYCLE],
    pwm_out_len: usize,
    dshot_out: [DshotOutputFrame; MAX_DSHOT_OUT_PER_CYCLE],
    dshot_out_len: usize,
    ext_pwm_out: [ExternalPwmOutputFrame; MAX_EXT_PWM_OUT_PER_CYCLE],
    ext_pwm_out_len: usize,
    pub reboot_requested: bool,
}

impl Default for SlaveOutputs {
    fn default() -> Self {
        Self::new()
    }
}

impl SlaveOutputs {
    pub const fn new() -> Self {
        Self {
            can_tx: [CanFrame {
                bus: CanBusId::Can1,
                id: 0,
                extended: false,
                len: 0,
                data: [0u8; 8],
            }; MAX_CAN_TX_PER_CYCLE],
            can_tx_len: 0,
            pwm_out: [PwmOutputFrame {
                port_id: 0,
                pwm_period_us: 0,
                channels: [0u16; 4],
            }; MAX_PWM_OUT_PER_CYCLE],
            pwm_out_len: 0,
            dshot_out: [DshotOutputFrame {
                dshot_id: 0,
                raw_throttles: [0u16; 4],
                packets: [0u16; 4],
            }; MAX_DSHOT_OUT_PER_CYCLE],
            dshot_out_len: 0,
            ext_pwm_out: [ExternalPwmOutputFrame {
                uart_id: 0,
                pwm_period_us: 0,
                channel_num: 0,
                channels: [0u16; MAX_EXTERNAL_PWM_CHANNELS],
            }; MAX_EXT_PWM_OUT_PER_CYCLE],
            ext_pwm_out_len: 0,
            reboot_requested: false,
        }
    }

    #[inline]
    pub fn clear(&mut self) {
        self.can_tx_len = 0;
        self.pwm_out_len = 0;
        self.dshot_out_len = 0;
        self.ext_pwm_out_len = 0;
        self.reboot_requested = false;
    }

    #[inline]
    pub fn push_can(&mut self, frame: CanFrame) -> bool {
        if self.can_tx_len < MAX_CAN_TX_PER_CYCLE {
            self.can_tx[self.can_tx_len] = frame;
            self.can_tx_len += 1;
            true
        } else {
            false
        }
    }

    #[inline]
    pub fn push_pwm(&mut self, frame: PwmOutputFrame) -> bool {
        if self.pwm_out_len < MAX_PWM_OUT_PER_CYCLE {
            self.pwm_out[self.pwm_out_len] = frame;
            self.pwm_out_len += 1;
            true
        } else {
            false
        }
    }

    #[inline]
    pub fn push_dshot(&mut self, frame: DshotOutputFrame) -> bool {
        if self.dshot_out_len < MAX_DSHOT_OUT_PER_CYCLE {
            self.dshot_out[self.dshot_out_len] = frame;
            self.dshot_out_len += 1;
            true
        } else {
            false
        }
    }

    #[inline]
    pub fn push_ext_pwm(&mut self, frame: ExternalPwmOutputFrame) -> bool {
        if self.ext_pwm_out_len < MAX_EXT_PWM_OUT_PER_CYCLE {
            self.ext_pwm_out[self.ext_pwm_out_len] = frame;
            self.ext_pwm_out_len += 1;
            true
        } else {
            false
        }
    }

    #[inline]
    pub fn can_frames(&self) -> &[CanFrame] {
        &self.can_tx[..self.can_tx_len]
    }

    #[inline]
    pub fn pwm_frames(&self) -> &[PwmOutputFrame] {
        &self.pwm_out[..self.pwm_out_len]
    }

    #[inline]
    pub fn dshot_frames(&self) -> &[DshotOutputFrame] {
        &self.dshot_out[..self.dshot_out_len]
    }

    #[inline]
    pub fn ext_pwm_frames(&self) -> &[ExternalPwmOutputFrame] {
        &self.ext_pwm_out[..self.ext_pwm_out_len]
    }
}
