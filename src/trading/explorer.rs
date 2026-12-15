//! Search candidate starts from an immutable generator on the connection.
//! Only a selected row dispatches the locate event and claims a map ID.
//! MapStore defers painting to the connection or save worker.
use super::*;
use crate::maps::{MapPreview, MapStore};
use crate::play::{StructuresLocateEvents, StructuresLocateReply, WorldAccess};
use crate::region::ChunkPos;

const RADIUS: i32 = 100;

impl Definition {
    pub(super) fn map_destination(&self) -> Option<&'static str> {
        let icon = self.offer.sell.map_icon()?;
        let modifier = &self.modifier.as_ref()?["given_item_modifier"];
        let [map, guard] = modifier.as_array()?.as_slice() else {
            return None;
        };
        if map["type"] != "minecraft:exploration_map"
            || map["search_radius"] != RADIUS
            || map.get("conditions").is_some()
            || map.get("zoom").is_some()
            || map
                .get("decoration")
                .map_or(Some("minecraft:mansion"), |v| v.as_str())
                != Some(icon)
            || *guard
                != serde_json::json!({"type":"minecraft:filtered",
                "item_filter":{"predicates":{"minecraft:map_id":{}}},
                "on_fail":{"type":"minecraft:discard"}})
        {
            return None;
        }
        let [target] = crate::commands::locate::targets(map["destination"].as_str()?)? else {
            return None;
        };
        Some(*target)
    }
}

impl Trading {
    pub(crate) fn destinations(&self, level: i32, biome: &str) -> Vec<&'static str> {
        self.professions
            .get("minecraft:cartographer")
            .and_then(|levels| levels.get(level.wrapping_sub(1) as usize))
            .into_iter()
            .flatten()
            .filter(|row| row.variants.is_empty() || row.variants.iter().any(|key| key == biome))
            .filter_map(Definition::map_destination)
            .collect()
    }
}

pub(crate) struct Explorer {
    pub world: WorldAccess,
    pub hook: Option<StructuresLocateEvents>,
    pub maps: Arc<MapStore>,
    pub origin: [i32; 3],
    pub unexplored: bool,
    pub optimize: bool,
    pub preview: Arc<MapPreview>,
    pub candidates: HashMap<&'static str, ([i32; 3], ChunkPos, i32)>,
}

impl Explorer {
    pub(super) fn apply(&self, target: &'static str, item: &mut Item) -> io::Result<bool> {
        let search = self.world.map_search(
            self.hook.as_ref(),
            self.origin,
            target,
            RADIUS,
            self.unexplored,
        );
        let (pos, claim) = match search {
            Some(StructuresLocateReply::Result { pos, .. }) => (pos, None),
            Some(StructuresLocateReply::Search { structures, radius }) => {
                // A plugin can narrow the search or request another prepared
                // target. Never launch a new terrain search from this owner.
                let [id] = structures.as_slice() else {
                    return Ok(false);
                };
                let Some(&(pos, start, ring)) = self.candidates.get(id) else {
                    return Ok(false);
                };
                if ring > radius || self.optimize && ring != radius {
                    return Ok(false);
                }
                (pos, self.unexplored.then_some((*id, start)))
            }
            _ => return Ok(false),
        };
        let Some(id) = self.maps.exploration(pos, 2, claim, &self.preview)? else {
            return Ok(false);
        };
        item.set_map_id(id)?;
        item.set_map_target(pos[0], pos[2])?;
        Ok(true)
    }
}
