//! Nether fortress starts use the weighted Nether complexes set. If a
//! bastion is considered first, its actual rotated center biome decides
//! whether the fortress gets a second attempt.
mod layout;
mod place;
mod read;
use super::*;
use crate::nbt::{Compound, Tag};
use crate::registry::RegistrySnapshot;
use crate::terrain::{SpringTick, TerrainSampler, read::invalid};
use layout::{Kind, Piece};
use std::io;

pub const VANILLA_FORTRESSES: &str = "target/registry/fortresses.bin";
type Pos = [i32; 3];

/// A native structure reference can outlive its loaded source. Once the
/// fortress won its start, its piece graph only uses the world seed and
/// source chunk. Reconstruct just the boxes without generating any terrain.
pub(crate) fn fortress_boxes(seed: i64, source: ChunkPos) -> Vec<[i32; 6]> {
    let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
    rng.set_large_feature_seed(seed, source.x, source.z);
    layout::build(rng, source)
        .into_iter()
        .map(|p| p.bb)
        .collect()
}

pub struct FortressCatalog {
    bastions: [[[i32; 2]; 4]; 4],
    geometry: [Vec<Cell>; 13],
    bricks: u32,
    spawner: u32,
    chests: [u32; 4],
}
struct Cell {
    pos: Pos,
    op: Op,
}
enum Op {
    Column,
    Block {
        states: [u32; 4],
        fence: bool,
        lava: bool,
    },
}

pub struct FortressStart<'a> {
    catalog: &'a FortressCatalog,
    pieces: Vec<Piece>,
    source: ChunkPos,
    bounds: [ChunkPos; 2],
    seed: i64,
    step: i32,
    index: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FortressSlice {
    pub template: TemplateSlice,
    pub post_processing: Vec<Pos>,
    pub lava_ticks: Vec<SpringTick>,
}

impl<'a> StructurePlan<'a> {
    pub fn fortress_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<FortressStart<'a>>> {
        if !self.uses(terrain)
            || source.x.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK + 9
            || source.z.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK + 9
        {
            return Err(invalid("incompatible terrain or fortress source"));
        }
        let Some(set) = self.set("minecraft:nether_complexes") else {
            return Ok(None);
        };
        if !self.matches(set, source) {
            return Ok(None);
        }
        let catalog = self
            .fortresses
            .ok_or_else(|| invalid("missing fortress geometry"))?;
        let mut resolver = self.sampler.resolver();
        for entry in set.attempt_order(self.seed, source) {
            let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
            rng.set_large_feature_seed(self.seed, source.x, source.z);
            let is_bastion = entry.name == "minecraft:bastion_remnant";
            let quart = if is_bastion {
                let turn = rng.next_bounded(4) as usize;
                let variant = rng.next_bounded(4) as usize;
                let [dx, dz] = catalog.bastions[variant][turn];
                // JigsawPlacement divides the sum of the two coordinates
                // toward zero, then floors to a quart position.
                [
                    ((source.x * 32 + dx) / 2) >> 2,
                    33 >> 2,
                    ((source.z * 32 + dz) / 2) >> 2,
                ]
            } else if entry.name == TemplateKind::Fortress.name() {
                [source.x * 4, 16, source.z * 4]
            } else {
                return Err(invalid("unsupported Nether complex"));
            };
            if !entry.accepts_biome(resolver.biome_quart(quart)) {
                continue;
            }
            if is_bastion {
                return Ok(None);
            }
            let pieces = layout::build(rng, source);
            let mut low = source;
            let mut high = source;
            for p in &pieces {
                low.x = low.x.min(p.bb[0] >> 4).max(source.x - 8);
                low.z = low.z.min(p.bb[2] >> 4).max(source.z - 8);
                high.x = high.x.max(p.bb[3] >> 4).min(source.x + 8);
                high.z = high.z.max(p.bb[5] >> 4).min(source.z + 8);
            }
            if !self.permit_start(TemplateKind::Fortress.name(), source, || {
                piece_bounds(pieces.iter().map(|piece| piece.bb))
            }) {
                return Ok(None);
            }
            return Ok(Some(FortressStart {
                catalog,
                pieces,
                source,
                bounds: [low, high],
                seed: self.seed,
                step: entry.step,
                index: entry.index,
            }));
        }
        Ok(None)
    }
}

impl FortressStart<'_> {
    pub fn chunk_bounds(&self) -> [ChunkPos; 2] {
        self.bounds
    }

    pub(in crate::terrain) fn intersects(&self, chunk: ChunkPos, margin: i32) -> bool {
        let [low, high] = self.bounds;
        low.x <= chunk.x + margin
            && high.x >= chunk.x - margin
            && low.z <= chunk.z + margin
            && high.z >= chunk.z - margin
    }

    pub(in crate::terrain) fn order(starts: &mut [&Self]) {
        super::template::order_references(starts, |s| s.source);
    }

    /// Unplaced pieces, including each chest roll and end filler seed.
    pub fn to_nbt(&self) -> Compound {
        self.nbt(false)
    }
    fn nbt(&self, placed: bool) -> Compound {
        let mut n = Compound::new();
        n.insert(
            "Children",
            Tag::List(self.pieces.iter().map(|p| p.nbt(placed)).collect()),
        );
        n.insert("ChunkZ", Tag::Int(self.source.z));
        n.insert("id", Tag::String(TemplateKind::Fortress.name().into()));
        n.insert("ChunkX", Tag::Int(self.source.x));
        n.insert("references", Tag::Int(0));
        n
    }
}
