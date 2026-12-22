//! Symbolic jungle temple and desert pyramid geometry. Rust selects the
//! site, orients the piece, clips each target chunk, runs both random
//! streams and serializes the resulting structure and loot containers.

mod piece;
pub(in crate::terrain) use piece::{TempleReplay, column_height};
mod read;

use super::super::{BaseBlock, SurfaceChunk, TerrainSampler, read::invalid};
use super::{site, *};
use crate::nbt::{Compound, Tag};
use crate::registry::RegistrySnapshot;
use std::io;

pub const VANILLA_TEMPLES: &str = "target/registry/temples.bin";

pub struct TempleCatalog {
    jungle: Geometry,
    desert: Geometry,
    palette: Palette,
}

struct Palette {
    moss: u32,
    sand: u32,
    suspicious: u32,
    chests: [u32; 4],
}

struct Geometry {
    cells: Vec<Cell>,
    sand: Vec<[i32; 3]>,
}

#[derive(Clone, Copy)]
struct Cell {
    local: [i32; 3],
    states: [u32; 4],
    op: Op,
}

#[derive(Clone, Copy)]
enum Op {
    State,
    Solid,
    Column,
    Moss,
    Variant(u32),
    Roof(u32),
    Chest(usize),
    Dispenser(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TempleKind {
    Jungle,
    Desert,
}

impl TempleKind {
    fn dimensions(self) -> [i32; 3] {
        match self {
            Self::Jungle => [12, 10, 15],
            Self::Desert => [21, 15, 21],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Jungle => "minecraft:jungle_pyramid",
            Self::Desert => "minecraft:desert_pyramid",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Jungle => "minecraft:jungle_temples",
            Self::Desert => "minecraft:desert_pyramids",
        }
    }
}

/// The initial start before its first placement, with a fixed orientation
/// and per-step decoration index. Place into one or four fresh chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TempleStart {
    kind: TempleKind,
    source: ChunkPos,
    seed: i64,
    direction: usize,
    index: i32,
    step: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TempleSlice {
    pub chunk: ChunkPos,
    pub source: ChunkPos,
    pub kind: TempleKind,
    pub random_draws: i32,
    /// Start after this chunk's placement. Save only at the source, after
    /// the last chunk. Each touched chunk carries a reference to the source.
    pub start: Compound,
    pub containers: Vec<TempleContainer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TempleContainer {
    pub pos: [i32; 3],
    pub id: &'static str,
    pub loot_table: &'static str,
    pub loot_seed: i64,
}

impl TempleContainer {
    pub fn block_name(&self) -> &'static str {
        if self.id == "minecraft:brushable_block" {
            "minecraft:suspicious_sand"
        } else {
            self.id
        }
    }

    pub fn to_nbt(&self) -> Compound {
        let [x, y, z] = self.pos;
        let mut data = Compound::new();
        data.insert("LootTable", Tag::String(self.loot_table.into()));
        data.insert("z", Tag::Int(z));
        data.insert("y", Tag::Int(y));
        data.insert("id", Tag::String(self.id.into()));
        if self.loot_seed != 0 {
            data.insert("LootTableSeed", Tag::Long(self.loot_seed));
        }
        data.insert("x", Tag::Int(x));
        if self.id != "minecraft:brushable_block" {
            data.insert("Items", Tag::List(vec![]));
        }
        data.insert("components", Tag::Compound(Compound::new()));
        data
    }
}

impl StructurePlan<'_> {
    pub fn temple_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
        kind: TempleKind,
    ) -> io::Result<Option<TempleStart>> {
        let Some(entry) = self.center_entry(terrain, source, kind.key(), kind.name(), |b| {
            b != BaseBlock::Air
        })?
        else {
            return Ok(None);
        };
        // SinglePieceStructure checks the unrotated size, including the
        // positive endpoint of each extent, before constructing a piece.
        let [width, _, depth] = kind.dimensions();
        let shape = terrain.settings();
        for dx in [0, width] {
            for dz in [0, depth] {
                let height = terrain.base_height((source.x << 4) + dx, (source.z << 4) + dz, |b| {
                    b != BaseBlock::Air
                });
                if height <= shape.sea_level {
                    return Ok(None);
                }
            }
        }
        let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
        rng.set_large_feature_seed(self.seed, source.x, source.z);
        let start = TempleStart {
            source,
            kind,
            seed: self.seed,
            direction: rng.next_bounded(4) as usize,
            step: entry.step,
            index: entry.index,
        };
        Ok(self
            .permit_start(kind.name(), source, || Some(start.bounds(64)))
            .then_some(start))
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Progress {
    height: Option<i32>,
    base: i32,
    placed: [bool; 4],
}

impl TempleStart {
    pub fn source(&self) -> ChunkPos {
        self.source
    }
    pub fn kind(&self) -> TempleKind {
        self.kind
    }
    pub fn step(&self) -> i32 {
        self.step
    }

    fn bounds(&self, base: i32) -> [i32; 6] {
        let [width, height, depth] = self.kind.dimensions();
        let [w, d] = if self.direction.is_multiple_of(2) {
            [width, depth]
        } else {
            [depth, width]
        };
        let (x, z) = (self.source.x << 4, self.source.z << 4);
        [x, base, z, x + w - 1, base + height - 1, z + d - 1]
    }

    fn world(&self, base: i32, [x, y, z]: [i32; 3]) -> [i32; 3] {
        let [x0, _, z0, x1, _, z1] = self.bounds(base);
        match self.direction {
            0 => [x0 + x, base + y, z1 - z],
            1 => [x0 + z, base + y, z0 + x],
            2 => [x0 + x, base + y, z0 + z],
            _ => [x1 - z, base + y, z0 + x],
        }
    }

    pub fn to_nbt(&self) -> Compound {
        self.nbt(Progress {
            base: 64,
            ..Default::default()
        })
    }

    fn nbt(&self, progress: Progress) -> Compound {
        let mut piece = Compound::new();
        let jungle = self.kind == TempleKind::Jungle;
        let [width, height, depth] = self.kind.dimensions();
        let flags = progress.placed.map(|v| Tag::Byte(i8::from(v)));
        piece.insert(
            if jungle {
                "placedMainChest"
            } else {
                "hasPlacedChest2"
            },
            flags[2].clone(),
        );
        piece.insert("HPos", Tag::Int(progress.height.unwrap_or(-1)));
        piece.insert("Width", Tag::Int(width));
        piece.insert("BB", Tag::IntArray(self.bounds(progress.base).to_vec()));
        piece.insert(
            "id",
            Tag::String(
                if jungle {
                    "minecraft:tejp"
                } else {
                    "minecraft:tedp"
                }
                .into(),
            ),
        );
        if !jungle {
            piece.insert("hasPlacedChest3", flags[3].clone());
        }
        piece.insert("O", Tag::Int((self.direction as i32 + 2) % 4));
        piece.insert("Height", Tag::Int(height));
        if !jungle {
            piece.insert("hasPlacedChest1", flags[1].clone());
        }
        piece.insert("Depth", Tag::Int(depth));
        piece.insert("GD", Tag::Int(0));
        if jungle {
            piece.insert("placedTrap1", flags[0].clone());
            piece.insert("placedHiddenChest", flags[3].clone());
            piece.insert("placedTrap2", flags[1].clone());
        } else {
            piece.insert("hasPlacedChest0", flags[0].clone());
        }
        site::start_nbt(self.source, self.kind.name(), piece)
    }
}
