//! Structure start candidates in a fresh dimension. A placement test selects a
//! source chunk, then weighted attempts run until a structure's own generation
//! point, biome and terrain constraints succeed. A candidate alone does not
//! imply that a structure was generated there.

mod beard;
mod command;
pub use beard::Beardifier;
mod compile;
mod fortress;
pub(crate) use fortress::fortress_boxes;
pub(in crate::terrain) mod stronghold;
pub use fortress::{FortressCatalog, FortressSlice, FortressStart, VANILLA_FORTRESSES};
pub(crate) use stronghold::stronghold_boxes;
mod hut;
mod locate;
pub(in crate::terrain) mod mineshaft;
pub(super) mod monument;
pub use hut::{GeneratedSwampHut, StructureSpawn, SwampHutStart};
pub(crate) use monument::monument_box;
mod placement;
pub(crate) use placement::canonical_placement_events;
pub(in crate::terrain) use placement::{PlacementScope, SurfacePlacement};
pub use placement::{
    StructureBlockEdit, StructurePlacement, StructurePlacementEvents, StructureRegion, StructureTransformer,
};
mod rings;
pub(crate) use rings::RingSearch;
mod site;
mod spread;
mod template;
pub(in crate::terrain) use template::{PortalStart, feature_edges};
pub(super) mod temple;
pub use template::{
    AncientCityCatalog, BastionCatalog, BastionStart, CampCatalog, CityCatalog, FossilCatalog,
    MansionCatalog, OutpostCatalog, RuinCatalog, TemplateBlockEntity, TemplateCatalog,
    TemplateKind, TemplateSlice, TemplateStart, TrailRuinsCatalog, TrialChamberCatalog,
    TrialChamberStart, VANILLA_ANCIENT_CITIES, VANILLA_BASTIONS, VANILLA_CAMPS, VANILLA_CITIES,
    VANILLA_FOSSILS, VANILLA_MANSIONS, VANILLA_OUTPOSTS, VANILLA_RUINS, VANILLA_TEMPLATES,
    VANILLA_TRAIL_RUINS, VANILLA_TRIAL_CHAMBERS, VANILLA_VILLAGES, VillageCatalog, VillageStart,
};
pub(super) mod treasure;
pub use temple::{
    TempleCatalog, TempleContainer, TempleKind, TempleSlice, TempleStart, VANILLA_TEMPLES,
};

pub use treasure::{BuriedTreasureStart, GeneratedChest, GeneratedTreasure};

use crate::climate::{BiomePreset, Climate, ClimateSampler, Parameter};
use crate::random::{LegacyRandomSource, RandomSource, WorldgenRandom};
use crate::region::ChunkPos;
use rings::Rings;
use spread::Spread;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

pub const VANILLA_STRUCTURES: &str = "target/registry/structures.bin";

pub struct StructureSpawnEvent {
    pub structure: &'static str,
    pub source: ChunkPos,
    /// Inclusive piece bounds. The host applies the structure's terrain adjustment.
    pub bounds: [i32; 6],
}

/// Returning false vetoes the valid start for every replay of this source.
pub type StructureSpawnEvents = Arc<dyn Fn(StructureSpawnEvent) -> bool + Send + Sync>;
type SpawnDecisions = Mutex<HashMap<(ChunkPos, &'static str), Arc<OnceLock<bool>>>>;

pub(super) fn piece_bounds(mut pieces: impl Iterator<Item = [i32; 6]>) -> Option<[i32; 6]> {
    let first = pieces.next()?;
    Some(pieces.fold(first, |mut bounds, piece| {
        for axis in 0..3 {
            bounds[axis] = bounds[axis].min(piece[axis]);
            bounds[axis + 3] = bounds[axis + 3].max(piece[axis + 3]);
        }
        bounds
    }))
}

/// WorldGenRegion workers have no current RegionizedWorldData. BaseSpawner
/// uses vanilla defaults there and saves them as explicit block entity fields.
pub(crate) fn spawner_nbt(pos: [i32; 3], mob: &str) -> crate::nbt::Compound {
    spawner_nbt_with_defaults(pos, Some(mob), &crate::config::Spawner::default())
}

/// A freshly placed spawner has no SpawnData until setEntityId or the first
/// spawn attempt. Only the delays have Paper's additional full-width tags.
pub(crate) fn spawner_nbt_with_defaults(
    [x, y, z]: [i32; 3],
    mob: Option<&str>,
    defaults: &crate::config::Spawner,
) -> crate::nbt::Compound {
    use crate::nbt::{Compound, Tag};
    let mut tag = Compound::new();
    let min = defaults.min_spawn_delay;
    let max = defaults.max_spawn_delay;
    let limit = i32::from(i16::MAX);
    if min > limit || max > limit {
        tag.insert("Paper.MinSpawnDelay", Tag::Int(min));
        tag.insert("Paper.MaxSpawnDelay", Tag::Int(max));
    }
    tag.insert("MinSpawnDelay", Tag::Short(min.min(limit) as i16));
    tag.insert(
        "MaxNearbyEntities",
        Tag::Short(defaults.max_nearby_entities as i16),
    );
    if let Some(mob) = mob {
        let mut entity = Compound::new();
        entity.insert("id", Tag::String(mob.into()));
        let mut spawn = Compound::new();
        spawn.insert("entity", Tag::Compound(entity));
        tag.insert("SpawnData", Tag::Compound(spawn));
    }
    tag.insert("z", Tag::Int(z));
    tag.insert("x", Tag::Int(x));
    tag.insert("MaxSpawnDelay", Tag::Short(max.min(limit) as i16));
    tag.insert("SpawnCount", Tag::Short(defaults.spawn_count as i16));
    tag.insert(
        "RequiredPlayerRange",
        Tag::Short(defaults.required_player_range as i16),
    );
    tag.insert("id", Tag::String("minecraft:mob_spawner".into()));
    tag.insert("SpawnPotentials", Tag::List(vec![]));
    tag.insert("y", Tag::Int(y));
    tag.insert("SpawnRange", Tag::Short(defaults.spawn_range as i16));
    tag.insert("components", Tag::Compound(Compound::new()));
    tag.insert("Delay", Tag::Short(20));
    tag
}

pub struct StructureCatalog {
    presets: [Preset; 5],
    buried_salt: i32,
    temples: Option<TempleCatalog>,
    templates: Option<TemplateCatalog>,
    ruins: Option<RuinCatalog>,
    fossils: Option<FossilCatalog>,
    cities: Option<CityCatalog>,
    fortresses: Option<FortressCatalog>,
    villages: Option<VillageCatalog>,
    trial_chambers: Option<TrialChamberCatalog>,
    outposts: Option<OutpostCatalog>,
    camps: Option<CampCatalog>,
    ancient_cities: Option<AncientCityCatalog>,
    trail_ruins: Option<TrailRuinsCatalog>,
    bastions: Option<BastionCatalog>,
    monument_biomes: Option<Vec<u32>>,
    mineshafts: Option<mineshaft::Catalog>,
    mansions: Option<MansionCatalog>,
}

struct Preset {
    sets: Vec<StructureSet>,
    excluded: Vec<StructureSet>,
    fixed_biome: Option<u32>,
    spawn: Vec<Vec<(usize, Parameter)>>,
}

/// Per-world overrides. Keys in `salts` are full structure set identifiers,
/// such as `minecraft:villages`. The three Paper overrides have distinct RNG
/// rules and are applied separately.
#[derive(Clone, Debug, Default)]
pub struct StructureSeeds {
    pub salts: BTreeMap<String, i32>,
    pub mineshaft: Option<i32>,
    pub buried_treasure: Option<i32>,
    pub stronghold: Option<i64>,
}

#[derive(Debug)]
pub struct StructureSet {
    pub name: String,
    pub entries: Vec<StructureEntry>,
    offset: [i32; 3],
    placement: Placement,
}

#[derive(Debug)]
enum Placement {
    Command(ChunkPos),
    Spread(Spread),
    Rings(Rings),
    Origin,
}

#[derive(Debug)]
pub struct StructureEntry {
    pub name: String,
    pub weight: i32,
    /// Decoration step and registry order within that step.
    pub step: i32,
    pub index: i32,
    /// Runtime biome identifiers, in ascending order.
    pub biomes: Vec<u32>,
}

impl StructureEntry {
    pub fn accepts_biome(&self, biome: u32) -> bool {
        self.biomes.binary_search(&biome).is_ok()
    }
}

impl StructureSet {
    /// Locate position for a start chunk, including any configured offset.
    pub fn locate_pos(&self, chunk: ChunkPos) -> [i32; 3] {
        [
            (chunk.x << 4).wrapping_add(self.offset[0]),
            self.offset[1],
            (chunk.z << 4).wrapping_add(self.offset[2]),
        ]
    }

    /// Weighted selection without replacement. Stop taking entries at the
    /// first success. The caller must check placement separately.
    pub fn attempt_order(&self, seed: i64, chunk: ChunkPos) -> Vec<&StructureEntry> {
        let mut options: Vec<_> = self.entries.iter().collect();
        if options.len() <= 1 {
            return options;
        }
        let mut random = WorldgenRandom::new(LegacyRandomSource::new(0));
        random.set_large_feature_seed(seed, chunk.x, chunk.z);
        let mut total = options.iter().map(|e| e.weight).sum::<i32>();
        let mut order = Vec::with_capacity(options.len());
        while !options.is_empty() {
            let mut draw = random.next_bounded(total);
            let index = options
                .iter()
                .position(|e| {
                    draw -= e.weight;
                    draw < 0
                })
                .expect("positive weights sum to total");
            let entry = options.remove(index);
            total -= entry.weight;
            order.push(entry);
        }
        order
    }
}

// Entries are keyed by the origin chunk and belong to a single
// generator configuration. Adjacent replay windows share rejected starts
// as well as accepted starts and their layouts.
#[derive(Default)]
pub(crate) struct StructureReplayCache {
    decisions: SpawnDecisions,
    mineshafts: crate::generation::InputCache<Option<std::sync::Arc<mineshaft::Start>>>,
    monuments: crate::generation::InputCache<Option<std::sync::Arc<monument::Start>>>,
    strongholds: crate::generation::InputCache<Option<std::sync::Arc<stronghold::Start>>>,
    mansions: crate::generation::InputCache<Option<template::mansion::Site>>,
    ruins: crate::generation::InputCache<Option<usize>>,
    portals: crate::generation::InputCache<Option<template::portal::PortalLayout>>,
}

impl StructureReplayCache {
    pub(crate) fn cancelled(&self, source: ChunkPos, structure: &'static str) -> bool {
        self.decisions
            .lock()
            .unwrap()
            .get(&(source, structure))
            .and_then(|decision| decision.get())
            == Some(&false)
    }
}

pub struct StructurePlan<'a> {
    preset: &'a Preset,
    dimension: BiomePreset,
    sampler: ClimateSampler<'a>,
    pub(super) temples: Option<&'a TempleCatalog>,
    pub(super) templates: Option<&'a TemplateCatalog>,
    pub(super) ruins: Option<&'a RuinCatalog>,
    pub(super) fossils: Option<&'a FossilCatalog>,
    pub(super) cities: Option<&'a CityCatalog>,
    pub(super) fortresses: Option<&'a FortressCatalog>,
    pub(super) villages: Option<&'a VillageCatalog>,
    pub(super) trial_chambers: Option<&'a TrialChamberCatalog>,
    pub(super) outposts: Option<&'a OutpostCatalog>,
    pub(super) camps: Option<&'a CampCatalog>,
    pub(super) ancient_cities: Option<&'a AncientCityCatalog>,
    pub(super) trail_ruins: Option<&'a TrailRuinsCatalog>,
    pub(super) bastions: Option<&'a BastionCatalog>,
    monument_biomes: Option<&'a [u32]>,
    mineshafts: Option<&'a mineshaft::Catalog>,
    mansions: Option<&'a MansionCatalog>,
    seed: i64,
    config: StructureSeeds,
    spawn: OnceLock<[i32; 3]>,
    rings: OnceLock<Vec<ChunkPos>>,
    pub(crate) stronghold_searches: &'a [RingSearch],
    pub(crate) valid_strongholds: Option<&'a OnceLock<Vec<ChunkPos>>>,
    pub(crate) replay_cache: Option<&'a StructureReplayCache>,
    pub(crate) spawn_events: Option<&'a StructureSpawnEvents>,
    pub(crate) placement_events: Option<&'a StructurePlacementEvents>,
}

pub struct StructureCandidate<'a> {
    pub set: &'a StructureSet,
    pub locate: [i32; 3],
    pub attempts: Vec<&'a StructureEntry>,
}

impl StructureCatalog {
    fn command_entry<'a>(
        &'a self,
        preset: &'a Preset,
        id: &str,
    ) -> Option<(&'a StructureSet, &'a StructureEntry)> {
        std::iter::once(preset)
            .chain(&self.presets)
            .flat_map(|preset| preset.sets.iter().chain(&preset.excluded))
            .find_map(|set| {
                let entry = set.entries.iter().find(|entry| entry.name == id)?;
                Some((set, entry))
            })
    }

    /// FlatLevelSource filters the supplied holders as complete sets. Keep
    /// every weighted entry in an eligible set for the normal attempt order.
    pub(crate) fn restrict_flat(
        &mut self,
        biome: u32,
        overrides: Option<&[String]>,
    ) -> std::io::Result<()> {
        if let Some(names) = overrides
            && names.iter().any(|id| {
                !self
                    .presets
                    .iter()
                    .flat_map(|preset| &preset.sets)
                    .any(|set| set.name == *id)
            })
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "unknown flat structure set",
            ));
        }
        let preset = &mut self.presets[1];
        preset.fixed_biome = Some(biome);
        preset.spawn.clear();
        (preset.sets, preset.excluded) =
            std::mem::take(&mut preset.sets)
                .into_iter()
                .partition(|set| {
                    overrides.is_none_or(|names| names.contains(&set.name))
                        && set.entries.iter().any(|entry| entry.accepts_biome(biome))
                });
        Ok(())
    }

    /// Attach geometry for optional jungle and desert temple placement.
    pub fn with_temples(mut self, temples: TempleCatalog) -> Self {
        self.temples = Some(temples);
        self
    }

    /// Attach the checked local igloo and shipwreck NBT resources.
    pub fn with_templates(mut self, templates: TemplateCatalog) -> Self {
        self.templates = Some(templates);
        self
    }

    /// Attach the vanilla warm and cold ocean ruin resources.
    pub fn with_ruins(mut self, ruins: RuinCatalog) -> Self {
        self.ruins = Some(ruins);
        self
    }

    /// Attach the Nether fossil templates and dried ghast rotations.
    pub fn with_fossils(mut self, fossils: FossilCatalog) -> Self {
        self.fossils = Some(fossils);
        self
    }

    /// Attach the End city layout templates and their state rotations.
    pub fn with_end_cities(mut self, cities: CityCatalog) -> Self {
        self.cities = Some(cities);
        self
    }

    pub fn with_villages(mut self, villages: VillageCatalog) -> Self {
        self.villages = Some(villages);
        self
    }

    pub fn with_ancient_cities(mut self, cities: AncientCityCatalog) -> Self {
        self.ancient_cities = Some(cities);
        self
    }

    pub fn with_trail_ruins(mut self, ruins: TrailRuinsCatalog) -> Self {
        self.trail_ruins = Some(ruins);
        self
    }

    pub fn with_camps(mut self, camps: CampCatalog) -> Self {
        self.camps = Some(camps);
        self
    }

    pub fn with_outposts(mut self, outposts: OutpostCatalog) -> Self {
        self.outposts = Some(outposts);
        self
    }

    pub fn with_trial_chambers(mut self, trial: TrialChamberCatalog) -> Self {
        self.trial_chambers = Some(trial);
        self
    }

    /// Attach rigid jigsaw pools, rules and templates for bastion remnants.
    pub fn with_bastions(mut self, bastions: BastionCatalog) -> Self {
        self.bastions = Some(bastions);
        self
    }

    /// Attach Nether fortress geometry and the four bastion center shapes.
    pub fn with_fortresses(mut self, fortresses: FortressCatalog) -> Self {
        self.fortresses = Some(fortresses);
        self
    }

    pub fn plan<'a>(
        &'a self,
        climate: &'a Climate,
        preset: BiomePreset,
        seed: i64,
    ) -> StructurePlan<'a> {
        self.plan_with(climate, preset, seed, StructureSeeds::default())
    }

    pub fn plan_with<'a>(
        &'a self,
        climate: &'a Climate,
        preset: BiomePreset,
        seed: i64,
        config: StructureSeeds,
    ) -> StructurePlan<'a> {
        self.plan_with_sampler(climate.sampler(preset, seed), preset, seed, config)
    }

    /// Build a plan from a sampler seeded for this preset and world seed.
    pub fn plan_with_sampler<'a>(
        &'a self,
        mut sampler: ClimateSampler<'a>,
        preset: BiomePreset,
        seed: i64,
        mut config: StructureSeeds,
    ) -> StructurePlan<'a> {
        let dimension = preset;
        let preset = &self.presets[match preset {
            BiomePreset::Nether => 0,
            BiomePreset::Overworld => 1,
            BiomePreset::LargeBiomes => 2,
            BiomePreset::Amplified => 3,
            BiomePreset::End => 4,
        }];
        config.buried_treasure.get_or_insert(self.buried_salt);
        if let Some(biome) = preset.fixed_biome {
            sampler.fixed = Some(biome);
            // ChunkGeneratorStructureState.createForFlat still uses the
            // level seed for every random-spread set.
            config.stronghold.get_or_insert(0);
        }
        StructurePlan {
            preset,
            dimension,
            sampler,
            temples: self.temples.as_ref(),
            templates: self.templates.as_ref(),
            ruins: self.ruins.as_ref(),
            fossils: self.fossils.as_ref(),
            cities: self.cities.as_ref(),
            fortresses: self.fortresses.as_ref(),
            villages: self.villages.as_ref(),
            trial_chambers: self.trial_chambers.as_ref(),
            outposts: self.outposts.as_ref(),
            camps: self.camps.as_ref(),
            ancient_cities: self.ancient_cities.as_ref(),
            trail_ruins: self.trail_ruins.as_ref(),
            bastions: self.bastions.as_ref(),
            monument_biomes: self.monument_biomes.as_deref(),
            mineshafts: self.mineshafts.as_ref(),
            mansions: self.mansions.as_ref(),
            seed,
            config,
            spawn: OnceLock::new(),
            rings: OnceLock::new(),
            stronghold_searches: &[],
            valid_strongholds: None,
            replay_cache: None,
            spawn_events: None,
            placement_events: None,
        }
    }
}

impl<'a> StructurePlan<'a> {
    fn permit_start(
        &self,
        structure: &'static str,
        source: ChunkPos,
        bounds: impl FnOnce() -> Option<[i32; 6]>,
    ) -> bool {
        let (Some(callback), Some(cache)) = (self.spawn_events, self.replay_cache) else {
            return true;
        };
        let Some(bounds) = bounds() else {
            return false;
        };
        let decision = cache
            .decisions
            .lock()
            .unwrap()
            .entry((source, structure))
            .or_default()
            .clone();
        *decision.get_or_init(|| {
            callback(StructureSpawnEvent {
                structure,
                source,
                bounds,
            })
        })
    }

    pub(super) fn uses(&self, sampler: &super::TerrainSampler) -> bool {
        self.dimension == sampler.preset() && self.seed == sampler.seed()
    }

    /// Noise-spawn search result, before any player height/safety adjustment.
    pub fn spawn_target(&self) -> [i32; 3] {
        *self
            .spawn
            .get_or_init(|| rings::spawn(&self.sampler, &self.preset.spawn))
    }

    pub fn origin(&self) -> ChunkPos {
        let [x, _, z] = self.spawn_target();
        ChunkPos::new(x >> 4, z >> 4)
    }

    /// All biome-eligible sets, in generator order.
    pub fn sets(&self) -> &'a [StructureSet] {
        &self.preset.sets
    }

    pub fn set(&self, name: &str) -> Option<&'a StructureSet> {
        self.sets().iter().find(|set| set.name == name)
    }

    /// Random-spread position in the cell containing `source`, before
    /// frequency reductions and exclusion tests. Other placements return None.
    pub fn potential_chunk(&self, name: &str, source: ChunkPos) -> Option<ChunkPos> {
        match &self.set(name)?.placement {
            Placement::Spread(spread) => {
                Some(spread.position(self.seed, source, self.config.salts.get(name).copied()))
            }
            _ => None,
        }
    }

    /// Relocated strongholds in ring order. Computed once on first use.
    pub fn ring_positions(&self, name: &str) -> Option<&[ChunkPos]> {
        match &self.set(name)?.placement {
            Placement::Rings(rings) => Some(self.rings.get_or_init(|| {
                rings.generate(&self.sampler, self.config.stronghold.unwrap_or(self.seed))
            })),
            _ => None,
        }
    }

    fn stronghold_rings(&self) -> Option<&'a rings::Rings> {
        match &self.set("minecraft:strongholds")?.placement {
            Placement::Rings(rings) => Some(rings),
            _ => None,
        }
    }

    pub(crate) fn stronghold_searches(&self) -> Vec<RingSearch> {
        self.stronghold_rings().map_or_else(Vec::new, |rings| {
            rings.searches(self.config.stronghold.unwrap_or(self.seed))
        })
    }

    pub(crate) fn resolve_strongholds(&self) -> Vec<ChunkPos> {
        let Some(rings) = self.stronghold_rings() else {
            return Vec::new();
        };
        let Some(entry) = self.stronghold_entry() else {
            return Vec::new();
        };
        let mut resolver = self.sampler.resolver();
        rings
            .resolve_all(&self.sampler, self.stronghold_searches)
            .into_iter()
            .filter(|p| entry.accepts_biome(resolver.biome_quart([p.x * 4, 0, p.z * 4])))
            .collect()
    }

    fn stronghold_entry(&self) -> Option<&'a StructureEntry> {
        self.set("minecraft:strongholds")?
            .entries
            .iter()
            .find(|entry| entry.name == "minecraft:stronghold")
    }

    pub fn is_candidate(&self, name: &str, source: ChunkPos) -> bool {
        self.set(name).is_some_and(|set| self.matches(set, source))
    }

    fn matches(&self, set: &StructureSet, source: ChunkPos) -> bool {
        match &set.placement {
            Placement::Command(at) => *at == source,
            Placement::Origin => source == self.origin(),
            Placement::Rings(_) => self
                .ring_positions(&set.name)
                .is_some_and(|positions| positions.contains(&source)),
            Placement::Spread(spread) => spread.matches(self, &set.name, source),
        }
    }

    /// All sets to try for this source chunk, in generator order.
    pub fn candidates(&self, source: ChunkPos) -> Vec<StructureCandidate<'a>> {
        self.sets()
            .iter()
            .filter(|set| self.matches(set, source))
            .map(|set| StructureCandidate {
                set,
                locate: set.locate_pos(source),
                attempts: set.attempt_order(self.seed, source),
            })
            .collect()
    }
}

/// Select which structure pieces to include during feature placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructureProfile {
    Treasure,
    /// Includes treasure and pending witch/cat requests for swamp huts.
    SwampHuts,
    /// Includes treasure, huts and single- and multi-chunk temples.
    Temples,
    /// Includes temples plus NBT-backed igloos and shipwrecks.
    Templates,
    /// Includes templates and warm and cold ocean ruin clusters.
    Ruins,
    /// All prior profiles plus Nether fossils and dried ghasts.
    Fossils,
    /// End city starts and references in the End.
    EndCities,
    /// Nether fossil and fortress starts and references.
    Fortresses,
    /// Both weighted Nether complexes and Nether fossils.
    Bastions,
}

/// Starts local to this chunk and references to intersecting pieces.
/// Chunk references are independent of the structure's locate counter.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GeneratedStructures {
    pub treasure: Option<GeneratedTreasure>,
    pub swamp_hut: Option<GeneratedSwampHut>,
    pub temples: Vec<TempleSlice>,
    pub templates: Vec<TemplateSlice>,
    /// Structure entities whose fractional position falls in this chunk
    /// even though their template block anchor is in a neighbor.
    pub arrivals: Vec<crate::nbt::Compound>,
}

impl GeneratedStructures {
    pub fn to_nbt(&self) -> crate::nbt::Compound {
        Self::pack(
            self.treasure.as_ref(),
            self.swamp_hut.as_ref(),
            &self.temples,
            &self.templates,
        )
    }

    fn pack(
        treasure: Option<&GeneratedTreasure>,
        hut: Option<&GeneratedSwampHut>,
        temples: &[TempleSlice],
        templates: &[TemplateSlice],
    ) -> crate::nbt::Compound {
        use crate::nbt::{Compound, Tag};
        let mut starts = Compound::new();
        let mut refs = Compound::new();
        let mut insert = |id: &str, source: ChunkPos, start| {
            starts.insert(id, Tag::Compound(start));
            refs.insert(id, Tag::LongArray(vec![source.packed()]));
        };
        if let Some(t) = treasure {
            insert("minecraft:buried_treasure", t.source, t.to_nbt());
        }
        if let Some(h) = hut {
            insert("minecraft:swamp_hut", h.source(), h.to_nbt());
        }
        let mut add_slice =
            |id: &str, chunk: ChunkPos, source: ChunkPos, start: &Compound, reference: bool| {
                if chunk == source {
                    starts.insert(id, Tag::Compound(start.clone()));
                }
                if !reference {
                    return;
                }
                if let Some(Tag::LongArray(entries)) = refs.get_mut(id) {
                    entries.push(source.packed());
                } else {
                    refs.insert(id, Tag::LongArray(vec![source.packed()]));
                }
            };
        for slice in temples {
            add_slice(
                slice.kind.name(),
                slice.chunk,
                slice.source,
                &slice.start,
                true,
            );
        }
        for slice in templates {
            let reference = !matches!(slice.kind, TemplateKind::RuinedPortal(_))
                || slice.has_portal_reference();
            add_slice(
                slice.kind.name(),
                slice.chunk,
                slice.source,
                &slice.start,
                reference,
            );
        }
        let mut data = Compound::new();
        data.insert("References", Tag::Compound(refs));
        data.insert("starts", Tag::Compound(starts));
        data
    }
}
