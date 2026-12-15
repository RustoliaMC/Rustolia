use super::{PacketReader, PacketWriter, Result};
use crate::phys::Vec3;

pub struct LpVec3;

impl LpVec3 {
    pub const ABS_MAX_VALUE: f64 = 17_179_869_183.0;
    pub const ABS_MIN_VALUE: f64 = 3.051944088384301e-5;
    const MAX_QUANTIZED: u64 = 32766;
    const MASK: u64 = 32767;
    const SHIFTS: [u32; 3] = [3, 18, 33];

    pub const fn has_continuation_bit(lowest: u8) -> bool {
        lowest & 4 != 0
    }

    pub fn read(input: &mut PacketReader<'_>) -> Result<Vec3> {
        let lowest = input.read_u8()?;
        if lowest == 0 {
            return Ok(Vec3::ZERO);
        }
        let middle = input.read_u8()?;
        let highest = input.read_u32()?;
        let bits = u64::from(highest) << 16 | u64::from(middle) << 8 | u64::from(lowest);
        let mut scale = u64::from(lowest & 3);
        if Self::has_continuation_bit(lowest) {
            scale |= u64::from(input.read_var_i32()? as u32) << 2;
        }
        let [x, y, z] = Self::SHIFTS.map(|shift| {
            let quantized = ((bits >> shift) & Self::MASK).min(Self::MAX_QUANTIZED);
            (quantized as f64 * 2.0 / Self::MAX_QUANTIZED as f64 - 1.0) * scale as f64
        });
        Ok(Vec3::new(x, y, z))
    }

    pub fn write(output: &mut PacketWriter<'_>, value: Vec3) {
        let values = value.to_array().map(|v| {
            if v.is_nan() {
                0.0
            } else {
                v.clamp(-Self::ABS_MAX_VALUE, Self::ABS_MAX_VALUE)
            }
        });
        let length = values.into_iter().map(f64::abs).fold(0.0, f64::max);
        if length < Self::ABS_MIN_VALUE {
            output.write_u8(0);
            return;
        }
        let scale = length.ceil() as u64;
        let continued = scale > 3;
        let markers = (scale & 3) | if continued { 4 } else { 0 };
        let mut bits = markers;
        for (value, shift) in values.into_iter().zip(Self::SHIFTS) {
            let quantized = (value / scale as f64 * 0.5 + 0.5) * Self::MAX_QUANTIZED as f64;
            bits |= (quantized.round() as u64) << shift;
        }
        output.write_u8(bits as u8);
        output.write_u8((bits >> 8) as u8);
        output.write_u32((bits >> 16) as u32);
        if continued {
            output.write_var_i32((scale >> 2) as i32);
        }
    }
}
