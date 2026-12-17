//! Village pools are shared across seeds. The surface, choice of town
//! center and each projected street are resolved against the destination world.
mod command;
mod layout;
mod place;
mod read;
mod trail;
use crate::terrain::ore::sculk::Sculk;

use super::jigsaw::{self, Block, Piece, Port};
use super::*;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

pub const VANILLA_ANCIENT_CITIES: &str = "target/registry/ancient_cities.bin";
const ANCIENT_CITY: &str = "minecraft:ancient_city";
const ANCIENT_CITIES: &str = "minecraft:ancient_cities";
pub struct AncientCityCatalog(VillageCatalog);

pub const VANILLA_TRAIL_RUINS: &str = "target/registry/trail_ruins.bin";
const TRAIL: &str = "minecraft:trail_ruins";
pub struct TrailRuinsCatalog(VillageCatalog);

pub const VANILLA_CAMPS: &str = "target/registry/abandoned_camps.bin";
const CAMPS: &str = "minecraft:abandoned_camp";
pub struct CampCatalog(VillageCatalog);
const CAMP_KINDS: [&str; 18] = [
    "minecraft:abandoned_camp_bamboo_jungle",
    "minecraft:abandoned_camp_birch_forest",
    "minecraft:abandoned_camp_cherry_grove",
    "minecraft:abandoned_camp_dappled_forest",
    "minecraft:abandoned_camp_flower_forest",
    "minecraft:abandoned_camp_forest",
    "minecraft:abandoned_camp_meadow",
    "minecraft:abandoned_camp_old_growth_birch_forest",
    "minecraft:abandoned_camp_old_growth_pine_taiga",
    "minecraft:abandoned_camp_old_growth_spruce_taiga",
    "minecraft:abandoned_camp_pale_garden",
    "minecraft:abandoned_camp_savanna",
    "minecraft:abandoned_camp_snowy_taiga",
    "minecraft:abandoned_camp_sparse_jungle",
    "minecraft:abandoned_camp_swamp",
    "minecraft:abandoned_camp_taiga",
    "minecraft:abandoned_camp_windswept_forest",
    "minecraft:abandoned_camp_wooded_badlands",
];

pub const VANILLA_OUTPOSTS: &str = "target/registry/outposts.bin";
const OUTPOST: &str = "minecraft:pillager_outpost";
const OUTPOSTS: &str = "minecraft:pillager_outposts";
pub struct OutpostCatalog(VillageCatalog);

pub const VANILLA_TRIAL_CHAMBERS: &str = "target/registry/trial_chambers.bin";
const TRIAL: &str = "minecraft:trial_chambers";
pub struct TrialChamberCatalog(VillageCatalog);
pub type TrialChamberStart<'a> = VillageStart<'a>;

pub const VANILLA_VILLAGES: &str = "target/registry/villages.bin";
const EMPTY: &str = "minecraft:empty";
const KINDS: [&str; 5] = [
    "minecraft:village_plains",
    "minecraft:village_desert",
    "minecraft:village_savanna",
    "minecraft:village_snowy",
    "minecraft:village_taiga",
];

#[derive(Clone, Copy, Eq, PartialEq)]
enum Family {
    Village,
    Camp,
    Trial,
    Outpost,
    AncientCity,
    Trail,
}

impl Family {
    fn underground(self) -> bool {
        matches!(self, Self::AncientCity | Self::Trial | Self::Trail)
    }

    fn kinds(self) -> &'static [&'static str] {
        match self {
            Self::Village => &KINDS,
            Self::Camp => &CAMP_KINDS,
            Self::Trial => &[TRIAL],
            Self::AncientCity => &[ANCIENT_CITY],
            Self::Trail => &[TRAIL],
            Self::Outpost => &[OUTPOST],
        }
    }
}

impl VillageCatalog {
    pub(crate) fn structure_types() -> impl Iterator<Item = &'static str> {
        [
            Family::Village,
            Family::Camp,
            Family::Trial,
            Family::Outpost,
            Family::AncientCity,
            Family::Trail,
        ]
        .into_iter()
        .flat_map(|family| family.kinds().iter().copied())
    }
}

fn start_pool(id: &str) -> String {
    if let Some(variant) = id.strip_prefix("minecraft:abandoned_camp_") {
        return format!("minecraft:abandoned_camp/tent/{variant}");
    }
    if id == TRAIL {
        return "minecraft:trail_ruins/tower".into();
    }
    if id == ANCIENT_CITY {
        return "minecraft:ancient_city/city_center".into();
    }
    if id == OUTPOST {
        return "minecraft:pillager_outpost/base_plates".into();
    }
    if id == TRIAL {
        return "minecraft:trial_chambers/chamber/end".into();
    }
    format!(
        "minecraft:village/{}/town_centers",
        id.trim_start_matches("minecraft:village_")
    )
}

#[derive(Clone)]
struct Graph {
    kind: TemplateKind,
    step: i32,
    index: i32,
    pieces: Arc<[Piece]>,
    bounds: [ChunkPos; 2],
}

type StartKey = (i64, BiomePreset, ChunkPos);
type Cached = Arc<OnceLock<io::Result<Option<Graph>>>>;

#[derive(Default)]
struct StartCache {
    order: VecDeque<StartKey>,
    entries: HashMap<StartKey, Cached>,
}

impl StartCache {
    fn slot(&mut self, key: StartKey) -> Cached {
        if let Some(slot) = self.entries.get(&key) {
            return Arc::clone(slot);
        }
        if self.entries.len() == 1024 {
            let oldest = self.order.pop_front().expect("full jigsaw cache");
            self.entries.remove(&oldest);
        }
        let slot = Arc::new(OnceLock::new());
        self.order.push_back(key);
        self.entries.insert(key, Arc::clone(&slot));
        slot
    }
}

pub struct VillageCatalog {
    family: Family,
    camp_features: HashMap<String, crate::terrain::ore::CampFeature>,
    sculk: Option<Arc<Sculk>>,
    archaeology: Option<trail::Archaeology>,
    cache: Mutex<StartCache>,
    pools: HashMap<String, Pool>,
    elements: Vec<Element>,
    shapes: HashMap<String, Shape>,
    processors: HashMap<String, Vec<Rule>>,
    degradation: HashMap<String, f32>,
}

struct Pool {
    fallback: String,
    ids: Vec<Option<usize>>,
    height: i32,
}

struct Element {
    name: String,
    processor: String,
    // ListPoolElement uses the first template for connections. The
    // other layers share its rotation and have independent processors.
    overlays: Vec<(String, Option<f32>)>,
    rigid: bool,
    data: Compound,
}

struct Shape {
    size: Pos,
    ports: Vec<Port>,
    cells: Vec<Block>,
    containers: HashMap<usize, Compound>,
    entities: Vec<Entity>,
    expand: i32,
    feature: Option<String>,
}

struct Rule {
    predicate: Predicate,
    location: Option<String>,
    output: [u32; 4],
}

enum Predicate {
    Door,
    Name(String, Option<f32>),
    State(u32),
}

pub struct VillageStart<'a> {
    direct: bool,
    catalog: &'a VillageCatalog,
    pub(in crate::terrain) kind: TemplateKind,
    pub(in crate::terrain) source: ChunkPos,
    seed: i64,
    step: i32,
    index: i32,
    pieces: Arc<[Piece]>,
    bounds: [ChunkPos; 2],
}

impl VillageStart<'_> {
    pub(in crate::terrain) fn intersects(&self, chunk: ChunkPos, margin: i32) -> bool {
        let [lo, hi] = self.bounds;
        lo.x <= chunk.x + margin
            && hi.x >= chunk.x - margin
            && lo.z <= chunk.z + margin
            && hi.z >= chunk.z - margin
    }

    pub(in crate::terrain) fn order(starts: &mut [&Self]) {
        order_references(starts, |v| v.source);
    }

    fn nbt(&self) -> Compound {
        let mut start = Compound::new();
        start.insert(
            "Children",
            Tag::List(
                self.pieces
                    .iter()
                    .map(|piece| {
                        let mut tag = piece.nbt(&self.catalog.elements[piece.element].data);
                        if self.catalog.family == Family::Trial
                            && let Tag::Compound(fields) = &mut tag
                        {
                            fields.insert(
                                "liquid_settings",
                                Tag::String("ignore_waterlogging".into()),
                            );
                        }
                        tag
                    })
                    .collect(),
            ),
        );
        start.insert("ChunkX", Tag::Int(self.source.x));
        start.insert("ChunkZ", Tag::Int(self.source.z));
        start.insert("id", Tag::String(self.kind.name().into()));
        start.insert("references", Tag::Int(0));
        start
    }
}

impl<'a> StructurePlan<'a> {
    pub fn camp_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<VillageStart<'a>>> {
        self.pool_start(terrain, source, self.camps.map(|c| &c.0), CAMPS)
    }

    pub fn village_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<VillageStart<'a>>> {
        self.pool_start(terrain, source, self.villages, "minecraft:villages")
    }

    pub fn trail_ruins_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<VillageStart<'a>>> {
        self.pool_start(terrain, source, self.trail_ruins.map(|c| &c.0), TRAIL)
    }

    pub fn ancient_city_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<VillageStart<'a>>> {
        self.pool_start(
            terrain,
            source,
            self.ancient_cities.map(|c| &c.0),
            ANCIENT_CITIES,
        )
    }

    pub fn outpost_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<VillageStart<'a>>> {
        self.pool_start(terrain, source, self.outposts.map(|c| &c.0), OUTPOSTS)
    }

    pub fn trial_chamber_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<TrialChamberStart<'a>>> {
        self.pool_start(terrain, source, self.trial_chambers.map(|c| &c.0), TRIAL)
    }

    fn pool_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
        catalog: Option<&'a VillageCatalog>,
        set_name: &str,
    ) -> io::Result<Option<VillageStart<'a>>> {
        let (Some(catalog), Some(set)) = (catalog, self.set(set_name)) else {
            return Ok(None);
        };
        if !self.uses(terrain)
            || source.x.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK + 9
            || source.z.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK + 9
        {
            return Err(invalid("incompatible terrain or village source"));
        }
        if !self.matches(set, source) {
            return Ok(None);
        }
        let command = matches!(set.placement, Placement::Command(_));
        let graph = if command {
            self.pool_graph(terrain, source, catalog, set)?
        } else {
            // Density shaping, decoration and locate share the natural layout.
            let key = (self.seed, self.dimension, source);
            let slot = catalog.cache.lock().unwrap().slot(key);
            slot.get_or_init(|| self.pool_graph(terrain, source, catalog, set))
                .as_ref()
                .map_err(|err| invalid(err.to_string()))?
                .clone()
        };
        Ok(graph.map(|g| VillageStart {
            direct: false,
            catalog,
            source,
            kind: g.kind,
            seed: self.seed,
            step: g.step,
            index: g.index,
            pieces: g.pieces,
            bounds: g.bounds,
        }))
    }

    fn pool_graph(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
        catalog: &VillageCatalog,
        set: &StructureSet,
    ) -> io::Result<Option<Graph>> {
        let mut resolver = self.sampler.resolver();
        let mut heights = layout::Heights::new(terrain);
        for entry in set.attempt_order(self.seed, source) {
            let &name = catalog
                .family
                .kinds()
                .iter()
                .find(|&&k| k == entry.name)
                .ok_or_else(|| invalid("unknown village type"))?;
            let mut random = WorldgenRandom::new(LegacyRandomSource::new(0));
            random.set_large_feature_seed(self.seed, source.x, source.z);
            // UniformHeight is sampled before the starting rotation.
            let height = (catalog.family == Family::Trial).then(|| -40 + random.next_bounded(21));
            let turn = random.next_bounded(4) as usize;
            let pool = &catalog.pools[&start_pool(name)].ids;
            let Some(element) = pool[random.next_bounded(pool.len() as i32) as usize] else {
                continue;
            };
            let shape = &catalog.shapes[&catalog.elements[element].name];
            // JigsawPlacement.getRandomNamedJigsaw shuffles the parent
            // sockets before matching its anchor, consuming the layout stream.
            let anchor = if catalog.family == Family::AncientCity {
                let socket = layout::sockets(&mut random, shape)
                    .into_iter()
                    .find(|p| p.name == "minecraft:city_anchor")
                    .ok_or_else(|| invalid("missing ancient city anchor"))?;
                jigsaw::rotate(socket.local, turn)
            } else {
                [0; 3]
            };
            let mut root = Piece::at(
                shape.size,
                element,
                turn,
                [source.x * 16 - anchor[0], 0, source.z * 16 - anchor[2]],
            );
            let [x, _, z, u, _, v] = root.bb;
            let (cx, cz) = ((x + u) / 2, (z + v) / 2);
            let cy = if catalog.family == Family::AncientCity {
                -27
            } else if catalog.family == Family::Trail {
                heights.at(cx, cz) - 15
            } else {
                height.unwrap_or_else(|| heights.at(cx, cz))
            };
            if !matches!(set.placement, Placement::Command(_))
                && !entry.accepts_biome(resolver.biome_quart([cx >> 2, cy >> 2, cz >> 2]))
            {
                continue;
            }
            root.origin[1] = cy - anchor[1] - root.ground;
            root.bb[1] += root.origin[1];
            root.bb[4] += root.origin[1];
            if catalog.family == Family::Trial && (root.bb[1] < -54 || root.bb[4] > 309) {
                continue;
            }
            let pieces = layout::grow(
                catalog,
                root,
                [cx, cy, cz],
                random,
                &mut heights,
                self.seed,
                None,
            )?;
            let (mut lo, mut hi) = (source, source);
            for piece in &pieces {
                // StructureStart.adjustBoundingBox expands terrain-adapting
                // structures by 12 before calculating chunk references.
                lo.x = lo.x.min((piece.bb[0] - 12) >> 4);
                lo.z = lo.z.min((piece.bb[2] - 12) >> 4);
                hi.x = hi.x.max((piece.bb[3] + 12) >> 4);
                hi.z = hi.z.max((piece.bb[5] + 12) >> 4);
            }
            return Ok(Some(Graph {
                kind: match catalog.family {
                    Family::Trial => TemplateKind::TrialChambers,
                    Family::AncientCity => TemplateKind::AncientCity,
                    Family::Trail => TemplateKind::TrailRuins,
                    Family::Outpost => TemplateKind::Outpost,
                    Family::Village => TemplateKind::Village(name),
                    Family::Camp => TemplateKind::Camp(name),
                },
                step: entry.step,
                index: entry.index,
                pieces: pieces.into(),
                bounds: [lo, hi],
            }));
        }
        Ok(None)
    }

    pub(in crate::terrain) fn pools_near(
        &self,
        terrain: &TerrainSampler,
        target: ChunkPos,
        halo: i32,
    ) -> io::Result<Vec<VillageStart<'a>>> {
        let mut result = Vec::new();
        for (catalog, name) in [
            (self.villages, "minecraft:villages"),
            (self.camps.map(|c| &c.0), CAMPS),
            (self.trial_chambers.map(|c| &c.0), TRIAL),
            (self.outposts.map(|c| &c.0), OUTPOSTS),
            (self.ancient_cities.map(|c| &c.0), ANCIENT_CITIES),
            (self.trail_ruins.map(|c| &c.0), TRAIL),
        ] {
            let Some(set) = catalog.and_then(|_| self.set(name)) else {
                continue;
            };
            let Placement::Spread(spread) = &set.placement else {
                return Err(invalid("expected a village spread"));
            };
            let radius = 8 + halo;
            let cells = |n: i32| {
                (n - radius).div_euclid(spread.spacing)..=(n + radius).div_euclid(spread.spacing)
            };
            for x in cells(target.x) {
                for z in cells(target.z) {
                    let origin = ChunkPos::new(x * spread.spacing, z * spread.spacing);
                    let source = spread.position(
                        self.seed,
                        origin,
                        self.config.salts.get(&set.name).copied(),
                    );
                    if (source.x - target.x).abs() <= radius
                        && (source.z - target.z).abs() <= radius
                        && let Some(start) = self.pool_start(terrain, source, catalog, name)?
                        && start.intersects(target, halo)
                    {
                        result.push(start);
                    }
                }
            }
        }
        Ok(result)
    }

    pub(crate) fn pool_beardifier(
        &self,
        terrain: &TerrainSampler,
        chunk: ChunkPos,
    ) -> io::Result<Beardifier> {
        let mut beard = Beardifier::default();
        let villages = self.pools_near(terrain, chunk, 0)?;
        let mut order = villages.iter().collect::<Vec<_>>();
        VillageStart::order(&mut order);
        let (x, z) = (chunk.x << 4, chunk.z << 4);
        for start in order {
            for piece in start.pieces.iter() {
                let mut bb = piece.bb;
                if bb[3] < x - 12 || bb[0] > x + 27 || bb[5] < z - 12 || bb[2] > z + 27 {
                    continue;
                }
                if start.catalog.family == Family::Trial {
                    beard.encapsulated.push(bb);
                } else if start.catalog.elements[piece.element].rigid {
                    bb[1] += piece.ground;
                    if start.catalog.family == Family::AncientCity {
                        beard.boxes.push(bb);
                    } else if start.catalog.family == Family::Trail {
                        beard.buried.push(bb);
                    } else {
                        beard.rigid.push(bb);
                    }
                }
                beard.junctions.extend(
                    piece
                        .anchors
                        .iter()
                        .copied()
                        .filter(|&[u, _, v]| u > x - 12 && u < x + 27 && v > z - 12 && v < z + 27),
                );
            }
        }
        Ok(beard)
    }
}

// Fractional entity positions can cross a chunk seam after rotation;
// a trial with resident or feature templates would need additional routing.
#[cfg(test)]
impl VillageStart<'_> {
    pub(in crate::terrain) fn chamber_local(&self) -> bool {
        self.pieces.iter().all(|piece| {
            let element = &self.catalog.elements[piece.element];
            std::iter::once(&element.name)
                .chain(element.overlays.iter().map(|(name, _)| name))
                .all(|name| {
                    let shape = &self.catalog.shapes[name];
                    shape.entities.is_empty() && shape.feature.is_none()
                })
        })
    }
}
