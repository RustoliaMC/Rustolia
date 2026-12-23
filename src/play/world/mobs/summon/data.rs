//! EntityDataAccessor. Resolve an identity from resident snapshots, then
//! retrieve its current data and apply supported changes on its tick owner.
//! UUID, runtime relationships and transient simulation state survive edits.
use super::*;
use crate::auxiliary::EntityTags;
use crate::commands::data::{Candidate, Selector};
use crate::play::roster::Slot;

const MISSING: &str = "No entity was found";

fn ground_entity(kind: &str) -> bool {
    matches!(kind, "minecraft:item" | "minecraft:experience_orb")
}

impl Candidate {
    pub(in crate::play) fn chunk(self) -> ChunkPos {
        EntityPose {
            pos: self.pos,
            ..Default::default()
        }
        .chunk()
    }
}

impl World {
    pub(in crate::play) fn data_candidates(
        &self,
        selector: &Selector,
        origin: [f64; 3],
        best: &mut impl crate::commands::data::CandidateSink,
    ) {
        let Some(sim) = self.mobs.get() else { return };
        {
            let groups: Vec<_> = sim
                .state
                .lock()
                .unwrap()
                .by_chunk
                .values()
                .cloned()
                .collect();
            for group in groups {
                for actor in group.iter().filter(|m| m.health > 0.) {
                    selector.consider(
                        best,
                        origin,
                        actor.pose.pos,
                        actor.id,
                        actor.uuid,
                        actor.kind.id(),
                        actor.custom_name.as_deref(),
                    );
                }
            }
        }
        for group in sim.stands.lock().unwrap().values() {
            for stand in group {
                selector.consider(
                    best,
                    origin,
                    stand.pose.pos,
                    stand.id,
                    stand.uuid,
                    armor_stands::ID,
                    stand.name.as_deref(),
                );
            }
        }
        for group in sim.boats.lock().unwrap().values() {
            for boat in group {
                selector.consider(
                    best,
                    origin,
                    boat.pose.pos,
                    boat.id,
                    boat.uuid,
                    boat.kind,
                    None,
                );
            }
        }
        for group in sim.shots.lock().unwrap().values() {
            for flight in group.iter().filter(|f| f.shot.hit.is_none()) {
                let shot = &flight.shot;
                selector.consider(
                    best,
                    origin,
                    shot.pose.pos,
                    shot.id,
                    shot.uuid,
                    shot.kind.id(),
                    None,
                );
            }
        }
        if let Some(ground) = self.ground.get() {
            ground.data_candidates(selector, origin, best);
        }
    }

    pub(in crate::play) fn selector_mob(&self, actor: Candidate) -> Option<Mob> {
        let sim = self.mobs.get()?;
        let state = sim.state.lock().unwrap();
        state.by_chunk.get(&actor.chunk())?.iter()
            .find(|mob| mob.id == actor.id && mob.uuid == actor.uuid && mob.health > 0.)
            .cloned()
    }

    pub(in crate::play) fn selector_data(&self, target: Candidate) -> io::Result<Compound> {
        let sim = self.mobs.get().ok_or_else(|| invalid(MISSING))?;
        let mut fields = sim.fields(target.chunk(), target, self.ground.get())?;
        fields.remove("id");
        fields.remove("Rustolia.Ownerless");
        Ok(fields)
    }

    pub(in crate::play) fn access_data<R: Send + 'static>(
        &self,
        target: Candidate,
        edit: impl FnOnce(&mut Compound) -> io::Result<R> + Send + 'static,
    ) -> io::Result<R> {
        if target.kind == "minecraft:player" {
            return Err(invalid("Unable to modify player data"));
        }
        let key = if target.kind == "minecraft:ender_dragon" {
            self.dragon.command_owner(target.id).ok_or_else(|| invalid(MISSING))?
        } else {
            target.chunk()
        };
        let copied = self.staged_copy();
        let mut pending = None;
        let mut edit = Some(edit);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let live = self.live.clone();
            let sim = self.mobs.clone();
            let ground = self.ground.clone();
            pending = match Slot::on_region(&self.live, key, move || {
                if !live.owns(key)
                    || !live.chunk_state(key)
                        .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
                {
                    return Err(invalid(MISSING));
                }
                let sim = sim.get().ok_or_else(|| invalid(MISSING))?;
                let ground = ground.get();
                let mut current = sim.fields(key, target, ground)?;
                // NbtPredicate.getEntityTagToCompare uses saveWithoutId.
                current.remove("id");
                current.remove("Rustolia.Ownerless");
                let (old, data, feedback) = if let Some((old, data, feedback)) = pending {
                    if current != old {
                        return Err(invalid("Entity data changed during relocation"));
                    }
                    (old, data, feedback)
                } else {
                    let mut data = current.clone();
                    let feedback = edit.take().unwrap()(&mut data)?;
                    (current, data, feedback)
                };
                if data == old {
                    return Ok(Ok(feedback));
                }
                if copied {
                    return Err(invalid("Cannot modify copied entity data"));
                }
                let _guard = sim.rewards.read().unwrap();
                match sim.apply_data(&live, key, target, ground, &old, data.clone()) {
                    Ok(()) => Ok(Ok(feedback)),
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        Ok(Err((old, data, feedback)))
                    }
                    Err(error) => Err(error),
                }
            })?? {
                Ok(feedback) => return Ok(feedback),
                Err(pending) => Some(pending),
            };
            if TickWorld::is_worker() || std::time::Instant::now() >= deadline {
                return Err(invalid("Entity data destination is busy"));
            }
            edit = None;
        }
    }
}

fn only_tags_changed(previous: &Compound, data: &Compound) -> bool {
    previous.iter().chain(data.iter()).all(|(key, _)| {
        *key == "Tags" || previous.get_utf16(key.as_utf16()) == data.get_utf16(key.as_utf16())
    })
}

fn restore_identity(data: &mut Compound, old: &Compound, kind: &str) {
    data.insert("id", Tag::String(kind.into()));
    if let Some(uuid) = old.get("UUID") {
        data.insert("UUID", uuid.clone());
    }
}

fn reload_pose(data: &mut Compound, target: Candidate) -> io::Result<EntityPose> {
    // Entity.load uses zero vectors for absent pose fields and clamps position.
    let vector = |key: &str| match data.get(key) {
        Some(Tag::List(values)) if values.len() == 3 => {
            std::array::from_fn(|i| number(&values[i]).unwrap_or(0.))
        }
        _ => [0.; 3],
    };
    let [x, y, z] = vector("Pos");
    let pos = [
        x.clamp(-30_000_512., 30_000_512.),
        y.clamp(-20_000_000., 20_000_000.),
        z.clamp(-30_000_512., 30_000_512.),
    ];
    let motion = vector("Motion");
    let rotation = match data.get("Rotation") {
        Some(Tag::List(values)) if values.len() == 2 => {
            std::array::from_fn(|i| number(&values[i]).unwrap_or(0.) as f32)
        }
        _ => [0.; 2],
    };
    let pose = EntityPose {
        pos,
        motion,
        rotation,
        grounded: matches!(data.get("OnGround"), Some(Tag::Byte(n)) if *n != 0),
    };
    pose.validate()?;
    let pose = EntityPose { motion: pose.loaded_motion(), ..pose };
    let encoded = EntityRecord::create(target.kind, target.uuid, pose)?;
    for key in ["Pos", "Motion", "Rotation", "OnGround"] {
        data.insert(key, encoded.get(key).expect("encoded entity pose").clone());
    }
    Ok(pose)
}

fn replace_group<G: Default, E>(
    groups: &mut HashMap<ChunkPos, G>,
    source: ChunkPos,
    destination: ChunkPos,
    index: usize,
    entries: impl Fn(&mut G) -> &mut Vec<E>,
    next: E,
) {
    let group = entries(groups.get_mut(&source).expect("resolved entity group"));
    if source == destination {
        group[index] = next;
    } else {
        group.remove(index);
        if group.is_empty() {
            groups.remove(&source);
        }
        entries(groups.entry(destination).or_default()).push(next);
    }
}

fn reload_group<G: Default, E>(
    groups: &mut HashMap<ChunkPos, G>,
    source: ChunkPos,
    destination: ChunkPos,
    entries: impl Fn(&mut G) -> &mut Vec<E>,
    matches: impl Fn(&E) -> bool,
    next: E,
) -> io::Result<()> {
    let group = groups.get_mut(&source).ok_or_else(|| invalid(MISSING))?;
    let index = entries(group).iter().position(matches).ok_or_else(|| invalid(MISSING))?;
    replace_group(groups, source, destination, index, entries, next);
    Ok(())
}

impl Simulation {
    // These residents have compact runtime records, several of which are Copy.
    // Keep tag sets on the dimension and seed them from the original Java NBT.
    pub(in crate::play::world::mobs) fn load_object_tags(
        &self,
        uuid: [u8; 16],
        source: &store::JavaNbt,
    ) {
        let tags = source.original().map(EntityTags::read).unwrap_or_default();
        let mut saved = self.object_tags.lock().unwrap();
        if tags.names().is_empty() {
            saved.remove(&uuid);
        } else {
            saved.insert(uuid, tags);
        }
    }

    // Called under the exclusive checkpoint barrier. Retire deleted objects
    // without dropping the source's pending portal departures.
    pub(in crate::play::world::mobs) fn snapshot_object_tags(&self) -> store::ObjectTags {
        if self.object_tags.lock().unwrap().is_empty() {
            return Default::default();
        }
        let mut live = HashSet::new();
        self.visit_objects(|_, _, uuid, _| {
            live.insert(uuid);
        });
        let pending = self.portals.checkpoint_objects(Default::default());
        live.extend(pending.tnt.iter().map(|v| v.uuid));
        live.extend(pending.bullets.iter().map(|v| v.uuid));
        live.extend(pending.falls.iter().flat_map(|g| g.iter().map(|v| v.uuid)));
        let mut saved = self.object_tags.lock().unwrap();
        saved.retain(|uuid, _| live.contains(uuid));
        saved.clone()
    }

    fn object_fields(&self, t: Candidate) -> io::Result<Option<Compound>> {
        use store::ObjectRecord;
        let key = t.chunk();
        let same = |id, uuid| id == t.id && uuid == t.uuid;
        let missing = || invalid(MISSING);
        let mut fields = match t.kind {
            "minecraft:ender_dragon" => {
                let runtime = self.dragon.upgrade().ok_or_else(missing)?;
                return runtime.command_record(t, None).map(Some);
            }
            name if displays::DisplayKind::from_id(name).is_some() => self
                .displays
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|group| group.iter().find(|v| same(v.id, v.uuid)))
                .ok_or_else(missing)?
                .save(),
            "minecraft:eye_of_ender" => self
                .eyes
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|group| group.iter().find(|v| same(v.id, v.uuid)))
                .cloned()
                .map(ObjectRecord::Eye)
                .ok_or_else(missing)?
                .save()?,
            "minecraft:ominous_item_spawner" => self
                .ominous
                .lock()
                .unwrap()
                .get(&t.id)
                .filter(|v| v.uuid == t.uuid && v.pose.chunk() == key)
                .cloned()
                .map(ObjectRecord::Spawner)
                .ok_or_else(missing)?
                .save()?,
            "minecraft:item_frame" | "minecraft:glow_item_frame" => {
                let anchor = t.pos.map(|n| n.floor() as i32);
                let frames = self.frames.lock().unwrap();
                let frame = frames
                    .range((anchor, 0)..=(anchor, 5))
                    .filter_map(|(_, slot)| slot.as_ref())
                    .find(|f| same(f.id, f.uuid) && f.kind() == t.kind)
                    .ok_or_else(missing)?;
                frame.saved_frame()?
            }
            "minecraft:painting" => self
                .paintings
                .lock()
                .unwrap()
                .get(&t.id)
                .filter(|p| p.uuid == t.uuid && p.pose.chunk() == key)
                .ok_or_else(missing)?
                .record()?,
            "minecraft:cushion" => self
                .cushions
                .lock()
                .unwrap()
                .get(&t.id)
                .filter(|c| c.uuid == t.uuid && c.pose.chunk() == key)
                .ok_or_else(missing)?
                .record()?,
            "minecraft:end_crystal" => {
                if let Some(fields) = self.spike_fields(t)? {
                    return Ok(Some(fields));
                }
                self.placed_crystals.lock().unwrap().get(t.id)
                    .filter(|c| same(c.id, c.uuid) && c.pose.chunk() == key)
                    .map(ObjectRecord::Crystal)
                    .ok_or_else(missing)?
                    .save()?
            }
            "minecraft:tnt" => self
                .tnt
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|g| g.iter().find(|v| same(v.id, v.uuid)))
                .copied()
                .map(ObjectRecord::Tnt)
                .ok_or_else(missing)?
                .save()?,
            "minecraft:shulker_bullet" => self
                .bullets
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|g| g.iter().find(|v| same(v.id, v.uuid)))
                .cloned()
                .map(|v| ObjectRecord::Bullet(v, [0; 16]))
                .ok_or_else(missing)?
                .save()?,
            "minecraft:evoker_fangs" => self
                .fangs
                .lock()
                .unwrap()
                .get(&t.id)
                .filter(|f| f.uuid == t.uuid && f.pose.chunk() == key)
                .copied()
                .map(ObjectRecord::Fang)
                .ok_or_else(missing)?
                .save()?,
            "minecraft:falling_block" => self
                .falls
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|g| g.iter().find(|v| same(v.id, v.uuid)))
                .ok_or_else(missing)?
                .java_record()?,
            "minecraft:area_effect_cloud" => self
                .clouds
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|g| g.iter().find(|v| same(v.id, v.uuid)))
                .cloned()
                .map(ObjectRecord::Cloud)
                .ok_or_else(missing)?
                .save()?,
            _ => return Ok(None),
        };
        if let Some(tags) = self.object_tags.lock().unwrap().get(&t.uuid) {
            tags.write(&mut fields);
        }
        Ok(Some(fields))
    }

    fn reload_object(
        &self,
        live: &TickWorld,
        key: ChunkPos,
        destination: ChunkPos,
        target: Candidate,
        data: &Compound,
    ) -> io::Result<()> {
        use store::ObjectRecord;
        let same = |id, uuid| id == target.id && uuid == target.uuid;
        let missing = || invalid(MISSING);
        match target.kind {
            "minecraft:item_frame" | "minecraft:glow_item_frame" => {
                let mut next = Frame::load_java(target.id, data, &self.registry, self.dimension)?;
                let mut frames = self.frames.lock().unwrap();
                let old_pos = target.pos.map(|n| n.floor() as i32);
                let (previous, frame) = frames.range((old_pos, 0)..=(old_pos, 5))
                    .find_map(|(key, slot)| {
                        let frame = slot.as_ref()?;
                        same(frame.id, frame.uuid).then_some((*key, frame))
                    })
                    .ok_or_else(missing)?;
                let location = (next.pos, next.face);
                let _destination = live.reserve_entity_destination(next.pose().chunk())?;
                next.checks = frame.checks;
                if location == previous {
                    frame.change_map(self, next.item.as_ref());
                    next.ship = frame.ship;
                } else {
                    if frames.get(&location).is_some_and(Option::is_some) {
                        return Err(invalid("Item frame attachment is occupied"));
                    }
                    frame.change_map(self, None);
                    frames.insert(previous, None);
                }
                frames.insert(location, Some(next));
                self.object_tags.lock().unwrap().remove(&target.uuid);
                return Ok(());
            }
            "minecraft:painting" => {
                let next = Painting::load_java(
                    target.id, data, &self.registry, self.painting_variants.dimensions(), self.dimension,
                )?;
                let destination = next.pose.chunk();
                let _destination = live.reserve_entity_destination(destination)?;
                let mut paintings = self.paintings.lock().unwrap();
                if !paintings.get(&target.id).is_some_and(|v| same(v.id, v.uuid)) {
                    return Err(missing());
                }
                paintings.insert(target.id, destination, next);
                self.object_tags.lock().unwrap().remove(&target.uuid);
                return Ok(());
            }
            "minecraft:ender_dragon" => {
                return self.dragon.upgrade().ok_or_else(missing)?
                    .reload_command_data(target, data, &self.registry);
            }
            name if displays::DisplayKind::from_id(name).is_some() => {
                let mut next = Display::load(target.id, data.clone(), &self.registry)?;
                let mut groups = self.displays.lock().unwrap();
                let (index, old) = groups.get(&key).into_iter().flatten().enumerate()
                    .find(|(_, display)| same(display.id, display.uuid))
                    .ok_or_else(missing)?;
                next.passengers.clone_from(&old.passengers);
                next.vehicle = old.vehicle;
                replace_group(&mut groups, key, destination, index, |g| g, next);
                self.object_tags.lock().unwrap().remove(&target.uuid);
                return Ok(());
            }
            _ => {}
        }
        let record = EntityRecord::read(data)?;
        let mut object = ObjectRecord::load(&record, data, &self.registry, self.dimension)?;
        object.assign(target.id);
        object.validate(self)?;
        match object {
            ObjectRecord::Flight(mut shot, shooter) => {
                let mut groups = self.shots.lock().unwrap();
                let (index, old) = groups.get(&key).into_iter().flat_map(|list| list.iter())
                    .enumerate().find(|(_, f)| same(f.shot.id, f.shot.uuid) && f.shot.hit.is_none())
                    .ok_or_else(missing)?;
                if shooter == old.shooter {
                    shot.owner = old.shot.owner;
                    shot.witch = old.shot.witch;
                    shot.snow_golem = old.shot.snow_golem;
                    shot.villager = old.shot.villager;
                }
                shot.impulse_revision = old.shot.impulse_revision.wrapping_add(1);
                let mut next = old.clone();
                next.shot = shot;
                next.shooter = shooter;
                replace_group(&mut groups, key, destination, index, Arc::make_mut, next);
                return Ok(());
            }
            ObjectRecord::Eye(next) => reload_group(
                &mut self.eyes.lock().unwrap(), key, destination, Arc::make_mut,
                |v| same(v.id, v.uuid), next,
            )?,
            ObjectRecord::Spawner(next) => {
                let mut index = self.ominous.lock().unwrap();
                if !index.get(&target.id).is_some_and(|v| same(v.id, v.uuid)) {
                    return Err(missing());
                }
                index.insert(target.id, destination, next);
            }
            ObjectRecord::Tnt(next) => reload_group(
                &mut self.tnt.lock().unwrap(), key, destination, |g| g,
                |v| same(v.id, v.uuid), next,
            )?,
            ObjectRecord::Bullet(mut next, _) => {
                let mut groups = self.bullets.lock().unwrap();
                let (index, old) = groups.get(&key).into_iter().flatten().enumerate()
                    .find(|(_, v)| same(v.id, v.uuid)).ok_or_else(missing)?;
                next.owner = old.owner;
                next.impulse_revision = old.impulse_revision.wrapping_add(1);
                replace_group(&mut groups, key, destination, index, |g| g, next);
            }
            ObjectRecord::Fall(next) => reload_group(
                &mut self.falls.lock().unwrap(), key, destination, Arc::make_mut,
                |v| same(v.id, v.uuid), next,
            )?,
            ObjectRecord::Cloud(next) => reload_group(
                &mut self.clouds.lock().unwrap(), key, destination, Arc::make_mut,
                |v| same(v.id, v.uuid), next,
            )?,
            ObjectRecord::Fang(next) => {
                let mut index = self.fangs.lock().unwrap();
                if !index.get(&target.id).is_some_and(|v| same(v.id, v.uuid)) {
                    return Err(missing());
                }
                index.insert(target.id, destination, next);
            }
            ObjectRecord::Cushion(next) => {
                let mut index = self.cushions.lock().unwrap();
                if !index.get(&target.id).is_some_and(|v| same(v.id, v.uuid)) {
                    return Err(missing());
                }
                index.insert(target.id, destination, next);
            }
            ObjectRecord::Crystal(next) => {
                let mut placed = self.placed_crystals.lock().unwrap();
                if !placed.entities().any(|v| same(v.id, v.uuid)) {
                    return Err(missing());
                }
                placed.remove(target.id);
                placed.publish(next);
            }
            _ => return Err(invalid("Unsupported entity data change")),
        }
        self.object_tags.lock().unwrap().insert(target.uuid, EntityTags::read(data));
        Ok(())
    }

    fn fields(
        &self,
        key: ChunkPos,
        t: Candidate,
        ground: Option<&ground::Ground>,
    ) -> io::Result<Compound> {
        let same = |id, uuid| id == t.id && uuid == t.uuid;
        if ground_entity(t.kind) {
            ground.ok_or_else(|| invalid(MISSING))?.data_fields(key, t)
        } else if t.kind == armor_stands::ID {
            let stand = self
                .stands
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|g| g.iter().find(|s| same(s.id, s.uuid)))
                .cloned();
            stand.ok_or_else(|| invalid(MISSING))?.save()
        } else if objects::vehicle(t.kind).is_some() {
            let boat = self
                .boats
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|g| g.iter().find(|b| same(b.id, b.uuid)))
                .cloned();
            boat.ok_or_else(|| invalid(MISSING))?.saved_vehicle()
        } else if Kind::from_id(t.kind).is_some() {
            let mob = self
                .state
                .lock()
                .unwrap()
                .by_chunk
                .get(&key)
                .and_then(|g| {
                    g.iter()
                        .find(|m| same(m.id, m.uuid) && m.health > 0. && m.kind.id() == t.kind)
                })
                .cloned();
            Ok(mob.ok_or_else(|| invalid(MISSING))?.save_resident())
        } else if let Some(fields) = self.object_fields(t)? {
            Ok(fields)
        } else {
            let group = self
                .shots
                .lock()
                .unwrap()
                .get(&key)
                .cloned()
                .ok_or_else(|| invalid(MISSING))?;
            let flight = group
                .iter()
                .find(|f| same(f.shot.id, f.shot.uuid) && f.shot.hit.is_none())
                .ok_or_else(|| invalid(MISSING))?;
            store::ObjectRecord::Flight(flight.shot.clone(), flight.shooter).save()
        }
    }

    fn apply_data(
        &self,
        live: &TickWorld,
        key: ChunkPos,
        t: Candidate,
        ground: Option<&ground::Ground>,
        old: &Compound,
        mut data: Compound,
    ) -> io::Result<()> {
        let same = |id, uuid| id == t.id && uuid == t.uuid;
        restore_identity(&mut data, old, t.kind);
        let mut previous = old.clone();
        restore_identity(&mut previous, old, t.kind);
        if data == previous {
            return Ok(());
        }
        let tags_only = only_tags_changed(&previous, &data);
        if tags_only {
            let tags = EntityTags::read(&data);
            if ground_entity(t.kind) {
                return ground
                    .and_then(|g| g.actor_tags(key, t, Some(tags)))
                    .map(|_| ())
                    .ok_or_else(|| invalid(MISSING));
            }
            if t.kind == "minecraft:ender_dragon" {
                self.dragon.upgrade().ok_or_else(|| invalid(MISSING))?
                    .command_record(t, Some(&tags))?;
                return Ok(());
            }
            if t.kind == "minecraft:end_crystal" && self.reload_spike(t, &data)? {
                return Ok(());
            }
            if self.object_fields(t)?.is_some() {
                self.object_tags.lock().unwrap().insert(t.uuid, tags);
                return Ok(());
            }
        }
        let pose = reload_pose(&mut data, t)?;
        let destination = pose.chunk();
        let hanging = matches!(t.kind, "minecraft:item_frame" | "minecraft:glow_item_frame" | "minecraft:painting");
        let _destination = if destination != t.chunk() && !hanging {
            live.reserve_entity_destination(destination)?
        } else {
            None
        };
        if t.kind == "minecraft:end_crystal" && self.reload_spike(t, &data)? {
            return Ok(());
        }
        if ground_entity(t.kind) {
            if t.kind == "minecraft:item"
                && old.get("Item") != data.get("Item")
                && let Some(Tag::Compound(raw)) = data.get("Item")
            {
                let stack = objects::item(raw.clone(), &self.registry)?;
                data.insert("Item", stack.compound(None));
            }
            return ground.ok_or_else(|| invalid(MISSING))?
                .reload_data(key, destination, t, &self.registry, &data);
        }
        if t.kind == armor_stands::ID {
            let mut list = self.stands.lock().unwrap();
            let (index, stand) = list.get(&key).into_iter().flatten().enumerate()
                .find(|(_, s)| same(s.id, s.uuid)).ok_or_else(|| invalid(MISSING))?;
            let next = if tags_only {
                let mut stand = stand.clone();
                stand.scoreboard_tags = EntityTags::read(&data);
                stand
            } else {
                reload_stand(stand, old, data, &self.registry)?
            };
            replace_group(&mut list, key, destination, index, |group| group, next);
            return Ok(());
        }
        if objects::vehicle(t.kind).is_some() {
            let mut list = self.boats.lock().unwrap();
            let (index, boat) = list.get(&key).into_iter().flatten().enumerate()
                .find(|(_, b)| same(b.id, b.uuid)).ok_or_else(|| invalid(MISSING))?;
            let mut next = boat.clone();
            if tags_only {
                next.scoreboard_tags = EntityTags::read(&data);
            } else {
                next.reload_command_data(&data, &self.registry)?;
            }
            replace_group(&mut list, key, destination, index, |group| group, next);
            return Ok(());
        }
        if Kind::from_id(t.kind).is_none() {
            if tags_only {
                let mut groups = self.shots.lock().unwrap();
                let group = groups.get_mut(&key).ok_or_else(|| invalid(MISSING))?;
                let index = group.iter().position(|f| {
                    same(f.shot.id, f.shot.uuid) && f.shot.hit.is_none()
                }).ok_or_else(|| invalid(MISSING))?;
                Arc::make_mut(group)[index].shot.event_data.tags(Some(EntityTags::read(&data)));
                return Ok(());
            }
            return self.reload_object(live, key, destination, t, &data);
        }
        let mut state = self.state.lock().unwrap();
        let list = state.by_chunk.get(&key).ok_or_else(|| invalid(MISSING))?;
        let (index, mob) = list.iter().enumerate()
            .find(|(_, m)| same(m.id, m.uuid) && m.health > 0. && m.kind.id() == t.kind)
            .ok_or_else(|| invalid(MISSING))?;
        if tags_only {
            Arc::make_mut(state.by_chunk.get_mut(&key).unwrap())[index].scoreboard_tags =
                EntityTags::read(&data);
            return Ok(());
        }
        let mut next = edit_mob(mob, old, data, &self.registry)?;
        if matches!(next.kind, Kind::Villager | Kind::ZombieVillager | Kind::WanderingTrader) {
            next.villager.set_dimension(self.dimension)?;
        }
        let transmitter = next.attributes.has(crate::attributes::Key::Transmit)
            || mob.attributes.has(crate::attributes::Key::Transmit);
        replace_group(&mut state.by_chunk, key, destination, index, Arc::make_mut, next);
        state.waypoints.changed(transmitter);
        Ok(())
    }
}

fn reload_stand(
    stand: &ArmorStand,
    old: &Compound,
    mut data: Compound,
    registry: &RegistrySnapshot,
) -> io::Result<ArmorStand> {
    if old.get("equipment") != data.get("equipment") {
        gear(&mut data, registry)?;
    }
    if let Some(value) = data.get("Health") {
        let health = number(value)?.min(20.) as f32;
        data.insert("Health", Tag::Float(health.to_bits()));
    }
    let mut next = ArmorStand::load_java(stand.id, &data, registry)?;
    next.java_nbt.rider = stand.java_nbt.rider;
    next.wobble = stand.wobble;
    next.command_swing = stand.command_swing;
    next.waypoint.revision = stand.waypoint.revision.wrapping_add(u64::from(
        old.get("locator_bar_icon") != data.get("locator_bar_icon"),
    ));
    Ok(next)
}

fn edit_mob(
    mob: &Mob,
    old: &Compound,
    mut data: Compound,
    registry: &RegistrySnapshot,
) -> io::Result<Mob> {
    if old.get("equipment") != data.get("equipment") {
        gear(&mut data, registry)?;
    }
    let maximum = if old.get("attributes") == data.get("attributes") {
        mob.max_health()
    } else {
        Mob::load_attributes(&data)?.max_health(mob.base_health(), &mob.effects)
    };
    let health = data.get("Health").map(number).transpose()?
        .unwrap_or(f64::from(maximum)).clamp(0., f64::from(maximum)) as f32;
    // The saved-mob loader only accepts living records. Death ticking starts
    // from the loaded health once the updated entity is back in its group.
    data.insert("Health", Tag::Float(if health == 0. { maximum } else { health }.to_bits()));
    if data.get("HurtTime").is_none() {
        data.insert("HurtTime", Tag::Short(0));
    }
    if data.get("PersistenceRequired").is_none() {
        data.insert("PersistenceRequired", Tag::Byte(0));
    }
    for field in ["Fire", "Air"] {
        if let Some(value) = data.get(field) {
            data.insert(field, Tag::Short(number(value)? as i16));
        }
    }
    let mut next = Mob::load_resident(mob.id, &data)?;
    next.retain_command_runtime(mob, old, &data);
    next.health = health;
    Ok(next)
}

impl World {
    pub(in crate::play) fn selector_properties(
        &self,
        actor: Candidate,
    ) -> Option<([f32; 2], [f64; 2], crate::auxiliary::EntityTags)> {
        let key = actor.chunk();
        let sim = self.mobs.get()?;
        let same = |id, uuid| actor.id == id && actor.uuid == uuid;
        if ground_entity(actor.kind) {
            let tags = self.ground.get()?.actor_tags(key, actor, None)?;
            let size = if actor.kind == "minecraft:item" {
                0.25
            } else {
                0.5
            };
            return Some(([0.; 2], [size; 2], tags));
        }
        if actor.kind == armor_stands::ID {
            let group = sim.stands.lock().unwrap();
            let stand = group.get(&key)?.iter().find(|s| same(s.id, s.uuid))?;
            let bounds = stand.body();
            return Some((
                stand.pose.rotation,
                [bounds.max[0] - bounds.min[0], bounds.max[1] - bounds.min[1]],
                stand.scoreboard_tags.clone(),
            ));
        }
        if Kind::from_id(actor.kind).is_some() {
            let state = sim.state.lock().unwrap();
            let mob = state
                .by_chunk
                .get(&key)?
                .iter()
                .find(|m| same(m.id, m.uuid))?;
            return Some((
                mob.pose.rotation,
                mob.dimensions(),
                mob.scoreboard_tags.clone(),
            ));
        }
        if objects::vehicle(actor.kind).is_some() {
            let groups = sim.boats.lock().unwrap();
            let boat = groups.get(&key)?.iter().find(|v| same(v.id, v.uuid))?;
            let bounds = boat.body();
            return Some((
                boat.pose.rotation,
                [bounds.max[0] - bounds.min[0], bounds.max[1] - bounds.min[1]],
                boat.scoreboard_tags.clone(),
            ));
        }
        if let Some(group) = sim.shots.lock().unwrap().get(&key)
            && let Some(flight) = group.iter().find(|s| same(s.shot.id, s.shot.uuid))
        {
            return Some((
                flight.shot.pose.rotation,
                [0.25; 2],
                flight.shot.event_data.tags(None),
            ));
        }
        let size = match actor.kind {
            "minecraft:ender_dragon" => [16., 8.],
            "minecraft:end_crystal" => [2.; 2],
            "minecraft:falling_block" | "minecraft:tnt" => [0.98; 2],
            "minecraft:experience_orb" => [0.5; 2],
            "minecraft:evoker_fangs" => [0.5, 0.8],
            _ => [0.25; 2],
        };
        let tags = if actor.kind == "minecraft:ender_dragon" {
            EntityTags::read(&self.dragon.command_record(actor, None).ok()?)
        } else if actor.kind == "minecraft:end_crystal"
            && let Some(fields) = sim.spike_fields(actor).ok()?
        {
            EntityTags::read(&fields)
        } else {
            sim.object_tags.lock().unwrap().get(&actor.uuid).cloned().unwrap_or_default()
        };
        Some(([0.; 2], size, tags))
    }
}

#[test]
fn entity_data_commands_reload_armor_stand_motion_and_keep_uuid() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let server = crate::play::LocalServer::with_settings(
        root.path(), 0, registry, crate::play::PlaySettings::default(),
    )?;
    let world = &server.world;
    let key = ChunkPos::new(0, 0);
    let (view, _) = world.watch(key)?;
    let control = world.live.control(key).unwrap();
    control.post(crate::tick::Action::Pause).unwrap();
    world.call(key, |_| ())?;
    world.call(key, |_| ())?;
    assert!(control.is_frozen());

    server.world_command("summon armor_stand 4.5 100 4.5")?;
    let find_stand = || {
        let mut raw = "@n[type=armor_stand]";
        let selector = Selector::read_entities(&mut raw, true).unwrap();
        let mut actors = Vec::new();
        world.data_candidates(&selector, [4.5, 100., 4.5], &mut actors);
        actors.into_iter().next().unwrap()
    };
    let before = find_stand();
    server.world_command(
        "data merge entity @n[type=armor_stand] {UUID:[I;1,2,3,4],Motion:[0.0d,1.0d,0.0d],Pos:[5.5d,100.0d,4.5d]}",
    )?;
    let after = find_stand();
    assert_eq!(after.id, before.id);
    assert_eq!(after.uuid, before.uuid);
    assert_eq!(after.pos, [5.5, 100., 4.5]);
    let motion = |actor| world.access_data(actor, |data| Ok(data.get("Motion").cloned()));
    assert_eq!(motion(after)?, Some(Tag::List(vec![Tag::Double(0), Tag::Double(1_f64.to_bits()), Tag::Double(0)])));

    server.world_command("data modify entity @n[type=armor_stand] Motion[1] set value 2.0d")?;
    assert_eq!(motion(after)?, Some(Tag::List(vec![Tag::Double(0), Tag::Double(2_f64.to_bits()), Tag::Double(0)])));
    server.world_command("data modify entity @n[type=armor_stand] Motion[1] set value 11.0d")?;
    assert_eq!(motion(after)?, Some(Tag::List(vec![Tag::Double(0); 3])));
    drop(view);
    Ok(())
}

#[test]
fn entity_data_moves_an_armor_stand_between_two_live_region_owners() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let server = crate::play::LocalServer::with_settings(
        root.path(), 0, registry, crate::play::PlaySettings::default(),
    )?;
    let world = &server.world;
    let source = ChunkPos::new(0, 0);
    let destination = ChunkPos::new(128, 0);
    let (_source, _) = world.watch(source)?;
    let (_destination, _) = world.watch(destination)?;
    assert_ne!(world.live.owner(source), world.live.owner(destination));
    server.world_command("summon armor_stand 4.5 100 4.5 {NoGravity:1b}")?;
    let find = || {
        let mut raw = "@e[type=armor_stand]";
        let selector = Selector::read_entities(&mut raw, true).unwrap();
        let mut actors = Vec::new();
        world.data_candidates(&selector, [0.; 3], &mut actors);
        assert_eq!(actors.len(), 1);
        actors[0]
    };
    let previous = find();
    server.world_command(
        "data merge entity @e[type=armor_stand,limit=1] {Pos:[2052.5d,100.0d,4.5d],UUID:[I;1,2,3,4],Tags:[\"moved\"]}",
    )?;
    world.call(destination, |_| ())?;
    let moved = find();
    assert_eq!(moved.chunk(), destination);
    assert_eq!((moved.id, moved.uuid), (previous.id, previous.uuid));
    let tags = world.access_data(moved, |data| Ok(EntityTags::read(data)))?;
    assert_eq!(tags.names(), ["moved"]);
    assert!(world.selector_data(previous).is_err());
    Ok(())
}
