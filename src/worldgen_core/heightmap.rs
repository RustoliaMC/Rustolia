//! Column heightmaps using Minecraft's non-straddling packed long format.

pub use crate::worldgen_placement::Heightmap as HeightmapType;
use crate::{phys::BlockPos, worldgen_placement::PredicateWorld};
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
