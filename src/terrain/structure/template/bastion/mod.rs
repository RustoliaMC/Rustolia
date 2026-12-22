//! Rigid, single-template jigsaws for the pinned Nether bastion pools.
//! Snapshot data supplies no world positions, random choices or piece graphs.
mod layout;
mod place;
mod read;

use super::jigsaw::{self, Block, Piece, Port};
use super::*;
use std::collections::HashMap;

pub const VANILLA_BASTIONS: &str = "target/registry/bastions.bin";
const STARTS: &str = "minecraft:bastion/starts";
const EMPTY: &str = "minecraft:empty";

pub struct BastionCatalog {
    pools: HashMap<String, Vec<usize>>,
    elements: Vec<Element>,
    shapes: HashMap<String, Shape>,
    rules: HashMap<String, Vec<Rule>>,
}

struct Element {
    name: String,
    processors: String,
    data: Compound,
}

struct Shape {
    size: Pos,
    ports: Vec<Port>,
    cells: Vec<Block>,
    containers: HashMap<usize, Container>,
    entities: Vec<Entity>,
}

enum Container {
    Chest(&'static str),
    Spawner(Compound),
}

struct Rule {
    predicate: Predicate,
    output: u32,
}

enum Predicate {
    Block { name: String, chance: f32 },
    Height { distance: i32, chance: f32 },
}

pub struct BastionStart<'a> {
    catalog: &'a BastionCatalog,
    source: ChunkPos,
    seed: i64,
    step: i32,
    index: i32,
    bounds: [ChunkPos; 2],
    pieces: Vec<Piece>,
}

impl<'a> StructurePlan<'a> {
    pub fn bastion_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<BastionStart<'a>>> {
        if !self.uses(terrain)
            || source.x.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK + 9
            || source.z.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK + 9
        {
            return Err(invalid("incompatible terrain or bastion source"));
        }
        let Some(set) = self.set("minecraft:nether_complexes") else {
            return Ok(None);
        };
        if !self.matches(set, source) {
            return Ok(None);
        }
        let mut resolver = self.sampler.resolver();
        for entry in set.attempt_order(self.seed, source) {
            if entry.name == TemplateKind::Fortress.name() {
                if entry.accepts_biome(resolver.biome_quart([source.x * 4, 16, source.z * 4])) {
                    return Ok(None);
                }
                continue;
            }
            if entry.name != TemplateKind::Bastion.name() {
                return Err(invalid("unsupported Nether complex"));
            }
            let catalog = self
                .bastions
                .ok_or_else(|| invalid("missing bastion templates"))?;
            let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
            rng.set_large_feature_seed(self.seed, source.x, source.z);
            let turn = rng.next_bounded(4) as usize;
            let pool = &catalog.pools[STARTS];
            let id = pool[rng.next_bounded(pool.len() as i32) as usize];
            let root = Piece::new(catalog, id, turn, [source.x * 16, 32, source.z * 16]);
            let [x, _, z, u, _, v] = root.bb;
            // The selection point uses Java's truncating division, including
            // for negative coordinates. The ground anchor is one above base.
            let center = [(x + u) / 2, 33, (z + v) / 2];
            if !entry.accepts_biome(resolver.biome_quart(center.map(|n| n >> 2))) {
                return Ok(None);
            }
            let pieces = layout::grow(catalog, root, center, rng)?;
            let (mut low, mut high) = (source, source);
            for p in &pieces {
                low.x = low.x.min(p.bb[0] >> 4);
                low.z = low.z.min(p.bb[2] >> 4);
                high.x = high.x.max(p.bb[3] >> 4);
                high.z = high.z.max(p.bb[5] >> 4);
            }
            if !self.permit_start(TemplateKind::Bastion.name(), source, || {
                piece_bounds(pieces.iter().map(|piece| piece.bb))
            }) {
                return Ok(None);
            }
            return Ok(Some(BastionStart {
                catalog,
                source,
                seed: self.seed,
                step: entry.step,
                index: entry.index,
                bounds: [low, high],
                pieces,
            }));
        }
        Ok(None)
    }
}

impl BastionStart<'_> {
    pub fn chunk_bounds(&self) -> [ChunkPos; 2] {
        self.bounds
    }
    pub(in crate::terrain) fn intersects(&self, chunk: ChunkPos, margin: i32) -> bool {
        let [low, high] = self.bounds;
        low.x <= chunk.x + margin
            && low.z <= chunk.z + margin
            && high.x >= chunk.x - margin
            && high.z >= chunk.z - margin
    }
    pub(in crate::terrain) fn order(starts: &mut [&Self]) {
        order_references(starts, |s| s.source);
    }
    pub fn to_nbt(&self) -> Compound {
        let mut start = Compound::new();
        start.insert(
            "Children",
            Tag::List(
                self.pieces
                    .iter()
                    .map(|p| p.nbt(&self.catalog.elements[p.element].data))
                    .collect(),
            ),
        );
        start.insert("ChunkZ", Tag::Int(self.source.z));
        start.insert("id", Tag::String(TemplateKind::Bastion.name().into()));
        start.insert("ChunkX", Tag::Int(self.source.x));
        start.insert("references", Tag::Int(0));
        start
    }
}
