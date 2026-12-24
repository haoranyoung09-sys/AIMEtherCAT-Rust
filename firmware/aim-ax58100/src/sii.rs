//! Pure `#![no_std]` ETG.1000 SII (Slave Information Interface) EEPROM binary image generator
//! for ASIX AX58100 AIM Universal Modules (`0x03` standard 80/80B and `0x04` Large PDO 80/112B).
//!
//! The generated image can be flashed directly into the AX58100's on-chip EEPROM via
//! SOEM `eepromtool` or TwinCAT ESI programmer so the ESC boots with SPI Mode 3 PDI,
//! Vendor ID `0x00000000`, Product Code `0x03`/`0x04`, CoE Mailbox (SM0/SM1), and
//! exact RxPDO/TxPDO SyncManager sizes (SM2/SM3).

use aim_ecat_protocol::pdo::{AIM_VENDOR_ID, AimModuleSpec};

use crate::regs::addr;

/// Standard AX58100 SII EEPROM image size (`512` bytes / 4 Kbit, fits all AX58100 variants).
pub const SII_IMAGE_LEN: usize = 512;

/// Compute the ETG.1000 SII header CRC-8 (polynomial `0x07`, init `0xFF`, MSB-first)
/// over bytes `0..14` (words `0x0000..0x0006`).
pub const fn sii_header_crc8(header14: &[u8]) -> u8 {
    let mut crc: u8 = 0xFF;
    let mut i = 0usize;
    let limit = if header14.len() < 14 {
        header14.len()
    } else {
        14
    };
    while i < limit {
        crc ^= header14[i];
        let mut bit = 0u8;
        while bit < 8 {
            if (crc & 0x80) != 0 {
                crc = (crc << 1) ^ 0x07;
            } else {
                crc <<= 1;
            }
            bit += 1;
        }
        i += 1;
    }
    crc
}

/// Verify the ETG.1000 SII header CRC-8 stored in byte 14 (`word 0x0007` low byte).
#[inline]
pub const fn sii_crc8_valid(image: &[u8]) -> bool {
    if image.len() < 16 {
        return false;
    }
    image[14] == sii_header_crc8(image)
}

/// Generate a complete, ready-to-flash 512-byte AX58100 SII EEPROM binary image.
///
/// Configures:
/// - SPI Slave PDI (`0x0080`), SPI Mode 3 + active-low push-pull IRQ (`0x0203`)
/// - Vendor ID = `0x0000_0000`, Product Code = `spec.product_code`, Serial Number = `sn`
/// - Standard Mailbox SM0 (`0x1000`, 128B) / SM1 (`0x1080`, 128B) with CoE enabled (`0x0004`)
/// - Process Data SM2 (`0x1100`, `rx_wire_len`) / SM3 (`0x1200`, `tx_wire_len`)
/// - SII Categories: `STRINGS (0x000A)`, `GENERAL (0x001E)`, `FMMU (0x0028)`,
///   `SYNCM (0x0029)`, `TXPDO (0x0032)`, `RXPDO (0x0033)`, and `END (0xFFFF)`.
pub fn generate_ax58100_sii(spec: AimModuleSpec, sn: u32) -> [u8; SII_IMAGE_LEN] {
    let mut img = [0xFFu8; SII_IMAGE_LEN];
    // Zero fixed header region (words 0x0000..0x0040 = bytes 0..128)
    img[..128].fill(0);

    // Words 0x0000..0x0006: PDI Control & Configuration
    put_u16(&mut img, 0x0000, 0x0080); // PDI Control: SPI Slave (0x80)
    put_u16(&mut img, 0x0001, 0x0203); // PDI Config: SPI Mode 3 (0x03), active-low push-pull IRQ
    put_u16(&mut img, 0x0002, 0x0000); // Sync Impulse Length
    put_u16(&mut img, 0x0003, 0x0000); // PDI Config2
    put_u16(&mut img, 0x0004, 0x0000); // Configured Station Alias
    put_u16(&mut img, 0x0005, 0x0000);
    put_u16(&mut img, 0x0006, 0x0000);

    // Word 0x0007: ETG.1000 Checksum over bytes 0..14
    let crc = sii_header_crc8(&img[..14]);
    put_u16(&mut img, 0x0007, u16::from(crc));

    // Words 0x0008..0x000F: Identity (Vendor ID, Product Code, Revision, Serial Number)
    put_u32(&mut img, 0x0008, AIM_VENDOR_ID);
    put_u32(&mut img, 0x000A, spec.product_code);
    put_u32(&mut img, 0x000C, 0x0001_0008); // Revision 1.0, SW rev 8
    put_u32(&mut img, 0x000E, sn);

    // Words 0x0018..0x001C: Standard Mailbox Configuration (SM0/SM1) + Supported Protocols (CoE)
    put_u16(&mut img, 0x0018, addr::DEFAULT_SM0_ADDR);
    put_u16(&mut img, 0x0019, addr::DEFAULT_SM0_LEN);
    put_u16(&mut img, 0x001A, addr::DEFAULT_SM1_ADDR);
    put_u16(&mut img, 0x001B, addr::DEFAULT_SM1_LEN);
    put_u16(&mut img, 0x001C, 0x0004); // Mailbox protocol bit 2 = CoE

    // Words 0x003E..0x003F: EEPROM size (0x000F = 16 Kbit / 2 KB AX58100 internal EEPROM) & Version
    put_u16(&mut img, 0x003E, 0x000F);
    put_u16(&mut img, 0x003F, 0x0001);

    // Build SII Categories starting at byte offset 128 (word 0x0040)
    let mut cur = 128usize;

    // 1. Category 0x000A: STRINGS ([1]=name, [2]="AIM")
    {
        let name = spec.name.as_bytes();
        let group = b"AIM";
        let raw_len = 1 + 1 + name.len() + 1 + group.len();
        let padded_len = (raw_len + 1) & !1;
        cur = write_cat_header(&mut img, cur, 0x000A, (padded_len / 2) as u16);
        let start = cur;
        img[cur] = 2; // 2 strings
        cur += 1;
        img[cur] = name.len() as u8;
        cur += 1;
        img[cur..cur + name.len()].copy_from_slice(name);
        cur += name.len();
        img[cur] = group.len() as u8;
        cur += 1;
        img[cur..cur + group.len()].copy_from_slice(group);
        cur += group.len();
        if cur - start < padded_len {
            img[cur] = 0;
            cur += 1;
        }
    }

    // 2. Category 0x001E: GENERAL (32 bytes = 16 words)
    {
        cur = write_cat_header(&mut img, cur, 0x001E, 16);
        let base = cur;
        img[base..base + 32].fill(0);
        img[base] = 2; // GroupIdx -> "AIM"
        img[base + 1] = 2; // ImgIdx -> "AIM"
        img[base + 2] = 1; // OrderIdx -> module name
        img[base + 3] = 1; // NameIdx -> module name
        img[base + 5] = 0x01; // CoE Details: Enable SDO
        cur += 32;
    }

    // 3. Category 0x0028: FMMU (4 bytes = 2 words: Outputs, Inputs, MbxState, pad)
    {
        cur = write_cat_header(&mut img, cur, 0x0028, 2);
        img[cur] = 0x01; // FMMU0: Outputs
        img[cur + 1] = 0x02; // FMMU1: Inputs
        img[cur + 2] = 0x03; // FMMU2: SyncM status
        img[cur + 3] = 0x00;
        cur += 4;
    }

    // 4. Category 0x0029: SyncManager (4 * 8 bytes = 16 words)
    {
        cur = write_cat_header(&mut img, cur, 0x0029, 16);
        let sms: [(u16, u16, u8, u8, u8); 4] = [
            (
                addr::DEFAULT_SM0_ADDR,
                addr::DEFAULT_SM0_LEN,
                0x26,
                0x01,
                0x01,
            ), // SM0 MbxOut
            (
                addr::DEFAULT_SM1_ADDR,
                addr::DEFAULT_SM1_LEN,
                0x22,
                0x01,
                0x02,
            ), // SM1 MbxIn
            (
                addr::DEFAULT_SM2_ADDR,
                spec.rx_wire_len() as u16,
                0x64,
                0x01,
                0x03,
            ), // SM2 RxPDO
            (
                addr::DEFAULT_SM3_ADDR,
                spec.tx_wire_len() as u16,
                0x20,
                0x01,
                0x04,
            ), // SM3 TxPDO
        ];
        for (start_addr, len, ctrl, enable, sm_type) in sms {
            img[cur..cur + 2].copy_from_slice(&start_addr.to_le_bytes());
            img[cur + 2..cur + 4].copy_from_slice(&len.to_le_bytes());
            img[cur + 4] = ctrl;
            img[cur + 5] = 0x00; // status
            img[cur + 6] = enable;
            img[cur + 7] = sm_type;
            cur += 8;
        }
    }

    // 5. Category 0x0032: TXPDO (`0x1A00` mapped to SM3)
    {
        let tx_chunks = (spec.slave_to_master_buf_len / 8) as u8;
        let entries = 1 + tx_chunks;
        let words = 4 + (entries as u16) * 4;
        cur = write_cat_header(&mut img, cur, 0x0032, words);
        cur = write_pdo_header(&mut img, cur, 0x1A00, entries, 3, 1);
        cur = write_pdo_entry(&mut img, cur, 0x6000, 1, 0, 0x05, 8); // u8 slave_status
        for idx in 0..tx_chunks {
            cur = write_pdo_entry(&mut img, cur, 0x6000, 2 + idx, 0, 0x1B, 64); // u64 chunk
        }
    }

    // 6. Category 0x0033: RXPDO (`0x1600` mapped to SM2)
    {
        let rx_chunks = (spec.master_to_slave_buf_len / 8) as u8;
        let entries = 1 + rx_chunks;
        let words = 4 + (entries as u16) * 4;
        cur = write_cat_header(&mut img, cur, 0x0033, words);
        cur = write_pdo_header(&mut img, cur, 0x1600, entries, 2, 1);
        cur = write_pdo_entry(&mut img, cur, 0x7000, 1, 0, 0x05, 8); // u8 master_status
        for idx in 0..rx_chunks {
            cur = write_pdo_entry(&mut img, cur, 0x7000, 2 + idx, 0, 0x1B, 64); // u64 chunk
        }
    }

    // Category End Marker `0xFFFF`
    if cur + 2 <= SII_IMAGE_LEN {
        img[cur] = 0xFF;
        img[cur + 1] = 0xFF;
    }

    img
}

fn put_u16(buf: &mut [u8], word_addr: usize, val: u16) {
    let off = word_addr * 2;
    buf[off..off + 2].copy_from_slice(&val.to_le_bytes());
}

fn put_u32(buf: &mut [u8], word_addr: usize, val: u32) {
    let off = word_addr * 2;
    buf[off..off + 4].copy_from_slice(&val.to_le_bytes());
}

fn write_cat_header(buf: &mut [u8], cur: usize, cat_type: u16, word_size: u16) -> usize {
    buf[cur..cur + 2].copy_from_slice(&cat_type.to_le_bytes());
    buf[cur + 2..cur + 4].copy_from_slice(&word_size.to_le_bytes());
    cur + 4
}

fn write_pdo_header(
    buf: &mut [u8],
    cur: usize,
    pdo_index: u16,
    entries: u8,
    sync_manager: u8,
    name_idx: u8,
) -> usize {
    buf[cur..cur + 2].copy_from_slice(&pdo_index.to_le_bytes());
    buf[cur + 2] = entries;
    buf[cur + 3] = sync_manager;
    buf[cur + 4] = 0; // DC sync
    buf[cur + 5] = name_idx;
    buf[cur + 6] = 0x10; // Flags: Fixed content
    buf[cur + 7] = 0x00;
    cur + 8
}

fn write_pdo_entry(
    buf: &mut [u8],
    cur: usize,
    index: u16,
    subindex: u8,
    name_idx: u8,
    data_type: u8,
    bit_len: u8,
) -> usize {
    buf[cur..cur + 2].copy_from_slice(&index.to_le_bytes());
    buf[cur + 2] = subindex;
    buf[cur + 3] = name_idx;
    buf[cur + 4] = data_type;
    buf[cur + 5] = bit_len;
    buf[cur + 6] = 0;
    buf[cur + 7] = 0;
    cur + 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sii_eeprom_image_valid_crc_and_identity() {
        let img = generate_ax58100_sii(AimModuleSpec::H750_UNIVERSAL, 4587574);
        assert!(sii_crc8_valid(&img));
        assert_eq!(u16::from_le_bytes([img[0], img[1]]), 0x0080); // SPI PDI
        assert_eq!(u16::from_le_bytes([img[2], img[3]]), 0x0203); // SPI Mode 3
        assert_eq!(
            u32::from_le_bytes([img[16], img[17], img[18], img[19]]),
            0x0000_0000
        );
        assert_eq!(
            u32::from_le_bytes([img[20], img[21], img[22], img[23]]),
            0x03
        );
        assert_eq!(
            u32::from_le_bytes([img[28], img[29], img[30], img[31]]),
            4587574
        );

        let img_large = generate_ax58100_sii(AimModuleSpec::H750_UNIVERSAL_LARGE_PDO, 1008601);
        assert!(sii_crc8_valid(&img_large));
        assert_eq!(
            u32::from_le_bytes([img_large[20], img_large[21], img_large[22], img_large[23]]),
            0x04
        );
        assert_eq!(
            u32::from_le_bytes([img_large[28], img_large[29], img_large[30], img_large[31]]),
            1008601
        );
    }
}
