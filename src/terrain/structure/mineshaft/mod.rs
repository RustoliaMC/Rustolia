//! MineshaftStructure uses one layout stream per candidate, shared by
//! the two variants until they choose their vertical offset. The validity
//! biome is sampled at middle-X, minimum-Z and the adjusted starting Y.
mod layout;
mod place;
use super::*;
use crate::nbt::{Compound, Tag};
use crate::registry::RegistrySnapshot;
use crate::terrain::{BaseBlock, TerrainSampler, read::invalid};
use layout::{Bounds, Face, Graph, Kind, Piece};
pub(in crate::terrain) use place::{Level, Replay};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex},
};

type Pos = [i32; 3];
const SET: &str = "minecraft:mineshafts";
const NORMAL: &str = "minecraft:mineshaft";
const MESA: &str = "minecraft:mineshaft_mesa";
type Key = (i64, BiomePreset, ChunkPos);
type Cached = Arc<OnceLock<Option<Arc<Start>>>>;

pub(super) struct Catalog {
    cache: Mutex<VecDeque<(Key, Cached)>>,
    blocking: Vec<u32>,
    unstable: Vec<u32>,
    palette: [place::Palette; 2],
}

pub(in crate::terrain) struct Start {
    pub source: ChunkPos,
    pub step: i32,
    pub index: i32,
    pub mesa: bool,
    pieces: Vec<Piece>,
    entrances: Vec<Bounds>,
    bounds: Bounds,
}

impl StructureCatalog {
    pub(crate) fn with_mineshafts(mut self, registry: &RegistrySnapshot) -> io::Result<Self> {
        self.mineshafts = Some(Catalog {
            cache: Mutex::default(),
            palette: [
                place::Palette::load(registry, false)?,
                place::Palette::load(registry, true)?,
            ],
            unstable: registry
                .tag_ids("minecraft:block", "minecraft:unstable_bottom_center")?
                .ok_or_else(|| invalid("missing unstable center support block tag"))?,
            blocking: registry
                .tag_ids("minecraft:worldgen/biome", "minecraft:mineshaft_blocking")?
                .ok_or_else(|| invalid("missing mineshaft blocking biome tag"))?,
        });
        Ok(self)
    }
}

impl StructurePlan<'_> {
    pub(super) fn mineshaft(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<Arc<Start>>> {
        let start = if let Some(cache) = self.replay_cache {
            cache
                .mineshafts
                .get_or_init(source, || self.find_mineshaft(terrain, source))?
                .as_ref()
                .clone()
        } else {
            self.find_mineshaft(terrain, source)?
        };
        Ok(start.filter(|start| self.permit_start(start.name(), source, || Some(start.bounds))))
    }

    fn find_mineshaft(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<Arc<Start>>> {
        let Some(catalog) = self.mineshafts else {
            return Ok(None);
        };
        let Some(set) = self.center_set(terrain, source, SET)? else {
            return Ok(None);
        };
        let key = (self.seed, self.dimension, source);
        let slot = {
            let mut cache = catalog
                .cache
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some((_, slot)) = cache.iter().find(|(k, _)| *k == key) {
                slot.clone()
            } else {
                if cache.len() >= 256 {
                    cache.pop_front();
                }
                let slot = Arc::new(OnceLock::new());
                cache.push_back((key, slot.clone()));
                slot
            }
        };
        let start = slot.get_or_init(|| {
            let mut biomes = self.sampler.resolver();
            let mut graph = None;
            for entry in set.attempt_order(self.seed, source) {
                let mesa = match entry.name.as_str() {
                    NORMAL => false,
                    MESA => true,
                    _ => continue,
                };
                let mut layout = graph
                    .get_or_insert_with(|| Graph::build(self.seed, source))
                    .clone();
                let dy = layout.adjust(terrain, mesa);
                let biome = biomes.biome_quart([source.x * 4 + 2, (50 + dy) >> 2, source.z * 4]);
                if entry.accepts_biome(biome) {
                    return Some(Arc::new(Start {
                        source,
                        mesa,
                        index: entry.index,
                        step: entry.step,
                        pieces: layout.pieces,
                        entrances: layout.entrances,
                        bounds: layout.bounds,
                    }));
                }
            }
            None
        });
        Ok(start.clone())
    }

    pub(in crate::terrain) fn mineshafts_near(
        &self,
        terrain: &TerrainSampler,
        target: ChunkPos,
    ) -> io::Result<Vec<Arc<Start>>> {
        let mut starts = vec![];
        if self.mineshafts.is_none() {
            return Ok(starts);
        }
        // All feet are within eighty blocks of the root. The longest
        // corridor extends at most nineteen blocks from a foot.
        for x in target.x - 8..=target.x + 8 {
            for z in target.z - 8..=target.z + 8 {
                let source = ChunkPos::new(x, z);
                if x.unsigned_abs() > super::super::MAX_CARVED_CHUNK
                    || z.unsigned_abs() > super::super::MAX_CARVED_CHUNK
                {
                    continue;
                }
                if let Some(start) = self.mineshaft(terrain, source)?
                    && start.intersects(target, 1)
                {
                    starts.push(start);
                }
            }
        }
        Ok(starts)
    }
}

impl Start {
    pub(super) fn name(&self) -> &'static str {
        if self.mesa { MESA } else { NORMAL }
    }

    pub(in crate::terrain) fn intersects(&self, chunk: ChunkPos, margin: i32) -> bool {
        let [x, _, z, x1, _, z1] = self.bounds;
        (x >> 4) - margin <= chunk.x
            && chunk.x <= (x1 >> 4) + margin
            && (z >> 4) - margin <= chunk.z
            && chunk.z <= (z1 >> 4) + margin
    }

    pub(in crate::terrain) fn order(starts: &mut [&Self]) {
        super::template::order_references(starts, |s| s.source)
    }

    pub(in crate::terrain) fn nbt(&self, placed: impl Fn(usize) -> bool) -> Compound {
        let mut tag = Compound::new();
        tag.insert("id", Tag::String(self.name().into()));
        tag.insert("ChunkX", Tag::Int(self.source.x));
        tag.insert("ChunkZ", Tag::Int(self.source.z));
        tag.insert("references", Tag::Int(0));
        tag.insert(
            "Children",
            Tag::List(
                self.pieces
                    .iter()
                    .enumerate()
                    .map(|(i, p)| p.nbt(self.mesa, &self.entrances, placed(i)))
                    .collect(),
            ),
        );
        tag
    }
}
