//! Pure `#![no_std]` wire-level CAN, UART, I2C, and DSHOT600 peripheral codecs for STM32 slave firmware.

use aim_ecat_protocol::devices::damiao::DmControlType;
use aim_ecat_protocol::devices::dd_motor::DdMotorFeedback;
use aim_ecat_protocol::devices::lk_motor::{
    LkBroadcastMotorFeedback, LkMotorCmd, LkSingleFeedback,
};
use aim_ecat_protocol::devices::sensors::{
    Ms5837Osr, SuperCapCmd, SuperCapFeedback, SuperCapState,
};

use crate::hal::{CanBusId, CanFrame};

/// Number of timer DMA slots for one DSHOT600 frame (16 data bits + 2 low reset tail slots).
pub const DSHOT_DMA_SLOTS: usize = 18;

/// Encode a 16-bit DSHOT600 packet (`11-bit throttle + 1-bit telemetry + 4-bit XOR CRC`).
#[inline]
pub const fn encode_dshot_packet(value: u16, telemetry: bool) -> u16 {
    let clamped = if value > 2047 { 2047 } else { value };
    let packet = (clamped << 1) | (telemetry as u16);
    let crc = (packet ^ (packet >> 4) ^ (packet >> 8)) & 0x0F;
    (packet << 4) | crc
}

/// Expand a 16-bit DSHOT600 packet (MSB-first) into an 18-slot STM32 TIM CCR DMA duty waveform.
///
/// Uses standard DSHOT600 duty ratios:
/// - Bit `1`: 75.0% of `timer_arr` (`1.25 us` high in `1.67 us` period)
/// - Bit `0`: 37.5% of `timer_arr` (`0.625 us` high in `1.67 us` period)
/// - Slots `16..18`: `0` (inter-frame low reset gap)
pub const fn encode_dshot_dma_waveform(packet: u16, timer_arr: u16) -> [u16; DSHOT_DMA_SLOTS] {
    let bit1 = ((timer_arr as u32 * 3) / 4) as u16;
    let bit0 = ((timer_arr as u32 * 3) / 8) as u16;
    let mut out = [0u16; DSHOT_DMA_SLOTS];
    let mut i = 0usize;
    while i < 16 {
        let mask = 1u16 << (15 - i);
        out[i] = if (packet & mask) != 0 { bit1 } else { bit0 };
        i += 1;
    }
    out
}

/// Expand 4 DSHOT600 packets into a 4-channel interleaved STM32 TIM1 `DMAR` burst buffer (`18 * 4 = 72` words).
///
/// Layout per bit `b` (`0..18`): `[ch1_ccr, ch2_ccr, ch3_ccr, ch4_ccr]`.
pub const fn encode_dshot_dma_burst_4ch(
    packets: [u16; 4],
    timer_arr: u16,
) -> [u16; DSHOT_DMA_SLOTS * 4] {
    let w0 = encode_dshot_dma_waveform(packets[0], timer_arr);
    let w1 = encode_dshot_dma_waveform(packets[1], timer_arr);
    let w2 = encode_dshot_dma_waveform(packets[2], timer_arr);
    let w3 = encode_dshot_dma_waveform(packets[3], timer_arr);
    let mut out = [0u16; DSHOT_DMA_SLOTS * 4];
    let mut i = 0usize;
    while i < DSHOT_DMA_SLOTS {
        out[i * 4] = w0[i];
        out[i * 4 + 1] = w1[i];
        out[i * 4 + 2] = w2[i];
        out[i * 4 + 3] = w3[i];
        i += 1;
    }
    out
}

/// Return the MS5837-30BA I2C D1 (pressure) conversion command byte for the configured OSR.
#[inline]
pub const fn ms5837_d1_cmd(osr: Ms5837Osr) -> u8 {
    match osr {
        Ms5837Osr::Osr256 => 0x40,
        Ms5837Osr::Osr512 => 0x42,
        Ms5837Osr::Osr1024 => 0x44,
        Ms5837Osr::Osr2048 => 0x46,
        Ms5837Osr::Osr4096 => 0x48,
        Ms5837Osr::Osr8192 => 0x4A,
    }
}

/// Return the MS5837-30BA I2C D2 (temperature) conversion command byte for the configured OSR.
#[inline]
pub const fn ms5837_d2_cmd(osr: Ms5837Osr) -> u8 {
    match osr {
        Ms5837Osr::Osr256 => 0x50,
        Ms5837Osr::Osr512 => 0x52,
        Ms5837Osr::Osr1024 => 0x54,
        Ms5837Osr::Osr2048 => 0x56,
        Ms5837Osr::Osr4096 => 0x58,
        Ms5837Osr::Osr8192 => 0x5A,
    }
}

/// Safe conversion wait time in milliseconds for each MS5837-30BA OSR setting (per datasheet).
#[inline]
pub const fn ms5837_conv_delay_ms(osr: Ms5837Osr) -> u64 {
    match osr {
        Ms5837Osr::Osr256 => 1,
        Ms5837Osr::Osr512 => 2,
        Ms5837Osr::Osr1024 => 3,
        Ms5837Osr::Osr2048 => 5,
        Ms5837Osr::Osr4096 => 10,
        Ms5837Osr::Osr8192 => 20,
    }
}

/// Damiao motor enable CAN payload (`0xFF..FC`).
pub const DM_ENABLE_PAYLOAD: [u8; 8] = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFC];
/// Damiao motor disable CAN payload (`0xFF..FD`).
pub const DM_DISABLE_PAYLOAD: [u8; 8] = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFD];
/// Damiao motor clear-error CAN payload (`0xFF..FB`).
pub const DM_CLEAR_ERR_PAYLOAD: [u8; 8] = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFB];

/// Build the STM32 FDCAN control frame for a Damiao motor directly from its RxPDO slice.
///
/// RxPDO slice layout (aligned with `aim_ecat_protocol::devices::damiao::DmMotorCmd`):
/// - `MIT` (9B): `[enable, raw_mit_0..8]` -> CAN ID `can_id`
/// - `PositionWithSpeedLimit` (9B): `[enable, pos_f32_le(4B), spd_f32_le(4B)]` -> CAN ID `can_id + 0x100`
/// - `Speed` (5B): `[enable, spd_f32_le(4B)]` -> CAN ID `can_id + 0x200`
pub fn encode_damiao_can_frame(
    bus: CanBusId,
    can_id: u16,
    control_type: DmControlType,
    rx_slice: &[u8],
    was_enabled: bool,
) -> (CanFrame, bool) {
    let enable = rx_slice.first().copied().unwrap_or(0) != 0;
    let base_id = u32::from(can_id);
    let ctrl_id = match control_type {
        DmControlType::Mit => base_id,
        DmControlType::PositionWithSpeedLimit => base_id + 0x100,
        DmControlType::Speed => base_id + 0x200,
    };

    if !enable {
        return (CanFrame::standard(bus, ctrl_id, DM_DISABLE_PAYLOAD), false);
    }

    if !was_enabled {
        // Send enable transition frame on rising edge of `enable`
        return (CanFrame::standard(bus, ctrl_id, DM_ENABLE_PAYLOAD), true);
    }

    let mut data = [0u8; 8];
    match control_type {
        DmControlType::Mit | DmControlType::PositionWithSpeedLimit => {
            if rx_slice.len() >= 9 {
                data.copy_from_slice(&rx_slice[1..9]);
            }
            (CanFrame::standard(bus, ctrl_id, data), true)
        }
        DmControlType::Speed => {
            if rx_slice.len() >= 5 {
                data[0..4].copy_from_slice(&rx_slice[1..5]);
            }
            (CanFrame::standard_len(bus, ctrl_id, 4, data), true)
        }
    }
}

/// Build an LkTech motor CAN frame covering all 8 official control modes.
pub fn encode_lk_can_frame(bus: CanBusId, can_packet_id: Option<u32>, cmd: LkMotorCmd) -> CanFrame {
    let id = can_packet_id.unwrap_or(0x141);
    match cmd {
        LkMotorCmd::BroadcastCurrent { currents } => {
            let mut data = [0u8; 8];
            for (i, &c) in currents.iter().enumerate() {
                let b = c.to_le_bytes();
                data[i * 2] = b[0];
                data[i * 2 + 1] = b[1];
            }
            CanFrame::standard(bus, 0x280, data)
        }
        LkMotorCmd::OpenloopCurrent { enable, torque } => {
            if enable == 0 {
                return CanFrame::standard(bus, id, [0x80, 0, 0, 0, 0, 0, 0, 0]);
            }
            let t = torque.to_le_bytes();
            CanFrame::standard(bus, id, [0xA0, 0, 0, 0, t[0], t[1], 0, 0])
        }
        LkMotorCmd::Torque { enable, torque } => {
            if enable == 0 {
                return CanFrame::standard(bus, id, [0x80, 0, 0, 0, 0, 0, 0, 0]);
            }
            let t = torque.to_le_bytes();
            CanFrame::standard(bus, id, [0xA1, 0, 0, 0, t[0], t[1], 0, 0])
        }
        LkMotorCmd::SpeedWithTorqueLimit {
            enable,
            torque_limit,
            speed,
        } => {
            if enable == 0 {
                return CanFrame::standard(bus, id, [0x80, 0, 0, 0, 0, 0, 0, 0]);
            }
            let lim = torque_limit.to_le_bytes();
            let spd = speed.to_le_bytes();
            CanFrame::standard(
                bus,
                id,
                [0xA2, 0, lim[0], lim[1], spd[0], spd[1], spd[2], spd[3]],
            )
        }
        LkMotorCmd::MultiRoundPosition { enable, angle } => {
            if enable == 0 {
                return CanFrame::standard(bus, id, [0x80, 0, 0, 0, 0, 0, 0, 0]);
            }
            let a = angle.to_le_bytes();
            CanFrame::standard(bus, id, [0xA3, 0, 0, 0, a[0], a[1], a[2], a[3]])
        }
        LkMotorCmd::MultiRoundPositionWithSpeedLimit {
            enable,
            speed_limit,
            angle,
        } => {
            if enable == 0 {
                return CanFrame::standard(bus, id, [0x80, 0, 0, 0, 0, 0, 0, 0]);
            }
            let s = speed_limit.to_le_bytes();
            let a = angle.to_le_bytes();
            CanFrame::standard(bus, id, [0xA4, 0, s[0], s[1], a[0], a[1], a[2], a[3]])
        }
        LkMotorCmd::SingleRoundPosition {
            enable,
            direction,
            angle,
        } => {
            if enable == 0 {
                return CanFrame::standard(bus, id, [0x80, 0, 0, 0, 0, 0, 0, 0]);
            }
            let a = angle.to_le_bytes();
            CanFrame::standard(bus, id, [0xA5, direction, 0, 0, a[0], a[1], a[2], a[3]])
        }
        LkMotorCmd::SingleRoundPositionWithSpeedLimit {
            enable,
            direction,
            speed_limit,
            angle,
        } => {
            if enable == 0 {
                return CanFrame::standard(bus, id, [0x80, 0, 0, 0, 0, 0, 0, 0]);
            }
            let s = speed_limit.to_le_bytes();
            let a = angle.to_le_bytes();
            CanFrame::standard(
                bus,
                id,
                [0xA6, direction, s[0], s[1], a[0], a[1], a[2], a[3]],
            )
        }
    }
}

/// Decode an LkTech single-motor 8-byte CAN reply frame.
pub fn decode_lk_single_can_feedback(data: &[u8; 8], enabled: bool) -> LkSingleFeedback {
    LkSingleFeedback {
        online: 1,
        enabled: u8::from(enabled && data[0] != 0x80),
        temperature: data[1],
        current: i16::from_le_bytes([data[2], data[3]]),
        speed: i16::from_le_bytes([data[4], data[5]]),
        encoder: u16::from_le_bytes([data[6], data[7]]),
    }
}

/// Decode an LkTech broadcast motor reply frame (`0x141..=0x144`).
pub fn decode_lk_broadcast_can_feedback(data: &[u8; 8]) -> LkBroadcastMotorFeedback {
    LkBroadcastMotorFeedback {
        online: 1,
        temperature: data[1],
        current: i16::from_le_bytes([data[2], data[3]]),
        speed: i16::from_le_bytes([data[4], data[5]]),
        encoder: u16::from_le_bytes([data[6], data[7]]),
    }
}

/// Encode 4 Direct-Drive (DD / 本末) motor commands (big-endian `i16`) into an 8-byte CAN frame.
pub fn encode_dd_can_group_cmd(values: [i16; 4]) -> [u8; 8] {
    let mut out = [0u8; 8];
    for (i, &v) in values.iter().enumerate() {
        let b = v.to_be_bytes();
        out[i * 2] = b[0];
        out[i * 2 + 1] = b[1];
    }
    out
}

/// Decode an 8-byte Direct-Drive (DD / 本末) motor CAN feedback frame.
pub fn decode_dd_can_feedback(data: &[u8; 8]) -> DdMotorFeedback {
    DdMotorFeedback {
        online: 1,
        rpm: i16::from_be_bytes([data[0], data[1]]),
        current: i16::from_be_bytes([data[2], data[3]]),
        ecd: u16::from_be_bytes([data[4], data[5]]),
        error_code: data[6],
        mode: data[7],
    }
}

/// Encode a Super Capacitor control CAN frame.
pub fn encode_supercap_can_frame(bus: CanBusId, tx_id: u32, cmd: SuperCapCmd) -> CanFrame {
    CanFrame::standard(
        bus,
        tx_id,
        [
            cmd.cap_enable,
            cmd.do_charge,
            cmd.max_charge_power,
            cmd.allow_charge_power,
            0,
            0,
            0,
            0,
        ],
    )
}

/// Decode a Super Capacitor telemetry CAN frame.
pub fn decode_supercap_can_feedback(data: &[u8; 8]) -> SuperCapFeedback {
    SuperCapFeedback {
        online: 1,
        cap_valid: data[0] != 0,
        cap_status: SuperCapState::from_u8(data[1]),
        cap_remain_percentage: data[2],
        chassis_power: data[3],
        battery_voltage: data[4],
        chassis_only_power: data[5],
    }
}

/// Validate a raw 18-byte DJI DBUS / DR16 UART frame (stick channels within `364..=1684`).
pub fn validate_dbus_frame(raw: &[u8; 18]) -> bool {
    let ch0 = ((raw[0] as u16) | ((raw[1] as u16) << 8)) & 0x07FF;
    let ch1 = (((raw[1] as u16) >> 3) | ((raw[2] as u16) << 5)) & 0x07FF;
    let ch2 = (((raw[2] as u16) >> 6) | ((raw[3] as u16) << 2) | ((raw[4] as u16) << 10)) & 0x07FF;
    let ch3 = (((raw[4] as u16) >> 1) | ((raw[5] as u16) << 7)) & 0x07FF;
    (364..=1684).contains(&ch0)
        && (364..=1684).contains(&ch1)
        && (364..=1684).contains(&ch2)
        && (364..=1684).contains(&ch3)
}

/// Validate a raw 25-byte SBUS UART frame (`0x0F` header, `0x00` footer) and return its 23-byte body.
pub fn extract_sbus_payload(raw: &[u8; 25]) -> Option<[u8; 23]> {
    if raw[0] != 0x0F || raw[24] != 0x00 {
        return None;
    }
    let mut out = [0u8; 23];
    out.copy_from_slice(&raw[1..24]);
    Some(out)
}

/// Compute DJI RoboMaster CRC-16 (poly `0x8408` reflected, init `0xFFFF`) used by VT13 RC.
pub fn dji_crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            if (crc & 0x0001) != 0 {
                crc = (crc >> 1) ^ 0x8408;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

/// Validate a raw 21-byte DJI VT13 UART frame (`0xA9 0x53` header + trailing CRC-16 LE)
/// and extract the 17-byte packed payload.
pub fn extract_vt13_payload(raw: &[u8; 21]) -> Option<[u8; 17]> {
    if raw[0] != 0xA9 || raw[1] != 0x53 {
        return None;
    }
    let expected = u16::from_le_bytes([raw[19], raw[20]]);
    if dji_crc16(&raw[..19]) != expected {
        return None;
    }
    let mut out = [0u8; 17];
    out.copy_from_slice(&raw[2..19]);
    Some(out)
}

/// Compute MS5837-30BA PROM CRC-4 check over the 7 calibration words `c[0..7]`.
pub fn ms5837_crc4_valid(prom: &[u16; 7]) -> bool {
    let expected = (prom[0] >> 12) & 0x000F;
    let mut n_rem: u16 = 0;
    for i in 0..16usize {
        let byte = if i < 14 {
            let word = if i == 0 {
                prom[0] & 0x0FFF
            } else {
                prom[i / 2]
            };
            if i % 2 == 0 {
                (word >> 8) as u8
            } else {
                (word & 0xFF) as u8
            }
        } else {
            0
        };
        n_rem ^= u16::from(byte);
        for _ in 0..8 {
            if (n_rem & 0x8000) != 0 {
                n_rem = (n_rem << 1) ^ 0x3000;
            } else {
                n_rem <<= 1;
            }
        }
    }
    ((n_rem >> 12) & 0x000F) == expected
}

/// First- and second-order MS5837-30BA temperature & pressure compensation.
///
/// Returns `(temp_centi_c, pressure_deci_mbar)` ready to serialize directly into `Ms5837Frame` TxPDO
/// (`temperature_c = temp_centi_c / 100.0`, `pressure_mbar = pressure_deci_mbar / 10.0`).
pub fn ms5837_compensate(prom: &[u16; 7], d1: u32, d2: u32) -> (i32, i32) {
    let c1 = i64::from(prom[1]);
    let c2 = i64::from(prom[2]);
    let c3 = i64::from(prom[3]);
    let c4 = i64::from(prom[4]);
    let c5 = i64::from(prom[5]);
    let c6 = i64::from(prom[6]);

    let dt: i64 = i64::from(d2) - (c5 << 8);
    let mut temp: i64 = 2000 + ((dt * c6) >> 23);

    let mut off: i64 = (c2 << 16) + ((c4 * dt) >> 7);
    let mut sens: i64 = (c1 << 15) + ((c3 * dt) >> 8);

    // Second-order compensation per TE Connectivity MS5837-30BA datasheet
    let (ti, offi, sensi) = if temp < 2000 {
        let t_diff = temp - 2000;
        let t2 = t_diff * t_diff;
        let ti = (3 * dt * dt) >> 33;
        let mut offi = (3 * t2) >> 1;
        let mut sensi = (5 * t2) >> 3;
        if temp < -1500 {
            let t_low = temp + 1500;
            let t_low2 = t_low * t_low;
            offi += 7 * t_low2;
            sensi += 4 * t_low2;
        }
        (ti, offi, sensi)
    } else {
        let t_diff = temp - 2000;
        let ti = (2 * dt * dt) >> 37;
        let offi = (t_diff * t_diff) >> 4;
        (ti, offi, 0)
    };

    off -= offi;
    sens -= sensi;
    temp -= ti;

    let pressure: i64 = (((i64::from(d1) * sens) >> 21) - off) >> 13;
    (temp as i32, pressure as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dshot_packet_crc_matches_spec() {
        // Throttle 1046 with telemetry = false:
        // packet = 1046 << 1 = 2092 = 0x82C -> crc = 0x8 ^ 0x2 ^ 0xC = 0x6
        let pkt = encode_dshot_packet(1046, false);
        assert_eq!(pkt, (0x82C << 4) | 0x6);

        // Throttle 0 with telemetry = false -> 0x0000
        assert_eq!(encode_dshot_packet(0, false), 0x0000);

        // Verify 18-slot DSHOT600 DMA waveform (MSB first, 75% / 37.5% ARR, 2 trailing zero slots)
        let arr = 400u16; // bit1 = 300, bit0 = 150
        let wave = encode_dshot_dma_waveform(0x8001, arr);
        assert_eq!(wave[0], 300); // bit 15 = 1
        assert_eq!(wave[1], 150); // bit 14 = 0
        assert_eq!(wave[15], 300); // bit 0 = 1
        assert_eq!(wave[16], 0); // reset slot 1
        assert_eq!(wave[17], 0); // reset slot 2

        // Verify 4-ch interleaved DMA burst layout
        let burst = encode_dshot_dma_burst_4ch([0x8000, 0x0000, 0x8000, 0x0000], arr);
        assert_eq!(&burst[0..4], &[300, 150, 300, 150]);
        assert_eq!(&burst[68..72], &[0, 0, 0, 0]);
    }

    #[test]
    fn ms5837_osr_commands_and_second_order_branches() {
        assert_eq!(ms5837_d1_cmd(Ms5837Osr::Osr256), 0x40);
        assert_eq!(ms5837_d1_cmd(Ms5837Osr::Osr8192), 0x4A);
        assert_eq!(ms5837_d2_cmd(Ms5837Osr::Osr4096), 0x58);
        assert_eq!(ms5837_conv_delay_ms(Ms5837Osr::Osr8192), 20);

        let prom = [0u16, 34982, 36352, 20328, 22354, 26646, 26146];
        // Warm temperature branch (>= 20 C): higher D2
        let (t_warm, p_warm) = ms5837_compensate(&prom, 5_000_000, 7_500_000);
        assert!(t_warm > 2000);
        assert!(p_warm > 0);
        // Freezing branch (< -15 C): very low D2
        let (t_cold, _) = ms5837_compensate(&prom, 5_000_000, 1_000_000);
        assert!(t_cold < -1500);
    }

    #[test]
    fn vt13_and_sbus_validation_works() {
        let mut sbus = [0u8; 25];
        sbus[0] = 0x0F;
        sbus[1] = 0xAA;
        sbus[24] = 0x00;
        let payload = extract_sbus_payload(&sbus).unwrap();
        assert_eq!(payload[0], 0xAA);
        sbus[0] = 0x00;
        assert!(extract_sbus_payload(&sbus).is_none());

        let mut vt = [0u8; 21];
        vt[0] = 0xA9;
        vt[1] = 0x53;
        vt[2] = 0x42;
        let crc = dji_crc16(&vt[..19]).to_le_bytes();
        vt[19] = crc[0];
        vt[20] = crc[1];
        let vt_payload = extract_vt13_payload(&vt).unwrap();
        assert_eq!(vt_payload[0], 0x42);
        vt[20] ^= 0x01;
        assert!(extract_vt13_payload(&vt).is_none());
    }

    #[test]
    fn ms5837_datasheet_reference_values() {
        // TE Connectivity MS5837-30BA datasheet reference example:
        // C1=34982, C2=36352, C3=20328, C4=22354, C5=26646, C6=26146
        // D1=4958179, D2=6815414 -> T = 19.81 C (1981), P = 3999.8 mbar (39998)
        let prom = [0u16, 34982, 36352, 20328, 22354, 26646, 26146];
        let (temp, press) = ms5837_compensate(&prom, 4_958_179, 6_815_414);
        assert!((temp - 1981).abs() <= 5, "temp={temp}");
        assert!((press - 39998).abs() <= 10, "press={press}");
    }
}
