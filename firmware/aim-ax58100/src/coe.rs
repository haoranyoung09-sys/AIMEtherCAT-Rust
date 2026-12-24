//! Pure `#![no_std]` EtherCAT Mailbox (SM0/SM1) and CoE SDO server for AIM Universal Modules.
//!
//! Serves all CoE objects required by `AIMEtherCAT/EcatV2_Master`, `aim-ecat-master`, and SOEM/ethercrab:
//! - `0x1000:00`: Device Type (`u32`)
//! - `0x1008:00`: Manufacturer Device Name (ASCII string)
//! - `0x100A:00`: Manufacturer Software Version (`"008"`, 3-byte ASCII)
//! - `0x1018:00..04`: Identity Object (Vendor ID, Product Code, Revision, 32-bit Serial Number)
//! - `0x1C12:00..01` / `0x1C13:00..01`: SyncManager 2/3 PDO Assignment
//! - `0x8000:00`: AIM `sdo_len` (`u16` LE, Read/Write -> updates `UniversalSlaveRuntime`)

use aim_ecat_protocol::pdo::{AIM_VENDOR_ID, sdo};
use aim_slave_core::UniversalSlaveRuntime;

/// Standard EtherCAT Mailbox Header size (6 bytes).
pub const MBX_HEADER_LEN: usize = 6;
/// CoE Service Header size (2 bytes).
pub const COE_HEADER_LEN: usize = 2;
/// Minimum SDO Expedited frame size (8 bytes: cmd + index(2) + subindex + data(4)).
pub const SDO_HEADER_LEN: usize = 8;
/// Minimum total CoE SDO mailbox frame length (`6 + 2 + 8 = 16` bytes).
pub const MIN_COE_SDO_FRAME_LEN: usize = MBX_HEADER_LEN + COE_HEADER_LEN + SDO_HEADER_LEN;

/// EtherCAT Mailbox Protocol Type for CoE (`0x03`).
pub const MBX_TYPE_COE: u8 = 0x03;

/// CoE service codes (bits `[15:12]` of CoE header).
pub const COE_SERVICE_SDO_REQ: u16 = 0x02;
pub const COE_SERVICE_SDO_RES: u16 = 0x03;

/// Standard CANopen / CoE SDO abort codes.
pub mod abort {
    pub const READ_ONLY: u32 = 0x0601_0002;
    pub const OBJECT_NOT_FOUND: u32 = 0x0602_0000;
    pub const SUBINDEX_NOT_FOUND: u32 = 0x0609_0011;
    pub const VALUE_TOO_HIGH: u32 = 0x0609_0031;
    pub const GENERAL_ERROR: u32 = 0x0800_0000;
}

/// Process a raw EtherCAT Mailbox request read from SM0 and write the reply into `resp_buf`.
///
/// Returns `Some(reply_len)` when a response should be written to SM1, or `None` if the frame
/// is not a valid CoE SDO request.
pub fn handle_coe_mailbox(
    req_buf: &[u8],
    resp_buf: &mut [u8],
    runtime: &mut UniversalSlaveRuntime,
) -> Option<usize> {
    if req_buf.len() < MIN_COE_SDO_FRAME_LEN || resp_buf.len() < MIN_COE_SDO_FRAME_LEN {
        return None;
    }

    let mbx_len = u16::from_le_bytes([req_buf[0], req_buf[1]]) as usize;
    let mbx_addr = u16::from_le_bytes([req_buf[2], req_buf[3]]);
    let mbx_type = req_buf[5] & 0x0F;
    let mbx_cnt = (req_buf[5] >> 4) & 0x07;

    if mbx_type != MBX_TYPE_COE || mbx_len < COE_HEADER_LEN + SDO_HEADER_LEN {
        return None;
    }

    let coe_hdr = u16::from_le_bytes([req_buf[6], req_buf[7]]);
    let coe_service = (coe_hdr >> 12) & 0x0F;
    if coe_service != COE_SERVICE_SDO_REQ {
        return None;
    }

    let sdo_cmd = req_buf[8];
    let ccs = (sdo_cmd >> 5) & 0x07;
    let index = u16::from_le_bytes([req_buf[9], req_buf[10]]);
    let subindex = req_buf[11];

    resp_buf.fill(0);

    let reply_sdo_len = match ccs {
        // SDO Initiate Upload Request (Master reads from Slave)
        2 => handle_sdo_upload(index, subindex, runtime, &mut resp_buf[8..]),
        // SDO Initiate Download Request (Master writes to Slave)
        1 => {
            let expedited = (sdo_cmd & 0x02) != 0;
            let size_indicated = (sdo_cmd & 0x01) != 0;
            let data = if expedited {
                let n = if size_indicated {
                    ((sdo_cmd >> 2) & 0x03) as usize
                } else {
                    0
                };
                let data_len = 4usize.saturating_sub(n);
                &req_buf[12..12 + data_len]
            } else {
                // Normal (non-expedited) single-mailbox download
                let total_len =
                    u32::from_le_bytes([req_buf[12], req_buf[13], req_buf[14], req_buf[15]])
                        as usize;
                let end = (16 + total_len).min(req_buf.len());
                &req_buf[16..end]
            };
            handle_sdo_download(index, subindex, data, runtime, &mut resp_buf[8..])
        }
        _ => write_sdo_abort(index, subindex, abort::GENERAL_ERROR, &mut resp_buf[8..]),
    };

    let coe_payload_len = (COE_HEADER_LEN + reply_sdo_len) as u16;
    resp_buf[0..2].copy_from_slice(&coe_payload_len.to_le_bytes());
    resp_buf[2..4].copy_from_slice(&mbx_addr.to_le_bytes());
    resp_buf[4] = 0; // channel=0, priority=0
    resp_buf[5] = MBX_TYPE_COE | ((mbx_cnt & 0x07) << 4);

    let reply_coe_hdr = COE_SERVICE_SDO_RES << 12;
    resp_buf[6..8].copy_from_slice(&reply_coe_hdr.to_le_bytes());

    Some(MBX_HEADER_LEN + COE_HEADER_LEN + reply_sdo_len)
}

fn handle_sdo_upload(
    index: u16,
    subindex: u8,
    runtime: &UniversalSlaveRuntime,
    out: &mut [u8],
) -> usize {
    let spec = runtime.spec();
    // Each 64-bit chunk covers 8 bytes of payload after the 1-byte status header.
    let rx_chunks = (spec.master_to_slave_buf_len / 8) as u8;
    let tx_chunks = (spec.slave_to_master_buf_len / 8) as u8;

    match (index, subindex) {
        (0x1000, 0x00) => write_expedited_upload(index, subindex, &0u32.to_le_bytes(), out),
        (0x1008, 0x00) => {
            let name = spec.name.as_bytes();
            write_normal_upload(index, subindex, name, out)
        }
        (0x1009, 0x00) => write_expedited_upload(index, subindex, b"2.0", out),
        (sdo::INDEX_SW_VERSION, sdo::SUBINDEX_SW_VERSION) => {
            let sw = runtime.sw_rev_ascii();
            write_expedited_upload(index, subindex, &sw, out)
        }
        (sdo::INDEX_IDENTITY, 0x00) => write_expedited_upload(index, subindex, &[4u8], out),
        (sdo::INDEX_IDENTITY, 0x01) => {
            write_expedited_upload(index, subindex, &AIM_VENDOR_ID.to_le_bytes(), out)
        }
        (sdo::INDEX_IDENTITY, 0x02) => {
            write_expedited_upload(index, subindex, &spec.product_code.to_le_bytes(), out)
        }
        (sdo::INDEX_IDENTITY, 0x03) => {
            write_expedited_upload(index, subindex, &1u32.to_le_bytes(), out)
        }
        (sdo::INDEX_IDENTITY, sdo::SUBINDEX_SERIAL_NUMBER) => {
            write_expedited_upload(index, subindex, &runtime.sn().to_le_bytes(), out)
        }
        (sdo::INDEX_IDENTITY, _) => {
            write_sdo_abort(index, subindex, abort::SUBINDEX_NOT_FOUND, out)
        }
        // SyncManager Communication Types (`0x1C00`)
        (0x1C00, 0x00) => write_expedited_upload(index, subindex, &[4u8], out),
        (0x1C00, 0x01) => write_expedited_upload(index, subindex, &[1u8], out), // SM0: Mbx Out
        (0x1C00, 0x02) => write_expedited_upload(index, subindex, &[2u8], out), // SM1: Mbx In
        (0x1C00, 0x03) => write_expedited_upload(index, subindex, &[3u8], out), // SM2: Process Data Out
        (0x1C00, 0x04) => write_expedited_upload(index, subindex, &[4u8], out), // SM3: Process Data In
        (0x1C00, _) => write_sdo_abort(index, subindex, abort::SUBINDEX_NOT_FOUND, out),
        // SyncManager PDO Assignment (`0x1C12` RxPDO -> `0x1600`, `0x1C13` TxPDO -> `0x1A00`)
        (0x1C12, 0x00) | (0x1C13, 0x00) => write_expedited_upload(index, subindex, &[1u8], out),
        (0x1C12, 0x01) => write_expedited_upload(index, subindex, &0x1600u16.to_le_bytes(), out),
        (0x1C13, 0x01) => write_expedited_upload(index, subindex, &0x1A00u16.to_le_bytes(), out),
        (0x1C12, _) | (0x1C13, _) => {
            write_sdo_abort(index, subindex, abort::SUBINDEX_NOT_FOUND, out)
        }
        // RxPDO Mapping Object (`0x1600`): 1x u8 (`master_status`) + N x u64 (`master_to_slave_buf`)
        (0x1600, 0x00) => write_expedited_upload(index, subindex, &[1 + rx_chunks], out),
        (0x1600, 0x01) => {
            // 0x7000:01, 8 bits
            let entry: u32 = 0x7000_0108;
            write_expedited_upload(index, subindex, &entry.to_le_bytes(), out)
        }
        (0x1600, sub) if sub >= 2 && sub <= 1 + rx_chunks => {
            let entry: u32 = 0x7000_0040 | (u32::from(sub) << 8);
            write_expedited_upload(index, subindex, &entry.to_le_bytes(), out)
        }
        (0x1600, _) => write_sdo_abort(index, subindex, abort::SUBINDEX_NOT_FOUND, out),
        // TxPDO Mapping Object (`0x1A00`): 1x u8 (`slave_status`) + M x u64 (`slave_to_master_buf`)
        (0x1A00, 0x00) => write_expedited_upload(index, subindex, &[1 + tx_chunks], out),
        (0x1A00, 0x01) => {
            // 0x6000:01, 8 bits
            let entry: u32 = 0x6000_0108;
            write_expedited_upload(index, subindex, &entry.to_le_bytes(), out)
        }
        (0x1A00, sub) if sub >= 2 && sub <= 1 + tx_chunks => {
            let entry: u32 = 0x6000_0040 | (u32::from(sub) << 8);
            write_expedited_upload(index, subindex, &entry.to_le_bytes(), out)
        }
        (0x1A00, _) => write_sdo_abort(index, subindex, abort::SUBINDEX_NOT_FOUND, out),
        (sdo::INDEX_ARG_LEN, sdo::SUBINDEX_ARG_LEN) => write_expedited_upload(
            index,
            subindex,
            &runtime.expected_sdo_len().to_le_bytes(),
            out,
        ),
        _ => write_sdo_abort(index, subindex, abort::OBJECT_NOT_FOUND, out),
    }
}

fn handle_sdo_download(
    index: u16,
    subindex: u8,
    data: &[u8],
    runtime: &mut UniversalSlaveRuntime,
    out: &mut [u8],
) -> usize {
    match (index, subindex) {
        (sdo::INDEX_ARG_LEN, sdo::SUBINDEX_ARG_LEN) => {
            if data.len() < 2 {
                return write_sdo_abort(index, subindex, abort::GENERAL_ERROR, out);
            }
            let len = u16::from_le_bytes([data[0], data[1]]);
            if runtime.set_sdo_len(len).is_err() {
                return write_sdo_abort(index, subindex, abort::VALUE_TOO_HIGH, out);
            }
            // Download Initiate Response (`scs = 3` -> `0x60`)
            out[0] = 0x60;
            out[1..3].copy_from_slice(&index.to_le_bytes());
            out[3] = subindex;
            out[4..8].fill(0);
            SDO_HEADER_LEN
        }
        (0x1000, _) | (0x1008, _) | (sdo::INDEX_SW_VERSION, _) | (sdo::INDEX_IDENTITY, _) => {
            write_sdo_abort(index, subindex, abort::READ_ONLY, out)
        }
        _ => write_sdo_abort(index, subindex, abort::OBJECT_NOT_FOUND, out),
    }
}

fn write_expedited_upload(index: u16, subindex: u8, payload: &[u8], out: &mut [u8]) -> usize {
    let len = payload.len().min(4);
    let unused = (4 - len) as u8;
    // scs=2 (0x40) | n=(unused<<2) | e=1 (0x02) | s=1 (0x01)
    out[0] = 0x43 | (unused << 2);
    out[1..3].copy_from_slice(&index.to_le_bytes());
    out[3] = subindex;
    out[4..8].fill(0);
    out[4..4 + len].copy_from_slice(&payload[..len]);
    SDO_HEADER_LEN
}

fn write_normal_upload(index: u16, subindex: u8, payload: &[u8], out: &mut [u8]) -> usize {
    let max_copy = out.len().saturating_sub(SDO_HEADER_LEN);
    let copy_len = payload.len().min(max_copy);
    // scs=2 (0x40) | e=0 | s=1 (0x01) => 0x41
    out[0] = 0x41;
    out[1..3].copy_from_slice(&index.to_le_bytes());
    out[3] = subindex;
    out[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    out[8..8 + copy_len].copy_from_slice(&payload[..copy_len]);
    SDO_HEADER_LEN + copy_len
}

fn write_sdo_abort(index: u16, subindex: u8, code: u32, out: &mut [u8]) -> usize {
    out[0] = 0x80;
    out[1..3].copy_from_slice(&index.to_le_bytes());
    out[3] = subindex;
    out[4..8].copy_from_slice(&code.to_le_bytes());
    SDO_HEADER_LEN
}

/// Helper to build a master-side CoE SDO Expedited Upload Request mailbox frame (16 bytes).
pub fn build_sdo_upload_request(
    index: u16,
    subindex: u8,
    counter: u8,
) -> [u8; MIN_COE_SDO_FRAME_LEN] {
    let mut buf = [0u8; MIN_COE_SDO_FRAME_LEN];
    buf[0..2].copy_from_slice(&((COE_HEADER_LEN + SDO_HEADER_LEN) as u16).to_le_bytes());
    buf[5] = MBX_TYPE_COE | ((counter & 0x07) << 4);
    buf[6..8].copy_from_slice(&(COE_SERVICE_SDO_REQ << 12).to_le_bytes());
    buf[8] = 0x40; // ccs=2 (upload)
    buf[9..11].copy_from_slice(&index.to_le_bytes());
    buf[11] = subindex;
    buf
}

/// Helper to build a master-side CoE SDO Expedited Download Request mailbox frame (16 bytes).
pub fn build_sdo_download_request(
    index: u16,
    subindex: u8,
    data: &[u8],
    counter: u8,
) -> [u8; MIN_COE_SDO_FRAME_LEN] {
    let mut buf = [0u8; MIN_COE_SDO_FRAME_LEN];
    let len = data.len().min(4);
    let unused = (4 - len) as u8;
    buf[0..2].copy_from_slice(&((COE_HEADER_LEN + SDO_HEADER_LEN) as u16).to_le_bytes());
    buf[5] = MBX_TYPE_COE | ((counter & 0x07) << 4);
    buf[6..8].copy_from_slice(&(COE_SERVICE_SDO_REQ << 12).to_le_bytes());
    buf[8] = 0x23 | (unused << 2); // ccs=1 (download), e=1, s=1
    buf[9..11].copy_from_slice(&index.to_le_bytes());
    buf[11] = subindex;
    buf[12..12 + len].copy_from_slice(&data[..len]);
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_ecat_protocol::pdo::AimModuleSpec;

    #[test]
    fn coe_serves_identity_device_name_and_rejects_readonly_write() {
        let mut rt = UniversalSlaveRuntime::new(4587574, AimModuleSpec::H750_UNIVERSAL);
        let mut resp = [0u8; 128];

        // Read 0x1018:04 (Serial Number)
        let req_sn = build_sdo_upload_request(0x1018, 0x04, 1);
        let len = handle_coe_mailbox(&req_sn, &mut resp, &mut rt).unwrap();
        assert_eq!(len, 16);
        assert_eq!(
            u32::from_le_bytes([resp[12], resp[13], resp[14], resp[15]]),
            4587574
        );

        // Read 0x1008:00 (Device Name via normal upload)
        let req_name = build_sdo_upload_request(0x1008, 0x00, 2);
        let len = handle_coe_mailbox(&req_name, &mut resp, &mut rt).unwrap();
        assert_eq!(resp[8], 0x41);
        let name_len = u32::from_le_bytes([resp[12], resp[13], resp[14], resp[15]]) as usize;
        assert_eq!(&resp[16..16 + name_len], b"H750UniversalModule");
        assert_eq!(len, 16 + name_len);

        // Attempt writing read-only 0x1018:04 -> SDO Abort READ_ONLY
        let req_ro = build_sdo_download_request(0x1018, 0x04, &0u32.to_le_bytes(), 3);
        handle_coe_mailbox(&req_ro, &mut resp, &mut rt).unwrap();
        assert_eq!(resp[8], 0x80);
        assert_eq!(
            u32::from_le_bytes([resp[12], resp[13], resp[14], resp[15]]),
            abort::READ_ONLY
        );
    }
}
