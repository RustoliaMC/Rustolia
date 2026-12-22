//! OceanRuinPieces rolls size, one warm or three cold layers, then the
//! optional surrounding cluster. Every new piece starts at Y 90. Its actual
//! elevation is resolved from the terrain when each destination is placed.
use super::*;

pub const VANILLA_RUINS: &str = "target/registry/ruins.bin";
pub struct RuinCatalog {
    pub(super) templates: BTreeMap<String, Template>,
    pub(super) warm: Group,
    pub(super) cold: Group,
}

pub(super) struct Group {
    pub(super) large_probability: f32,
    pub(super) cluster_probability: f32,
    pub(super) small: Vec<Vec<String>>,
    pub(super) big: Vec<Vec<String>>,
}

#[derive(Clone, Copy)]
pub(super) struct Layer {
    pub(super) integrity: f32,
    pub(super) large: bool,
}

impl<'a> StructurePlan<'a> {
    /// Test the ocean-floor biome and choose the warm or cold ruin. The
    /// returned start includes the cluster, if selected by its feature RNG.
    pub fn ocean_ruin_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<TemplateStart<'a>>> {
        const SET: &str = "minecraft:ocean_ruins";
        let choose = || -> io::Result<_> {
            let Some(set) = self.center_set(terrain, source, SET)? else {
                return Ok(None);
            };
            for entry in set.attempt_order(self.seed, source) {
                if !matches!(
                    entry.name.as_str(),
                    "minecraft:ocean_ruin_cold" | "minecraft:ocean_ruin_warm"
                ) {
                    return Err(invalid("unsupported ocean ruin variant"));
                }
                if self.center_valid(terrain, source, entry, |b| b == BaseBlock::Stone) {
                    return Ok(set.entries.iter().position(|e| std::ptr::eq(e, entry)));
                }
            }
            Ok(None)
        };
        let index = if let Some(cache) = self.replay_cache {
            *cache.ruins.get_or_init(source, choose)?
        } else {
            choose()?
        };
        let Some(entry) = index.and_then(|i| self.set(SET)?.entries.get(i)) else {
            return Ok(None);
        };
        let kind = match entry.name.as_str() {
            "minecraft:ocean_ruin_cold" => TemplateKind::ColdRuin,
            "minecraft:ocean_ruin_warm" => TemplateKind::WarmRuin,
            _ => return Err(invalid("unsupported ocean ruin variant")),
        };
        let catalog = self
            .ruins
            .ok_or_else(|| invalid("missing ocean ruin templates"))?;
        let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
        rng.set_large_feature_seed(self.seed, source.x, source.z);
        let origin = [source.x << 4, 90, source.z << 4];
        let start = TemplateStart {
            source,
            kind,
            seed: self.seed,
            step: entry.step,
            index: entry.index,
            pieces: catalog.layout(kind, origin, &mut rng),
        };
        Ok(self.permit_template(&start).then_some(start))
    }
}

impl RuinCatalog {
    fn layout<R: RandomSource>(
        &self,
        kind: TemplateKind,
        origin: Pos,
        random: &mut R,
    ) -> Vec<Piece<'_>> {
        let group = if kind == TemplateKind::ColdRuin {
            &self.cold
        } else {
            &self.warm
        };
        let mut pieces = Vec::new();
        let mut add = |origin: Pos, rotation, large, random: &mut R| {
            let choices = if large { &group.big } else { &group.small };
            let index = random.next_bounded(choices.len() as i32) as usize;
            for (name, integrity) in
                choices[index]
                    .iter()
                    .zip([if large { 0.9 } else { 0.8 }, 0.7, 0.5])
            {
                pieces.push(Piece {
                    mirror: mansion::Mirror::None,
                    city: None,
                    origin,
                    rotation,
                    base: None,
                    template: &self.templates[name],
                    ruin: Some(Layer { integrity, large }),
                });
            }
        };
        let rotation = random.next_bounded(4) as usize;
        let large = random.next_float() <= group.large_probability;
        add(origin, rotation, large, random);
        if large && random.next_float() <= group.cluster_probability {
            let parent = footprint(origin, rotation, 15, 15);
            let mut positions = locations(random, parent[0], parent[1]);
            let count = random.next_int_inclusive(4, 8);
            for _ in 0..count {
                let index = random.next_bounded(positions.len() as i32) as usize;
                let pos = positions.remove(index);
                let rotation = random.next_bounded(4) as usize;
                let [x0, z0, x1, z1] = footprint(pos, rotation, 5, 6);
                if x0 > parent[2] || z0 > parent[3] || x1 < parent[0] || z1 < parent[1] {
                    add(pos, rotation, false, random);
                }
            }
        }
        pieces
    }
}

fn footprint([x, _, z]: Pos, rotation: usize, width: i32, depth: i32) -> [i32; 4] {
    let (u, v) = match rotation {
        1 => (-depth, width),
        2 => (-width, -depth),
        3 => (depth, -width),
        _ => (width, depth),
    };
    [x + u.min(0), z + v.min(0), x + u.max(0), z + v.max(0)]
}

fn locations(rng: &mut impl RandomSource, x: i32, z: i32) -> Vec<Pos> {
    let mut draw = |min, max| rng.next_int_inclusive(min, max);
    vec![
        [x - 16 + draw(1, 8), 90, z + 16 + draw(1, 7)],
        [x - 16 + draw(1, 8), 90, z + draw(1, 7)],
        [x - 16 + draw(1, 8), 90, z - 16 + draw(4, 8)],
        [x + draw(1, 7), 90, z + 16 + draw(1, 7)],
        [x + draw(1, 7), 90, z - 16 + draw(4, 6)],
        [x + 16 + draw(1, 7), 90, z + 16 + draw(3, 8)],
        [x + 16 + draw(1, 7), 90, z + draw(1, 7)],
        [x + 16 + draw(1, 7), 90, z - 16 + draw(4, 8)],
    ]
}

impl TemplateStart<'_> {
    /// The cluster can leave holes between its pieces. Only the immediate
    /// neighborhood of each piece is needed for terrain and edge updates.
    pub(in crate::terrain) fn placement_inputs(&self) -> std::collections::BTreeSet<ChunkPos> {
        let mut chunks = std::collections::BTreeSet::new();
        for p in &self.pieces {
            let [x, _, z, u, _, v] = p.bounds();
            // An exposed neighbor can itself be a stair or gate,
            // consulting the next column during updateShapeAtEdge.
            for cz in (z - 2) >> 4..=(v + 2) >> 4 {
                for cx in (x - 2) >> 4..=(u + 2) >> 4 {
                    chunks.insert(ChunkPos::new(cx, cz));
                }
            }
        }
        chunks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cluster_search_includes_rotated_hulls_and_all_face_neighbors() {
        let group = || Group {
            large_probability: 1.0,
            cluster_probability: 1.0,
            small: vec![vec!["small".into()]; 8],
            big: vec![vec!["big".into()]; 4],
        };
        let template = |size| Template {
            size,
            name: String::new(),
            pivot: [0; 3],
            offset: [0; 3],
            palettes: vec![],
            blocks: vec![],
            entities: vec![],
            ghasts: None,
        };
        let catalog = RuinCatalog {
            warm: group(),
            cold: group(),
            templates: BTreeMap::from([
                ("small".into(), template([6, 7, 7])),
                ("big".into(), template([16; 3])),
            ]),
        };
        let source = ChunkPos::new(-1_875_002, 1_875_002);
        let origin = [source.x << 4, 90, source.z << 4];
        let kind = TemplateKind::WarmRuin;
        let mut bounds_min = 0;
        let mut bounds_max = 0;
        let mut input_min = 0;
        let mut input_max = 0;
        for seed in -512..512 {
            let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
            rng.set_large_feature_seed(seed, source.x, source.z);
            let pieces = catalog.layout(kind, origin, &mut rng);
            let start = TemplateStart {
                kind,
                source,
                seed,
                step: 0,
                index: 0,
                pieces,
            };
            let [nw, se] = start.chunk_bounds();
            assert!(nw.x <= source.x && nw.z <= source.z && se.x >= source.x && se.z >= source.z);
            bounds_min = bounds_min.min(nw.x - source.x).min(nw.z - source.z);
            bounds_max = bounds_max.max(se.x - source.x).max(se.z - source.z);
            for p in start.placement_inputs() {
                input_min = input_min.min(p.x - source.x).min(p.z - source.z);
                input_max = input_max.max(p.x - source.x).max(p.z - source.z);
            }
        }
        assert_eq!((bounds_min, bounds_max), (-3, 1));
        // The two-block edge-update halo can cross into one more chunk.
        assert_eq!((input_min, input_max), (-3, 2));
    }

    #[test]
    fn adjacent_cluster_candidates_use_inclusive_piece_bounds() {
        let origin = [-16, 90, -16];
        assert_eq!(footprint(origin, 0, 5, 6), [-16, -16, -11, -10]);
        assert_eq!(footprint(origin, 1, 5, 6), [-22, -16, -16, -11]);
        assert_eq!(footprint(origin, 2, 5, 6), [-21, -22, -16, -16]);
        assert_eq!(footprint(origin, 3, 5, 6), [-16, -21, -10, -16]);
    }
}
