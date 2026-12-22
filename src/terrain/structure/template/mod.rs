//! The local template snapshot includes vanilla NBT, the shipwreck selection
//! lists and state rotations. Positions, palette selection, heights, placement
//! and loot seeds are calculated per world in Rust.
mod village;
pub use village::{
    AncientCityCatalog, CampCatalog, OutpostCatalog, TrailRuinsCatalog, TrialChamberCatalog,
    TrialChamberStart, VANILLA_ANCIENT_CITIES, VANILLA_CAMPS, VANILLA_OUTPOSTS,
    VANILLA_TRAIL_RUINS, VANILLA_TRIAL_CHAMBERS, VANILLA_VILLAGES, VillageCatalog, VillageStart,
};
mod bastion;
mod jigsaw;
pub use bastion::{BastionCatalog, BastionStart, VANILLA_BASTIONS};
mod city;
pub use city::{CityCatalog, VANILLA_CITIES};
mod fossil;
pub(super) use fossil::order_references;
pub use fossil::{FossilCatalog, VANILLA_FOSSILS};
pub(super) mod mansion;
pub use mansion::{MansionCatalog, VANILLA_MANSIONS};
mod place;
pub(in crate::terrain) use place::feature_edges;
pub(super) mod portal;
pub(in crate::terrain) use portal::PortalStart;
mod read;
mod ruin;
pub use ruin::{RuinCatalog, VANILLA_RUINS};

use super::super::{BaseBlock, TerrainSampler, read::invalid};
use super::*;
use crate::nbt::{Compound, Tag};
use crate::registry::RegistrySnapshot;
use std::io;

pub const VANILLA_TEMPLATES: &str = "target/registry/templates.bin";
const TOP: &str = "minecraft:igloo/top";
const MIDDLE: &str = "minecraft:igloo/middle";
const BOTTOM: &str = "minecraft:igloo/bottom";
const ROTATIONS: [&str; 4] = [
    "NONE",
    "CLOCKWISE_90",
    "CLOCKWISE_180",
    "COUNTERCLOCKWISE_90",
];
type Pos = [i32; 3];

pub struct TemplateCatalog {
    templates: BTreeMap<String, Template>,
    ocean: Vec<String>,
    shore: Vec<String>,
    portal_states: BTreeMap<u32, [u32; 32]>,
    full_shapes: std::collections::HashSet<u32>,
    protected: std::collections::HashSet<u32>,
    temperatures: Vec<(f32, bool)>,
}

struct Template {
    name: String,
    size: Pos,
    pivot: Pos,
    offset: Pos,
    palettes: Vec<Vec<[u32; 8]>>,
    blocks: Vec<Cell>,
    entities: Vec<Entity>,
    ghasts: Option<[u32; 4]>,
}

struct Cell {
    pos: Pos,
    state: usize,
    marker: Option<Marker>,
    normalized: Option<Compound>,
    randomizable: bool,
}

#[derive(Clone, Copy)]
enum Marker {
    LootBelow(&'static str),
    RuinChest,
    Drowned,
    MansionChest(usize),
    Resident(&'static str),
    Sentry,
    Elytra,
}

struct Entity {
    block: Pos,
    local: [f64; 3],
    tag: Compound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateKind {
    Igloo,
    RuinedPortal(&'static str),
    Shipwreck,
    Beached,
    ColdRuin,
    Monument,
    Mansion,
    WarmRuin,
    NetherFossil,
    EndCity,
    Fortress,
    Stronghold,
    Mineshaft { mesa: bool },
    Bastion,
    Village(&'static str),
    Camp(&'static str),
    TrialChambers,
    Outpost,
    AncientCity,
    TrailRuins,
}

impl TemplateKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Igloo => "minecraft:igloo",
            Self::RuinedPortal(name) => name,
            Self::Shipwreck => "minecraft:shipwreck",
            Self::Beached => "minecraft:shipwreck_beached",
            Self::ColdRuin => "minecraft:ocean_ruin_cold",
            Self::Monument => "minecraft:monument",
            Self::Mansion => "minecraft:mansion",
            Self::WarmRuin => "minecraft:ocean_ruin_warm",
            Self::NetherFossil => "minecraft:nether_fossil",
            Self::EndCity => "minecraft:end_city",
            Self::Fortress => "minecraft:fortress",
            Self::Stronghold => "minecraft:stronghold",
            Self::Mineshaft { mesa: false } => "minecraft:mineshaft",
            Self::Mineshaft { mesa: true } => "minecraft:mineshaft_mesa",
            Self::Village(name) | Self::Camp(name) => name,
            Self::TrialChambers => "minecraft:trial_chambers",
            Self::AncientCity => "minecraft:ancient_city",
            Self::TrailRuins => "minecraft:trail_ruins",
            Self::Outpost => "minecraft:pillager_outpost",
            Self::Bastion => "minecraft:bastion_remnant",
        }
    }
}

pub struct TemplateStart<'a> {
    kind: TemplateKind,
    source: ChunkPos,
    seed: i64,
    step: i32,
    index: i32,
    pieces: Vec<Piece<'a>>,
}

#[derive(Clone)]
struct Piece<'a> {
    template: &'a Template,
    rotation: usize,
    origin: Pos,
    base: Option<i32>,
    ruin: Option<ruin::Layer>,
    city: Option<city::CityPiece<'a>>,
    mirror: mansion::Mirror,
}

/// Final writes for a destination, including updates to earlier pieces at
/// shared edges. The same final start is saved only by the source chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateSlice {
    pub source: ChunkPos,
    pub chunk: ChunkPos,
    pub kind: TemplateKind,
    pub start: Compound,
    pub random_draws: i32,
    pub blocks: Vec<(Pos, u32)>,
    pub block_entities: Vec<TemplateBlockEntity>,
    pub pending_spawns: Vec<Compound>,
    /// Source-water requests for callers interested in hydration.
    pub water_ticks: Vec<Pos>,
    /// Complete request order, including flowing liquids and lava.
    pub fluid_ticks: Vec<crate::terrain::SpringTick>,
    pub block_ticks: Vec<crate::terrain::GeneratedBlockTick>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateBlockEntity {
    pub pos: Pos,
    pub block: String,
    pub data: Compound,
}

impl<'a> StructurePlan<'a> {
    fn permit_template(&self, start: &TemplateStart<'_>) -> bool {
        self.permit_start(start.kind.name(), start.source, || {
            piece_bounds(start.pieces.iter().map(Piece::bounds))
        })
    }

    pub fn igloo_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<TemplateStart<'a>>> {
        let kind = TemplateKind::Igloo;
        let Some(entry) =
            self.center_entry(terrain, source, "minecraft:igloos", kind.name(), |b| {
                b != BaseBlock::Air
            })?
        else {
            return Ok(None);
        };
        self.template_start(source, kind, entry)
            .map(|start| self.permit_template(&start).then_some(start))
    }

    /// Run weighted attempts in order. Shipwreck variants test different
    /// biome sets and different noise column heightmaps.
    pub fn shipwreck_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<TemplateStart<'a>>> {
        let Some(set) = self.center_set(terrain, source, "minecraft:shipwrecks")? else {
            return Ok(None);
        };
        for entry in set.attempt_order(self.seed, source) {
            let kind = match entry.name.as_str() {
                "minecraft:shipwreck" => TemplateKind::Shipwreck,
                "minecraft:shipwreck_beached" => TemplateKind::Beached,
                _ => return Err(invalid("unknown shipwreck variant")),
            };
            if self.center_valid(
                terrain,
                source,
                entry,
                if kind == TemplateKind::Shipwreck {
                    |b| b == BaseBlock::Stone
                } else {
                    |b| b != BaseBlock::Air
                },
            ) {
                return self
                    .template_start(source, kind, entry)
                    .map(|start| self.permit_template(&start).then_some(start));
            }
        }
        Ok(None)
    }

    fn template_start(
        &self,
        source: ChunkPos,
        kind: TemplateKind,
        entry: &StructureEntry,
    ) -> io::Result<TemplateStart<'a>> {
        let catalog = self
            .templates
            .ok_or_else(|| invalid("missing structure templates"))?;
        let mut random = WorldgenRandom::new(LegacyRandomSource::new(0));
        random.set_large_feature_seed(self.seed, source.x, source.z);
        let rotation = random.next_bounded(4) as usize;
        let mut pieces = Vec::new();
        let mut add = |name: &str, depth| {
            let template = &catalog.templates[name];
            let [dx, dy, dz] = template.offset;
            pieces.push(Piece {
                city: None,
                mirror: mansion::Mirror::None,
                template,
                rotation,
                origin: [(source.x << 4) + dx, 90 + dy - depth, (source.z << 4) + dz],
                base: None,
                ruin: None,
            });
        };
        if kind == TemplateKind::Igloo {
            if random.next_double() < 0.5 {
                let depth = 4 + random.next_bounded(8);
                add(BOTTOM, depth * 3);
                for i in 0..depth - 1 {
                    add(MIDDLE, i * 3);
                }
            }
            add(TOP, 0);
        } else {
            let options = if kind == TemplateKind::Beached {
                &catalog.shore
            } else {
                &catalog.ocean
            };
            add(
                &options[random.next_bounded(options.len() as i32) as usize],
                0,
            );
        }
        Ok(TemplateStart {
            kind,
            source,
            seed: self.seed,
            step: entry.step,
            index: entry.index,
            pieces,
        })
    }
}

impl TemplateStart<'_> {
    pub fn source(&self) -> ChunkPos {
        self.source
    }
    pub fn kind(&self) -> TemplateKind {
        self.kind
    }
    pub(in crate::terrain) fn order(&self) -> (i32, i32) {
        (self.step, self.index)
    }

    pub fn to_nbt(&self) -> Compound {
        self.nbt(&self.pieces)
    }

    fn nbt(&self, pieces: &[Piece<'_>]) -> Compound {
        let mut start = Compound::new();
        start.insert(
            "Children",
            Tag::List(
                pieces
                    .iter()
                    .map(|p| Tag::Compound(p.nbt(self.kind)))
                    .collect(),
            ),
        );
        start.insert("ChunkZ", Tag::Int(self.source.z));
        start.insert("id", Tag::String(self.kind.name().into()));
        start.insert("ChunkX", Tag::Int(self.source.x));
        start.insert("references", Tag::Int(0));
        start
    }
}

impl Piece<'_> {
    fn transform(&self, [x, y, z]: Pos) -> Pos {
        let (x, z) = match self.mirror {
            mansion::Mirror::LeftRight => (x, -z),
            mansion::Mirror::FrontBack => (-x, z),
            mansion::Mirror::None => (x, z),
        };
        let [px, _, pz] = self.template.pivot;
        let [ox, oy, oz] = self.origin;
        let (u, v) = match self.rotation {
            1 => (px + pz - z, pz - px + x),
            2 => (2 * px - x, 2 * pz - z),
            3 => (px - pz + z, px + pz - x),
            _ => (x, z),
        };
        [ox + u, self.base.unwrap_or(oy) + y, oz + v]
    }

    fn bounds(&self) -> [i32; 6] {
        let [ax, ay, az] = self.transform([0; 3]);
        let [bx, by, bz] = self.transform(self.template.size.map(|n| n - 1));
        [ax.min(bx), ay, az.min(bz), ax.max(bx), by, az.max(bz)]
    }

    fn nbt(&self, kind: TemplateKind) -> Compound {
        let ship = matches!(kind, TemplateKind::Shipwreck | TemplateKind::Beached);
        let mut tag = Compound::new();
        let [x, y, z] = self.origin;
        if let Some(layer) = self.ruin {
            tag.insert("Integrity", Tag::Float(layer.integrity.to_bits()));
        }
        if ship {
            tag.insert(
                "isBeached",
                Tag::Byte(i8::from(kind == TemplateKind::Beached)),
            );
        }
        tag.insert("TPX", Tag::Int(x));
        tag.insert("BB", Tag::IntArray(self.bounds().to_vec()));
        tag.insert(
            "id",
            Tag::String(
                if matches!(kind, TemplateKind::RuinedPortal(_)) {
                    "minecraft:rupo"
                } else if ship {
                    "minecraft:shipwreck"
                } else if kind == TemplateKind::Mansion {
                    "minecraft:wmp"
                } else if self.city.is_some() {
                    "minecraft:ecp"
                } else if kind == TemplateKind::NetherFossil {
                    "minecraft:nefos"
                } else if self.ruin.is_some() {
                    "minecraft:orp"
                } else {
                    "minecraft:iglu"
                }
                .into(),
            ),
        );
        tag.insert(
            "TPY",
            Tag::Int(if kind != TemplateKind::Igloo {
                self.base.unwrap_or(y)
            } else {
                y
            }),
        );
        tag.insert("O", Tag::Int(2));
        tag.insert("TPZ", Tag::Int(z));
        tag.insert(
            if matches!(kind, TemplateKind::RuinedPortal(_)) {
                "Rotation"
            } else {
                "Rot"
            },
            Tag::String(ROTATIONS[self.rotation].into()),
        );
        if ship {
            tag.insert("height_adjusted", Tag::Byte(i8::from(self.base.is_some())));
        }
        if self.ruin.is_some() {
            tag.insert(
                "BiomeType",
                Tag::String(
                    if kind == TemplateKind::ColdRuin {
                        "COLD"
                    } else {
                        "WARM"
                    }
                    .into(),
                ),
            );
        }
        if let Some(city) = self.city {
            tag.insert("OW", Tag::Byte(i8::from(city.overwrite)));
        }
        if matches!(kind, TemplateKind::RuinedPortal(_)) {
            tag.insert("Mirror", Tag::String(self.mirror.name().into()));
        }
        if kind == TemplateKind::Mansion {
            tag.insert("Mi", Tag::String(self.mirror.name().into()));
        }
        tag.insert("Template", Tag::String(self.template.name.as_str().into()));
        tag.insert("GD", Tag::Int(self.city.map_or(0, |city| city.tag)));
        if let Some(layer) = self.ruin {
            tag.insert("IsLarge", Tag::Byte(i8::from(layer.large)));
        }
        tag
    }
}
