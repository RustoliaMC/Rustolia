//! BuriedTreasureStructure first tests the noise-column biome at chunk
//! center. Its piece then searches the already carved and partly decorated
//! terrain one block southeast of that column.

use super::super::{BaseBlock, SurfaceChunk, TerrainSampler, read::invalid};
use super::site::Level;
use super::*;
use crate::nbt::{Compound, Tag};
use crate::random::XoroshiroRandomSource;
use crate::registry::RegistrySnapshot;
use std::io;

const SET: &str = "minecraft:buried_treasures";
const STRUCTURE: &str = "minecraft:buried_treasure";
pub(in crate::terrain) const HORIZONTAL: [[i32; 3]; 4] =
    [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuriedTreasureStart {
    source: ChunkPos,
    seed: i64,
    step: i32,
    index: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedTreasure {
    pub source: ChunkPos,
    /// The piece bounding box contracts to the chosen cell on success.
    /// With no suitable base block it remains at Y 90.
    pub pos: [i32; 3],
    pub chest: Option<GeneratedChest>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedChest {
    pub pos: [i32; 3],
    pub loot_table: &'static str,
    pub loot_seed: i64,
}

impl StructurePlan<'_> {
    /// Includes placement, the early column rejection and the final
    /// generation-point biome check. The terrain must use this plan's seed
    /// and preset. Supplying Nether or End plans simply yields no starts.
    pub fn buried_treasure_start(
        &self,
        terrain: &TerrainSampler,
        chunk: ChunkPos,
    ) -> io::Result<Option<BuriedTreasureStart>> {
        Ok(self
            .center_entry(terrain, chunk, SET, STRUCTURE, |b| b == BaseBlock::Stone)?
            .map(|entry| BuriedTreasureStart {
                source: chunk,
                seed: self.seed,
                step: entry.step,
                index: entry.index,
            })
            .filter(|start| {
                self.permit_start(STRUCTURE, chunk, || {
                    let [x, y, z] = start.initial();
                    Some([x, y, z, x, y, z])
                })
            }))
    }
}

impl BuriedTreasureStart {
    pub fn source(&self) -> ChunkPos {
        self.source
    }

    pub fn step(&self) -> i32 {
        self.step
    }

    fn initial(&self) -> [i32; 3] {
        [(self.source.x << 4) + 9, 90, (self.source.z << 4) + 9]
    }

    pub fn to_nbt(&self) -> Compound {
        start_nbt(self.source, self.initial())
    }

    /// Run this piece once just before features of its decoration step.
    /// All reads and writes stay inside the supplied source chunk.
    pub fn place(
        &self,
        cells: &mut SurfaceChunk,
        registry: &RegistrySnapshot,
    ) -> io::Result<GeneratedTreasure> {
        self.place_transformed(cells, registry, None)
    }

    pub(in crate::terrain) fn place_transformed<'a>(
        &self,
        cells: &'a mut SurfaceChunk,
        registry: &'a RegistrySnapshot,
        placement: Option<super::SurfacePlacement<'a>>,
    ) -> io::Result<GeneratedTreasure> {
        let mut level = Level::new(cells, registry)?;
        level.placement = placement;
        let mut result = GeneratedTreasure {
            source: self.source,
            pos: self.initial(),
            chest: None,
        };
        let [x, _, z] = result.pos;
        let height = (-64..320)
            .rev()
            .find(|&y| {
                registry
                    .block_metadata(level.get([x, y, z]))
                    .unwrap()
                    .blocks_motion
            })
            .map_or(-64, |y| y + 1);
        for y in (-63..=height).rev() {
            let pos = [x, y, z];
            let below = level.get([x, y - 1, z]);
            if !matches!(
                level.name(below),
                "minecraft:sandstone"
                    | "minecraft:stone"
                    | "minecraft:andesite"
                    | "minecraft:granite"
                    | "minecraft:diorite"
            ) {
                continue;
            }
            let current = level.get(pos);
            let soft = if level.open(current) {
                registry
                    .default_block_state("minecraft:sand")
                    .ok_or_else(|| invalid("missing sand"))?
            } else {
                current
            };
            let chest = if y < 320 && level.name(current) != "minecraft:chest" {
                Some(chest_states(registry)?)
            } else {
                None
            };
            for [dx, dy, dz] in [
                [0, -1, 0],
                [0, 1, 0],
                [0, 0, -1],
                [0, 0, 1],
                [-1, 0, 0],
                [1, 0, 0],
            ] {
                let neighbor = [x + dx, y + dy, z + dz];
                if level.open(level.get(neighbor)) {
                    let exposed = level.open(level.get([x + dx, y + dy - 1, z + dz]));
                    level.set(neighbor, if exposed && dy != 1 { below } else { soft });
                }
            }
            result.pos = pos;
            if let Some(states) = chest {
                let facing = level.facing(pos);
                let mut random = WorldgenRandom::new(XoroshiroRandomSource::new(0));
                let base =
                    random.set_decoration_seed(self.seed, self.source.x << 4, self.source.z << 4);
                random.set_feature_seed(base, self.index, self.step);
                let record = GeneratedChest {
                    pos,
                    loot_table: "minecraft:chests/buried_treasure",
                    loot_seed: random.next_long(),
                };
                if level.set_record(pos, states[facing], Some(record.to_nbt())) {
                    result.chest = Some(record);
                }
            }
            break;
        }
        Ok(result)
    }
}

impl Level<'_> {
    fn open(&self, state: u32) -> bool {
        self.registry.block_metadata(state).unwrap().is_air
            || matches!(self.name(state), "minecraft:water" | "minecraft:lava")
    }

    /// StructurePiece.reorient tests the newly filled neighbors. In a
    /// fully enclosed pocket the default north lock ends up pointing east.
    pub(super) fn facing(&self, [x, y, z]: [i32; 3]) -> usize {
        let adjacent = HORIZONTAL.map(|[dx, _, dz]| self.get([x + dx, y, z + dz]));
        chest_facing(self.registry, adjacent)
    }
}

pub(in crate::terrain) fn chest_states(registry: &RegistrySnapshot) -> io::Result<[u32; 4]> {
    let mut chests = [0; 4];
    for (state, facing) in chests.iter_mut().zip(["north", "east", "south", "west"]) {
        *state = registry
            .block_state_id(
                "minecraft:chest",
                &[
                    ("type", "single"),
                    ("waterlogged", "false"),
                    ("facing", facing),
                ],
            )
            .ok_or_else(|| invalid("missing chest orientation"))?;
    }
    Ok(chests)
}

pub(super) fn chest_facing(registry: &RegistrySnapshot, adjacent: [u32; 4]) -> usize {
    reorient_chest(adjacent.map(|id| {
        (
            registry.block_state(id).unwrap().name == "minecraft:chest",
            registry.block_metadata(id).unwrap().solid_render,
        )
    }))
}

/// StructurePiece.reorient uses solid rendering, distinct from the legacy
/// solidity predicate used to count nearby walls in a monster room.
pub(in crate::terrain) fn reorient_chest(adjacent: [(bool, bool); 4]) -> usize {
    let solid = |dir: usize| adjacent[dir].1;
    let mut single = None;
    for (i, &(chest, _)) in adjacent.iter().enumerate() {
        if chest {
            return 0;
        }
        if solid(i) {
            if single.is_some() {
                single = None;
                break;
            }
            single = Some(i);
        }
    }
    if let Some(dir) = single {
        return (dir + 2) % 4;
    }
    let mut facing = 0;
    for turn in [2, 1, 2] {
        if solid(facing) {
            facing = (facing + turn) % 4;
        }
    }
    facing
}

fn start_nbt(source: ChunkPos, [x, y, z]: [i32; 3]) -> Compound {
    let mut piece = Compound::new();
    piece.insert("BB", Tag::IntArray(vec![x, y, z, x, y, z]));
    piece.insert("id", Tag::String("minecraft:btp".into()));
    piece.insert("O", Tag::Int(-1));
    piece.insert("GD", Tag::Int(0));
    site::start_nbt(source, STRUCTURE, piece)
}

impl GeneratedTreasure {
    /// Return a chunk's complete `structures` field for a single treasure
    /// start, including its self-reference and the post-placement piece box.
    pub fn structure_nbt(&self) -> Compound {
        GeneratedStructures::pack(Some(self), None, &[], &[])
    }

    pub fn to_nbt(&self) -> Compound {
        start_nbt(self.source, self.pos)
    }
}

impl GeneratedChest {
    /// The table is deferred. Canvas also persists the initially empty
    /// item list for containers with Paper lootable data.
    pub fn to_nbt(&self) -> Compound {
        let [x, y, z] = self.pos;
        let mut data = Compound::new();
        data.insert("LootTable", Tag::String(self.loot_table.into()));
        data.insert("z", Tag::Int(z));
        data.insert("y", Tag::Int(y));
        data.insert("id", Tag::String("minecraft:chest".into()));
        if self.loot_seed != 0 {
            data.insert("LootTableSeed", Tag::Long(self.loot_seed));
        }
        data.insert("x", Tag::Int(x));
        data.insert("Items", Tag::List(vec![]));
        data.insert("components", Tag::Compound(Compound::new()));
        data
    }
}
