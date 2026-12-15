//! Wire primitives used by the entity position paths.

use super::Vec3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionPathWireError {
    Truncated,
    VarIntTooLong,
    InvalidStepCount,
    AllocationFailed,
}

pub(crate) fn read<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], PositionPathWireError> {
    let (value, tail) = input
        .split_first_chunk()
        .ok_or(PositionPathWireError::Truncated)?;
    *input = tail;
    Ok(*value)
}

pub(crate) fn put_var_int(value: i32, output: &mut Vec<u8>) {
    let mut word = value as u32;
    while word & !0x7f != 0 {
        output.push((word as u8 & 0x7f) | 0x80);
        word >>= 7;
    }
    output.push(word as u8);
}

pub(crate) fn get_var_int(input: &mut &[u8]) -> Result<i32, PositionPathWireError> {
    let mut value = 0_u32;
    for shift in (0..35).step_by(7) {
        let [byte] = read(input)?;
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value as i32);
        }
    }
    Err(PositionPathWireError::VarIntTooLong)
}

pub(crate) fn write_vec(position: Vec3, output: &mut Vec<u8>) {
    for coordinate in [position.x, position.y, position.z] {
        output.extend_from_slice(&coordinate.to_be_bytes());
    }
}

pub(crate) fn read_vec(input: &mut &[u8]) -> Result<Vec3, PositionPathWireError> {
    Ok(Vec3::new(
        f64::from_be_bytes(read(input)?),
        f64::from_be_bytes(read(input)?),
        f64::from_be_bytes(read(input)?),
    ))
}
