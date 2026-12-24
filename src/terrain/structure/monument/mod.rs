//! OceanMonumentStructure and its single saved OMB piece. As on a Java
//! reload, the random room graph is reconstructed from the start chunk;
//! placement draws belong to the *destination* chunk decoration stream.
mod details;
mod interior;
mod piece;
mod rooms;
mod shell;

use super::super::{BaseBlock, SpringTick, SurfaceChunk, TerrainSampler, read::invalid};
use super::{site, *};
use crate::nbt::{Compound, Tag};
use crate::random::XoroshiroRandomSource;
use crate::registry::RegistrySnapshot;
use rooms::{Layout, Room, Shape};
use std::{io, sync::Arc};

const SET: &str = "minecraft:ocean_monuments";
const ID: &str = "minecraft:monument";
type Pos = [i32; 3];

pub(crate) fn monument_box(source: ChunkPos) -> [i32; 6] {
    let x = (source.x << 4) - 29;
    let z = (source.z << 4) - 29;
    [x, 39, z, x + 57, 61, z + 57]
}

impl StructureCatalog {
    pub(crate) fn with_monuments(mut self, registry: &RegistrySnapshot) -> io::Result<Self> {
        self.monument_biomes = registry
            .tag_ids(
                "minecraft:worldgen/biome",
                "minecraft:required_ocean_monument_surrounding",
            )?
            .filter(|v| !v.is_empty());
        Ok(self)
    }
}

impl StructurePlan<'_> {
    pub(super) fn monument_site(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<&StructureEntry>> {
        let Some(allowed) = self.monument_biomes else {
            return Ok(None);
        };
        let Some(entry) = self.center_entry(terrain, source, SET, ID, |b| b == BaseBlock::Stone)?
        else {
            return Ok(None);
        };
        // BiomeResolver.getBiomesWithin uses an inclusive quart cube
        // centered nine blocks from the chunk origin, radius 29 at Y 63.
        let mut resolver = self.sampler.resolver();
        for z in (source.z << 2) - 5..=(source.z << 2) + 9 {
            for x in (source.x << 2) - 5..=(source.x << 2) + 9 {
                for y in 8..=23 {
                    if !allowed.contains(&resolver.biome_quart([x, y, z])) {
                        return Ok(None);
                    }
                }
            }
        }
        Ok(Some(entry))
    }

    pub(in crate::terrain) fn monuments_near(
        &self,
        terrain: &TerrainSampler,
        target: ChunkPos,
    ) -> io::Result<Vec<Arc<Start>>> {
        let mut starts = Vec::new();
        if self.monument_biomes.is_none() {
            return Ok(starts);
        }
        // A building covers four chunks per axis. Also replay the
        // neighboring feature sources contributing to the target.
        for z in target.z - 2..=target.z + 3 {
            for x in target.x - 2..=target.x + 3 {
                let source = ChunkPos::new(x, z);
                if x.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
                    || z.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
                {
                    continue;
                }
                let start = if let Some(cache) = self.replay_cache {
                    cache
                        .monuments
                        .get_or_init(source, || self.monument_start(terrain, source))?
                        .as_ref()
                        .clone()
                } else {
                    self.monument_start(terrain, source)?
                };
                starts.extend(
                    start.filter(|_| self.permit_start(ID, source, || Some(monument_box(source)))),
                );
            }
        }
        Ok(starts)
    }

    fn monument_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<Arc<Start>>> {
        Ok(self.monument_site(terrain, source)?.map(|entry| {
            let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
            rng.set_large_feature_seed(self.seed, source.x, source.z);
            Arc::new(Start {
                source,
                seed: self.seed,
                step: entry.step,
                index: entry.index,
                direction: rng.next_bounded(4),
                layout: Layout::new(&mut rng),
            })
        }))
    }
}

pub(in crate::terrain) struct Start {
    source: ChunkPos,
    seed: i64,
    pub(in crate::terrain) step: i32,
    pub(in crate::terrain) index: i32,
    direction: i32,
    layout: Layout,
}

impl Start {
    pub(in crate::terrain) fn intersects(&self, chunk: ChunkPos) -> bool {
        (-2..=1).contains(&(chunk.x - self.source.x))
            && (-2..=1).contains(&(chunk.z - self.source.z))
    }

    fn nbt(&self) -> Compound {
        let mut piece = Compound::new();
        piece.insert("BB", Tag::IntArray(monument_box(self.source).to_vec()));
        piece.insert("id", Tag::String("minecraft:omb".into()));
        piece.insert("O", Tag::Int((self.direction + 2) % 4));
        piece.insert("GD", Tag::Int(0));
        site::start_nbt(self.source, ID, piece)
    }

    fn world(&self, [x, y, z]: Pos) -> Pos {
        // Direction.Plane.HORIZONTAL draws north, east, south, west.
        let (dx, dz) = match self.direction {
            0 => (x, 57 - z),
            1 => (z, x),
            2 => (x, z),
            _ => (57 - z, x),
        };
        let [west, base, north, ..] = monument_box(self.source);
        [west + dx, base + y, north + dz]
    }

    pub(in crate::terrain) fn source(&self) -> ChunkPos {
        self.source
    }

    pub(in crate::terrain) fn place(
        &self,
        cells: &mut SurfaceChunk,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        ticks: &mut Vec<SpringTick>,
    ) -> io::Result<TemplateSlice> {
        self.place_transformed(cells, registry, chunk, ticks, None)
    }

    pub(in crate::terrain) fn place_transformed<'a>(
        &'a self,
        cells: &'a mut SurfaceChunk,
        registry: &'a RegistrySnapshot,
        chunk: ChunkPos,
        ticks: &'a mut Vec<SpringTick>,
        placement: Option<super::SurfacePlacement<'a>>,
    ) -> io::Result<TemplateSlice> {
        let mut rng = WorldgenRandom::new(XoroshiroRandomSource::new(0));
        let decoration = rng.set_decoration_seed(self.seed, chunk.x << 4, chunk.z << 4);
        rng.set_feature_seed(decoration, self.index, self.step);
        let before = rng.count();
        let mut builder = piece::Builder::new(self, registry, cells, chunk, ticks, placement)?;
        builder.exterior();
        for room in &self.layout.pieces {
            builder.room(room, &self.layout, &mut rng);
        }
        Ok(TemplateSlice {
            source: self.source,
            chunk,
            kind: TemplateKind::Monument,
            start: self.nbt(),
            random_draws: rng.count() - before,
            // Placement already took place in the same surface buffer as huts.
            blocks: Vec::new(),
            block_entities: Vec::new(),
            pending_spawns: builder.elders,
            water_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
            block_ticks: Vec::new(),
        })
    }
}
