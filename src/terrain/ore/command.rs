//! Hydrate the decorator from player-edited palettes. Do not regenerate
//! columns or run the source chunk's unrelated biome placement modifiers.
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::commands::Place;
use crate::registry::RegistrySnapshot;
use crate::terrain::{
    TerrainSampler,
    place::{Plan, Site, configured},
    structure::VillageStart,
};

impl Site<'_> {
    pub(in crate::terrain) fn volume(
        &self,
        key: ChunkPos,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<CarvedVolume>> {
        let Some(chunk) = (self.column)(key) else {
            return Ok(None);
        };
        let height = self.range.len();
        let mut cells = SurfaceChunk {
            states: vec![0; 256 * height],
            updates: vec![false; 256 * height],
        };
        let mut biomes = Vec::with_capacity(height / 16);
        for y in (self.range.start >> 4)..(self.range.end >> 4) {
            let Some(section) = chunk.section(y) else {
                return Ok(None);
            };
            let Some(palette) = section.block_palette() else {
                return Ok(None);
            };
            let palette = palette
                .iter()
                .map(|s| {
                    registry
                        .block_id(s)
                        .ok_or_else(|| invalid("unknown placement block"))
                })
                .collect::<io::Result<Vec<_>>>()?;
            let offset = ((y << 4) - self.range.start) as usize;
            for i in 0..4096 {
                let id = section
                    .block_index(i)
                    .and_then(|slot| palette.get(slot))
                    .ok_or_else(|| invalid("invalid placement palette"))?;
                cells.states[(i & 255) * height + offset + (i >> 8)] = *id;
            }
            let mut section_biomes = [0; 64];
            for (i, biome) in section_biomes.iter_mut().enumerate() {
                *biome = section
                    .biome_at(i)
                    .and_then(|b| registry.biome_id(&b.to_string_lossy()))
                    .ok_or_else(|| invalid("unknown placement biome"))?;
            }
            biomes.push(section_biomes);
        }
        Ok(Some(CarvedVolume { cells, biomes }))
    }

    pub(in crate::terrain) fn changes(
        &self,
        pos: ChunkPos,
        before: &[u32],
        after: &[u32],
        plan: &mut Plan,
    ) {
        let height = self.range.len();
        for (i, (&old, &new)) in before.iter().zip(after).enumerate() {
            if old != new {
                let col = (i / height) as i32;
                let at = [
                    (pos.x << 4) + (col & 15),
                    self.range.start + (i % height) as i32,
                    (pos.z << 4) + (col >> 4),
                ];
                plan.cells.push((at, new));
            }
        }
    }
}

impl TerrainDecorator {
    pub(crate) fn command_indices(&self) -> Vec<(i32, i32)> {
        self.0
            .features
            .iter()
            .map(|feature| (feature.step, feature.index))
            .collect()
    }

    pub(crate) fn command_feature(
        &self,
        request: &Place,
        site: &Site<'_>,
        registry: &RegistrySnapshot,
        terrain: &TerrainSampler,
        dimension: &str,
        flat: Option<&[(i32, i32)]>,
    ) -> io::Result<Option<Plan>> {
        let origin = ChunkPos::new(request.pos[0] >> 4, request.pos[2] >> 4);
        let id = request.id.as_str();
        // Several standalone trees are embedded in selectors, without a
        // direct biome entry. Reuse their unmodified feature-pool providers.
        let direct = matches!(
            id,
            "minecraft:oak"
                | "minecraft:spruce"
                | "minecraft:pine"
                | "minecraft:acacia"
                | "minecraft:birch"
                | "minecraft:fancy_oak"
                | "minecraft:jungle_tree"
                | "minecraft:pile_hay"
                | "minecraft:pile_melon"
                | "minecraft:pile_pumpkin"
                | "minecraft:pile_ice"
                | "minecraft:pile_snow"
        ) && dimension == "overworld";
        let selected = self.0.features.iter().enumerate().find_map(|(i, f)| {
            let (step, index) = if let Some(keys) = flat {
                *keys.get(i)?
            } else {
                (f.step, f.index)
            };
            configured(id, &format!("{dimension}/{step}/{index}")).then_some(f)
        });
        if !direct && selected.is_none() {
            return Ok(None);
        }
        let mut plan = Plan::default();
        let mut random = Random::new(XoroshiroRandomSource::new(site.seed));
        let mut cache = std::collections::HashMap::new();
        let placed = self.command_grid(
            site,
            registry,
            terrain,
            origin,
            &mut cache,
            &mut plan,
            |grid, _| {
                if direct {
                    grid.village_feature(registry, id, &mut random, request.pos)?;
                    Ok(grid.stats.blocks != 0)
                } else if let Some(feature) = selected {
                    grid.invoke(
                        feature,
                        &mut random,
                        request.pos,
                        &vec![true; self.0.biome_count],
                    )
                } else {
                    Ok(false)
                }
            },
        )?;
        Ok(placed.then_some(plan))
    }

    pub(in crate::terrain) fn command_pool(
        &self,
        site: &Site<'_>,
        registry: &RegistrySnapshot,
        terrain: &TerrainSampler,
        start: &VillageStart<'_>,
        bounds: [ChunkPos; 2],
        scope: impl Fn(ChunkPos) -> Option<crate::terrain::structure::PlacementScope>,
    ) -> io::Result<Option<Plan>> {
        let [nw, se] = bounds;
        let mut cache = std::collections::HashMap::new();
        let mut plan = Plan::default();
        let mut random = Random::new(XoroshiroRandomSource::new(site.seed));
        for z in nw.z..=se.z {
            cache.retain(|&key: &ChunkPos, _| key.z >= z - 1);
            for x in nw.x..=se.x {
                let key = ChunkPos::new(x, z);
                if !self.command_grid(
                    site,
                    registry,
                    terrain,
                    key,
                    &mut cache,
                    &mut plan,
                    |grid, plan| {
                        grid.structure_placement = scope(key);
                        let slice = start.place_with(registry, key, &mut random, grid)?;
                        grid.structure_placement = None;
                        for entry in slice.block_entities {
                            plan.records.insert(entry.pos, entry.data);
                        }
                        plan.ticks.extend(slice.block_ticks);
                        plan.fluids.extend(slice.fluid_ticks);
                        Ok(true)
                    },
                )? {
                    return Ok(None);
                }
            }
        }
        Ok(Some(plan))
    }

    #[allow(clippy::too_many_arguments)]
    fn command_grid(
        &self,
        site: &Site<'_>,
        registry: &RegistrySnapshot,
        terrain: &TerrainSampler,
        origin: ChunkPos,
        cache: &mut std::collections::HashMap<ChunkPos, CarvedVolume>,
        plan: &mut Plan,
        action: impl FnOnce(&mut Grid<'_, '_>, &mut Plan) -> io::Result<bool>,
    ) -> io::Result<bool> {
        let decorator = &self.0;
        if site.range.len() != decorator.height || site.range.start != decorator.min_y {
            return Ok(false);
        }
        let keys: [ChunkPos; 9] = std::array::from_fn(|i| {
            ChunkPos::new(origin.x - 1 + (i % 3) as i32, origin.z - 1 + (i / 3) as i32)
        });
        let mut volumes = Vec::with_capacity(9);
        for key in keys {
            if let std::collections::hash_map::Entry::Vacant(entry) = cache.entry(key) {
                let Some(volume) = site.volume(key, registry)? else {
                    return Ok(false);
                };
                entry.insert(volume);
            }
            volumes.push(cache[&key].clone());
        }
        let mut columns = volumes
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        let mut replay = columns
            .iter_mut()
            .map(GridChunk::direct)
            .collect::<Vec<_>>();
        let mut grid = Grid {
            decorator,
            generation_min: terrain.generator_min_y().max(decorator.min_y),
            sea_level: terrain.settings().sea_level,
            registry: Some(registry),
            width: 3,
            nw_x: origin.x - 1,
            nw_z: origin.z - 1,
            chunks: &mut replay,
            biomes: Vec::new(),
            eligible: Vec::new(),
            stats: DecorationStats::default(),
            fluid_ticks: vec![],
            block_ticks: vec![],
            nests: vec![],
            gateways: vec![],
            room_entities: vec![],
            crystals: vec![],
            post_processing: vec![],
            center: 4,
            region_random: Some(XoroshiroRandomSource::new(site.seed)),
            village_writes: None,
            structure_placement: None,
            floor: vec![[i16::MIN; 256]; 9],
            next_source_floor: Vec::new(),
            plant_tops: vec![std::array::from_fn(|_| std::cell::Cell::new([-1; 3])); 9],
        };
        if !action(&mut grid, plan)? || !grid.crystals.is_empty() {
            return Ok(false);
        }
        plan.fluids.extend(grid.fluid_ticks);
        plan.ticks.extend(grid.block_ticks);
        for entity in grid.room_entities {
            plan.records.insert(entity.pos, entity.data);
        }
        for nest in grid.nests {
            plan.records.insert(nest.pos, nest.to_nbt());
        }
        for gateway in grid.gateways {
            plan.records.insert(gateway.pos, gateway.to_nbt());
        }
        for (key, volume) in keys.into_iter().zip(volumes) {
            let old = cache.get_mut(&key).unwrap();
            site.changes(key, &old.cells.states, &volume.cells.states, plan);
            *old = volume;
        }
        Ok(true)
    }
}
