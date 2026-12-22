//! RuinedPortalStructure. The selected variant determines both the noise
//! heightmap and the order of the draws before the template is chosen.
use super::*;
use crate::terrain::warm_enough_to_rain;
use std::sync::Arc;

const SET: &str = "minecraft:ruined_portals";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Vertical {
    Land,
    Ocean,
    Mountain,
    Underground,
    Buried,
    Nether,
}

impl Vertical {
    fn name(self) -> &'static str {
        match self {
            Self::Land => "on_land_surface",
            Self::Ocean => "on_ocean_floor",
            Self::Mountain => "in_mountain",
            Self::Underground => "underground",
            Self::Buried => "partly_buried",
            Self::Nether => "in_nether",
        }
    }
}

pub(in crate::terrain) struct PortalStart<'a> {
    pub(in crate::terrain) source: ChunkPos,
    pub(in crate::terrain) kind: TemplateKind,
    pub(in crate::terrain) step: i32,
    pub(in crate::terrain) index: i32,
    pub(super) catalog: &'a TemplateCatalog,
    pub(super) seed: i64,
    pub(super) piece: Piece<'a>,
    pub(super) vertical: Vertical,
    pub(super) cold: bool,
    pub(super) mossiness: f32,
    pub(super) overgrown: bool,
    pub(super) vines: bool,
}

pub(in crate::terrain::structure) struct PortalLayout {
    kind: TemplateKind,
    step: i32,
    index: i32,
    name: String,
    rotation: usize,
    mirror: mansion::Mirror,
    origin: Pos,
    vertical: Vertical,
    cold: bool,
    mossiness: f32,
    overgrown: bool,
    vines: bool,
}

impl<'a> StructurePlan<'a> {
    /// At most one vanilla start can reach a destination. Sample spread
    /// cells rather than constructing an RNG for every neighboring chunk.
    pub(in crate::terrain) fn portal_near(
        &self,
        terrain: &TerrainSampler,
        target: ChunkPos,
    ) -> io::Result<Option<PortalStart<'a>>> {
        if self.templates.is_none() {
            return Ok(None);
        }
        let Some(set) = self.set(SET) else {
            return Ok(None);
        };
        let Placement::Spread(spread) = &set.placement else {
            return Err(invalid("unsupported ruined portal placement"));
        };
        // FRONT_BACK reflects X before rotating around the pivot. A center
        // can move two chunks, then the scatter pass reaches one more.
        let cells =
            |v: i32| (v - 3).div_euclid(spread.spacing)..=(v + 3).div_euclid(spread.spacing);
        for z in cells(target.z) {
            for x in cells(target.x) {
                let probe = ChunkPos::new(x * spread.spacing, z * spread.spacing);
                let source = spread.position(self.seed, probe, self.config.salts.get(SET).copied());
                if (source.x - target.x).abs() > 3 || (source.z - target.z).abs() > 3 {
                    continue;
                }
                if let Some(start) = self.ruined_portal_start(terrain, source)? {
                    let center = start.center_chunk();
                    if source == target
                        || ((center.x - target.x).abs() <= 1 && (center.z - target.z).abs() <= 1)
                    {
                        return Ok(Some(start));
                    }
                }
            }
        }
        Ok(None)
    }

    pub(in crate::terrain) fn ruined_portal_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<PortalStart<'a>>> {
        let (Some(set), Some(catalog)) = (self.set(SET), self.templates) else {
            return Ok(None);
        };
        if !self.uses(terrain) || !self.matches(set, source) {
            return Ok(None);
        }
        let make = || self.portal_layout(terrain, source, set, catalog);
        let layout = if let Some(cache) = self.replay_cache {
            cache.portals.get_or_init(source, make)?
        } else {
            Arc::new(make()?)
        };
        Ok(layout
            .as_ref()
            .as_ref()
            .map(|layout| PortalStart {
                source,
                kind: layout.kind,
                step: layout.step,
                index: layout.index,
                catalog,
                seed: self.seed,
                piece: Piece {
                    template: &catalog.templates[&layout.name],
                    rotation: layout.rotation,
                    mirror: layout.mirror,
                    origin: layout.origin,
                    base: None,
                    ruin: None,
                    city: None,
                },
                vertical: layout.vertical,
                cold: layout.cold,
                mossiness: layout.mossiness,
                overgrown: layout.overgrown,
                vines: layout.vines,
            })
            .filter(|start| {
                self.permit_start(start.kind.name(), source, || Some(start.piece.bounds()))
            }))
    }

    fn portal_layout(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
        set: &StructureSet,
        catalog: &TemplateCatalog,
    ) -> io::Result<Option<PortalLayout>> {
        let min_y = terrain.settings().min_y;
        let highest = min_y + terrain.settings().height as i32 - 1;
        // Every variant shares the same origin column.
        let mut biomes = self.sampler.resolver();
        let bottom = (min_y - 32) >> 2;
        let column = (bottom..=highest >> 2)
            .map(|q| biomes.biome_quart([source.x << 2, q, source.z << 2]))
            .collect::<Vec<_>>();
        for entry in set.attempt_order(self.seed, source) {
            // All biome checks use the origin at its projected height.
            // Reject impossible variants before generating five noise columns.
            if !column.iter().any(|&id| entry.accepts_biome(id)) {
                continue;
            }
            let mut random = WorldgenRandom::new(LegacyRandomSource::new(0));
            random.set_large_feature_seed(self.seed, source.x, source.z);
            use Vertical::*;
            let (id, vertical, mossiness, can_freeze) = match entry.name.as_str() {
                "minecraft:ruined_portal" => (
                    "minecraft:ruined_portal",
                    if random.next_float() < 0.5 {
                        Underground
                    } else {
                        Land
                    },
                    0.2,
                    true,
                ),
                "minecraft:ruined_portal_mountain" => (
                    "minecraft:ruined_portal_mountain",
                    if random.next_float() < 0.5 {
                        Mountain
                    } else {
                        Land
                    },
                    0.2,
                    true,
                ),
                "minecraft:ruined_portal_desert" => {
                    ("minecraft:ruined_portal_desert", Buried, 0., false)
                }
                "minecraft:ruined_portal_jungle" => {
                    ("minecraft:ruined_portal_jungle", Land, 0.8, false)
                }
                "minecraft:ruined_portal_ocean" => {
                    ("minecraft:ruined_portal_ocean", Ocean, 0.8, true)
                }
                "minecraft:ruined_portal_swamp" => {
                    ("minecraft:ruined_portal_swamp", Ocean, 0.5, false)
                }
                "minecraft:ruined_portal_nether" => {
                    ("minecraft:ruined_portal_nether", Nether, 0., false)
                }
                _ => return Err(invalid("unknown ruined portal variant")),
            };
            // Air pocket probabilities are exactly zero or one in the pin,
            // so the sample() shortcut consumes no draw.
            let (prefix, count) = if random.next_float() < 0.05 {
                ("giant_portal", 3)
            } else {
                ("portal", 10)
            };
            let name = format!(
                "minecraft:ruined_portal/{prefix}_{}",
                1 + random.next_bounded(count)
            );
            let template = &catalog.templates[&name];
            let mut piece = Piece {
                template,
                rotation: random.next_bounded(4) as usize,
                mirror: if random.next_float() < 0.5 {
                    mansion::Mirror::None
                } else {
                    mansion::Mirror::FrontBack
                },
                origin: [source.x << 4, 0, source.z << 4],
                base: None,
                ruin: None,
                city: None,
            };
            let y = suitable_y(terrain, &piece, vertical, &mut random);
            piece.origin[1] = y;
            let biome_id = column
                .get(((y >> 2) - bottom) as usize)
                .copied()
                .unwrap_or_else(|| biomes.biome_quart([source.x << 2, y >> 2, source.z << 2]));
            if !entry.accepts_biome(biome_id) {
                continue;
            }
            let (temp, frozen) = catalog.temperatures[biome_id as usize];
            let cold = can_freeze && !warm_enough_to_rain(piece.origin, temp, frozen);
            let overgrown = id == "minecraft:ruined_portal_jungle";
            return Ok(Some(PortalLayout {
                kind: TemplateKind::RuinedPortal(id),
                step: entry.step,
                index: entry.index,
                name,
                rotation: piece.rotation,
                mirror: piece.mirror,
                origin: piece.origin,
                vertical,
                cold,
                mossiness,
                overgrown,
                vines: overgrown || id == "minecraft:ruined_portal_swamp",
            }));
        }
        Ok(None)
    }
}

fn center(piece: &Piece<'_>) -> [i32; 2] {
    let [x, _, z, x1, _, z1] = piece.bounds();
    [x + (x1 - x + 1) / 2, z + (z1 - z + 1) / 2]
}

fn suitable_y(
    terrain: &TerrainSampler,
    piece: &Piece<'_>,
    vertical: Vertical,
    random: &mut impl RandomSource,
) -> i32 {
    let min_y = terrain.settings().min_y;
    let minimum = min_y + 15;
    let opaque = |b| {
        if vertical == Vertical::Ocean {
            b == BaseBlock::Stone
        } else {
            b != BaseBlock::Air
        }
    };
    let [cx, cz] = center(piece);
    let mut y = if vertical == Vertical::Nether {
        if random.next_float() < 0.5 {
            27 + random.next_bounded(3)
        } else {
            29 + random.next_bounded(72)
        }
    } else {
        let surface = terrain.base_height(cx, cz, opaque) - 1;
        let ceiling = surface - piece.template.size[1];
        match vertical {
            Vertical::Buried => ceiling + 2 + random.next_bounded(7),
            Vertical::Underground | Vertical::Mountain => {
                let lower = if vertical == Vertical::Mountain {
                    70
                } else {
                    minimum
                };
                if lower < ceiling {
                    lower + random.next_bounded(ceiling - lower + 1)
                } else {
                    ceiling
                }
            }
            _ => surface,
        }
    };
    if y <= minimum {
        return y;
    }
    let [x, _, z, x1, _, z1] = piece.bounds();
    let columns = [[x, z], [x1, z], [x, z1], [x1, z1]].map(|[x, z]| terrain.base_column(x, z));
    while y > minimum
        && columns
            .iter()
            .filter(|column| {
                column
                    .get((y - min_y) as usize)
                    .is_some_and(|c| opaque(c.block))
            })
            .count()
            < 3
    {
        y -= 1;
    }
    y
}

impl PortalStart<'_> {
    pub(super) fn center(&self) -> [i32; 2] {
        center(&self.piece)
    }

    pub(in crate::terrain) fn center_chunk(&self) -> ChunkPos {
        let [x, z] = self.center();
        ChunkPos::new(x >> 4, z >> 4)
    }

    pub(super) fn air_pocket(&self) -> bool {
        matches!(self.vertical, Vertical::Mountain | Vertical::Underground)
    }

    pub(in crate::terrain) fn slice(&self, chunk: ChunkPos) -> TemplateSlice {
        let mut tag = self.piece.nbt(self.kind);
        let mut properties = Compound::new();
        properties.insert("mossiness", Tag::Float(self.mossiness.to_bits()));
        for (k, v) in [
            ("cold", self.cold),
            ("air_pocket", self.air_pocket()),
            ("overgrown", self.overgrown),
            ("vines", self.vines),
            ("replace_with_blackstone", self.vertical == Vertical::Nether),
        ] {
            properties.insert(k, Tag::Byte(i8::from(v)));
        }
        tag.insert("Properties", Tag::Compound(properties));
        tag.insert(
            "VerticalPlacement",
            Tag::String(self.vertical.name().into()),
        );
        TemplateSlice {
            source: self.source,
            chunk,
            kind: self.kind,
            start: site::start_nbt(self.source, self.kind.name(), tag),
            random_draws: 0,
            blocks: vec![],
            block_entities: vec![],
            pending_spawns: vec![],
            water_ticks: vec![],
            fluid_ticks: vec![],
            block_ticks: vec![],
        }
    }
}

impl TemplateSlice {
    pub(in crate::terrain) fn has_portal_reference(&self) -> bool {
        let Some(Tag::List(children)) = self.start.get("Children") else {
            return false;
        };
        let [Tag::Compound(piece)] = children.as_slice() else {
            return false;
        };
        let Some(Tag::IntArray(bounds)) = piece.get("BB") else {
            return false;
        };
        let [x, _, z, x1, _, z1] = bounds.as_slice() else {
            return false;
        };
        (*x >> 4..=*x1 >> 4).contains(&self.chunk.x) && (*z >> 4..=*z1 >> 4).contains(&self.chunk.z)
    }
}
