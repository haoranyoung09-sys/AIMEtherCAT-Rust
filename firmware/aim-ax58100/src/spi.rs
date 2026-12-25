//! Exact ASIX AX58100 / Beckhoff ET1100 SPI PDI byte-level transport (`#![no_std]`).
//!
//! Protocol reference (ET1100 Hardware Data Sheet Section II, AX58100 SPI Slave PDI):
//! - SPI Mode 3 (CPOL=1, CPHA=1) or Mode 0, MSB first, up to 20–30 MHz.
//! - 2-byte address phase for `addr <= 0x1FFF`:
//!   - `hdr[0] = (addr >> 5) as u8`
//!   - `hdr[1] = (((addr & 0x1F) << 3) | cmd) as u8`
//! - 3-byte extended address phase for `addr > 0x1FFF`:
//!   - `hdr[0] = (addr >> 5) as u8`
//!   - `hdr[1] = (((addr & 0x1F) << 3) | CMD_ADDR_EXT) as u8`
//!   - `hdr[2] = (((addr >> 8) & 0xE0) | (cmd << 2)) as u8`
//! - During bytes `0..2` of the address phase, the ESC simultaneously returns the 16-bit
//!   `AL Event Request` register (`0x0220`) on MISO (little-endian).
//! - For Read with Wait State (`CMD_READ_WS = 0b011`), one dummy `0xFF` byte follows the address
//!   phase; during the data phase, MOSI transmits `0x00` for bytes `0..len-1` and `0xFF` for the
//!   final byte to terminate the read burst.

/// ET1100 / AX58100 3-bit SPI PDI commands.
pub mod cmd {
    pub const NOP: u8 = 0b000;
    pub const READ: u8 = 0b010;
    pub const READ_WS: u8 = 0b011;
    pub const WRITE: u8 = 0b100;
    pub const ADDR_EXT: u8 = 0b110;
}

/// Maximum single SPI burst transfer size (covers 128B mailbox or 113B Large PDO).
pub const MAX_SPI_BURST: usize = 256;

/// Single segment inside a `CS#`-framed SPI transaction.
pub enum SpiSegment<'a> {
    /// Transmit `tx` bytes while discarding MISO.
    Write(&'a [u8]),
    /// Full-duplex transfer: clock out `tx` while capturing MISO into `rx` (same length).
    Transfer(&'a mut [u8], &'a [u8]),
}

/// Minimal zero-dependency `CS#`-framed SPI bus trait for the AX58100 ESC.
///
/// Implemented directly by `aim-h7-universal` over `embassy_stm32::spi::Spi` + `CS#` GPIO,
/// or by any `embedded_hal::spi::SpiDevice` wrapper in downstream firmware crates.
pub trait EscSpiBus {
    type Error;

    /// Execute all `segments` atomically under a single asserted `CS#` low pulse.
    fn transaction(&mut self, segments: &mut [SpiSegment<'_>]) -> Result<(), Self::Error>;
}

/// Low-level SPI PDI transport for the ASIX AX58100 ESC.
pub struct Ax58100Spi<SPI> {
    spi: SPI,
    use_wait_state: bool,
    last_al_event: u16,
}

impl<SPI> Ax58100Spi<SPI> {
    /// Wrap an [`EscSpiBus`] (which manages the AX58100 `CS#` line automatically).
    ///
    /// Wait-state reads (`CMD_READ_WS`) are enabled by default for reliable 20+ MHz STM32H7 SPI clocks.
    pub const fn new(spi: SPI) -> Self {
        Self {
            spi,
            use_wait_state: true,
            last_al_event: 0,
        }
    }

    /// Enable or disable the 1-byte `0xFF` read wait state (`CMD_READ_WS` vs `CMD_READ`).
    pub fn set_wait_state(&mut self, enable: bool) {
        self.use_wait_state = enable;
    }

    /// Most recent `AL Event Request` (`0x0220`) returned on MISO during the last SPI address phase.
    #[inline]
    pub const fn last_al_event(&self) -> u16 {
        self.last_al_event
    }

    /// Borrow the underlying SPI device (useful in tests/diagnostics).
    #[inline]
    pub fn inner(&self) -> &SPI {
        &self.spi
    }

    /// Mutably borrow the underlying SPI device.
    #[inline]
    pub fn inner_mut(&mut self) -> &mut SPI {
        &mut self.spi
    }
}

/// Encode the 2-byte or 3-byte ET1100/AX58100 SPI address/command header.
#[inline]
pub fn encode_spi_header(addr: u16, command: u8) -> ([u8; 3], usize) {
    let b0 = ((addr >> 5) & 0xFF) as u8;
    if addr <= 0x1FFF {
        let b1 = (((addr & 0x1F) << 3) as u8) | (command & 0x07);
        ([b0, b1, 0], 2)
    } else {
        let b1 = (((addr & 0x1F) << 3) as u8) | cmd::ADDR_EXT;
        let b2 = (((addr >> 8) & 0xE0) as u8) | ((command & 0x07) << 2);
        ([b0, b1, b2], 3)
    }
}

impl<SPI: EscSpiBus> Ax58100Spi<SPI> {
    /// Read `dst.len()` bytes starting at ESC register/RAM address `addr`.
    /// Returns the `AL Event Request` register captured during the address phase.
    pub fn read(&mut self, addr: u16, dst: &mut [u8]) -> Result<u16, SPI::Error> {
        if dst.is_empty() {
            return Ok(self.last_al_event);
        }
        let read_cmd = if self.use_wait_state {
            cmd::READ_WS
        } else {
            cmd::READ
        };

        let mut offset = 0usize;
        while offset < dst.len() {
            let chunk = (dst.len() - offset).min(MAX_SPI_BURST);
            let burst_addr = addr.wrapping_add(offset as u16);
            let (hdr, hdr_len) = encode_spi_header(burst_addr, read_cmd);
            let mut hdr_rx = [0u8; 3];
            let ws_tx = [0xFFu8; 1];
            let mut ws_rx = [0u8; 1];

            // Use an 8-byte stack buffer for register reads so `read_u8`/`read_u16` avoid
            // zero-initializing 256 bytes on the stack per ESC register poll.
            if chunk <= 8 {
                let mut tx_small = [0x00u8; 8];
                tx_small[chunk - 1] = 0xFF;
                if self.use_wait_state {
                    let mut segs = [
                        SpiSegment::Transfer(&mut hdr_rx[..hdr_len], &hdr[..hdr_len]),
                        SpiSegment::Transfer(&mut ws_rx, &ws_tx),
                        SpiSegment::Transfer(&mut dst[offset..offset + chunk], &tx_small[..chunk]),
                    ];
                    self.spi.transaction(&mut segs)?;
                } else {
                    let mut segs = [
                        SpiSegment::Transfer(&mut hdr_rx[..hdr_len], &hdr[..hdr_len]),
                        SpiSegment::Transfer(&mut dst[offset..offset + chunk], &tx_small[..chunk]),
                    ];
                    self.spi.transaction(&mut segs)?;
                }
            } else {
                let mut tx_dummy = [0x00u8; MAX_SPI_BURST];
                // Terminate every CS#-framed SPI read burst with 0xFF on the final MOSI byte.
                tx_dummy[chunk - 1] = 0xFF;
                if self.use_wait_state {
                    let mut segs = [
                        SpiSegment::Transfer(&mut hdr_rx[..hdr_len], &hdr[..hdr_len]),
                        SpiSegment::Transfer(&mut ws_rx, &ws_tx),
                        SpiSegment::Transfer(&mut dst[offset..offset + chunk], &tx_dummy[..chunk]),
                    ];
                    self.spi.transaction(&mut segs)?;
                } else {
                    let mut segs = [
                        SpiSegment::Transfer(&mut hdr_rx[..hdr_len], &hdr[..hdr_len]),
                        SpiSegment::Transfer(&mut dst[offset..offset + chunk], &tx_dummy[..chunk]),
                    ];
                    self.spi.transaction(&mut segs)?;
                }
            }
            self.last_al_event = u16::from_le_bytes([hdr_rx[0], hdr_rx[1]]);
            offset += chunk;
        }
        Ok(self.last_al_event)
    }

    /// Write `src` bytes starting at ESC register/RAM address `addr`.
    /// Returns the `AL Event Request` register captured during the address phase.
    pub fn write(&mut self, addr: u16, src: &[u8]) -> Result<u16, SPI::Error> {
        if src.is_empty() {
            return Ok(self.last_al_event);
        }
        let (hdr, hdr_len) = encode_spi_header(addr, cmd::WRITE);
        let mut hdr_rx = [0u8; 3];
        let mut segs = [
            SpiSegment::Transfer(&mut hdr_rx[..hdr_len], &hdr[..hdr_len]),
            SpiSegment::Write(src),
        ];
        self.spi.transaction(&mut segs)?;
        self.last_al_event = u16::from_le_bytes([hdr_rx[0], hdr_rx[1]]);
        Ok(self.last_al_event)
    }

    #[inline]
    pub fn read_u8(&mut self, addr: u16) -> Result<u8, SPI::Error> {
        let mut b = [0u8; 1];
        self.read(addr, &mut b)?;
        Ok(b[0])
    }

    #[inline]
    pub fn read_u16(&mut self, addr: u16) -> Result<u16, SPI::Error> {
        let mut b = [0u8; 2];
        self.read(addr, &mut b)?;
        Ok(u16::from_le_bytes(b))
    }

    #[inline]
    pub fn write_u16(&mut self, addr: u16, value: u16) -> Result<u16, SPI::Error> {
        self.write(addr, &value.to_le_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spi_header_2byte_and_3byte_encoding() {
        // 0x0130 (AL_STATUS) with READ_WS (0b011):
        // b0 = 0x0130 >> 5 = 0x09, b1 = ((0x0130 & 0x1F) << 3) | 0b011 = (0x10 << 3) | 3 = 0x83
        let (hdr, len) = encode_spi_header(0x0130, cmd::READ_WS);
        assert_eq!(len, 2);
        assert_eq!(&hdr[..2], &[0x09, 0x83]);

        // Extended address > 0x1FFF: 0x2000 with WRITE (0b100)
        let (hdr3, len3) = encode_spi_header(0x2000, cmd::WRITE);
        assert_eq!(len3, 3);
        assert_eq!(hdr3[1] & 0x07, cmd::ADDR_EXT);
        assert_eq!((hdr3[2] >> 2) & 0x07, cmd::WRITE);
        assert_eq!(hdr3[2] & 0xE0, 0x20);
    }
}
