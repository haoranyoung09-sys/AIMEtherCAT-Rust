//! Little-endian binary serialization helpers (`no_std` compatible),
//! matching `EcatV2_Master`'s `aim::io::little_endian` utilities.

use crate::pdo::PdoError;

/// Bounds-checked little-endian cursor for reading PDO/SDO payloads.
#[derive(Debug)]
pub struct ByteReader<'a> {
    buf: &'a [u8],
    offset: usize,
}

impl<'a> ByteReader<'a> {
    #[inline]
    pub const fn new(buf: &'a [u8]) -> Self {
        Self { buf, offset: 0 }
    }

    #[inline]
    pub const fn with_offset(buf: &'a [u8], offset: usize) -> Self {
        Self { buf, offset }
    }

    #[inline]
    pub const fn offset(&self) -> usize {
        self.offset
    }

    #[inline]
    pub const fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.offset)
    }

    #[inline]
    pub fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], PdoError> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(PdoError::BufferTooShort {
                expected: usize::MAX,
                actual: self.buf.len(),
            })?;
        if end > self.buf.len() {
            return Err(PdoError::BufferTooShort {
                expected: end,
                actual: self.buf.len(),
            });
        }
        let slice = &self.buf[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    #[inline]
    pub fn read_u8(&mut self) -> Result<u8, PdoError> {
        Ok(self.read_bytes(1)?[0])
    }

    #[inline]
    pub fn read_i8(&mut self) -> Result<i8, PdoError> {
        Ok(self.read_u8()? as i8)
    }

    #[inline]
    pub fn read_u16(&mut self) -> Result<u16, PdoError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    #[inline]
    pub fn read_i16(&mut self) -> Result<i16, PdoError> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    #[inline]
    pub fn read_u32(&mut self) -> Result<u32, PdoError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    #[inline]
    pub fn read_i32(&mut self) -> Result<i32, PdoError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    #[inline]
    pub fn read_f32(&mut self) -> Result<f32, PdoError> {
        let b = self.read_bytes(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Read an IEEE-754 binary16 (half-precision float) in little-endian order and convert to `f32`.
    #[inline]
    pub fn read_f16(&mut self) -> Result<f32, PdoError> {
        let bits = self.read_u16()?;
        Ok(f16_bits_to_f32(bits))
    }
}

/// Bounds-checked little-endian cursor for writing PDO/SDO payloads.
#[derive(Debug)]
pub struct ByteWriter<'a> {
    buf: &'a mut [u8],
    offset: usize,
}

impl<'a> ByteWriter<'a> {
    #[inline]
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, offset: 0 }
    }

    #[inline]
    pub fn with_offset(buf: &'a mut [u8], offset: usize) -> Self {
        Self { buf, offset }
    }

    #[inline]
    pub const fn offset(&self) -> usize {
        self.offset
    }

    #[inline]
    pub fn write_bytes(&mut self, src: &[u8]) -> Result<(), PdoError> {
        let end = self
            .offset
            .checked_add(src.len())
            .ok_or(PdoError::BufferTooShort {
                expected: usize::MAX,
                actual: self.buf.len(),
            })?;
        if end > self.buf.len() {
            return Err(PdoError::BufferTooShort {
                expected: end,
                actual: self.buf.len(),
            });
        }
        self.buf[self.offset..end].copy_from_slice(src);
        self.offset = end;
        Ok(())
    }

    #[inline]
    pub fn write_u8(&mut self, v: u8) -> Result<(), PdoError> {
        self.write_bytes(&[v])
    }

    #[inline]
    pub fn write_i8(&mut self, v: i8) -> Result<(), PdoError> {
        self.write_u8(v as u8)
    }

    #[inline]
    pub fn write_u16(&mut self, v: u16) -> Result<(), PdoError> {
        self.write_bytes(&v.to_le_bytes())
    }

    #[inline]
    pub fn write_i16(&mut self, v: i16) -> Result<(), PdoError> {
        self.write_bytes(&v.to_le_bytes())
    }

    #[inline]
    pub fn write_u32(&mut self, v: u32) -> Result<(), PdoError> {
        self.write_bytes(&v.to_le_bytes())
    }

    #[inline]
    pub fn write_i32(&mut self, v: i32) -> Result<(), PdoError> {
        self.write_bytes(&v.to_le_bytes())
    }

    #[inline]
    pub fn write_f32(&mut self, v: f32) -> Result<(), PdoError> {
        self.write_bytes(&v.to_le_bytes())
    }

    #[inline]
    pub fn write_f16(&mut self, v: f32) -> Result<(), PdoError> {
        self.write_u16(f32_to_f16_bits(v))
    }
}

/// Convert IEEE-754 binary16 bit representation to `f32` (`no_std`).
pub fn f16_bits_to_f32(bits: u16) -> f32 {
    let sign = ((bits as u32) & 0x8000) << 16;
    let exp = ((bits >> 10) & 0x1F) as u32;
    let frac = (bits & 0x03FF) as u32;

    if exp == 0 {
        if frac == 0 {
            return f32::from_bits(sign);
        }
        // Subnormal binary16 -> normalize to f32
        let mut mant = frac;
        let mut e: i32 = -14;
        while (mant & 0x0400) == 0 {
            mant <<= 1;
            e -= 1;
        }
        mant &= 0x03FF;
        let f32_exp = ((e + 127) as u32) << 23;
        let f32_frac = mant << 13;
        f32::from_bits(sign | f32_exp | f32_frac)
    } else if exp == 31 {
        // Inf or NaN
        let f32_frac = frac << 13;
        f32::from_bits(sign | 0x7F80_0000 | f32_frac)
    } else {
        let f32_exp = (exp + (127 - 15)) << 23;
        let f32_frac = frac << 13;
        f32::from_bits(sign | f32_exp | f32_frac)
    }
}

/// Convert `f32` to IEEE-754 binary16 bit representation (`no_std`, round-to-nearest-even).
pub fn f32_to_f16_bits(val: f32) -> u16 {
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let frac = bits & 0x007F_FFFF;

    if exp == 255 {
        // Inf or NaN (preserve quiet NaN payload)
        let f16_frac = if frac != 0 {
            0x0200 | ((frac >> 13) as u16)
        } else {
            0
        };
        return sign | 0x7C00 | f16_frac;
    }

    if exp == 0 {
        // Zero or f32 subnormal -> signed zero in binary16
        return sign;
    }

    let unbiased = exp - 127;
    if unbiased > 15 {
        return sign | 0x7C00; // Overflow -> Inf
    }
    if unbiased < -25 {
        return sign; // Underflow -> signed zero
    }
    if unbiased < -14 {
        // Subnormal binary16 with round-to-nearest-even (shift in 14..=24)
        let shift = (-14 - unbiased) as u32 + 13;
        let mant = frac | 0x0080_0000;
        let sub_mant = mant >> shift;
        let half = 1u32 << (shift - 1);
        let rem = mant & ((1u32 << shift) - 1);
        let round_up = rem > half || (rem == half && (sub_mant & 1) == 1);
        let rounded = sub_mant + u32::from(round_up);
        return sign | (rounded as u16);
    }

    // Normal binary16 with round-to-nearest-even (may carry into exponent or Inf)
    let f16_exp = ((unbiased + 15) as u32) << 10;
    let f16_frac = frac >> 13;
    let rem = frac & 0x1FFF;
    let round_up = rem > 0x1000 || (rem == 0x1000 && (f16_frac & 1) == 1);
    let rounded = (f16_exp | f16_frac) + u32::from(round_up);
    sign | (rounded as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f16_roundtrip_common_values() {
        for v in [0.0f32, 1.0, -1.0, 24.5, 300.0, 12.25, -0.5] {
            let bits = f32_to_f16_bits(v);
            let back = f16_bits_to_f32(bits);
            assert!((back - v).abs() < 0.05, "v={v}, back={back}");
        }
        // Standard IEEE-754 binary16 for 1.0 is 0x3C00
        assert_eq!(f16_bits_to_f32(0x3C00), 1.0);
        // 273.15 K (~300 K) test
        let k = f32_to_f16_bits(298.15);
        assert!((f16_bits_to_f32(k) - 298.15).abs() < 0.2);
    }

    #[test]
    fn f16_round_to_nearest_even_edges() {
        // Halfway between 1.0 (0x3C00, even) and 1.0 + 2^-10 (0x3C01, odd) -> ties to even (0x3C00)
        assert_eq!(f32_to_f16_bits(1.0 + 2f32.powi(-11)), 0x3C00);
        // Halfway between 1.0 + 2^-10 (0x3C01, odd) and 1.0 + 2^-9 (0x3C02, even) -> ties to even (0x3C02)
        assert_eq!(
            f32_to_f16_bits(1.0 + 2f32.powi(-10) + 2f32.powi(-11)),
            0x3C02
        );
        // Max finite f16 is 65504.0 (0x7BFF); 65520.0 rounds up to +Inf (0x7C00)
        assert_eq!(f32_to_f16_bits(65504.0), 0x7BFF);
        assert_eq!(f32_to_f16_bits(65520.0), 0x7C00);
        // Smallest positive subnormal 2^-24 (0x0001)
        assert_eq!(f32_to_f16_bits(2f32.powi(-24)), 0x0001);
        assert_eq!(f16_bits_to_f32(0x0001), 2f32.powi(-24));
        // Negative zero preserved
        assert_eq!(f32_to_f16_bits(-0.0), 0x8000);
    }
}
