//! Scattered swamp huts. Building the piece includes its support columns
//! and fence shape checks. Mob creation belongs to the entity subsystem.
use super::super::{BaseBlock, SurfaceChunk, TerrainSampler, read::invalid};
use super::site::Level;
use super::*;
use crate::nbt::{Compound, Tag};
use crate::registry::RegistrySnapshot;
use std::io;

const SET: &str = "minecraft:swamp_huts";
const STRUCTURE: &str = "minecraft:swamp_hut";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwampHutStart {
    source: ChunkPos,
    direction: Facing,
    step: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Facing {
    North,
    East,
    South,
    West,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedSwampHut {
    start: SwampHutStart,
    pub ground: i32,
    pub post_processing: Vec<[i32; 3]>,
    pub spawn_requests: Vec<StructureSpawn>,
    pub(crate) spawn_edits: Vec<Compound>,
}

/// A persistent structure mob request. The block coordinate is the floor
/// position and its X and Z centers are used for the actual spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureSpawn {
    pub id: &'static str,
    pub block: [i32; 3],
}

impl StructureSpawn {
    pub fn position(&self) -> [f64; 3] {
        let [x, y, z] = self.block;
        [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]
    }

    /// A Rustolia queue record. This is distinct from an entity save tag.
    pub fn request_nbt(&self) -> Compound {
        let mut tag = Compound::new();
        tag.insert("id", Tag::String(self.id.into()));
        tag.insert("block", Tag::IntArray(self.block.to_vec()));
        tag
    }
}

impl StructurePlan<'_> {
    pub fn swamp_hut_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<SwampHutStart>> {
        let Some(entry) =
            self.center_entry(terrain, source, SET, STRUCTURE, |b| b != BaseBlock::Air)?
        else {
            return Ok(None);
        };
        let mut random = WorldgenRandom::new(LegacyRandomSource::new(0));
        random.set_large_feature_seed(self.seed, source.x, source.z);
        let direction = [Facing::North, Facing::East, Facing::South, Facing::West]
            [random.next_bounded(4) as usize];
        let start = SwampHutStart {
            source,
            direction,
            step: entry.step,
        };
        Ok(self
            .permit_start(STRUCTURE, source, || Some(start.bounds(64)))
            .then_some(start))
    }
}

impl SwampHutStart {
    pub fn source(&self) -> ChunkPos {
        self.source
    }

    pub fn step(&self) -> i32 {
        self.step
    }

    fn bounds(&self, y: i32) -> [i32; 6] {
        let x = self.source.x << 4;
        let z = self.source.z << 4;
        let (dx, dz) = match self.direction {
            Facing::North | Facing::South => (6, 8),
            Facing::East | Facing::West => (8, 6),
        };
        [x, y, z, x + dx, y + 6, z + dz]
    }

    fn world(&self, ground: i32, [x, y, z]: [i32; 3]) -> [i32; 3] {
        let (dx, dz) = match self.direction {
            Facing::North => (x, 8 - z),
            Facing::East => (z, x),
            Facing::South => (x, z),
            Facing::West => (8 - z, x),
        };
        [
            (self.source.x << 4) + dx,
            ground + y,
            (self.source.z << 4) + dz,
        ]
    }

    fn nbt(&self, ground: Option<i32>, spawn: bool) -> Compound {
        let mut piece = Compound::new();
        piece.insert("Cat", Tag::Byte(i8::from(spawn)));
        piece.insert("HPos", Tag::Int(ground.unwrap_or(-1)));
        piece.insert("Width", Tag::Int(7));
        piece.insert(
            "BB",
            Tag::IntArray(self.bounds(ground.unwrap_or(64)).to_vec()),
        );
        piece.insert("id", Tag::String("minecraft:tesh".into()));
        piece.insert("O", Tag::Int((self.direction as i32 + 2) % 4));
        piece.insert("Height", Tag::Int(7));
        piece.insert("Witch", Tag::Byte(i8::from(spawn)));
        piece.insert("Depth", Tag::Int(9));
        piece.insert("GD", Tag::Int(0));
        site::start_nbt(self.source, STRUCTURE, piece)
    }

    pub fn to_nbt(&self) -> Compound {
        self.nbt(None, false)
    }

    fn average_ground(&self, level: &Level<'_>) -> i32 {
        let [min_x, _, min_z, max_x, _, max_z] = self.bounds(64);
        let mut total = 0;
        for z in min_z..=max_z {
            for x in min_x..=max_x {
                total += (-64..320)
                    .rev()
                    .find(|&y| {
                        level
                            .registry
                            .block_metadata(level.get([x, y, z]))
                            .unwrap()
                            .motion_blocking_no_leaves
                    })
                    .map_or(-64, |y| y + 1);
            }
        }
        total / (7 * 9)
    }

    pub fn place(
        &self,
        cells: &mut SurfaceChunk,
        registry: &RegistrySnapshot,
    ) -> io::Result<GeneratedSwampHut> {
        self.place_transformed(cells, registry, None)
    }

    pub(in crate::terrain) fn place_transformed<'a>(
        &self,
        cells: &'a mut SurfaceChunk,
        registry: &'a RegistrySnapshot,
        placement: Option<super::SurfacePlacement<'a>>,
    ) -> io::Result<GeneratedSwampHut> {
        let mut level = Level::new(cells, registry)?;
        level.placement = placement;
        let ground = self.average_ground(&level);
        let pos = |p| self.world(ground, p);
        let id = |name| {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid(format!("missing {name}")))
        };
        let air = id("minecraft:air")?;
        let planks = id("minecraft:spruce_planks")?;
        let log = id("minecraft:oak_log")?;
        let fence = id("minecraft:oak_fence")?;
        let mushroom = id("minecraft:potted_red_mushroom")?;
        let table = id("minecraft:crafting_table")?;
        let cauldron = id("minecraft:cauldron")?;
        let stairs = self.stairs(registry)?;
        let mut post_processing = vec![];
        // Inclusive local boxes. As in StructurePiece.generateBox, each
        // box paints its entire interior before the next one runs.
        let mut fill = |[x0, y0, z0, x1, y1, z1]: [i32; 6], state| {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    for z in z0..=z1 {
                        let p = pos([x, y, z]);
                        if (-63..=319).contains(&p[1]) {
                            level.set(p, state);
                            if state == fence {
                                post_processing.push(p);
                            }
                        }
                    }
                }
            }
        };
        for bounds in [
            [1, 1, 1, 5, 1, 7],
            [1, 4, 2, 5, 4, 7],
            [2, 1, 0, 4, 1, 0],
            [2, 2, 2, 3, 3, 2],
            [1, 2, 3, 1, 3, 6],
            [5, 2, 3, 5, 3, 6],
            [2, 2, 7, 4, 3, 7],
        ] {
            fill(bounds, planks);
        }
        for x in [1, 5] {
            for z in [2, 7] {
                fill([x, 0, z, x, 3, z], log);
            }
        }
        for ([x, y, z], state) in [
            ([2, 3, 2], fence),
            ([3, 3, 7], fence),
            ([1, 3, 4], air),
            ([5, 3, 4], air),
            ([5, 3, 5], air),
            ([1, 3, 5], mushroom),
            ([3, 2, 6], table),
            ([4, 2, 6], cauldron),
            ([1, 2, 1], fence),
            ([5, 2, 1], fence),
        ] {
            fill([x, y, z, x, y, z], state);
        }
        for (bounds, state) in [
            [0, 4, 1, 6, 4, 1],
            [0, 4, 2, 0, 4, 7],
            [6, 4, 2, 6, 4, 7],
            [0, 4, 8, 6, 4, 8],
            [0, 4, 1, 0, 4, 1],
            [6, 4, 1, 6, 4, 1],
            [0, 4, 8, 0, 4, 8],
            [6, 4, 8, 6, 4, 8],
        ]
        .into_iter()
        .zip(stairs)
        {
            fill(bounds, state);
        }
        for z in [2, 7] {
            for x in [1, 5] {
                let mut p = pos([x, -1, z]);
                while p[1] > -63 && p[1] <= 319 {
                    if !level.replaceable(p) {
                        break;
                    }
                    level.set(p, log);
                    p[1] -= 1;
                }
            }
        }
        let block = pos([2, 2, 5]);
        let mut spawn_requests = vec![];
        let mut spawn_edits = vec![];
        if (-63..=319).contains(&block[1]) {
            for id in ["minecraft:witch", "minecraft:cat"] {
                let spawn = StructureSpawn { id, block };
                let mut request = spawn.request_nbt();
                if level.spawn(&mut request) {
                    spawn_requests.push(spawn);
                    spawn_edits.push(request);
                }
            }
        }
        Ok(GeneratedSwampHut {
            start: *self,
            ground,
            post_processing,
            spawn_requests,
            spawn_edits,
        })
    }

    // LEFT_RIGHT mirroring precedes CLOCKWISE_90 rotation. Mirroring
    // swaps the handedness of the north/south outer stair corners.
    fn stairs(&self, registry: &RegistrySnapshot) -> io::Result<[u32; 8]> {
        let mut ids = [0; 8];
        let mirror = matches!(self.direction, Facing::South | Facing::West);
        let rotate = matches!(self.direction, Facing::East | Facing::West);
        for (slot, (mut facing, mut shape)) in ids.iter_mut().zip([
            (0, 0),
            (1, 0),
            (3, 0),
            (2, 0),
            (0, 2),
            (0, 1),
            (2, 1),
            (2, 2),
        ]) {
            if mirror && facing % 2 == 0 {
                facing = (facing + 2) % 4;
                if shape != 0 {
                    shape = 3 - shape;
                }
            }
            if rotate {
                facing = (facing + 1) % 4;
            }
            *slot = registry
                .block_state_id(
                    "minecraft:spruce_stairs",
                    &[
                        ("facing", ["north", "east", "south", "west"][facing]),
                        ("half", "bottom"),
                        ("shape", ["straight", "outer_left", "outer_right"][shape]),
                        ("waterlogged", "false"),
                    ],
                )
                .ok_or_else(|| invalid("missing swamp hut stair state"))?;
        }
        Ok(ids)
    }
}

impl GeneratedSwampHut {
    pub fn source(&self) -> ChunkPos {
        self.start.source
    }

    /// The piece marks both spawn attempts as requested when their
    /// common destination lies inside the writable chunk bounds.
    pub fn to_nbt(&self) -> Compound {
        self.start
            .nbt(Some(self.ground), !self.spawn_requests.is_empty())
    }
}
