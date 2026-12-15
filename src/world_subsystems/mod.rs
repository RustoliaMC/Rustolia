//! World subsystem algorithms and owner-local integration interfaces.

pub mod alternate_current;
/// World-border package metadata. The border implementation lives in `crate::level::border`.
pub mod border {}
pub mod gameevent;
pub mod lighting;
pub mod pathfinder;
pub mod portal;
pub mod redstone;
pub mod saveddata;
pub mod timers;

#[cfg(test)]
mod tests;

use crate::phys::{BlockPos, Direction};

fn relative(pos: BlockPos, direction: Direction) -> BlockPos {
    let step = direction.step();
    std::array::from_fn(|axis| pos[axis].wrapping_add(step[axis]))
}

fn invalid_data(message: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}

fn pack_block_pos([x, y, z]: BlockPos) -> i64 {
    ((i64::from(x) & 0x3ffffff) << 38) | ((i64::from(z) & 0x3ffffff) << 12) | (i64::from(y) & 0xfff)
}

fn unpack_block_pos(packed: i64) -> BlockPos {
    [
        (packed >> 38) as i32,
        (packed << 52 >> 52) as i32,
        (packed << 26 >> 38) as i32,
    ]
}
