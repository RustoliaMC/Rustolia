//! A transfer runs entirely on the owner. Stage both neighbors before
//! publishing anything, including when several chest halves share a chunk.
//! Dirty::publication fences the resulting group at checkpoint time.
use super::*;
use crate::chunk::{HOPPER, Hopper};
use crate::hopper;
use crate::hopper::Transfers;
use crate::nbt::Tag;
use std::collections::{BTreeMap, HashSet};

mod crafter;
mod dispense;
mod endpoint;
mod moves;
#[cfg(test)]
mod tests;
mod vehicles;

type Pos = [i32; 3];

#[derive(Clone, Copy)]
enum Phase<'a> {
    Contact(i32),
    Tick(&'a HashSet<Pos>),
}

impl Phase<'_> {
    fn ticked(self, pos: Pos) -> bool {
        match self {
            // Before the block-entity pass, both ends still carry the
            // previous redstone time.
            Self::Contact(_) => true,
            Self::Tick(done) => done.contains(&pos),
        }
    }
}

struct ContainerChange {
    pos: Pos,
    old: BlockState,
    state: BlockState,
    revision: u64,
    effect: ChangeEffect,
}

#[derive(Clone, Copy)]
enum ChangeEffect {
    Shelf,
    WoodenShelf,
    Song(jukebox::Playback),
    Compost,
}

pub(super) struct Context<'a> {
    pub registry: &'a RegistrySnapshot,
    pub barrel_rows: u8,
    pub furnaces: Option<&'a crate::furnace::Furnaces>,
    pub brewing: Option<&'a crate::brewing::Brewing>,
    pub events: Option<(&'a InventoryMoveEvents, &'a Weak<TickWorld>)>,
    pub pickup_events: Option<(&'a InventoryPickupEvents, &'a Weak<TickWorld>)>,
}

fn chunk([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

fn available(loaded: &Loaded) -> bool {
    available_in_world(loaded, false)
}

fn available_in_world(loaded: &Loaded, in_place_java: bool) -> bool {
    loaded.editable && (!loaded.copied || in_place_java) && loaded.writing.strong_count() == 0
}

fn staged_chunk<'a>(
    chunks: &Chunks,
    staged: &'a mut BTreeMap<ChunkPos, ChunkData>,
    pos: Pos,
) -> &'a mut ChunkData {
    let key = chunk(pos);
    staged
        .entry(key)
        .or_insert_with(|| (**chunks[&key].chunk.read().unwrap()).clone())
}

fn discover(data: &ChunkData) -> io::Result<Vec<Pos>> {
    let mut positions = Vec::new();
    for entity in data.block_entities().map_err(io::Error::other)? {
        let Tag::Compound(fields) = entity else {
            continue;
        };
        if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == HOPPER) {
            continue;
        }
        if let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
            (fields.get("x"), fields.get("y"), fields.get("z"))
            && chunk([x, y, z]) == data.pos()
        {
            positions.push([x, y, z]);
        }
    }
    Ok(positions)
}

fn facing(block: &BlockState) -> Option<u8> {
    let name = block.property("facing")?;
    ["down", "", "north", "south", "west", "east"]
        .iter()
        .position(|&id| !id.is_empty() && *name == id)
        .map(|v| v as u8)
}

impl<'a> Context<'a> {
    pub(super) fn tick(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        dirty: &Dirty,
        simulation: Option<&mobs::Simulation>,
    ) -> io::Result<()> {
        let mut work = Vec::new();
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
            if !available_in_world(loaded, ground.in_place_java)
                || loaded.hoppers.as_ref().is_some_and(Vec::is_empty)
            {
                continue;
            }
            if !live.tick_readiness(key).is_some_and(|s| {
                matches!(
                    s.status,
                    FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                )
            }) {
                continue;
            }
            if loaded.hoppers.is_none() {
                loaded.hoppers = Some(discover(&loaded.chunk.read().unwrap())?);
            }
            work.extend_from_slice(loaded.hoppers.as_ref().unwrap());
        }
        // Keep block entity order inside a chunk. HashMap iteration must
        // not determine the receiving hopper's one-tick cooldown adjustment.
        work.sort_by_key(|&pos| chunk(pos));
        let mut ticked = HashSet::with_capacity(work.len());
        let runtime = simulation.map(|sim| {
            let vehicles = !work.is_empty() && !sim.boats.lock().unwrap().is_empty();
            (sim, vehicles.then_some(live))
        });
        // A loose entity touching the block's mouth runs tryMoveItems
        // independently of the periodic collection cube above the block.
        for (cell, id, pos) in ground.hopper_contacts(&work, live) {
            if ground.inside_hopper(chunks, cell, id, pos, simulation) {
                self.step_visible(chunks, ground, dirty, pos, Phase::Contact(id), runtime)?;
            }
        }
        if let Some(sim) = simulation {
            self.tick_carts(chunks, live, sim, ground, dirty)?;
        }
        for pos in work {
            if runtime.is_some() {
                self.step_visible(chunks, ground, dirty, pos, Phase::Tick(&ticked), runtime)?;
            } else {
                self.step(chunks, ground, dirty, pos, &ticked)?;
            }
            ticked.insert(pos);
        }
        Ok(())
    }

    fn step(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        dirty: &Dirty,
        pos: Pos,
        ticked: &HashSet<Pos>,
    ) -> io::Result<()> {
        self.step_visible(chunks, ground, dirty, pos, Phase::Tick(ticked), None)
    }

    fn step_visible(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        dirty: &Dirty,
        pos @ [x, y, z]: Pos,
        phase: Phase<'_>,
        runtime: Option<(&mobs::Simulation, Option<&TickWorld>)>,
    ) -> io::Result<()> {
        let fleet = runtime.and_then(|(sim, live)| live.map(|live| (sim, live)));
        let sim = runtime.map(|(sim, _)| sim);
        let settings = sim.map(|sim| sim.hopper_settings).unwrap_or_default();
        let listeners = self.events.is_some()
            || sim.is_some_and(|sim| {
                sim.inventory_search_events.is_some() || sim.inventory_prepare_events.is_some()
            });
        let key = chunk(pos);
        let (before, enabled, face) = {
            let data = chunks[&key].chunk.read().unwrap();
            let Some(block) = data.block(x, y, z) else {
                return Ok(());
            };
            let Some(face) = facing(block) else {
                return Ok(());
            };
            // Leave unsupported block entities and deferred loot intact.
            let Ok(hopper) = data.hopper(x, y, z, self.registry) else {
                return Ok(());
            };
            (
                hopper,
                block.property("enabled").is_some_and(|s| *s == "true"),
                face,
            )
        };
        let contact = matches!(phase, Phase::Contact(_));
        if contact && (!enabled || before.cooldown > 0 || ground.hoppers_paused()) {
            return Ok(());
        }
        let ready = enabled && (contact || before.cooldown.wrapping_sub(1) <= 0);
        let output = match face {
            2 => [x, y, z - 1],
            3 => [x, y, z + 1],
            4 => [x - 1, y, z],
            5 => [x + 1, y, z],
            _ => [x, y - 1, z],
        };
        let above = [x, y + 1, z];
        // Look up the destination only for a real ejection. The pull
        // may still be skipped if the hopper was full and ejection failed.
        let output_state = if ready && before.slots.iter().any(Option::is_some) {
            match endpoint::load_in_world(chunks, output, self, ground.in_place_java) {
                Ok(state) => Ok(state),
                Err(waiting) => waiting
                    .open(chunks, output, self, ground, dirty)?
                    .map(Some)
                    .ok_or(endpoint::Deferred::Busy),
            }
        } else {
            Ok(None)
        };
        let input_state = if ready && !contact {
            endpoint::load_in_world(chunks, above, self, ground.in_place_java)
        } else {
            Ok(None)
        };
        // A paired endpoint is indivisible. If its partner is unavailable,
        // age the cooldown but defer both directions and ground suction.
        let (mut dest, mut source, pending, deferred) = match (output_state, input_state) {
            (Ok(dest), Ok(source)) => (dest, source, None, false),
            (Ok(dest), Err(loot)) if !matches!(loot, endpoint::Deferred::Busy) => {
                (dest, None, Some(loot), false)
            }
            _ => (None, None, None, true),
        };
        // HopperBlockEntity checks block inventories first. A vehicle
        // intersecting a search cube takes precedence over loose items.
        let mut boats = vehicles::Search::default();
        if ready
            && !deferred
            && let Some((sim, live)) = fleet
        {
            if dest.is_none() && before.slots.iter().any(Option::is_some) {
                boats.output = vehicles::find(sim, live, chunks, self.registry, output)?;
            }
            if !contact && source.is_none() && pending.is_none() {
                let center = above.map(|v| f64::from(v) + 0.5);
                boats.input =
                    vehicles::find_near(sim, live, chunks, self.registry, center, None, false)?;
            }
        }
        if boats.present() && ground.hoppers_paused() {
            return Ok(());
        }
        // Some transfers rewrite both the palette and the block entity.
        // Keep the exact input snapshots across both kinds of callback.
        // The input above shares this hopper's chunk.
        let mut guarded = Vec::new();
        if (listeners || self.pickup_events.is_some())
            && (boats.present()
                || [&dest, &source]
                    .into_iter()
                    .any(|s| s.as_ref().is_some_and(endpoint::State::changes_block)))
        {
            guarded.push(chunks[&key].chunk.read().unwrap().clone());
            if (dest.is_some() || boats.output.is_some()) && chunk(output) != key {
                guarded.push(chunks[&chunk(output)].chunk.read().unwrap().clone());
            }
        }
        let current = |chunks: &Chunks, guarded: &[Arc<ChunkData>]| {
            guarded.iter().all(|was| {
                chunks.get(&was.pos()).is_some_and(|loaded| {
                    available_in_world(loaded, ground.in_place_java)
                        && Arc::ptr_eq(&loaded.chunk.read().unwrap(), was)
                })
            })
        };
        let mut next = before.clone();
        let shared = boats.shared();
        let (pushed, pulled) = boats.listeners(listeners);
        let mut handler = moves::Handler::new(self.events, sim, chunks, pos);
        handler.contact = contact;
        handler.output = Some((output, pushed.as_ref()));
        handler.input = pending.is_none().then_some((above, pulled.as_ref()));
        let mut notify = hopper::tick_neighbors(
            &mut next,
            enabled && !deferred,
            face,
            (
                dest.as_mut()
                    .map(|e| e.endpoint(phase.ticked(output)))
                    .or_else(|| boats.output.as_mut().map(vehicles::Cargo::endpoint)),
                source
                    .as_mut()
                    .map(|e| e.endpoint(phase.ticked(above)))
                    .or_else(|| boats.input.as_mut().map(vehicles::Cargo::endpoint)),
            ),
            shared,
            self.registry,
            &mut handler,
        )?;
        let mut denied_input = handler.denied_input;
        if !current(chunks, &guarded) {
            return Ok(());
        }
        let reserved = pending.is_some();
        if let Some(loot) = pending
            && (notify || hopper::can_pull(&next, self.registry)?)
        {
            let Some(mut state) = loot.open(chunks, above, self, ground, dirty)? else {
                return Ok(());
            };
            // The push callback's snapshots were checked above. The owner
            // just replaced the loot columns, so guard the new revisions.
            for data in &mut guarded {
                *data = chunks[&data.pos()].chunk.read().unwrap().clone();
            }
            let mut handler = moves::Handler::new(self.events, sim, chunks, pos);
            handler.input = Some((above, None));
            let input = state.endpoint(false);
            if handler.search(false, Some(input.slots())) {
                notify |= hopper::pull(&mut next, input, self.registry, &mut handler)?;
            }
            denied_input = handler.denied_input;
            if !current(chunks, &guarded) {
                return Ok(());
            }
            source = Some(state);
        }
        let pickup = ready
            && !deferred
            && (denied_input || !reserved && source.is_none() && boats.input.is_none())
            && hopper::can_pull(&next, self.registry)?;
        // Spigot applies hopper-check only when tryMoveItems returned
        // false. A subsequent full loose-item pickup replaces this delay.
        if !contact
            && !deferred
            && before.cooldown.wrapping_sub(1) <= 0
            && !notify
            && settings.check > 1
        {
            next.cooldown = settings.check;
        }
        let mut staged = BTreeMap::new();
        let mut signals = Vec::new();
        let mut changes = Vec::new();
        for (at, state) in [(output, dest), (above, source)] {
            if let Some(mut state) = state.filter(|s| s.changed()) {
                if !state.resolve_compost(chunks, at, runtime.map(|(sim, _)| sim))? {
                    return Ok(());
                }
                endpoint::write(
                    chunks,
                    &mut staged,
                    &mut signals,
                    &mut changes,
                    at,
                    &state,
                    self,
                )?;
            }
        }
        let mut commit =
            |chunks: &mut Chunks, after: &Hopper, debits: &[([u8; 16], u8)]| -> io::Result<()> {
                if !current(chunks, &guarded) {
                    // Ground::pickup_hopper must also discard its item debit.
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                if debits.is_empty()
                    && staged.is_empty()
                    && !boats.changed()
                    && after.slots == before.slots
                {
                    if after.cooldown != before.cooldown {
                        let loaded = &chunks[&key];
                        let mut data = loaded.chunk.write().unwrap();
                        Arc::make_mut(&mut data).set_hopper_cooldown(pos, after.cooldown)?;
                        drop(data);
                        dirty.mark(key, loaded);
                    }
                    // A cancelled pull returns true from Paper's hopperPull.
                    if notify {
                        chunks.get_mut(&key).unwrap().container_changed(pos);
                    }
                    return Ok(());
                }
                let column = staged_chunk(chunks, &mut staged, pos);
                column.update_hopper(pos, after, self.registry)?;
                column.record_pickups(ground.pickup_epoch(), debits);
                if boats.changed()
                    && let Some((sim, _)) = fleet
                    && !boats.commit(sim, ground)
                {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                signals.push(pos);
                publish(
                    chunks,
                    dirty,
                    std::mem::take(&mut staged),
                    &signals,
                    &changes,
                );
                if !debits.is_empty() {
                    dirty.retain_pickup(key);
                }
                Ok(())
            };
        if pickup {
            let area = match phase {
                Phase::Contact(id) => ground::HopperPickup::Contact(pos, id, settings.transfer),
                Phase::Tick(_) => ground::HopperPickup::Block(pos, settings.transfer),
            };
            let result =
                ground.pickup_with_debits(chunks, area, &mut next, self.pickup_events, &mut commit);
            if !current(chunks, &guarded)
                || result
                    .as_ref()
                    .is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock)
                || result?
            {
                return Ok(());
            }
        }
        match commit(chunks, &next, &[]) {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
            status => status,
        }
    }
}

fn publish(
    chunks: &mut Chunks,
    dirty: &Dirty,
    staged: BTreeMap<ChunkPos, ChunkData>,
    signals: &[Pos],
    changes: &[ContainerChange],
) {
    // No fallible steps beyond here. The same exclusive owner
    // still holds all loaded endpoints. Never wait for file I/O.
    dirty.publish_hopper(chunks, staged);
    // A push and a pull may share one chunk. Broadcast each
    // revision after both neighboring inventories and the hopper are live.
    for change in changes {
        let loaded = chunks.get_mut(&chunk(change.pos)).unwrap();
        match change.effect {
            ChangeEffect::Song(playback) => {
                loaded.jukeboxes = None;
                loaded.circuit.songs.push((change.pos, playback));
            }
            ChangeEffect::Compost => {
                let fill = hopper::compost::level(&change.old) != Some(8);
                if fill {
                    loaded.effects.level_event_data(
                        change.pos,
                        1500,
                        u32::from(change.old != change.state),
                    );
                }
                if change.old == change.state {
                    continue;
                }
                loaded.circuit.compost.push(change.pos);
            }
            ChangeEffect::Shelf => {}
            ChangeEffect::WoodenShelf => {
                loaded.circuit.shelves.push(change.pos);
            }
        }
        loaded.broadcast_at(
            change.pos,
            &change.old,
            &change.state,
            false,
            change.revision,
        );
        if change.old != change.state {
            loaded.container_shape_changed(change.pos);
        }
    }
    for &at in signals {
        chunks.get_mut(&chunk(at)).unwrap().container_changed(at);
    }
}

#[test]
fn pickup_receipts_follow_the_durable_hopper_across_interrupted_saves() -> io::Result<()> {
    use crate::player_data::Item;
    use std::fs;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let pos = [40, 64, 40];
    let open = |root: &Path| -> io::Result<_> {
        let (world, executor) = World::open(root, TickRate::default())?;
        world.install_ground(
            root,
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        Ok((world, executor))
    };
    for (pass, partial) in [
        ("incremental", false),
        ("disconnect", true),
        ("failed", false),
        ("full", true),
    ] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (world, executor) = open(root)?;
        let mut hopper = Hopper::default();
        if partial {
            hopper.slots.fill(Some(Item::new("stone", 64)?));
            hopper.slots[0].as_mut().unwrap().count = 62;
        }
        let mut column = crate::storage::flat_chunk(CENTER);
        column
            .set_block(
                40,
                64,
                40,
                BlockState::new(HOPPER)
                    .with_property("enabled", "true")
                    .with_property("facing", "down"),
            )
            .map_err(io::Error::other)?;
        column.set_hopper(40, 64, 40, &hopper, &registry)?;
        world.save.write(&column)?;
        let ground = world.ground.get().unwrap();
        let item = crate::drops::GroundItem::new(
            1,
            [4; 16],
            Item::new("stone", 5)?,
            [40.5, 65., 40.5],
            [0.; 3],
            &registry,
        )?;
        ground.publish(vec![item]);
        world.save_ground_and_chunks(PearlSave::All)?;
        let old_ground = fs::read(root.join("rustolia.items.dat"))?;
        let (view, _) = world.watch(CENTER)?;
        let store = world.ground.clone();
        let dirty = world.dirty.clone();
        world.call(CENTER, move |chunks| -> io::Result<()> {
            let store = store.get().unwrap();
            let context = Context {
                registry: &store.registry,
                barrel_rows: 3,
                furnaces: None,
                brewing: None,
                events: None,
                pickup_events: None,
            };
            context.step(chunks, store, &dirty, pos, &HashSet::new())?;
            assert!(dirty.pending(CENTER).is_some());
            Ok(())
        })??;
        match pass {
            "incremental" => world.save_chunks_incremental()?,
            "disconnect" => world.save_chunks()?,
            "full" => world.save_ground_and_chunks(PearlSave::All)?,
            _ => {
                // Allow the index rename, then fail before publishing terrain.
                let path = root.join(crate::storage::RegionPos::from(CENTER).name());
                let backup = root.join("backup");
                fs::rename(&path, &backup)?;
                fs::create_dir(&path)?;
                assert!(world.save_ground_and_chunks(PearlSave::All).is_err());
                fs::remove_dir(&path)?;
                fs::rename(backup, path)?;
                assert!(world.dirty.has_pending());
            }
        }
        assert!(root.join("rustolia.pickups.dat").is_file());
        if pass != "full" {
            assert_eq!(fs::read(root.join("rustolia.items.dat"))?, old_ground);
        }
        drop(view);
        executor.shutdown().unwrap();
        drop(world);
        for round in 0..2 {
            let (world, executor) = open(root)?;
            let saved = world
                .save
                .open_region(CENTER.into())?
                .unwrap()
                .read_chunk(CENTER)?
                .unwrap();
            let contents = saved.hopper(40, 64, 40, &registry)?;
            let remaining = world
                .drops(CENTER, 0)
                .items
                .values()
                .map(|item| item.item().unwrap().count)
                .sum::<u8>();
            let moved = if pass == "failed" {
                0
            } else if partial {
                2
            } else {
                5
            };
            assert_eq!(remaining, 5 - moved, "{pass} restart {round}");
            assert_eq!(
                contents.slots[0].as_ref().map_or(0, |s| s.count),
                if partial { 62 + moved } else { moved }
            );
            world.save_ground_and_chunks(PearlSave::All)?;
            executor.shutdown().unwrap();
        }
    }
    Ok(())
}

#[test]
fn cross_region_hopper_transfer_survives_failed_checkpoint_and_retry() -> io::Result<()> {
    use crate::player_data::Item;
    use std::fs;

    for incremental in [false, true] {
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        world.install_ground(
            dir.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        let source = [512, 64, 0];
        let destination = [511, 64, 0];
        assert_ne!(stripe(chunk(source)), stripe(chunk(destination)));
        for (pos @ [x, y, z], facing, count) in [(source, "west", 1), (destination, "down", 0)] {
            let mut data = crate::storage::flat_chunk(chunk(pos));
            data.set_block(
                x,
                y,
                z,
                BlockState::new(HOPPER)
                    .with_property("facing", facing)
                    .with_property("enabled", "true"),
            )
            .map_err(io::Error::other)?;
            let mut hopper = Hopper::default();
            if count > 0 {
                hopper.slots[0] = Some(Item::new("stone", count)?);
            }
            data.set_hopper(x, y, z, &hopper, &registry)?;
            world.save.write(&data)?;
        }

        let (view, _) = world.watch(chunk(source))?;
        let control = world.live.control(chunk(source)).unwrap();
        control.post(crate::tick::Action::Pause).unwrap();
        world.call(chunk(source), |_| ())?;
        world.call(chunk(source), |_| ())?;
        assert!(control.is_frozen());
        let dirty = world.dirty.clone();
        let ground = world.ground.clone();
        world.call(chunk(source), move |chunks| -> io::Result<()> {
            let ground = ground.get().unwrap();
            Context {
                registry: &ground.registry,
                barrel_rows: 3,
                furnaces: None,
                brewing: None,
                events: None,
                pickup_events: None,
            }
            .step(chunks, ground, &dirty, source, &HashSet::new())?;
            Ok(())
        })??;
        assert!(world.dirty.pending(chunk(source)).is_some());
        assert!(world.dirty.pending(chunk(destination)).is_some());

        let source_file = dir
            .path()
            .join(crate::storage::RegionPos::from(chunk(source)).name());
        let destination_file = dir
            .path()
            .join(crate::storage::RegionPos::from(chunk(destination)).name());
        let source_bytes = fs::read(&source_file)?;
        let destination_bytes = fs::read(&destination_file)?;
        let backup = dir.path().join("source-backup");
        fs::rename(&source_file, &backup)?;
        fs::create_dir(&source_file)?;
        let checkpoint = || {
            if incremental {
                world.save_chunks_incremental()
            } else {
                world.save_chunks()
            }
        };
        assert!(checkpoint().is_err());
        assert_eq!(fs::read(&destination_file)?, destination_bytes);
        assert_eq!(fs::read(&backup)?, source_bytes);
        assert!(world.dirty.pending(chunk(source)).is_some());
        assert!(world.dirty.pending(chunk(destination)).is_some());
        fs::remove_dir(&source_file)?;
        fs::rename(&backup, &source_file)?;
        checkpoint()?;

        for (pos @ [x, y, z], expected) in [(source, None), (destination, Some(1))] {
            let data = world.save.read_disk_chunk(chunk(pos))?.unwrap();
            assert_eq!(
                data.hopper(x, y, z, &registry)?.slots[0]
                    .as_ref()
                    .map(|i| i.count),
                expected
            );
        }
        assert!(world.dirty.pending(chunk(source)).is_none());
        assert!(world.dirty.pending(chunk(destination)).is_none());
        drop(view);
        executor.shutdown().unwrap();
    }
    Ok(())
}

#[test]
fn ordinary_hopper_tick_collects_through_a_floor_skull() -> io::Result<()> {
    use crate::player_data::Item;

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (world, executor) = World::open(root.path(), TickRate::default())?;
    world.install_ground(root.path(), registry, Default::default(), Default::default())?;
    let (_view, _) = world.watch(CENTER)?;
    let store = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let ground = store.get().unwrap();
        let registry = &ground.registry;
        let context = Context {
            registry,
            barrel_rows: 3,
            furnaces: None,
            brewing: None,
            events: None,
            pickup_events: None,
        };
        let dirty = Dirty::default();
        for (x, name, collects) in [
            (39, "minecraft:skeleton_skull", true),
            (40, "minecraft:stone", false),
            (41, "minecraft:beehive", true),
            (42, "minecraft:composter", false),
            (43, "minecraft:brewing_stand", false),
        ] {
            let pos = [x, 64, 40];
            let id = registry.default_block_state(name).unwrap();
            let block = registry.block_state(id).unwrap().pairs()
                .fold(BlockState::new(name), |block, (key, value)| block.with_property(key, value));
            {
                let mut guard = chunks[&CENTER].chunk.write().unwrap();
                let data = Arc::make_mut(&mut guard);
                let hopper = BlockState::new(HOPPER)
                    .with_property("enabled", "true")
                    .with_property("facing", "down");
                data.set_block(x, 64, 40, hopper).map_err(io::Error::other)?;
                data.set_hopper(x, 64, 40, &Hopper { cooldown: 0, ..Default::default() }, registry)?;
                data.set_block(x, 65, 40, block).map_err(io::Error::other)?;
                if name == "minecraft:skeleton_skull" {
                    data.place_music([x, 65, 40], None)?;
                }
            }
            ground.publish(vec![crate::drops::GroundItem::new(
                x, [x as u8; 16], Item::new("stone", 1)?,
                [f64::from(x) + 0.5, 65.5, 40.5], [0.; 3], registry,
            )?]);
            context.step(chunks, ground, &dirty, pos, &HashSet::new())?;
            let hopper = chunks[&CENTER].chunk.read().unwrap().hopper(x, 64, 40, registry)?;
            assert_eq!(hopper.slots[0].is_some(), collects, "{name}");
        }
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}
