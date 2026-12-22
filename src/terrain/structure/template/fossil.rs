//! Nether fossil starts use the original noise column before applying
//! BEARD_THIN. References extend 12 blocks past the actual bone template.

use super::*;
use crate::random::PositionalRandomFactory;

pub const VANILLA_FOSSILS: &str = "target/registry/fossils.bin";

pub struct FossilCatalog {
    pub(super) fossils: Vec<Template>,
}

impl<'a> StructurePlan<'a> {
    pub fn nether_fossil_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<TemplateStart<'a>>> {
        if !self.uses(terrain)
            || source.x.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK + 2
            || source.z.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK + 2
        {
            return Err(invalid("incompatible terrain sampler or fossil source"));
        }
        let Some(set) = self.set("minecraft:nether_fossils") else {
            return Ok(None);
        };
        if !self.matches(set, source) {
            return Ok(None);
        }
        let [entry] = set.entries.as_slice() else {
            return Err(invalid("unsupported fossil selection"));
        };
        let kind = TemplateKind::NetherFossil;
        let shape = terrain.settings();
        if entry.name != kind.name()
            || terrain.preset() != BiomePreset::Nether
            || shape.height != 128
            || shape.min_y != 0
        {
            return Err(invalid("invalid Nether fossil settings"));
        }
        let catalog = self
            .fossils
            .ok_or_else(|| invalid("missing Nether fossil templates"))?;
        let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
        rng.set_large_feature_seed(self.seed, source.x, source.z);
        let x = (source.x << 4) + rng.next_bounded(16);
        let z = (source.z << 4) + rng.next_bounded(16);
        // UniformHeight from absolute(32) through belowTop(2), inclusive.
        let top = rng.next_int_inclusive(32, shape.height as i32 - 3);
        if top <= shape.sea_level + 1 {
            return Ok(None);
        }
        let column = terrain.base_column(x, z);
        let Some(y) = (shape.sea_level + 1..top).rev().find(|&y| {
            column[y as usize + 1].block == BaseBlock::Air
                && column[y as usize].block == BaseBlock::Netherrack
        }) else {
            return Ok(None);
        };
        if !entry.accepts_biome(
            self.sampler
                .resolver()
                .biome_quart([x >> 2, y >> 2, z >> 2]),
        ) {
            return Ok(None);
        }
        let rotation = rng.next_bounded(4) as usize;
        let template = &catalog.fossils[rng.next_bounded(catalog.fossils.len() as i32) as usize];
        let piece = Piece {
            mirror: mansion::Mirror::None,
            city: None,
            template,
            rotation,
            origin: [x, y, z],
            base: None,
            ruin: None,
        };
        let start = TemplateStart {
            source,
            kind,
            seed: self.seed,
            index: entry.index,
            step: entry.step,
            pieces: vec![piece],
        };
        Ok(self.permit_template(&start).then_some(start))
    }

    /// Starts with references in this destination in StructureManager order,
    /// including starts whose only effect here is the terrain adjustment.
    pub fn nether_fossils_in_chunk(
        &self,
        terrain: &TerrainSampler,
        chunk: ChunkPos,
    ) -> io::Result<Vec<TemplateStart<'a>>> {
        if !self.uses(terrain)
            || chunk.x.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
            || chunk.z.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
        {
            return Err(invalid(
                "incompatible terrain sampler or fossil destination",
            ));
        }
        let mut starts = Vec::new();
        for z in chunk.z - 2..=chunk.z + 2 {
            for x in chunk.x - 2..=chunk.x + 2 {
                let Some(start) = self.nether_fossil_start(terrain, ChunkPos::new(x, z))? else {
                    continue;
                };
                let [nw, se] = start.chunk_bounds();
                if (nw.x..=se.x).contains(&chunk.x) && (nw.z..=se.z).contains(&chunk.z) {
                    starts.push(start);
                }
            }
        }
        order_references(&mut starts, |start| start.source);
        Ok(starts)
    }

    pub fn fossil_beardifier(
        &self,
        terrain: &TerrainSampler,
        chunk: ChunkPos,
    ) -> io::Result<Beardifier> {
        let rigid = self
            .nether_fossils_in_chunk(terrain, chunk)?
            .into_iter()
            .map(|start| start.pieces[0].bounds())
            .collect();
        Ok(Beardifier {
            rigid,
            ..Default::default()
        })
    }
}

// createReferences inserts by source X and then Z. Fastutil LongOpenHashSet
// returns zero first and scans the 32 default slots backwards. The spacing of
// two gives at most nine sources in the 5×5 search, below the rehash limit.
// Matching this order preserves float addition when three beards overlap.
pub(in crate::terrain::structure) fn order_references<T>(
    entries: &mut [T],
    pos: impl Fn(&T) -> ChunkPos,
) {
    if entries.len() < 2 {
        return;
    }
    entries.sort_unstable_by_key(&pos);
    let mut slots = [None; 33];
    for entry in entries.iter() {
        let source = pos(entry);
        let key = source.packed() as u64;
        let mut slot = 32;
        if key != 0 {
            let mixed = key.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let mixed = mixed ^ (mixed >> 32);
            slot = ((mixed ^ (mixed >> 16)) & 31) as usize;
            while slots[slot].is_some() {
                slot = (slot + 1) & 31;
            }
        }
        slots[slot] = Some(source);
    }
    entries.sort_unstable_by_key(|entry| {
        let source = pos(entry);
        slots.iter().rev().position(|&s| s == Some(source)).unwrap()
    });
}

impl TemplateSlice {
    pub(in crate::terrain) fn order_reference_slices(slices: &mut [Self]) {
        order_references(slices, |s| s.source)
    }
}

impl TemplateStart<'_> {
    pub fn beardifier(&self) -> Beardifier {
        let rigid = if self.kind == TemplateKind::NetherFossil {
            vec![self.pieces[0].bounds()]
        } else {
            vec![]
        };
        Beardifier {
            rigid,
            ..Default::default()
        }
    }

    fn bones(&self, registry: &RegistrySnapshot) -> io::Result<BTreeMap<Pos, u32>> {
        let piece = &self.pieces[0];
        let mut states = BTreeMap::new();
        for b in &piece.template.blocks {
            let state = piece.template.palettes[0][b.state][piece.rotation];
            let meta = registry
                .block_metadata(state)
                .ok_or_else(|| invalid("unknown fossil state"))?;
            if !meta.is_air {
                states.insert(piece.transform(b.pos), state);
            }
        }
        Ok(states)
    }

    fn place_ghast(
        &self,
        registry: &RegistrySnapshot,
        read: impl Fn(Pos) -> u32,
        states: &mut BTreeMap<Pos, u32>,
    ) -> io::Result<()> {
        let piece = &self.pieces[0];
        let [x, y, z, u, v, w] = piece.bounds();
        let mut rng = LegacyRandomSource::new(self.seed).fork_positional().at(
            x + (u - x + 1) / 2,
            y + (v - y + 1) / 2,
            z + (w - z + 1) / 2,
        );
        if rng.next_float() < 0.5 {
            let pos = [
                x + rng.next_bounded(u - x + 1),
                y,
                z + rng.next_bounded(w - z + 1),
            ];
            if let std::collections::btree_map::Entry::Vacant(slot) = states.entry(pos) {
                let previous = registry
                    .block_metadata(read(pos))
                    .ok_or_else(|| invalid("unknown fossil substrate"))?;
                if previous.is_air {
                    let ghasts = piece
                        .template
                        .ghasts
                        .ok_or_else(|| invalid("missing dried ghast variants"))?;
                    slot.insert(ghasts[rng.next_bounded(4) as usize]);
                }
            }
        }
        Ok(())
    }

    // The 12-block reference margin affects density and storage. Only the
    // piece bounds trigger placement. Its writable area then grows to cover
    // the complete fossil, even beyond this feature source's own chunk.
    pub(in crate::terrain) fn replay_fossil(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        read: impl Fn(Pos) -> u32,
    ) -> io::Result<TemplateSlice> {
        let [x, _, z, u, _, w] = self.pieces[0].bounds();
        let mut blocks = BTreeMap::new();
        let mut block_ticks = vec![];
        let mut fluid_ticks = vec![];
        if (x >> 4..=u >> 4).contains(&chunk.x) && (z >> 4..=w >> 4).contains(&chunk.z) {
            blocks = self.bones(registry)?;
            block_ticks =
                super::place::fossil_edges(registry, &read, &mut blocks, &mut fluid_ticks)?;
            self.place_ghast(registry, read, &mut blocks)?;
        }
        let mut draws = WorldgenRandom::new(crate::random::XoroshiroRandomSource::new(0));
        let decoration = draws.set_decoration_seed(self.seed, chunk.x << 4, chunk.z << 4);
        draws.set_feature_seed(decoration, self.index, self.step);
        Ok(TemplateSlice {
            source: self.source,
            chunk,
            kind: self.kind,
            random_draws: draws.count(),
            start: self.to_nbt(),
            blocks: blocks.into_iter().collect(),
            block_entities: vec![],
            pending_spawns: vec![],
            block_ticks,
            water_ticks: vec![],
            fluid_ticks,
        })
    }

    pub(super) fn place_fossil(
        &self,
        registry: &RegistrySnapshot,
        read: impl Fn(Pos) -> u32,
    ) -> io::Result<Vec<TemplateSlice>> {
        let [nw, se] = self.chunk_bounds();
        let mut states = self.bones(registry)?;
        self.place_ghast(registry, read, &mut states)?;
        let start = self.to_nbt();
        let mut out = Vec::new();
        for z in nw.z..=se.z {
            for x in nw.x..=se.x {
                let chunk = ChunkPos::new(x, z);
                let mut draws = WorldgenRandom::new(crate::random::XoroshiroRandomSource::new(0));
                let decoration = draws.set_decoration_seed(self.seed, x << 4, z << 4);
                draws.set_feature_seed(decoration, self.index, self.step);
                let blocks = states
                    .iter()
                    .filter(|&(&[u, _, v], _)| u >> 4 == x && v >> 4 == z)
                    .map(|(&p, &id)| (p, id))
                    .collect();
                out.push(TemplateSlice {
                    source: self.source,
                    chunk,
                    kind: self.kind,
                    random_draws: draws.count(),
                    start: start.clone(),
                    blocks,
                    block_entities: vec![],
                    pending_spawns: vec![],
                    block_ticks: vec![],
                    water_ticks: vec![],
                    fluid_ticks: vec![],
                });
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighboring_fossil_references_follow_java_zero_and_collision_order() {
        // Nine candidates near the origin exercise the special zero key
        // and a hash collision at slot 1. Compare Fastutil 8.5.18 iteration.
        let mut refs = (-2..=2)
            .step_by(2)
            .flat_map(|z| (-2..=2).step_by(2).map(move |x| ChunkPos::new(x, z)))
            .collect::<Vec<_>>();
        order_references(&mut refs, |&source| source);
        let expected = [
            (0, 0),
            (0, 2),
            (0, -2),
            (2, -2),
            (2, 2),
            (-2, 0),
            (-2, -2),
            (2, 0),
            (-2, 2),
        ];
        assert_eq!(refs, expected.map(|(x, z)| ChunkPos::new(x, z)));
    }
}
