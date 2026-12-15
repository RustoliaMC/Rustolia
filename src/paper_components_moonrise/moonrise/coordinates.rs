//! Vanilla packed coordinates used by Moonrise.

pub const fn chunk_key(x: i32, z: i32) -> i64 {
    ((z as i64) << 32) | (x as u32 as i64)
}

pub const fn chunk_coords(key: i64) -> [i32; 2] {
    [key as i32, (key >> 32) as i32]
}

pub const fn chunk_key_from_block(x: i32, z: i32) -> i64 {
    chunk_key(x >> 4, z >> 4)
}

/// Mth.floor compares against the narrowed integer before subtracting.
pub fn block_coordinate(coordinate: f64) -> i32 {
    let truncated = coordinate as i32;
    truncated.wrapping_sub(i32::from(coordinate < f64::from(truncated)))
}

pub fn chunk_coordinate(coordinate: f64) -> i32 {
    block_coordinate(coordinate) >> 4
}

pub const fn section_key(x: i32, y: i32, z: i32) -> i64 {
    pack(x, 22, 42) | pack(z, 22, 20) | pack(y, 20, 0)
}

pub const fn section_coords(key: i64) -> [i32; 3] {
    [unpack(key, 22, 42), unpack(key, 20, 0), unpack(key, 22, 20)]
}

pub const fn section_key_from_block(x: i32, y: i32, z: i32) -> i64 {
    section_key(x >> 4, y >> 4, z >> 4)
}

pub fn section_key_from_position(position: [f64; 3]) -> i64 {
    let [x, y, z] = position.map(|value| {
        let truncated = value as i64;
        truncated.wrapping_sub(i64::from(value < truncated as f64))
    });
    section_key((x >> 4) as i32, (y >> 4) as i32, (z >> 4) as i32)
}

pub const fn block_key(x: i32, y: i32, z: i32) -> i64 {
    pack(x, 26, 38) | pack(z, 26, 12) | pack(y, 12, 0)
}

pub const fn block_coords(key: i64) -> [i32; 3] {
    [unpack(key, 26, 38), unpack(key, 12, 0), unpack(key, 26, 12)]
}

const fn pack(value: i32, bits: u32, shift: u32) -> i64 {
    ((value as i64) & ((1 << bits) - 1)) << shift
}

const fn unpack(key: i64, bits: u32, shift: u32) -> i32 {
    ((key << (64 - shift - bits)) >> (64 - bits)) as i32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldHeight {
    pub min_section: i32,
    pub max_section: i32,
}

impl WorldHeight {
    pub const fn light_sections(self) -> (i64, i64) {
        (self.min_section as i64 - 1, self.max_section as i64 + 1)
    }

    pub const fn section_count(self) -> i64 {
        self.max_section as i64 - self.min_section as i64 + 1
    }

    pub const fn light_section_count(self) -> i64 {
        self.section_count() + 2
    }

    pub const fn block_y(self) -> (i64, i64) {
        (
            (self.min_section as i64) << 4,
            ((self.max_section as i64) << 4) | 15,
        )
    }
}
