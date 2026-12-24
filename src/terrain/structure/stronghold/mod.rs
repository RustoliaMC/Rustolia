//! StrongholdStructure retries its graph until a portal room connects.
//! Clip each piece at decoration time. Layout and decoration use separate
//! random sources, and the latter is shared by every start in this chunk.
mod blocks;
mod corridors;
mod layout;
mod portal;
mod rooms;

use super::*;
use crate::nbt::{Compound, Tag};
use crate::random::XoroshiroRandomSource;
use crate::registry::RegistrySnapshot;
use crate::terrain::{SpringTick, read::invalid};
use layout::{Door, Kind, Piece};
use std::io;

type Pos = [i32; 3];
type Draws = WorldgenRandom<XoroshiroRandomSource>;

pub(in crate::terrain) struct Start {
    source: ChunkPos,
    pieces: Vec<Piece>,
    pub(super) bounds: [ChunkPos; 2],
    seed: i64,
    index: i32,
    step: i32,
}

pub(in crate::terrain) struct Slice {
    pub template: TemplateSlice,
    pub posts: Vec<Pos>,
    pub fluids: Vec<SpringTick>,
}

/// A trusted, generated reference can point beyond a player's active view.
/// Reconstruct the same piece boxes without loading or decorating its start.
pub(crate) fn stronghold_boxes(seed: i64, source: ChunkPos, flat: bool) -> Vec<[i32; 6]> {
    layout::build(seed, source, flat)
        .into_iter()
        .map(|p| p.bb)
        .collect()
}

impl StructurePlan<'_> {
    pub(in crate::terrain) fn stronghold_starts(
        &self,
        center: ChunkPos,
    ) -> Vec<std::sync::Arc<Start>> {
        let (Some(rings), Some(entry)) = (self.stronghold_rings(), self.stronghold_entry()) else {
            return Vec::new();
        };
        let Some(positions) = self.valid_strongholds else {
            return Vec::new();
        };
        if !self.stronghold_searches.iter().any(|search| {
            search.near(center, 9) && {
                let p = rings.resolve(&self.sampler, search);
                p.x.abs_diff(center.x) <= 9 && p.z.abs_diff(center.z) <= 9
            }
        }) {
            return Vec::new();
        }
        positions
            .get_or_init(|| self.resolve_strongholds())
            .iter()
            .copied()
            .filter(|p| p.x.abs_diff(center.x) <= 9 && p.z.abs_diff(center.z) <= 9)
            .filter_map(|source| {
                let build = || {
                    self.stronghold_start(source, entry)
                        .map(std::sync::Arc::new)
                };
                if let Some(cache) = self.replay_cache {
                    cache
                        .strongholds
                        .get_or_insert(source, build)
                        .as_ref()
                        .clone()
                } else {
                    build()
                }
            })
            .filter(|start| {
                start.intersects(center, 1)
                    && self.permit_start("minecraft:stronghold", start.source, || {
                        piece_bounds(start.pieces.iter().map(|piece| piece.bb))
                    })
            })
            .collect()
    }

    pub(super) fn stronghold_start(
        &self,
        source: ChunkPos,
        entry: &StructureEntry,
    ) -> Option<Start> {
        let pieces = layout::build(self.seed, source, self.preset.fixed_biome.is_some());
        let first = pieces.first()?;
        let [x, _, z, x1, _, z1] = first.bb;
        let mut low = ChunkPos::new(x >> 4, z >> 4);
        let mut high = ChunkPos::new(x1 >> 4, z1 >> 4);
        for piece in &pieces[1..] {
            let [x, _, z, x1, _, z1] = piece.bb;
            low.x = low.x.min(x >> 4);
            low.z = low.z.min(z >> 4);
            high.x = high.x.max(x1 >> 4);
            high.z = high.z.max(z1 >> 4);
        }
        Some(Start {
            source,
            pieces,
            bounds: [low, high],
            seed: self.seed,
            index: entry.index,
            step: entry.step,
        })
    }
}

#[derive(Default)]
struct Surface {
    placement: Option<super::PlacementScope>,
    blocks: BTreeMap<Pos, u32>,
    entities: BTreeMap<Pos, TemplateBlockEntity>,
    posts: Vec<Pos>,
    fluids: Vec<SpringTick>,
}

struct Builder<'a> {
    piece: &'a Piece,
    rng: &'a mut Draws,
    registry: &'a RegistrySnapshot,
    chunk: ChunkPos,
    surface: &'a mut Surface,
    read: &'a dyn Fn(Pos) -> u32,
}

impl Start {
    pub(in crate::terrain) fn intersects(&self, chunk: ChunkPos, margin: i32) -> bool {
        let [lo, hi] = self.bounds;
        self.source.x.abs_diff(chunk.x) <= 8 + margin as u32
            && self.source.z.abs_diff(chunk.z) <= 8 + margin as u32
            && lo.x <= chunk.x + margin
            && hi.x >= chunk.x - margin
            && lo.z <= chunk.z + margin
            && hi.z >= chunk.z - margin
    }

    pub(in crate::terrain) fn order(starts: &mut [&Self]) {
        super::template::order_references(starts, |s| s.source);
    }

    pub(in crate::terrain) fn random(&self, chunk: ChunkPos) -> Draws {
        let mut rng = WorldgenRandom::new(XoroshiroRandomSource::new(0));
        let decoration = rng.set_decoration_seed(self.seed, chunk.x << 4, chunk.z << 4);
        rng.set_feature_seed(decoration, self.index, self.step);
        rng
    }

    fn nbt(&self) -> Compound {
        let mut n = Compound::new();
        n.insert(
            "Children",
            Tag::List(self.pieces.iter().map(|p| p.nbt(true)).collect()),
        );
        n.insert("ChunkZ", Tag::Int(self.source.z));
        n.insert("id", Tag::String("minecraft:stronghold".into()));
        n.insert("ChunkX", Tag::Int(self.source.x));
        n.insert("references", Tag::Int(0));
        n
    }

    pub(in crate::terrain) fn place_with(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        read: impl Fn(Pos) -> u32,
        rng: &mut Draws,
    ) -> io::Result<Slice> {
        self.place_transformed(registry, chunk, read, rng, None)
    }

    pub(in crate::terrain) fn source(&self) -> ChunkPos {
        self.source
    }

    pub(in crate::terrain) fn place_transformed(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        read: impl Fn(Pos) -> u32,
        rng: &mut Draws,
        placement: Option<super::PlacementScope>,
    ) -> io::Result<Slice> {
        let mut surface = Surface {
            placement,
            ..Default::default()
        };
        for piece in &self.pieces {
            let [x, _, z, x1, _, z1] = piece.bb;
            if !(x >> 4..=x1 >> 4).contains(&chunk.x) || !(z >> 4..=z1 >> 4).contains(&chunk.z) {
                continue;
            }
            let mut b = Builder {
                piece,
                rng,
                registry,
                chunk,
                surface: &mut surface,
                read: &read,
            };
            match piece.kind {
                Kind::Start | Kind::Stairs => b.stairs(),
                Kind::Straight => b.straight(),
                Kind::Prison => b.prison(),
                Kind::Left => b.left(),
                Kind::Right => b.right(),
                Kind::Room => b.room(),
                Kind::StraightStairs => b.straight_stairs(),
                Kind::Five => b.five(),
                Kind::Chest => b.chest_corridor(),
                Kind::Library => b.library(),
                Kind::Portal => b.portal(),
                Kind::Filler => b.filler(),
            }?;
        }
        if let Some(mut scope) = surface.placement.take() {
            let mut builder = Builder {
                piece: &self.pieces[0],
                rng,
                registry,
                chunk,
                surface: &mut surface,
                read: &read,
            };
            for edit in scope.replay_final_blocks() {
                let [x, _, z] = edit.pos;
                if ChunkPos::new(x >> 4, z >> 4) == chunk {
                    builder.write(edit.pos, edit.state, edit.data);
                }
            }
        }
        let mut block_entities = surface.entities.into_values().collect::<Vec<_>>();
        block_entities.sort_by_key(|e| {
            let [x, y, z] = e.pos;
            [y, z, x]
        });
        Ok(Slice {
            template: TemplateSlice {
                source: self.source,
                chunk,
                kind: TemplateKind::Stronghold,
                start: self.nbt(),
                random_draws: rng.count(),
                blocks: surface.blocks.into_iter().collect(),
                block_entities,
                pending_spawns: vec![],
                water_ticks: vec![],
                fluid_ticks: vec![],
                block_ticks: vec![],
            },
            posts: surface.posts,
            fluids: surface.fluids,
        })
    }
}
