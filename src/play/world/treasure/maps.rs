//! ExplorationMapFunction for shipwrecks, ocean ruins and abandoned camps.
//! The owner only reads the seed and claims a start. No chunk tickets,
//! disk access or full biome preview are needed to populate the chest.
use crate::climate::BiomeZoom;
use crate::generation::Generator;
use crate::level::BuiltinDimension;
use crate::loot::treasure::MapReward;
use crate::maps::{MapPreview, MapStore};
use crate::play::{
    StructuresLocateEvents, StructuresLocateReply, WorldAccess, time::Time, world::World,
};
use crate::player_data::Item;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

const RADIUS: i32 = 50;

pub(in crate::play::world) struct LootMaps {
    generator: Arc<Generator>,
    maps: Arc<MapStore>,
    preview: Option<Arc<MapPreview>>,
    world: WorldAccess,
    hook: Option<StructuresLocateEvents>,
    border: Arc<crate::play::world::border::Live>,
    environment: crate::config::EnvironmentSettings,
    time: Option<Time>,
    optimize: bool,
    unexplored: bool,
    unexplored_camps: bool,
    zoom: BiomeZoom,
}

impl LootMaps {
    pub(super) fn new(world: &World, registry: &RegistrySnapshot) -> io::Result<Option<Self>> {
        if world.staged_copy() || world.dimension() != BuiltinDimension::Overworld {
            return Ok(None);
        }
        let (Some(maps), Some(generator)) = (
            &world.maps,
            world.save.generator_handle().filter(|g| g.has_structures()),
        ) else {
            return Ok(None);
        };
        let preview = if world.map_settings.treasure_maps {
            MapPreview::new(&generator, registry)?
        } else {
            None
        };
        Ok(Some(Self {
            zoom: BiomeZoom::new(generator.seed()),
            generator,
            maps: maps.clone(),
            preview,
            world: world.access(),
            hook: world.structures_locate_events.clone(),
            border: world.border.clone(),
            environment: world.environment,
            time: world.time.clone(),
            optimize: world.optimize_treasure_map_locating,
            unexplored: !world.map_settings.find_discovered_loot,
            unexplored_camps: !world.map_settings.find_discovered_camp_loot,
        }))
    }

    pub(super) fn biome(&self, origin: [i32; 3]) -> io::Result<String> {
        let [x, y, z] = self.zoom.quart(origin).map(|q| q << 2);
        let y = y.clamp(-64, 319);
        let cell = crate::region::ChunkPos::new(x >> 4, z >> 4);
        if let Some(chunk) = self.world.owned_chunk(cell)
            && let Some(name) = chunk.biome(x, y, z)
        {
            return Ok(name.to_string_lossy());
        }
        self.generator.generated_biome([x, y, z]).map(str::to_owned)
    }

    pub(super) fn roll(&self, origin: [i32; 3], map: MapReward) -> io::Result<Option<Item>> {
        let Some(preview) = &self.preview else {
            return Ok(None);
        };
        let target = map.target;
        let unexplored = if target == "minecraft:buried_treasure" {
            self.unexplored
        } else {
            self.unexplored_camps
        };
        let request = self
            .world
            .map_search(self.hook.as_ref(), origin, target, RADIUS, unexplored);
        let (pos, claim) = match request {
            Some(StructuresLocateReply::Result { pos, .. }) => (pos, None),
            Some(StructuresLocateReply::Search { structures, radius })
                if structures == [target] =>
            {
                let known = self.maps.claimed_starts();
                if unexplored && known.is_none() {
                    return Ok(None);
                }
                let border = self
                    .border
                    .at(self.time.as_ref().map_or(0, Time::game_time));
                let mut claim = None;
                let Some((_, pos)) = self.generator.locate_available(
                    &[target],
                    origin,
                    self.environment.structure_border(border),
                    self.optimize,
                    radius,
                    |name, start, _| {
                        if unexplored {
                            if known
                                .as_ref()
                                .and_then(|m| m.get(name))
                                .is_some_and(|set| set.contains(&start.packed()))
                            {
                                return false;
                            }
                            claim = Some((name, start));
                        }
                        true
                    },
                )?
                else {
                    return Ok(None);
                };
                (pos, claim)
            }
            _ => return Ok(None),
        };
        let Some(id) = self.maps.exploration(pos, map.zoom, claim, preview)? else {
            return Ok(None);
        };
        let mut item = Item::new(map.item, 1)?;
        if let Some(name) = map.name {
            item.set_camp_name(name)?;
        }
        item.set_map_id(id)?;
        item.set_map_target(pos[0], pos[2])?;
        Ok(Some(item))
    }
}
