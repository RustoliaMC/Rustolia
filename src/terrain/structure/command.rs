//! /place structure supplies a single structure and accepts every biome.
//! This ephemeral preset does not affect locate, references or natural starts.
use super::*;
use crate::commands::{Place, PlaceKind};
use crate::registry::RegistrySnapshot;
use crate::terrain::{
    TerrainDecorator, TerrainSampler, XoroshiroRandomSource,
    place::{Plan, Site},
};
use std::io;

fn area([lo, hi]: [ChunkPos; 2]) -> impl Iterator<Item = ChunkPos> {
    (lo.z..=hi.z).flat_map(move |z| (lo.x..=hi.x).map(move |x| ChunkPos::new(x, z)))
}

impl Plan {
    fn append(&mut self, slice: TemplateSlice) {
        self.cells.extend(slice.blocks);
        for entry in slice.block_entities {
            self.records.insert(entry.pos, entry.data);
        }
        self.fluids.extend(slice.fluid_ticks);
        self.ticks.extend(slice.block_ticks);
    }
}

impl StructureCatalog {
    pub(crate) fn command_structure(
        &self,
        request: &Place,
        site: &Site<'_>,
        registry: &RegistrySnapshot,
        terrain: &TerrainSampler,
        features: &TerrainDecorator,
        climate: &Climate,
    ) -> io::Result<Option<Plan>> {
        let pos = request.pos;
        let source = ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
        let mut selected = self.plan(climate, terrain.preset(), terrain.seed());
        if let PlaceKind::Jigsaw { .. } = &request.kind {
            let Some(start) = selected.command_jigsaw(terrain, request, source)? else {
                return Ok(None);
            };
            return features.command_pool(site, registry, terrain, &start, start.bounds());
        }
        let Some((set, entry)) = self.command_entry(selected.preset, &request.id) else {
            return Ok(None);
        };
        // The starts still use the current generator and its terrain checks.
        // A one-entry set supplies the command's spacing and biome overrides
        // to the same builders used by generation.
        let biomes = registry
            .entries("minecraft:worldgen/biome")
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing biome registry"))?
            .len() as u32;
        let preset = Preset {
            sets: vec![StructureSet {
                name: set.name.clone(),
                offset: set.offset,
                placement: Placement::Command(source),
                entries: vec![StructureEntry {
                    name: entry.name.clone(),
                    weight: 1,
                    step: entry.step,
                    index: entry.index,
                    biomes: (0..biomes).collect(),
                }],
            }],
            excluded: vec![],
            fixed_biome: selected.preset.fixed_biome,
            spawn: vec![],
        };
        selected.preset = &preset;
        selected.place_command(
            &preset.sets[0].entries[0],
            source,
            site,
            registry,
            terrain,
            features,
        )
    }
}

impl StructurePlan<'_> {
    fn place_command(
        &self,
        entry: &StructureEntry,
        source: ChunkPos,
        site: &Site<'_>,
        registry: &RegistrySnapshot,
        terrain: &TerrainSampler,
        features: &TerrainDecorator,
    ) -> io::Result<Option<Plan>> {
        let id = entry.name.as_str();
        let loaded = |bounds| area(bounds).all(|key| (site.column)(key).is_some());
        let pool = match id {
            "minecraft:trial_chambers" => self.trial_chamber_start(terrain, source)?,
            "minecraft:ancient_city" => self.ancient_city_start(terrain, source)?,
            "minecraft:trail_ruins" => self.trail_ruins_start(terrain, source)?,
            "minecraft:pillager_outpost" => self.outpost_start(terrain, source)?,
            name if name.starts_with("minecraft:village_") => {
                self.village_start(terrain, source)?
            }
            name if name.starts_with("minecraft:abandoned_camp_") => {
                self.camp_start(terrain, source)?
            }
            _ => return self.place_pieces(entry, source, site, registry, terrain),
        };
        let Some(start) = pool else { return Ok(None) };
        if !loaded(start.bounds()) {
            return Ok(None);
        }
        features.command_pool(site, registry, terrain, &start, start.bounds())
    }

    fn place_pieces(
        &self,
        entry: &StructureEntry,
        source: ChunkPos,
        site: &Site<'_>,
        registry: &RegistrySnapshot,
        terrain: &TerrainSampler,
    ) -> io::Result<Option<Plan>> {
        let id = entry.name.as_str();
        let mut result = Plan::default();
        let mut random = WorldgenRandom::new(XoroshiroRandomSource::new(site.seed));
        let loaded = |bounds| area(bounds).all(|key| (site.column)(key).is_some());
        match id {
            "minecraft:buried_treasure" | "minecraft:swamp_hut" => {
                let Some(mut volume) = site.volume(source, registry)? else {
                    return Ok(None);
                };
                let before = volume.cells.states.clone();
                if id == "minecraft:swamp_hut" {
                    let Some(start) = self.swamp_hut_start(terrain, source)? else {
                        return Ok(None);
                    };
                    start.place(&mut volume.cells, registry)?;
                } else {
                    let Some(start) = self.buried_treasure_start(terrain, source)? else {
                        return Ok(None);
                    };
                    if let Some(chest) = start.place(&mut volume.cells, registry)?.chest {
                        result.records.insert(chest.pos, chest.to_nbt());
                    }
                }
                site.changes(source, &before, &volume.cells.states, &mut result);
            }
            "minecraft:desert_pyramid" | "minecraft:jungle_pyramid" => {
                let Some(catalog) = self.temples else {
                    return Ok(None);
                };
                let (kind, extent) = if id == "minecraft:desert_pyramid" {
                    (TempleKind::Desert, 1)
                } else {
                    (TempleKind::Jungle, 0)
                };
                let Some(start) = self.temple_start(terrain, source, kind)? else {
                    return Ok(None);
                };
                let bounds = [source, ChunkPos::new(source.x + extent, source.z + extent)];
                let mut before = vec![];
                for key in area(bounds) {
                    let Some(volume) = site.volume(key, registry)? else {
                        return Ok(None);
                    };
                    before.push(volume.cells);
                }
                let mut after = before.clone();
                for slice in start.place(catalog, registry, &mut after)? {
                    for entity in slice.containers {
                        result.records.insert(entity.pos, entity.to_nbt());
                    }
                }
                for ((key, old), new) in area(bounds).zip(before).zip(after) {
                    site.changes(key, &old.states, &new.states, &mut result);
                }
            }
            "minecraft:monument" => {
                let Some(start) = self.monuments_near(terrain, source)?.pop() else {
                    return Ok(None);
                };
                let [x, _, z, x1, _, z1] = monument_box(source);
                let bounds = [
                    ChunkPos::new(x >> 4, z >> 4),
                    ChunkPos::new(x1 >> 4, z1 >> 4),
                ];
                for key in area(bounds) {
                    let Some(mut volume) = site.volume(key, registry)? else {
                        return Ok(None);
                    };
                    let before = volume.cells.states.clone();
                    let slice =
                        start.place(&mut volume.cells, registry, key, &mut result.fluids)?;
                    result.append(slice);
                    site.changes(key, &before, &volume.cells.states, &mut result);
                }
            }
            "minecraft:bastion_remnant" if self.bastions.is_some() => {
                let Some(start) = self.bastion_start(terrain, source)? else {
                    return Ok(None);
                };
                if !loaded(start.chunk_bounds()) {
                    return Ok(None);
                }
                for key in area(start.chunk_bounds()) {
                    result.append(start.place_with(registry, key, &mut random)?);
                }
            }
            "minecraft:fortress" if self.fortresses.is_some() => {
                let Some(start) = self.fortress_start(terrain, source)? else {
                    return Ok(None);
                };
                if !loaded(start.chunk_bounds()) {
                    return Ok(None);
                }
                for key in area(start.chunk_bounds()) {
                    let slice = start.place_with(registry, key, site.read, &mut random)?;
                    result.append(slice.template);
                    result.fluids.extend(slice.lava_ticks);
                }
            }
            "minecraft:stronghold" => {
                let Some(start) = self.stronghold_start(source, entry) else {
                    return Ok(None);
                };
                if !loaded(start.bounds) {
                    return Ok(None);
                }
                for key in area(start.bounds) {
                    let slice = start.place_with(registry, key, site.read, &mut random)?;
                    result.append(slice.template);
                    result.fluids.extend(slice.fluids);
                }
            }
            name if name.starts_with("minecraft:ruined_portal") => {
                let Some(start) = self.ruined_portal_start(terrain, source)? else {
                    return Ok(None);
                };
                let center = start.center_chunk();
                if (site.column)(center).is_none() {
                    return Ok(None);
                }
                let slice = start.place(registry, center, site.read)?;
                let mut chunks = std::collections::BTreeSet::new();
                for &([x, _, z], _) in &slice.blocks {
                    chunks.insert((x >> 4, z >> 4));
                }
                result.append(slice);
                for (x, z) in chunks {
                    let key = ChunkPos::new(x, z);
                    if (site.column)(key).is_none() {
                        return Ok(None);
                    }
                    if key != center {
                        let mut slice = start.place(registry, key, site.read)?;
                        // Portal placement replays the whole template and scatter
                        // pass. Only its records and fluid ticks are chunk-local.
                        slice.blocks.clear();
                        slice.block_ticks.clear();
                        result.append(slice);
                    }
                }
            }
            _ => {
                let start = match id {
                    "minecraft:shipwreck" | "minecraft:shipwreck_beached"
                        if self.templates.is_some() =>
                    {
                        self.shipwreck_start(terrain, source)?
                    }
                    "minecraft:igloo" if self.templates.is_some() => {
                        self.igloo_start(terrain, source)?
                    }
                    "minecraft:ocean_ruin_cold" | "minecraft:ocean_ruin_warm"
                        if self.ruins.is_some() =>
                    {
                        self.ocean_ruin_start(terrain, source)?
                    }
                    "minecraft:end_city" if self.cities.is_some() => {
                        self.end_city_start(terrain, source)?
                    }
                    "minecraft:nether_fossil" if self.fossils.is_some() => {
                        self.nether_fossil_start(terrain, source)?
                    }
                    _ => None,
                };
                let Some(start) = start else { return Ok(None) };
                if !loaded(start.chunk_bounds()) {
                    return Ok(None);
                }
                for slice in start.place(registry, site.read)? {
                    result.append(slice);
                }
            }
        }
        Ok(Some(result))
    }
}
