//! State colors and MapItem.update shading. Surface height and depth
//! come from the caller's loaded columns, never from the snapshot.
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub const VANILLA_MAP_COLORS: &str = "target/registry/map_colors.bin";
pub const NONE: u8 = 0;
pub const WATER: u8 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    /// Skip NONE while descending from WORLD_SURFACE.
    pub id: u8,
    /// Includes waterlogged blocks, even those with a sturdy top face.
    pub fluid: bool,
    /// Use after descent, except at the dimension's minimum Y.
    pub surface: u8,
}

#[derive(Debug)]
pub struct Colors(Vec<Color>);

impl Colors {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let count = registry.block_states().len();
        let size = 24 + 4 * count;
        let mut bytes = Vec::with_capacity(size + 1);
        File::open(path)?
            .take(size as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() != size
            || &bytes[..4] != b"RMCO"
            || bytes[4..8] != 1u32.to_be_bytes()
            || bytes[8..12] != registry.protocol_version().to_be_bytes()
            || bytes[12..16] != registry.data_version().to_be_bytes()
            || bytes[16..20] != (count as u32).to_be_bytes()
        {
            return Err(invalid("incompatible map color snapshot"));
        }
        let (body, tail) = bytes.split_at(size - 4);
        let mut crc = flate2::Crc::new();
        crc.update(body);
        if crc.sum().to_be_bytes() != tail {
            return Err(invalid("map color checksum mismatch"));
        }
        let mut colors = Vec::with_capacity(count);
        for (index, &[hi, lo, id, surface]) in body[20..].as_chunks::<4>().0.iter().enumerate() {
            let block = u32::from(u16::from_be_bytes([hi, lo]));
            let meta = registry
                .block_metadata(index as u32)
                .ok_or_else(|| invalid("missing map block metadata"))?;
            let fluid = meta.has_fluid;
            if registry.id("minecraft:block", &registry.block_states()[index].name) != Some(block)
                || id > 61
                || surface > 61
                || (surface != id && (!fluid || meta.sturdy_faces & 2 != 0))
            {
                return Err(invalid("invalid map color record"));
            }
            colors.push(Color { id, fluid, surface });
        }
        Ok(Self(colors))
    }

    pub fn get(&self, state: u32) -> Option<Color> {
        self.0.get(state as usize).copied()
    }
}

/// Pack one pixel. Depth is the integer average, scale is the side
/// length in blocks, and parity is (pixel_x + pixel_z) & 1.
pub fn shade(color: u8, height: f64, previous: f64, depth: i32, scale: i32, parity: i32) -> u8 {
    let odd = f64::from(parity);
    let brightness = if color == WATER {
        let diff = f64::from(depth) * 0.1 + odd * 0.2;
        if diff < 0.5 {
            2
        } else if diff > 0.9 {
            0
        } else {
            1
        }
    } else {
        let diff = (height - previous) * 4.0 / (f64::from(scale) + 4.0) + (odd - 0.5) * 0.4;
        if diff > 0.6 {
            2
        } else if diff < -0.6 {
            0
        } else {
            1
        }
    };
    (color << 2) | brightness
}

#[test]
fn relief_and_water_follow_java_double_thresholds() {
    // 0.8 - 0.2 rounds just above 0.6. The same issue applies at
    // depth seven on odd pixels, where 7 * 0.1 + 0.2 exceeds 0.9.
    assert_eq!(shade(1, 64., 63., 0, 1, 0), 6);
    assert_eq!(shade(1, 63., 64., 0, 1, 1), 4);
    assert_eq!(shade(1, 64., 63., 0, 2, 0), 5);
    assert_eq!(shade(WATER, 0., 0., 4, 1, 0), 50);
    assert_eq!(shade(WATER, 0., 0., 5, 1, 0), 49);
    assert_eq!(shade(WATER, 0., 0., 7, 1, 1), 48);
    assert_eq!(shade(WATER, 0., 0., 9, 1, 0), 49);
}
