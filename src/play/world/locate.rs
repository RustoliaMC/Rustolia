//! ChunkGenerator.findNearestMapStructure is shared by /locate and Eyes of Ender.
use super::*;

impl WorldAccess {
    pub fn plugin_locate_biome(
        &self,
        origin: [i32; 3],
        search: [i32; 3],
        targets: &[bool],
    ) -> Option<(u32, [i32; 3])> {
        let world = self.world.upgrade()?;
        if !targets.contains(&true) {
            return None;
        }
        let height = self.dimension.build_range();
        if let Some(source) = world.biome_source() {
            return source.locate_with_steps(origin, height, targets, search, || world.mount.is_active());
        }
        if world.flat() {
            let id = world.registry.as_ref()?.id("minecraft:worldgen/biome", "minecraft:plains")?;
            let [x, y, z] = origin;
            return targets.get(id as usize).copied().unwrap_or(false)
                .then_some((id, [x, y.clamp(height.start + 1, height.end), z]));
        }
        let [radius, horizontal, vertical] = search;
        if radius < 0 || horizontal <= 0 || vertical <= 0 {
            return None;
        }
        let registry = world.registry.as_ref()?;
        let [mut x, y, mut z] = origin;
        let y = y.clamp(height.start, height.end - 1);
        let mut heights = vec![y];
        for offset in (vertical..height.end - height.start).step_by(vertical as usize) {
            heights.extend([y + offset, y - offset].into_iter().filter(|y| height.contains(y)));
        }
        let mut columns = HashMap::new();
        for leg in 0..=i64::from(radius / horizontal) * 4 {
            if !world.mount.is_active() {
                return None;
            }
            let (dx, dz) = [(horizontal, 0), (0, horizontal), (-horizontal, 0), (0, -horizontal)][(leg % 4) as usize];
            for _ in 0..=leg / 2 {
                let key = ChunkPos::new(x >> 4, z >> 4);
                let chunk = columns.entry(key).or_insert_with(|| world.structure_snapshot(key).ok().flatten());
                if let Some(chunk) = chunk {
                    for &y in &heights {
                        let id = chunk.biome(x, y, z)
                            .and_then(|biome| registry.id("minecraft:worldgen/biome", &biome.to_string_lossy()));
                        if let Some(id) = id.filter(|&id| targets.get(id as usize) == Some(&true)) {
                            return Some((id, [x, y, z]));
                        }
                    }
                }
                x = x.saturating_add(dx);
                z = z.saturating_add(dz);
            }
        }
        None
    }

    pub fn plugin_locate_structure(
        &self,
        origin: [i32; 3],
        targets: &[&'static str],
        radius: i32,
        unexplored: bool,
    ) -> io::Result<Option<(&'static str, [i32; 3])>> {
        let world = self.world.upgrade().ok_or_else(|| invalid("world is unavailable"))?;
        let time = world.time.as_ref().map_or(0, |clock| clock.game_time());
        if world.save.generator().is_some_and(|generator| generator.has_structures()) {
            return world.find_structure_options(targets, origin, time, radius, unexplored);
        }
        let [x, _, z] = origin;
        let range = |coordinate: i32| {
            ((coordinate >> 4).saturating_sub(radius).max(-1_875_000))
                ..=((coordinate >> 4).saturating_add(radius).min(1_874_999))
        };
        let mut closest = None;
        for cx in range(x) {
            for cz in range(z) {
                let Some(chunk) = world.structure_snapshot(ChunkPos::new(cx, cz))? else { continue };
                for &name in targets {
                    let Some(bounds) = chunk.structure_start_boxes(name).and_then(|boxes| boxes.first().copied()) else {
                        continue;
                    };
                    if unexplored && start_referenced(&chunk, name) {
                        continue;
                    }
                    let at = [cx * 16 + 8, bounds[1], cz * 16 + 8];
                    let distance = at.into_iter().zip(origin)
                        .map(|(a, b)| (i128::from(a) - i128::from(b)).pow(2)).sum::<i128>();
                    if closest.is_none_or(|old| (distance, at, name) < old) {
                        closest = Some((distance, at, name));
                    }
                }
            }
        }
        Ok(closest.map(|(_, at, name)| (name, at)))
    }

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

    /// Install the placement factory on the generator for this mounted world.
    pub fn set_structure_placement_events(
        &self,
        events: crate::terrain::structure::StructurePlacementEvents,
    ) {
        if let Some(world) = self.world.upgrade()
            && let Some(generator) = world.save.generator()
        {
            generator.with_structure_placement_events(events);
        }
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
        tables: &crate::trading::Trading,
        center: ChunkPos,
        id: i32,
        next_level: Option<i32>,
    ) -> io::Result<Option<Arc<crate::trading::Explorer>>> {
        let Some(level) = next_level else {
            return Ok(None);
        };
        if !self.map_settings.treasure_maps
            || self.dimension() != crate::level::BuiltinDimension::Overworld
            || self.staged_copy()
        {
            return Ok(None);
        }
        let (Some(maps), Some(generator), Some(registry)) = (
            &self.maps,
            self.save.generator().filter(|g| g.has_structures()),
            &self.registry,
        ) else {
            return Ok(None);
        };
        let (origin, job) = {
            let groups = self.mob_snapshot(center);
            let Some(mob) = groups
                .iter()
                .flat_map(|g| g.iter())
                .find(|m| m.id == id && m.kind == crate::mobs::Kind::Villager && m.health > 0.)
            else {
                return Ok(None);
            };
            let v = &mob.villager;
            if !(level == v.level + 1 || level == v.level && v.trades.offers.is_none()) {
                return Ok(None);
            }
            (mob.pose.pos.map(|n| n.floor() as i32), v.profession)
        };
        let targets = tables.destinations(job, level);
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
            let result = self.locate_starts(
                generator,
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

    pub(super) fn structure_snapshot(&self, pos: ChunkPos) -> io::Result<Option<Arc<ChunkData>>> {
        let loaded = self.index.lock().unwrap().get(&pos).and_then(Weak::upgrade);
        if let Some(chunk) = loaded.or_else(|| self.dirty.pending(pos)) {
            return Ok(Some(chunk.read().unwrap().clone()));
        }
        self.save
            .read_disk_chunk(pos)
            .map(|chunk| chunk.map(Arc::new))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Structure searches share the placement and inclusion rules"
    )]
    fn locate_starts(
        &self,
        generator: &crate::generation::Generator,
        keys: &[&'static str],
        origin: [i32; 3],
        border: crate::level::BorderState,
        optimize: bool,
        radius: i32,
        include: impl FnMut(&'static str, ChunkPos, i32) -> bool,
    ) -> io::Result<Option<(&'static str, [i32; 3])>> {
        // Confirm each candidate once during this search. A later command
        // can observe a newly generated or replaced column.
        let mut checked = HashMap::new();
        generator.locate_checked(
            keys,
            origin,
            self.environment.structure_border(border),
            optimize,
            radius,
            |pos, names| {
                let entries = match checked.entry(pos) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let starts = self.structure_snapshot(pos)?.map(|chunk| {
                            keys.iter()
                                .copied()
                                .filter(|name| {
                                    chunk
                                        .structure_start_boxes(name)
                                        .is_some_and(|boxes| !boxes.is_empty())
                                })
                                .collect::<Vec<_>>()
                        });
                        entry.insert(starts)
                    }
                };
                Ok(entries
                    .as_ref()
                    .map(|starts| names.iter().copied().find(|name| starts.contains(name))))
            },
            include,
        )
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
        self.find_structure_options(targets, origin, time, limit, false)
    }

    fn find_structure_options(
        &self,
        targets: &[&'static str],
        origin: [i32; 3],
        time: i64,
        limit: i32,
        unexplored: bool,
    ) -> io::Result<Option<(&'static str, [i32; 3])>> {
        let Some(generator) = self.save.generator().filter(|g| g.has_structures()) else {
            return Ok(None);
        };
        if targets.is_empty() {
            return Ok(None);
        }
        let search = |keys: &[&'static str], radius| {
            let known = if unexplored {
                self.maps.as_ref().and_then(|maps| maps.claimed_starts())
            } else {
                None
            };
            let result = self.locate_starts(
                generator,
                keys,
                origin,
                self.border_at(time),
                self.optimize_treasure_map_locating,
                radius,
                |name, pos, _| {
                    !unexplored || (!known.as_ref().and_then(|starts| starts.get(name))
                        .is_some_and(|positions| positions.contains(&pos.packed()))
                        && !self.structure_snapshot(pos).ok().flatten()
                            .is_some_and(|chunk| start_referenced(&chunk, name)))
                },
            )?;
            if unexplored && let (Some(maps), Some((name, [x, _, z]))) = (&self.maps, result)
                && maps.claim_structure(name, ChunkPos::new(x >> 4, z >> 4)) == Some(false)
            {
                return Ok(None);
            }
            Ok(result)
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
                find_unexplored: unexplored,
                owner: owner.clone(),
                chunk,
            })
        };
        // Do not acquire a generation ticket to notify listeners. A console
        // lookup may have no active region at its origin.
        let reply = if self.live.owns(center) {
            notify(self.access().owned_chunk(center))
        } else if self.live.owns_global() {
            notify(None)
        } else if TickWorld::is_worker() {
            return Err(io::ErrorKind::WouldBlock.into());
        } else if self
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

fn start_referenced(chunk: &ChunkData, name: &str) -> bool {
    let nbt = chunk.to_nbt();
    let Some(Tag::Compound(structures)) = nbt.get("structures") else { return false };
    let Some(Tag::Compound(starts)) = structures.get("starts") else { return false };
    let Some(Tag::Compound(start)) = starts.get(name) else { return false };
    matches!(start.get("references"), Some(Tag::Int(count)) if *count > 0)
}

#[test]
fn locate_structure_checks_persisted_start_before_predicting() -> io::Result<()> {
    const ID: &str = "minecraft:buried_treasure";
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let generator =
        crate::generation::Generator::load(registry, crate::climate::BiomePreset::Overworld, 0)?
            .with_treasure()?;
    let (world, executor) = World::terrain(dir.path(), &PlaySettings::default(), generator)?;
    let generator = world.save.generator().unwrap();
    let (origin, located) = (-30..=30)
        .flat_map(|z| (-30..=30).map(move |x| [x * 16, 64, z * 16]))
        .find_map(|origin| {
            generator
                .locate_structure(&[ID], origin, world.border_at(0), false, 0)
                .unwrap()
                .map(|located| (origin, located))
        })
        .expect("buried treasure placement");
    assert_eq!(
        world.find_structure_with_radius(&[ID], origin, 0, 0)?,
        Some(located)
    );
    let [x, _, z] = located.1;
    let key = ChunkPos::new(x >> 4, z >> 4);
    let chunk = crate::storage::flat_chunk(key);
    world.save.write(&chunk)?;
    assert_eq!(world.find_structure_with_radius(&[ID], origin, 0, 0)?, None);

    let imported = (-30..=30)
        .flat_map(|z| (-30..=30).map(move |x| [x * 16, 64, z * 16]))
        .find(|&origin| {
            generator
                .locate_structure(&[ID], origin, world.border_at(0), false, 0)
                .unwrap()
                .is_none()
        })
        .expect("chunk without a predicted buried treasure");
    for (key, origin) in [
        (key, origin),
        (ChunkPos::new(imported[0] >> 4, imported[2] >> 4), imported),
    ] {
        let mut fields = crate::storage::flat_chunk(key).to_nbt();
        fields.insert(
            "structures",
            Tag::Compound(
                crate::nbt::snbt::compound(&format!(
                    r#"{{starts:{{"{ID}":{{id:"{ID}",ChunkX:{},ChunkZ:{},Children:[{{BB:[I;{},60,{},{},60,{}]}}]}}}}}}"#,
                    key.x, key.z, origin[0], origin[2], origin[0], origin[2],
                ))
                .map_err(io::Error::other)?,
            ),
        );
        world
            .save
            .write(&ChunkData::from_nbt(fields).map_err(io::Error::other)?)?;
        let (_, hit) = world
            .find_structure_with_radius(&[ID], origin, 0, 0)?
            .expect("persisted buried treasure");
        assert_eq!(ChunkPos::new(hit[0] >> 4, hit[2] >> 4), key);
    }
    executor.shutdown().unwrap();
    Ok(())
}
