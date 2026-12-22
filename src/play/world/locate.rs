//! ChunkGenerator.findNearestMapStructure is shared by /locate and Eyes of Ender.
use super::*;

impl WorldAccess {
    /// Install the live plugin callback after the world has been mounted.
    pub fn set_structure_spawn_events(
        &self,
        events: crate::terrain::structure::StructureSpawnEvents,
    ) {
        let Some(world) = self.world.upgrade() else {
            return;
        };
        let Some(generator) = world.save.generator() else {
            return;
        };
        let mounted = self.world.clone();
        generator.with_structure_spawn_events(Arc::new(move |event| {
            // A durable source already recorded its accepted starts.
            if let Some(world) = mounted.upgrade()
                && let Ok(Some(chunk)) = world.save.read_disk_chunk(event.source)
                && (!world.save.in_place_java() || *chunk.status() == "minecraft:full")
            {
                return chunk
                    .structure_start_boxes(event.structure)
                    .is_some_and(|boxes| !boxes.is_empty());
            }
            events(event)
        }));
    }

    /// Only the owner can dispatch a map lookup. A plugin may supply
    /// a concrete destination or narrow the search before allocation.
    pub(crate) fn map_search(
        &self,
        hook: Option<&StructuresLocateEvents>,
        origin: [i32; 3],
        target: &'static str,
        radius: i32,
        find_unexplored: bool,
    ) -> Option<StructuresLocateReply> {
        let key = ChunkPos::new(origin[0] >> 4, origin[2] >> 4);
        let chunk = self.owned_chunk(key)?;
        let Some(hook) = hook else {
            return Some(StructuresLocateReply::Search {
                structures: vec![target],
                radius,
            });
        };
        let reply = hook(StructuresLocateEvent {
            origin,
            structures: vec![target],
            radius,
            find_unexplored,
            chunk: Some(chunk),
            owner: self.scheduler(),
        })?;
        match &reply {
            StructuresLocateReply::Result { structure, pos }
                if StructuresLocateEvent::structure(structure).is_some()
                    && pos[0].unsigned_abs() <= 30_000_000
                    && pos[2].unsigned_abs() <= 30_000_000 =>
            {
                Some(reply)
            }
            StructuresLocateReply::Search {
                radius: requested, ..
            } if (0..=radius).contains(requested) => Some(reply),
            _ => None,
        }
    }
}

impl World {
    /// Compute eligible candidate locations before entering the trade's
    /// owner call, using only the pinned seed and immutable snapshots.
    pub(super) fn explorer(
        &self,
        center: ChunkPos,
        id: i32,
        next_level: Option<i32>,
    ) -> io::Result<Option<Arc<crate::trading::Explorer>>> {
        let Some(level @ (2 | 3 | 5)) = next_level else {
            return Ok(None);
        };
        if !self.map_settings.treasure_maps
            || self.dimension() != crate::level::BuiltinDimension::Overworld
            || self.staged_copy()
        {
            return Ok(None);
        }
        let (Some(tables), Some(maps), Some(generator), Some(registry)) = (
            &self.trading,
            &self.maps,
            self.save.generator().filter(|g| g.has_structures()),
            &self.registry,
        ) else {
            return Ok(None);
        };
        let (origin, biome) = {
            let groups = self.mob_snapshot(center);
            let Some(mob) = groups
                .iter()
                .flat_map(|g| g.iter())
                .find(|m| m.id == id && m.kind == crate::mobs::Kind::Villager && m.health > 0.)
            else {
                return Ok(None);
            };
            let v = &mob.villager;
            if v.profession != "minecraft:cartographer"
                || !(level == v.level + 1 || level == v.level && v.trades.offers.is_none())
            {
                return Ok(None);
            }
            (mob.pose.pos.map(|n| n.floor() as i32), v.biome)
        };
        let targets = tables.destinations(level, biome);
        if targets.is_empty() {
            return Ok(None);
        }
        let unexplored = !self.map_settings.find_discovered_villager;
        let known = maps.claimed_starts();
        if unexplored && known.is_none() {
            return Ok(None);
        }
        let border = self.border_at(self.time.as_ref().map_or(0, |clock| clock.game_time()));
        let optimize = self.optimize_treasure_map_locating;
        let mut candidates = HashMap::new();
        for target in targets {
            let mut found = None;
            let result = generator.locate_available(
                &[target],
                origin,
                border,
                optimize,
                100,
                |name, start, ring| {
                    if unexplored
                        && known
                            .as_ref()
                            .and_then(|m| m.get(name))
                            .is_some_and(|set| set.contains(&start.packed()))
                    {
                        return false;
                    }
                    found = Some((start, ring));
                    true
                },
            )?;
            if let (Some((name, pos)), Some((start, ring))) = (result, found) {
                candidates.insert(name, (pos, start, ring));
            }
        }
        let Some(preview) = crate::maps::MapPreview::new(generator, registry)? else {
            return Ok(None);
        };
        Ok(Some(Arc::new(crate::trading::Explorer {
            world: self.access(),
            hook: self.structures_locate_events.clone(),
            maps: maps.clone(),
            origin,
            unexplored,
            optimize,
            preview,
            candidates,
        })))
    }

    pub(super) fn find_structure(
        &self,
        targets: &[&'static str],
        origin: [i32; 3],
        time: i64,
    ) -> io::Result<Option<(&'static str, [i32; 3])>> {
        self.find_structure_with_radius(targets, origin, time, 100)
    }

    pub(super) fn find_structure_with_radius(
        &self,
        targets: &[&'static str],
        origin: [i32; 3],
        time: i64,
        limit: i32,
    ) -> io::Result<Option<(&'static str, [i32; 3])>> {
        let Some(generator) = self.save.generator().filter(|g| g.has_structures()) else {
            return Ok(None);
        };
        if targets.is_empty() {
            return Ok(None);
        }
        let search = |keys: &[&'static str], radius| {
            generator.locate_structure(
                keys,
                origin,
                self.border_at(time),
                self.optimize_treasure_map_locating,
                radius,
            )
        };
        let Some(hook) = self.structures_locate_events.clone() else {
            return search(targets, limit);
        };

        let center = ChunkPos::new(origin[0] >> 4, origin[2] >> 4);
        let owner = self.live.clone();
        let structures = targets.to_vec();
        let notify = move |chunk| {
            hook(StructuresLocateEvent {
                origin,
                structures: structures.clone(),
                radius: limit,
                find_unexplored: false,
                owner: owner.clone(),
                chunk,
            })
        };
        // Do not acquire a generation ticket to notify listeners. A console
        // lookup may have no active region at its origin.
        let reply = if self
            .live
            .chunk_state(center)
            .is_some_and(|c| c.status == FullChunkStatus::EntityTicking)
        {
            self.call(center, move |chunks| {
                let chunk = chunks
                    .get(&center)
                    .map(|cell| cell.chunk.read().unwrap().clone());
                notify(chunk)
            })?
        } else if let Some(clock) = &self.time {
            clock.on_global(self, move |_| Ok(notify(None)))?
        } else {
            return Ok(None);
        };
        // Search on the calling thread, after the region callback completes.
        match reply {
            Some(StructuresLocateReply::Result { structure, pos })
                if StructuresLocateEvent::structure(structure).is_some() =>
            {
                Ok(Some((structure, pos)))
            }
            Some(StructuresLocateReply::Search { structures, radius })
                if (0..=limit).contains(&radius)
                    && !structures.is_empty()
                    && structures
                        .iter()
                        .all(|key| StructuresLocateEvent::structure(key).is_some()) =>
            {
                search(&structures, radius)
            }
            _ => Ok(None),
        }
    }
}
