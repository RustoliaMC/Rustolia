//! EntityDataAccessor. Resolve an identity from resident snapshots, then
//! retrieve its current data and apply supported changes on its tick owner.
//! UUID, runtime relationships and transient simulation state survive edits.
use super::*;
use crate::commands::data::{Candidate, Selector};
use crate::play::roster::Slot;

const MISSING: &str = "No entity was found";
const UNSUPPORTED: &str = "Unsupported entity data change";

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

    pub(in crate::play) fn access_data<R: Send + 'static>(
        &self,
        target: Candidate,
        edit: impl FnOnce(&mut Compound) -> io::Result<R> + Send + 'static,
    ) -> io::Result<R> {
        let key = target.chunk();
        let live = self.live.clone();
        let copied = self.staged_copy();
        let sim = self.mobs.clone();
        let ground = self.ground.clone();
        Slot::on_region(&self.live, key, move || {
            if !live.owns(key)
                || !live
                    .chunk_state(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                return Err(invalid(MISSING));
            }
            let sim = sim.get().ok_or_else(|| invalid(MISSING))?;
            let ground = ground.get();
            let mut old = sim.fields(key, target, ground)?;
            // NbtPredicate.getEntityTagToCompare uses saveWithoutId.
            old.remove("id");
            old.remove("Rustolia.Ownerless");
            let mut data = old.clone();
            let feedback = edit(&mut data)?;
            if data != old {
                if copied {
                    return Err(invalid("Cannot modify copied entity data"));
                }
                // EntityDataAccessor restores the original identity after loading.
                if let Some(uuid) = old.get("UUID") {
                    data.insert("UUID", uuid.clone());
                }
                let _guard = sim.rewards.read().unwrap();
                sim.apply_data(key, target, ground, &old, data)?;
            }
            Ok(feedback)
        })?
    }
}

// The two serialized records must differ only in fields the receiving
// entity can actually apply. A failed multi-key edit publishes nothing.
fn editable(previous: &Compound, data: &Compound, keys: &[&str]) -> io::Result<()> {
    for (key, _) in previous.iter().chain(data.iter()) {
        if previous.get_utf16(key.as_utf16()) != data.get_utf16(key.as_utf16())
            && !keys.iter().any(|k| *key == *k)
        {
            return Err(invalid(UNSUPPORTED));
        }
    }
    Ok(())
}

fn subset(data: &Compound, keys: &[&str]) -> Compound {
    keys.iter()
        .filter_map(|k| data.get(k).map(|v| (*k, v.clone())))
        .collect()
}

const STAND_FIELDS: &[&str] = &[
    "locator_bar_icon",
    "Tags",
    "Silent",
    "NoGravity",
    "Glowing",
    "Invulnerable",
    "CustomName",
    "CustomNameVisible",
    "Invisible",
    "Health",
    "Fire",
    "Small",
    "Marker",
    "ShowArms",
    "DisabledSlots",
    "NoBasePlate",
    "Pose",
    "equipment",
];
const VEHICLE_FIELDS: &[&str] = &[
    "Tags",
    "CustomName",
    "CustomNameVisible",
    "Fire",
    "fuse",
    "explosion_power",
    "explosion_speed_factor",
    "FlippedRotation",
    "DisplayState",
    "DisplayOffset",
    "leash",
    "Enabled",
    "Fuel",
    "PushX",
    "PushZ",
    "Items",
];

impl Simulation {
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
            Ok(mob.ok_or_else(|| invalid(MISSING))?.save())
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
            flight.shot.save(flight.shooter)
        }
    }

    fn apply_data(
        &self,
        key: ChunkPos,
        t: Candidate,
        ground: Option<&ground::Ground>,
        old: &Compound,
        mut data: Compound,
    ) -> io::Result<()> {
        let same = |id, uuid| id == t.id && uuid == t.uuid;
        if ground_entity(t.kind) && editable(old, &data, &["Tags"]).is_ok() {
            let Some(tags) = ground.and_then(|g| {
                g.actor_tags(key, t, Some(crate::auxiliary::EntityTags::read(&data)))
            }) else {
                return Err(invalid(MISSING));
            };
            drop(tags);
            return Ok(());
        }
        if t.kind == "minecraft:item" {
            editable(old, &data, &["Item", "PickupDelay", "Age", "Tags"])?;
            let tags = crate::auxiliary::EntityTags::read(&data);
            let Some(Tag::Compound(raw)) = data.remove("Item") else {
                return Err(invalid("Invalid item stack"));
            };
            let stack = objects::item(raw, &self.registry)?;
            let counter = |name| -> io::Result<i16> {
                let n = data.get(name).map(number).transpose()?.unwrap_or(0.);
                if n.fract() != 0. || n < i16::MIN as f64 || n > i16::MAX as f64 {
                    return Err(invalid("Invalid item counter"));
                }
                Ok(n as i16)
            };
            let age = counter("Age")?;
            let delay = counter("PickupDelay")?;
            if delay < 0 {
                return Err(invalid("Invalid pickup delay"));
            }
            return ground
                .ok_or_else(|| invalid(MISSING))?
                .data_item(key, t, |item| {
                    item.replace_stack(Some(stack), &self.registry)?;
                    item.scoreboard_tags = tags;
                    item.set_age(i32::from(age));
                    item.set_pickup_delay(delay);
                    Ok(())
                });
        }
        if t.kind == armor_stands::ID {
            editable(old, &data, STAND_FIELDS)?;
            let mut fields = subset(&data, STAND_FIELDS);
            gear(&mut fields, &self.registry)?;
            let mut list = self.stands.lock().unwrap();
            let stand = list
                .get_mut(&key)
                .and_then(|g| g.iter_mut().find(|s| same(s.id, s.uuid)))
                .ok_or_else(|| invalid(MISSING))?;
            let mut next = stand.clone();
            self.load_stand(&mut next, fields)?;
            next.waypoint.revision = stand.waypoint.revision.wrapping_add(u64::from(
                old.get("locator_bar_icon") != data.get("locator_bar_icon"),
            ));
            *stand = next;
            return Ok(());
        }
        if objects::vehicle(t.kind).is_some() {
            let mut vehicle_fields = VEHICLE_FIELDS.to_vec();
            match t.kind {
                Boat::COMMAND_CART => {
                    vehicle_fields.extend_from_slice(boats::command_cart::COMMAND_FIELDS)
                }
                Boat::SPAWNER_CART => vehicle_fields.extend(boats::spawner_cart::spawner_fields()),
                _ => (),
            }
            editable(old, &data, &vehicle_fields)?;
            let mut list = self.boats.lock().unwrap();
            let boat = list
                .get_mut(&key)
                .and_then(|g| g.iter_mut().find(|b| same(b.id, b.uuid)))
                .ok_or_else(|| invalid(MISSING))?;
            if editable(old, &data, &["Tags"]).is_ok() {
                boat.scoreboard_tags = crate::auxiliary::EntityTags::read(&data);
                return Ok(());
            }
            if boat.loot.is_some() {
                return Err(invalid(UNSUPPORTED));
            }
            let mut next = boat.clone();
            objects::load_vehicle(self, &mut next, subset(&data, &vehicle_fields))?;
            *boat = next;
            return Ok(());
        }
        if Kind::from_id(t.kind).is_none() {
            editable(old, &data, &["Tags"])?;
            let mut groups = self.shots.lock().unwrap();
            let flights = groups.get_mut(&key).ok_or_else(|| invalid(MISSING))?;
            let i = flights
                .iter()
                .position(|f| same(f.shot.id, f.shot.uuid) && f.shot.hit.is_none())
                .ok_or_else(|| invalid(MISSING))?;
            Arc::make_mut(flights)[i].shot.scoreboard_tags =
                crate::auxiliary::EntityTags::read(&data);
            return Ok(());
        }
        let mut state = self.state.lock().unwrap();
        let list = state
            .by_chunk
            .get_mut(&key)
            .ok_or_else(|| invalid(MISSING))?;
        let index = list
            .iter()
            .position(|m| same(m.id, m.uuid) && m.health > 0. && m.kind.id() == t.kind)
            .ok_or_else(|| invalid(MISSING))?;
        let next = edit_mob(&list[index], old, data, &self.registry)?;
        let transmitter = next.attributes.has(crate::attributes::Key::Transmit);
        Arc::make_mut(list)[index] = next;
        state.waypoints.changed(transmitter);
        Ok(())
    }
}

// Validate against the regular entity loader, then copy just the supported
// persistent properties. Replacing the entire Mob here would lose riders,
// reset AI clocks and reissue transient sounds and particles to observers.
fn edit_mob(
    mob: &Mob,
    old: &Compound,
    mut data: Compound,
    registry: &RegistrySnapshot,
) -> io::Result<Mob> {
    editable(
        old,
        &data,
        &[
            "Tags",
            "NoAI",
            "Silent",
            "Invulnerable",
            "NoGravity",
            "Glowing",
            "PersistenceRequired",
            "CustomName",
            "CustomNameVisible",
            "Johnny",
            "LastPoseTick",
            "locator_bar_icon",
            "attributes",
            "Health",
            "Fire",
            "Air",
            "PortalCooldown",
            "TicksFrozen",
            "Age",
            "ForcedAge",
            "AgeLocked",
            "IsBaby",
            "Color",
            "Sheared",
            "sheared",
            "powered",
            "ignited",
            "equipment",
            "LeftHanded",
        ],
    )?;
    let gear_change = old.get("equipment") != data.get("equipment")
        || old.get("LeftHanded") != data.get("LeftHanded");
    if gear_change {
        if !mob.kind.rolls_gear() {
            return Err(invalid(UNSUPPORTED));
        }
        gear(&mut data, registry)?;
    }
    let maximum = if old.get("attributes") != data.get("attributes") {
        if mob.kind.horse_family() || mob.kind == Kind::Shulker {
            return Err(invalid(UNSUPPORTED));
        }
        let mut attributes = crate::attributes::Attributes::load(&data, false)?;
        // Retain a reset value so the old modifier is removed on each
        // paired client even when the entire record disappeared.
        for key in mob.attributes.keys() {
            if !attributes.has(key) {
                attributes.set(
                    key,
                    mob.native_attribute(key)
                        .ok_or_else(|| invalid(UNSUPPORTED))?
                        .base,
                );
            }
        }
        attributes.save(&mut data);
        attributes.max_health(mob.base_health(), &mob.effects)
    } else {
        mob.max_health()
    };
    if let Some(value) = data.get("Health") {
        let n = number(value)?.min(f64::from(maximum)) as f32;
        if n <= 0. {
            return Err(invalid("Health must be positive"));
        }
        data.insert("Health", Tag::Float(n.to_bits()));
    }
    for field in ["Fire", "Air"] {
        if let Some(value) = data.get(field) {
            let n = number(value)?;
            data.insert(field, Tag::Short(n as i16));
        }
    }
    if data.get("PersistenceRequired").is_none() {
        data.insert("PersistenceRequired", Tag::Byte(0));
    }
    data.insert("id", Tag::String(mob.kind.id().into()));
    let loaded = Mob::load(mob.id, &data)?;
    let mut next = mob.clone();
    if next.custom_name != loaded.custom_name {
        next.name_revision = next.name_revision.wrapping_add(1);
        next.custom_name = loaded.custom_name;
    }
    if next.no_ai != loaded.no_ai {
        next.no_ai = loaded.no_ai;
        next.brain.path.clear();
        next.brain.target = None;
    }
    next.health = loaded.health;
    next.waypoint = loaded.waypoint;
    next.waypoint.revision = mob.waypoint.revision.wrapping_add(u64::from(
        old.get("locator_bar_icon") != data.get("locator_bar_icon"),
    ));
    next.attributes = loaded.attributes;
    next.attributes.cap_absorption(&mut next.effects);
    next.fire_ticks = loaded.fire_ticks;
    next.air = loaded.air;
    next.portal_cooldown = loaded.portal_cooldown;
    next.frozen = loaded.frozen;
    next.name_visible = loaded.name_visible;
    next.no_gravity = loaded.no_gravity;
    next.silent = loaded.silent;
    next.invulnerable = loaded.invulnerable;
    next.glowing_tag = loaded.glowing_tag;
    next.scoreboard_tags = loaded.scoreboard_tags;
    next.persistent = loaded.persistent;
    next.brain.johnny = loaded.brain.johnny;
    next.camel.last_pose_tick = loaded.camel.last_pose_tick;
    if !next.brain.johnny
        && let Some(prey) = next.brain.johnny_prey.take()
        && next.brain.prey == Some(prey)
    {
        next.brain.prey = None;
        next.brain.target = None;
        next.brain.pursuing = false;
        next.brain.path.clear();
    }
    next.age = loaded.age;
    next.forced_age = loaded.forced_age;
    next.age_locked = loaded.age_locked;
    next.baby_zombie = loaded.baby_zombie;
    next.wool_color = loaded.wool_color;
    next.sheared = loaded.sheared;
    next.ignited = loaded.ignited;
    next.powered = loaded.powered;
    if gear_change {
        next.gear = loaded.gear;
    }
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
                flight.shot.scoreboard_tags.clone(),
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
        Some(([0.; 2], size, Default::default()))
    }
}
