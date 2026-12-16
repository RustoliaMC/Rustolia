//! Column heightmaps using Minecraft's non-straddling packed long format.

pub use crate::worldgen_placement::Heightmap as HeightmapType;
use crate::{
    chunk::BlockState, chunk_wire::ChunkIds, phys::BlockPos, worldgen_placement::PredicateWorld,
};
use std::io;

const MOTION: &str = "minecraft:blocks_motion_in_heightmap";
const MOTION_NO_LEAVES: &str = "minecraft:blocks_motion_in_heightmap_no_leaves";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Usage {
    Worldgen,
    LiveWorld,
    Client,
}

pub const TYPES: [HeightmapType; 6] = [
    HeightmapType::WorldSurfaceWg,
    HeightmapType::WorldSurface,
    HeightmapType::OceanFloorWg,
    HeightmapType::OceanFloor,
    HeightmapType::MotionBlocking,
    HeightmapType::MotionBlockingNoLeaves,
];

pub const LIVE_TYPES: [HeightmapType; 4] = [
    HeightmapType::MotionBlocking,
    HeightmapType::MotionBlockingNoLeaves,
    HeightmapType::OceanFloor,
    HeightmapType::WorldSurface,
];

pub const fn type_from_id(id: i32) -> HeightmapType {
    if id >= 0 && (id as usize) < TYPES.len() {
        TYPES[id as usize]
    } else {
        TYPES[0]
    }
}

pub fn type_from_name(name: &str) -> Option<HeightmapType> {
    TYPES.into_iter().find(|kind| kind.name() == name)
}

pub const fn usage(kind: HeightmapType) -> Usage {
    match kind {
        HeightmapType::WorldSurfaceWg | HeightmapType::OceanFloorWg => Usage::Worldgen,
        HeightmapType::OceanFloor => Usage::LiveWorld,
        _ => Usage::Client,
    }
}

pub fn is_opaque(kind: HeightmapType, world: &dyn PredicateWorld, pos: BlockPos) -> bool {
    let state = world.block_at(pos);
    let in_tag = |tag| world.in_tag("minecraft:block", tag, state.block);
    let fluid = state.fluid != "minecraft:empty";
    match kind {
        HeightmapType::WorldSurfaceWg | HeightmapType::WorldSurface => !state.air,
        HeightmapType::OceanFloorWg | HeightmapType::OceanFloor => in_tag(MOTION),
        HeightmapType::MotionBlocking => in_tag(MOTION) || fluid,
        HeightmapType::MotionBlockingNoLeaves => in_tag(MOTION_NO_LEAVES) || fluid,
    }
}

/// Predicates derived from one block state's registry flags.
#[derive(Clone, Copy)]
pub struct Opacity {
    pub non_air: bool,
    pub fluid: bool,
    pub blocks_motion: bool,
    pub blocks_motion_no_leaves: bool,
}

impl Opacity {
    pub(crate) fn from_block(state: &BlockState, ids: &impl ChunkIds) -> Self {
        Self {
            non_air: !ids.is_air(state),
            fluid: ids.has_fluid(state),
            blocks_motion: ids.blocks_motion(state),
            blocks_motion_no_leaves: ids.blocks_motion_no_leaves(state),
        }
    }

    pub fn matches(self, kind: HeightmapType) -> bool {
        match kind {
            HeightmapType::WorldSurfaceWg | HeightmapType::WorldSurface => self.non_air,
            HeightmapType::OceanFloorWg | HeightmapType::OceanFloor => self.blocks_motion,
            HeightmapType::MotionBlocking => self.blocks_motion || self.fluid,
            HeightmapType::MotionBlockingNoLeaves => self.blocks_motion_no_leaves || self.fluid,
        }
    }
}

/// Refresh the four live maps after the block has been replaced. The caller
/// supplies chunk-local X/Z and the actual block predicates from the chunk.
pub fn update_heightmaps(
    mut maps: [&mut Heightmap; 4],
    [x, y, z]: BlockPos,
    state: Opacity,
    mut block_at: impl FnMut(BlockPos) -> Opacity,
) {
    let bottom = maps[0].min_y;
    let mut pending = 0u8;
    for (index, map) in maps.iter_mut().enumerate() {
        let first = map.first_available(x, z);
        if y.wrapping_add(2) <= first {
            continue;
        }
        if state.matches(map.kind) {
            if y >= first {
                map.set_height(x, z, y + 1);
            }
        } else if first == y + 1 {
            pending |= 1 << index;
        }
    }

    for below in (bottom..y).rev() {
        if pending == 0 {
            return;
        }
        let state = block_at([x, below, z]);
        for (index, map) in maps.iter_mut().enumerate() {
            let bit = 1 << index;
            if pending & bit != 0 && state.matches(map.kind) {
                map.set_height(x, z, below + 1);
                pending &= !bit;
            }
        }
    }
    for (index, map) in maps.iter_mut().enumerate() {
        if pending & (1 << index) != 0 {
            map.set_height(x, z, bottom);
        }
    }
}

#[derive(Debug, Clone)]
pub struct Heightmap {
    pub kind: HeightmapType,
    min_y: i32,
    height: i32,
    bits: usize,
    data: Vec<u64>,
}

impl Heightmap {
    pub fn new(kind: HeightmapType, min_y: i32, height: i32) -> Self {
        assert!(height > 0 && min_y.checked_add(height).is_some());
        let bits = (i32::BITS - height.leading_zeros()) as usize;
        Self {
            kind,
            min_y,
            height,
            bits,
            data: vec![0; 256usize.div_ceil(64 / bits)],
        }
    }

    pub fn raw_data(&self) -> &[u64] {
        &self.data
    }

    pub fn set_raw_data(&mut self, data: &[u64]) -> io::Result<()> {
        if data.len() != self.data.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid heightmap long count",
            ));
        }
        self.data.copy_from_slice(data);
        Ok(())
    }

    pub(crate) fn load_packed(&mut self, words: &[i64], validate_range: bool) -> bool {
        if self.data.len() != words.len() {
            return false;
        }
        for (target, &word) in self.data.iter_mut().zip(words) {
            *target = word as u64;
        }
        !validate_range
            || (0..16).all(|z| {
                (0..16).all(|x| {
                    let (word, shift, mask) = self.slot(x, z);
                    (self.data[word] >> shift) & mask <= self.height as u64
                })
            })
    }

    pub fn load_or_prime(
        &mut self,
        data: &[u64],
        highest_section_y: i32,
        opaque: impl FnMut(HeightmapType, BlockPos) -> bool,
    ) {
        if self.set_raw_data(data).is_err() {
            self.prime(highest_section_y, opaque);
        }
    }

    fn slot(&self, x: i32, z: i32) -> (usize, usize, u64) {
        assert!((0..16).contains(&x) && (0..16).contains(&z));
        let index = (x | (z << 4)) as usize;
        let per_long = 64 / self.bits;
        (
            index / per_long,
            index % per_long * self.bits,
            (1 << self.bits) - 1,
        )
    }

    pub fn first_available(&self, x: i32, z: i32) -> i32 {
        let (word, shift, mask) = self.slot(x, z);
        self.min_y + ((self.data[word] >> shift) & mask) as i32
    }

    pub fn highest_taken(&self, x: i32, z: i32) -> i32 {
        self.first_available(x, z) - 1
    }

    pub fn set_height(&mut self, x: i32, z: i32, first_available: i32) {
        let (word, shift, mask) = self.slot(x, z);
        let value = first_available - self.min_y;
        assert!((0..=self.height).contains(&value));
        self.data[word] = (self.data[word] & !(mask << shift)) | ((value as u64) << shift);
    }

    pub fn prime(
        &mut self,
        highest_section_y: i32,
        mut opaque: impl FnMut(HeightmapType, BlockPos) -> bool,
    ) {
        let end = highest_section_y
            .saturating_add(16)
            .min(self.min_y + self.height);
        for x in 0..16 {
            for z in 0..16 {
                let top = (self.min_y..end)
                    .rev()
                    .find(|&y| opaque(self.kind, [x, y, z]));
                self.set_height(x, z, top.map_or(self.min_y, |y| y + 1));
            }
        }
    }

    /// The caller supplies the opacity of the new state and access to the blocks below it.
    pub fn update(
        &mut self,
        [x, y, z]: BlockPos,
        new_opaque: bool,
        mut opaque: impl FnMut(HeightmapType, BlockPos) -> bool,
    ) -> bool {
        let first = self.first_available(x, z);
        if new_opaque && y >= first {
            self.set_height(x, z, y + 1);
            true
        } else if !new_opaque && y == first - 1 && y >= self.min_y {
            let top = (self.min_y..y)
                .rev()
                .find(|&below| opaque(self.kind, [x, below, z]));
            self.set_height(x, z, top.map_or(self.min_y, |below| below + 1));
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AIR: Opacity = Opacity {
        non_air: false,
        fluid: false,
        blocks_motion: false,
        blocks_motion_no_leaves: false,
    };
    const STONE: Opacity = Opacity {
        non_air: true,
        blocks_motion: true,
        blocks_motion_no_leaves: true,
        ..AIR
    };
    const LEAVES: Opacity = Opacity {
        blocks_motion_no_leaves: false,
        ..STONE
    };
    const WATER: Opacity = Opacity {
        non_air: true,
        fluid: true,
        ..AIR
    };
    const PLANT: Opacity = Opacity {
        non_air: true,
        ..AIR
    };

    fn live_maps() -> [Heightmap; 4] {
        [
            HeightmapType::MotionBlocking,
            HeightmapType::MotionBlockingNoLeaves,
            HeightmapType::OceanFloor,
            HeightmapType::WorldSurface,
        ]
        .map(|kind| Heightmap::new(kind, -64, 384))
    }

    #[test]
    fn heightmap_combined_removal_scans_each_y_once_across_sections() {
        let mut maps = live_maps();
        for map in &mut maps {
            map.set_height(15, 3, 18);
            map.set_height(14, 3, 112);
        }
        let mut reads = Vec::new();
        update_heightmaps(maps.each_mut(), [15, 17, 3], AIR, |pos| {
            reads.push(pos);
            match pos[1] {
                16 => PLANT,
                15 => LEAVES,
                -16 => WATER,
                _ => AIR,
            }
        });
        assert_eq!(
            reads,
            (-16..17).rev().map(|y| [15, y, 3]).collect::<Vec<_>>()
        );
        assert_eq!(
            maps.each_ref().map(|map| map.first_available(15, 3)),
            [16, -15, 16, 17]
        );
        assert_eq!(
            maps.each_ref().map(|map| map.first_available(14, 3)),
            [112; 4]
        );
    }

    #[test]
    fn heightmap_combined_raises_skips_and_resets_maps_independently() {
        let mut maps = live_maps();
        for (map, height) in maps.iter_mut().zip([7, 4, 5, 6]) {
            map.set_height(2, 1, height);
        }
        update_heightmaps(maps.each_mut(), [2, 4, 1], WATER, |[_, y, _]| {
            assert!((-64..4).contains(&y));
            AIR
        });
        assert_eq!(
            maps.each_ref().map(|map| map.first_available(2, 1)),
            [7, 5, -64, 6]
        );
        update_heightmaps(maps.each_mut(), [2, 319, 1], STONE, |_| {
            panic!("raising a map scans no blocks")
        });
        assert_eq!(
            maps.each_ref().map(|map| map.first_available(2, 1)),
            [320; 4]
        );

        let mut maps = live_maps();
        for map in &mut maps {
            map.set_height(2, 1, -63);
        }
        update_heightmaps(maps.each_mut(), [2, -64, 1], AIR, |_| {
            panic!("no blocks below minimum Y")
        });
        assert_eq!(maps.each_ref().map(|map| map.highest_taken(2, 1)), [-65; 4]);
    }

    #[test]
    fn heightmap_packed_update_keeps_adjacent_slots_and_padding() {
        let mut maps = live_maps();
        for map in &mut maps {
            let mut raw = vec![0; 37];
            raw[0] = 1 << 63;
            map.set_raw_data(&raw).unwrap();
            map.set_height(5, 0, 191);
            map.set_height(7, 0, 192);
        }
        update_heightmaps(maps.each_mut(), [6, 319, 0], WATER, |_| {
            panic!("no scan needed")
        });
        assert_eq!(maps[0].raw_data()[0], (1 << 63) | (384 << 54) | (255 << 45));
        assert_eq!(maps[0].raw_data()[1], 256);
        assert_eq!(maps[2].raw_data()[0], (1 << 63) | (255 << 45));
        assert_eq!(maps[3].raw_data(), maps[0].raw_data());
    }
}
