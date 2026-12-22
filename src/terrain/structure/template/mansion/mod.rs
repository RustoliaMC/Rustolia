//! Woodland mansion generation. A seeded 11-by-11 floor plan determines
//! the ordered template list independently of the chunk being decorated.
mod plan;
mod rooms;
mod walls;

use super::*;
use plan::*;

pub const VANILLA_MANSIONS: &str = "target/registry/mansions.bin";
pub(super) const PREFIX: &str = "minecraft:woodland_mansion/";
const SET: &str = "minecraft:woodland_mansions";
type Rng = WorldgenRandom<LegacyRandomSource>;

pub struct MansionCatalog(BTreeMap<String, Template>);

#[derive(Clone, Copy)]
pub(super) enum Mirror {
    None,
    LeftRight,
    FrontBack,
}
impl Mirror {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::LeftRight => "LEFT_RIGHT",
            Self::FrontBack => "FRONT_BACK",
        }
    }
}

impl MansionCatalog {
    pub(super) fn validated(parts: BTreeMap<String, Template>) -> io::Result<Self> {
        let mut required = Vec::new();
        for (prefix, n) in [
            ("1x1_a", 5),
            ("1x1_as", 4),
            ("1x1_b", 5),
            ("1x2_a", 9),
            ("1x2_b", 5),
            ("1x2_c", 4),
            ("1x2_d", 5),
            ("1x2_s", 2),
            ("1x2_se", 1),
            ("2x2_a", 4),
            ("2x2_b", 5),
            ("2x2_s", 1),
            ("carpet_south_", 2),
            ("carpet_west_", 2),
            ("indoors_door_", 2),
            ("indoors_wall_", 2),
        ] {
            for i in 1..=n {
                required.push(format!("{prefix}{i}"));
            }
        }
        for name in [
            "1x2_c_stairs",
            "1x2_d_stairs",
            "entrance",
            "roof",
            "roof_corner",
            "roof_front",
            "roof_inner_corner",
            "wall_corner",
            "wall_flat",
            "wall_window",
            "small_wall",
            "small_wall_corner",
            "carpet_east",
            "carpet_north",
            "corridor_floor",
        ] {
            required.push(name.into());
        }
        if parts.len() != required.len() || required.iter().any(|k| !parts.contains_key(k)) {
            return Err(invalid("incomplete woodland mansion catalog"));
        }
        Ok(Self(parts))
    }
}

impl StructureCatalog {
    pub(crate) fn with_mansions(mut self, catalog: MansionCatalog) -> Self {
        self.mansions = Some(catalog);
        self
    }
}

#[derive(Clone)]
pub(in crate::terrain::structure) struct Site {
    pos: Pos,
    rotation: usize,
    random: Rng,
}

impl<'a> StructurePlan<'a> {
    pub(in crate::terrain::structure) fn mansion_site(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<Site>> {
        if let Some(cache) = self.replay_cache {
            return Ok(cache
                .mansions
                .get_or_init(source, || self.find_mansion_site(terrain, source))?
                .as_ref()
                .clone());
        }
        self.find_mansion_site(terrain, source)
    }

    fn find_mansion_site(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<Site>> {
        let Some(set) = self.center_set(terrain, source, SET)? else {
            return Ok(None);
        };
        let [entry] = set.entries.as_slice() else {
            return Err(invalid("invalid mansion set"));
        };
        if entry.name != TemplateKind::Mansion.name() {
            return Err(invalid("invalid mansion type"));
        }
        let x = (source.x << 4) + 7;
        let z = (source.z << 4) + 7;
        let mut resolver = self.sampler.resolver();
        let mut valid = |y| entry.accepts_biome(resolver.biome_quart([x >> 2, y, z >> 2]));
        if !(-17..=79).any(&mut valid) {
            return Ok(None);
        }
        let mut random = WorldgenRandom::new(LegacyRandomSource::new(0));
        random.set_large_feature_seed(self.seed, source.x, source.z);
        let rotation = random.next_bounded(4) as usize;
        let [dx, dz] = [[5, 5], [-5, 5], [-5, -5], [5, -5]][rotation];
        let mut lowest = 319;
        for (u, v) in [(x, z), (x, z + dz), (x + dx, z), (x + dx, z + dz)] {
            lowest = lowest.min(terrain.base_height(u, v, |b| b != BaseBlock::Air) - 1);
            if lowest < 60 {
                return Ok(None);
            }
        }
        Ok(valid(lowest >> 2).then_some(Site {
            pos: [x, lowest, z],
            rotation,
            random,
        }))
    }

    pub(in crate::terrain) fn mansions_near(
        &self,
        terrain: &TerrainSampler,
        target: ChunkPos,
    ) -> io::Result<Vec<TemplateStart<'a>>> {
        let mut out = Vec::new();
        let (Some(catalog), Some(set)) = (self.mansions, self.set(SET)) else {
            return Ok(out);
        };
        let Placement::Spread(spread) = &set.placement else {
            return Err(invalid("invalid mansion placement"));
        };
        // Visit each possible spread cell just once. The feature window
        // extends one chunk beyond the eight-chunk reference radius.
        let cells =
            |v: i32| (v - 9).div_euclid(spread.spacing)..=(v + 9).div_euclid(spread.spacing);
        for gx in cells(target.x) {
            for gz in cells(target.z) {
                let cell = ChunkPos::new(gx * spread.spacing, gz * spread.spacing);
                let Some(source) = self.potential_chunk(SET, cell) else {
                    continue;
                };
                if source.x.abs_diff(target.x) > 9
                    || source.z.abs_diff(target.z) > 9
                    || source.x.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
                    || source.z.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
                {
                    continue;
                }
                let Some(Site {
                    pos,
                    rotation,
                    mut random,
                }) = self.mansion_site(terrain, source)?
                else {
                    continue;
                };
                let plan = Plan::new(&mut random);
                let mut builder = Layout {
                    catalog,
                    origin: pos,
                    rotation,
                    random,
                    pieces: Vec::new(),
                };
                builder.exterior(&plan)?;
                builder.interior(&plan);
                let entry = &set.entries[0];
                let start = TemplateStart {
                    kind: TemplateKind::Mansion,
                    source,
                    seed: self.seed,
                    step: entry.step,
                    index: entry.index,
                    pieces: builder.pieces,
                };
                let [a, b] = start.chunk_bounds();
                if a.x <= target.x + 1
                    && a.z <= target.z + 1
                    && b.x >= target.x - 1
                    && b.z >= target.z - 1
                    && self.permit_template(&start)
                {
                    out.push(start);
                }
            }
        }
        Ok(out)
    }
}

struct Layout<'a> {
    catalog: &'a MansionCatalog,
    origin: Pos,
    rotation: usize,
    random: Rng,
    pieces: Vec<Piece<'a>>,
}

fn shift([x, y, z]: Pos, dx: i32, dy: i32, dz: i32) -> Pos {
    [x + dx, y + dy, z + dz]
}
fn rotate(x: i32, z: i32, r: usize) -> (i32, i32) {
    match r % 4 {
        0 => (x, z),
        1 => (-z, x),
        2 => (-x, -z),
        _ => (z, -x),
    }
}

impl Layout<'_> {
    fn add(&mut self, name: &str, pos: Pos, rot: usize) {
        self.mirrored(name, pos, rot, Mirror::None);
    }
    fn mirrored(&mut self, name: &str, [x, y, z]: Pos, rot: usize, mirror: Mirror) {
        let (dx, dz) = rotate(x, z, self.rotation);
        let origin = shift(self.origin, dx, y, dz);
        self.pieces.push(Piece {
            template: &self.catalog.0[name],
            mirror,
            rotation: (self.rotation + rot) % 4,
            origin,
            base: Some(origin[1]),
            ruin: None,
            city: None,
        });
    }
}
