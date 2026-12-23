use super::*;
use crate::drops::wire;
use crate::drops::{self, GroundItem, Thrower};
use crate::experience::{self, Orb};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use tracking::GroundMovement;
use world::ground::Source;
mod pickup;

#[derive(Default)]
pub(super) struct Tracker {
    spawns: SpawnBudget,
    known: BTreeMap<i32, TrackedItem>,
    known_orbs: BTreeMap<i32, TrackedOrb>,
    filter_velocity: bool,
    strip_lore: bool,
    collector: Option<world::ground::CollectorGuard>,
    last_xp: Option<i64>,
    sequence: u64,
    last_pickup: Option<i64>,
    last_arrow: Option<i64>,
}

struct TrackedItem {
    stack: Item,
    flags: wire::ItemFlags,
    hits: u32,
    movement: GroundMovement,
}

struct TrackedOrb {
    metadata: experience::OrbMetadata,
    hits: u32,
    movement: GroundMovement,
}

impl TrackedOrb {
    fn new(orb: &Orb, filter: bool) -> Self {
        Self {
            metadata: orb.metadata(),
            hits: orb.hits(),
            movement: GroundMovement::new(orb.tracking_pose(), false, filter),
        }
    }

    fn sync(
        &mut self,
        orb: &Orb,
        mut send: impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let metadata = orb.metadata();
        let dirty = self.metadata != metadata;
        self.movement
            .sync(orb.id(), orb.tracking_pose(), dirty, &mut send)?;
        if dirty {
            send(
                drops::SET_ENTITY_DATA,
                &metadata.packet(orb.id(), self.metadata),
            )?;
            self.metadata = metadata;
        }
        // ServerEntity handles markHurt's syncVelocity after dirty data,
        // independently of Canvas filtering ordinary movement updates.
        if self.hits != orb.hits() {
            send(drops::SET_ENTITY_MOTION, &orb.motion_packet())?;
            self.hits = orb.hits();
        }
        Ok(())
    }
}

impl Tracker {
    pub(super) fn shown(&self, id: i32) -> bool {
        self.known.contains_key(&id) || self.known_orbs.contains_key(&id)
    }

    pub(super) fn new(filter_velocity: bool, strip_lore: bool) -> Self {
        Self {
            filter_velocity,
            strip_lore,
            ..Default::default()
        }
    }

    pub(super) fn suspend(&mut self) {
        if let Some(collector) = &mut self.collector {
            collector.update(None);
        }
    }

    pub(super) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &mut Player,
    ) -> io::Result<()> {
        let mut snapshot = session.world.drops(session.tracking_view(), self.sequence);
        let tick = session.slot.tick();
        self.spawns.begin(tick);
        let area = player.pickup_area();
        let active =
            !player.waiting && !player.dead() && player.abilities.mode != GameMode::Spectator;
        self.collector
            .get_or_insert_with(|| session.world.collector(session.slot.id))
            .update(active.then_some(player.pose.pos));
        if active
            && !player.has_transient_items()
            && self.last_pickup != Some(tick)
            && snapshot
                .items
                .values()
                .any(|item| item.pickup_delay() <= 0 && area.touches(&item.bounds()))
        {
            self.last_pickup = Some(tick);
            let before = if let Some(controls) = session.controls {
                let before = player.inventory.clone();
                pickup::collect(session, player, area, &snapshot.items, controls)?;
                before
            } else {
                let next = session.world.pick_up_mode(
                    &session.view,
                    session.slot,
                    area,
                    player.inventory.clone(),
                    player.selected,
                    player.abilities.mode,
                )?;
                std::mem::replace(&mut player.inventory, next)
            };
            let changed = before != player.inventory;
            if changed {
                session.publish(player);
                for (i, old) in before.iter().enumerate() {
                    if old != &player.inventory[i] {
                        if let Some(stack) = &player.inventory[i] {
                            let before = old
                                .as_ref()
                                .filter(|old| old.id == stack.id)
                                .map_or(0, |old| old.count);
                            let n = stack.count.saturating_sub(before);
                            if n > 0 {
                                player.stats.increment(
                                    session,
                                    statistics::PICKED_UP,
                                    &stack.id,
                                    i32::from(n),
                                );
                            }
                        }
                        player.send_slot(session.conn, session.registry, i)?;
                    }
                }
            }
            if changed || session.controls.is_some() {
                snapshot = session.world.drops(session.tracking_view(), self.sequence);
            }
        }
        if active && !player.has_transient_items() && self.last_arrow != Some(tick) {
            self.last_arrow = Some(tick);
            if let Some(next) = session.world.pickup_arrows(
                &session.view,
                session.slot,
                area,
                &player.inventory,
                player.selected,
                player.abilities.mode == GameMode::Creative,
            )? && next != player.inventory
            {
                let before = std::mem::replace(&mut player.inventory, next);
                session.publish(player);
                for (index, old) in before.iter().enumerate() {
                    if old != &player.inventory[index] {
                        player.send_slot(session.conn, session.registry, index)?;
                    }
                }
            }
        }
        let mut gained = false;
        if active
            && player.xp_delay == 0
            && self.last_xp != Some(tick)
            && snapshot.orbs.values().any(|orb| orb.touches_area(area))
        {
            // A fresh award can be in pickup range on its first snapshot.
            // Send the entity before the corresponding collect animation.
            for (&id, orb) in &snapshot.orbs {
                if orb.touches_area(area)
                    && let std::collections::btree_map::Entry::Vacant(entry) =
                        self.known_orbs.entry(id)
                    && self.spawns.take()
                {
                    entry.insert(Self::send_orb(session, orb, self.filter_velocity)?);
                }
            }
            self.last_xp = Some(tick);
            // The food clock may just have decremented the cooldown to
            // zero. Publish that value before the owner asks about pickup.
            if session.player_details {
                session.slot.refresh_details(player.details());
            }
            let id = session.slot.id;
            let controls = session.controls.cloned();
            let publish = session.player_details.then(|| session.slot.detail_publisher());
            let mut inventory = player.inventory.clone();
            let mut random = player.random.clone();
            let selected = player.selected;
            let max_health = player.max_health();
            let vitals = player.life.state;
            let experience = player.experience;
            let sleep_ticks = player.life.sleep_ticks;
            let pickup = session.world.collect_experience(
                &session.view,
                session.slot,
                area,
                session.controls,
                move |orb, delay, messages, registry| {
                    let refresh = |inventory: &crate::menu::Inventory| {
                        if let Some(publish) = &publish {
                            publish(roster::DetailSource {
                                inventory,
                                selected,
                                vitals,
                                max_health,
                                experience,
                                xp_delay: delay,
                                sleep_ticks,
                            });
                        }
                    };
                    let repaired = crate::enchantments::mend_with(
                        &mut inventory,
                        selected,
                        orb.value().max(0),
                        registry,
                        &mut random,
                        |items, slot, repair, cost| {
                            let mut decision = crate::enchantments::MendDecision {
                                repair: Some(repair),
                                item: None,
                            };
                            if let Some(listener) = &controls {
                                refresh(items);
                                let reply = listener(id, PlayerControl::Mend {
                                    orb: Box::new(orb.clone()),
                                    item: items[slot].as_ref().unwrap().clone(),
                                    slot,
                                    repair,
                                    cost,
                                });
                                messages.extend(reply.messages);
                                if let Some(reward) = reply.orb_reward {
                                    orb.set_reward(reward);
                                }
                                decision.repair = (!reply.cancelled).then_some(reply.experience.unwrap_or(repair));
                                decision.item = reply.mend_item;
                            }
                            Ok(decision)
                        },
                    )?;
                    let mut amount = repaired.remaining;
                    if amount > 0 && let Some(listener) = &controls {
                        refresh(&inventory);
                        let reply = listener(id, PlayerControl::ExperienceChange {
                            orb: Box::new(orb.clone()),
                            amount,
                        });
                        messages.extend(reply.messages);
                        if let Some(reward) = reply.orb_reward {
                            orb.set_reward(reward);
                        }
                        amount = if reply.cancelled { 0 } else { reply.experience.unwrap_or(amount) };
                    }
                    Ok((amount, (inventory, random, repaired.changed)))
                },
            )?;
            for message in pickup.messages {
                session.message(&message)?;
            }
            if let Some((inventory, random, changed)) = pickup.after {
                player.xp_delay = pickup.delay;
                player.inventory = inventory;
                player.random = random;
                for &slot in &changed {
                    player.send_slot(session.conn, session.registry, slot)?;
                }
                if !changed.is_empty() {
                    session.refresh(player)?;
                }
                if pickup.points != 0 {
                    if let Some(level) = player.experience.award(pickup.points) {
                        player.level_up_sound(session, level)?;
                    }
                    gained = true;
                }
            }
            snapshot = session.world.drops(session.tracking_view(), self.sequence);
        }
        // Leave pickup collision independent of entity broadcast settings.
        let sent = session.send_distance();
        let misc = session.world.tracking.misc;
        let hidden = session.slot.visibility.hidden_mobs();
        snapshot
            .items
            .retain(|_, item| !hidden.contains(&item.uuid()) && misc.contains(player.pose.pos, item.pos(), sent));
        snapshot
            .orbs
            .retain(|_, orb| !hidden.contains(&orb.uuid()) && misc.contains(player.pose.pos, orb.pos(), sent));
        self.sequence = snapshot.sequence;
        for (item, collector, count) in snapshot.collected {
            let amount = if self.known.contains_key(&item) {
                count
            } else if self.known_orbs.contains_key(&item) {
                1
            } else {
                continue;
            };
            session.conn.send(
                drops::TAKE_ITEM_ENTITY,
                &wire::collect(item, collector, amount),
            )?;
        }
        if gained {
            session
                .conn
                .send(experience::SET_EXPERIENCE, &player.experience.packet())?;
        }
        let removed: Vec<_> = self
            .known_orbs
            .extract_if(.., |id, _| !snapshot.orbs.contains_key(id))
            .map(|(id, _)| id)
            .chain(
                self.known
                    .extract_if(.., |id, _| !snapshot.items.contains_key(id))
                    .map(|(id, _)| id),
            )
            .collect();
        remove_entities(session.conn, &removed)?;
        self.sync_orbs(session, snapshot.orbs)?;
        for (id, item) in snapshot.items {
            let pose = item.tracking_pose();
            let stack = item
                .item()
                .ok_or_else(|| invalid("empty item in ground snapshot"))?;
            let flags = item.item_flags();
            let tracked = match self.known.entry(id) {
                Entry::Vacant(_) if !self.spawns.take() => continue,
                Entry::Vacant(entry) => {
                    session
                        .conn
                        .send(drops::ADD_ENTITY, &item.spawn_packet(session.registry)?)?;
                    session.conn.send(
                        drops::SET_ENTITY_DATA,
                        &item.metadata_packet_filtered(session.registry, self.strip_lore)?,
                    )?;
                    entry.insert(TrackedItem {
                        stack: stack.clone(),
                        flags,
                        hits: item.hits,
                        movement: GroundMovement::new(pose, true, self.filter_velocity),
                    })
                }
                Entry::Occupied(entry) => entry.into_mut(),
            };
            let changed = tracked.stack != *stack;
            let dirty = changed || flags != tracked.flags;
            tracked
                .movement
                .sync(id, pose, dirty, |kind, body| session.conn.send(kind, body))?;
            if dirty {
                session.conn.send(
                    drops::SET_ENTITY_DATA,
                    &item.metadata_changes(
                        session.registry,
                        self.strip_lore,
                        tracked.flags,
                        changed,
                    )?,
                )?;
                if changed {
                    tracked.stack.clone_from(stack);
                }
                tracked.flags = flags;
            }
            if tracked.hits != item.hits {
                session
                    .conn
                    .send(drops::SET_ENTITY_MOTION, &item.motion_packet())?;
                tracked.hits = item.hits;
            }
        }
        Ok(())
    }

    fn send_orb(session: &mut Session<'_>, orb: &Orb, filter: bool) -> io::Result<TrackedOrb> {
        session
            .conn
            .send(drops::ADD_ENTITY, &orb.spawn_packet(session.registry)?)?;
        session
            .conn
            .send(drops::SET_ENTITY_DATA, &orb.metadata_packet())?;
        let mut tracked = TrackedOrb::new(orb, filter);
        tracked.sync(orb, |kind, body| session.conn.send(kind, body))?;
        Ok(tracked)
    }

    fn sync_orbs(&mut self, session: &mut Session<'_>, orbs: BTreeMap<i32, Orb>) -> io::Result<()> {
        for (id, orb) in orbs {
            match self.known_orbs.entry(id) {
                Entry::Vacant(_) if !self.spawns.take() => continue,
                Entry::Vacant(entry) => {
                    entry.insert(Self::send_orb(session, &orb, self.filter_velocity)?);
                }
                Entry::Occupied(entry) => {
                    entry
                        .into_mut()
                        .sync(&orb, |kind, body| session.conn.send(kind, body))?;
                }
            }
        }
        Ok(())
    }
}

impl Player {
    pub(super) fn thrower(&self, session: &Session<'_>) -> Thrower {
        Thrower {
            uuid: session.slot.profile_id,
            pos: self.pose.pos,
            rotation: self.pose.rotation,
            eye_height: self.geometry().eye(),
        }
    }

    pub(super) fn throw_items(&self, session: &Session<'_>, stacks: Vec<Item>) -> io::Result<()> {
        let source = Source::Player(self.thrower(session));
        session
            .world
            .drop_stacks(&session.view, Some(session.slot), source, stacks)
    }

    pub(super) fn prepare_menu_drops<'a>(
        &self,
        session: &Session<'a>,
        stacks: Vec<Item>,
    ) -> io::Result<world::ground::PreparedMenuDrops<'a>> {
        session
            .world
            .prepare_menu_drops(&session.view, session.slot, self.thrower(session), stacks)
    }

    pub(super) fn throw_selected(
        &mut self,
        session: &mut Session<'_>,
        whole: bool,
    ) -> io::Result<()> {
        if self.waiting || self.abilities.mode == GameMode::Spectator {
            return Ok(());
        }
        if !whole {
            let now = Instant::now();
            if self
                .drop_window
                .is_none_or(|(start, _)| now.duration_since(start) >= session.world.drop_window)
            {
                self.drop_window = Some((now, 1));
            } else if let Some((_, count)) = &mut self.drop_window {
                if *count >= 20 {
                    session
                        .packet_diagnostics
                        .rejected(PacketOutcome::Resync, "items dropped too quickly");
                    return self.force_held_slot(session, self.selected);
                }
                *count += 1;
            }
        }
        let Some(mut stack) = self.inventory[self.selected].clone() else {
            return Ok(());
        };
        let previous = stack.count;
        if !whole {
            stack.count = 1;
        }
        if let Some(controls) = session.controls {
            return self.controlled_throw(session, controls, stack, previous);
        }
        let (key, n) = (stack.id.clone(), i32::from(stack.count));
        self.throw_items(session, vec![stack])?;
        self.stats.increment(session, statistics::DROPPED, &key, n);
        self.stats.custom(session, "minecraft:drop", 1);
        if whole || previous == 1 {
            self.inventory[self.selected] = None
        } else {
            self.inventory[self.selected].as_mut().unwrap().count -= 1
        }
        self.send_slot(session.conn, session.registry, self.selected)
    }

    fn controlled_throw(
        &mut self,
        session: &mut Session<'_>,
        controls: &PlayerControls,
        stack: Item,
        previous: u8,
    ) -> io::Result<()> {
        // ServerPlayer.drop removes from the selected hand before dispatch.
        // Publish this preview but retain the old inventory for rollback.
        let mut next = self.inventory.clone();
        if previous == stack.count {
            next[self.selected] = None;
        } else {
            next[self.selected].as_mut().unwrap().count -= stack.count;
        }
        if session.player_details {
            session.slot.refresh_details(roster::DetailSource {
                inventory: &next,
                ..self.details()
            });
        }
        let (key, n) = (stack.id.clone(), i32::from(stack.count));
        let result = session.world.throw_controlled(
            &session.view,
            session.slot,
            self.thrower(session),
            stack,
            controls,
        );
        let reply = match result {
            Ok(reply) => reply,
            Err(err) => {
                session.publish(self);
                return Err(err);
            }
        };
        if !reply.cancelled {
            self.stats.increment(session, statistics::DROPPED, &key, n);
            self.stats.custom(session, "minecraft:drop", 1);
        }
        if reply.cancelled {
            match reply.ground_item {
                Some(item) if next[self.selected].is_none() => next[self.selected] = Some(item),
                Some(item) => {
                    if drops::give(&item, &mut next, self.selected, session.registry)? != 0 {
                        next.clone_from(&self.inventory);
                    }
                }
                None => next.clone_from(&self.inventory),
            }
        }
        let before = std::mem::replace(&mut self.inventory, next);
        session.publish(self);
        for message in reply.messages {
            session.message(&message)?;
        }
        for (index, old) in before.iter().enumerate() {
            if index == self.selected || *old != self.inventory[index] {
                self.send_slot(session.conn, session.registry, index)?;
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn orb_flames_and_hurt_motion_are_per_viewer() -> io::Result<()> {
    use crate::nbt::Tag;
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
    use drops::{ENTITY_POSITION_SYNC, SET_ENTITY_DATA, SET_ENTITY_MOTION};

    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let mut saved = Orb::new(300, [9; 16], 7, [0.5, 64.1, 0.5], [0.; 3])?.to_nbt()?;
    saved.insert("NoGravity", Tag::Byte(1));
    let mut orb = Orb::from_nbt(300, &saved)?;
    let tick = |orb: &mut Orb, name: &str| -> io::Result<()> {
        let block = registry.default_block_state(name).unwrap();
        let result = orb.tick(&Default::default(), &registry, &[], |x, y, z| {
            ([x, y, z] == [0, 64, 0]).then_some(block)
        })?;
        assert!(!result.removed);
        Ok(())
    };
    let sample = |viewer: &mut TrackedOrb, orb: &Orb| {
        let mut sent = Vec::new();
        viewer
            .sync(orb, |kind, body| {
                sent.push((kind, body.to_vec()));
                Ok(())
            })
            .unwrap();
        sent
    };
    let mut first = TrackedOrb::new(&orb, true);
    assert_eq!(orb.metadata_packet(), [172, 2, 5, 8, 1, 8, 1, 7, 255]);
    assert_eq!(
        sample(&mut first, &orb),
        [(ENTITY_POSITION_SYNC, orb.position_packet())]
    );
    tick(&mut orb, "minecraft:fire")?;
    assert_eq!(
        sample(&mut first, &orb),
        [(SET_ENTITY_MOTION, orb.motion_packet())]
    );
    tick(&mut orb, "minecraft:fire")?;
    assert_eq!(
        sample(&mut first, &orb),
        [
            (SET_ENTITY_DATA, vec![172, 2, 0, 0, 1, 255]),
            (SET_ENTITY_MOTION, orb.motion_packet()),
        ]
    );
    assert!(sample(&mut first, &orb).is_empty());

    let mut late = TrackedOrb::new(&orb, true);
    assert_eq!(
        orb.metadata_packet(),
        [172, 2, 0, 0, 1, 5, 8, 1, 8, 1, 7, 255]
    );
    assert_eq!(
        sample(&mut late, &orb),
        [(ENTITY_POSITION_SYNC, orb.position_packet())]
    );
    tick(&mut orb, "minecraft:water")?;
    for viewer in [&mut first, &mut late] {
        assert_eq!(
            sample(viewer, &orb),
            [(SET_ENTITY_MOTION, orb.motion_packet())]
        );
    }
    tick(&mut orb, "minecraft:air")?;
    for viewer in [&mut first, &mut late] {
        assert_eq!(
            sample(viewer, &orb),
            [(SET_ENTITY_DATA, vec![172, 2, 0, 0, 0, 255])]
        );
        assert!(sample(viewer, &orb).is_empty());
    }
    Ok(())
}
