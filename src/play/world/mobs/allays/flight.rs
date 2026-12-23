//! NearestItemSensor, GoToWantedItem, StayCloseToTarget and item delivery.
//! Item sensor snapshots are shared among carriers on this owner. Transfers
//! recheck the current mob and the exact ground stack after listener dispatch.
use super::*;
use crate::drops::GroundItem;
use crate::mobs::Target;

type Point = [f64; 3];
type Read<'a> = dyn Fn(i32, i32, i32) -> Option<u32> + 'a;
type Items = HashMap<ChunkPos, Arc<Vec<GroundItem>>>;

fn distance(a: Point, b: Point) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn nearby(items: &Items, at: ChunkPos, radius: i32) -> impl Iterator<Item = &GroundItem> {
    (-radius..=radius)
        .flat_map(move |z| (-radius..=radius).map(move |x| ChunkPos::new(at.x + x, at.z + z)))
        .filter_map(|cell| items.get(&cell))
        .flat_map(|group| group.iter())
}

fn touches(mob: &Mob, item: &GroundItem, range: [f64; 3]) -> bool {
    let mut bounds = mob.body(mob.pose.pos);
    for (i, r) in range.into_iter().enumerate() {
        bounds.min[i] -= r;
        bounds.max[i] += r;
    }
    bounds.intersects_entity(&item.bounds())
}

/// The sample only constrains the item type and potion contents. A partially
/// filled inventory slot additionally requires a stackable component patch.
fn room(sim: &Simulation, mob: &Mob, stack: &Item) -> Option<u8> {
    let sample = mob.allay.held.as_deref()?;
    if sample.id != stack.id
        || sample.components().get("minecraft:potion_contents")
            != stack.components().get("minecraft:potion_contents")
    {
        return None;
    }
    let used = match mob.allay.cargo.as_deref() {
        None => 0,
        Some(old) if old.id == stack.id && old.components() == stack.components() => old.count,
        _ => return None,
    };
    let capacity = crate::drops::stack_limit(stack, &sim.registry).ok()?;
    (used < capacity).then(|| capacity - used)
}

enum Action {
    Throw(Point),
    Pick(Box<GroundItem>),
}

pub(in crate::play::world::mobs) struct Couriers<'a> {
    sim: &'a Simulation,
    live: &'a TickWorld,
    ground: &'a ground::Ground,
    players: &'a [Target],
    block: &'a Read<'a>,
    owners: Option<HashMap<[u8; 16], i32>>,
    items: Option<Items>,
    pending: Vec<(ChunkPos, i32, Action)>,
}

impl<'a> Couriers<'a> {
    pub(in crate::play::world::mobs) fn new(
        sim: &'a Simulation,
        live: &'a TickWorld,
        ground: &'a ground::Ground,
        players: &'a [Target],
        block: &'a Read<'a>,
    ) -> Self {
        Self {
            sim,
            live,
            ground,
            players,
            block,
            owners: None,
            items: None,
            pending: Vec::new(),
        }
    }

    fn listen(&self, mob: &mut Mob) {
        if mob.allay.listener.is_none() {
            return;
        }
        let eyes = mob.eyes();
        let offset = (eyes[1] - mob.pose.pos[1]) as f32;
        let at = mob.pose.pos.map(f64::floor);
        let listener = mob.allay.listener.as_mut().unwrap();
        listener.tick(
            self.sim.clock.game_time(),
            self.sim.dimension,
            |pos @ [x, y, z]| {
                distance(at, pos.map(f64::from)) < 1024. * 1024.
                    && self.live.owns(ChunkPos::new(x >> 4, z >> 4))
                    && (self.block)(x, y, z)
                        .and_then(|id| self.sim.registry.block_state(id))
                        .is_some_and(|s| s.name == crate::redstone::music::NOTE)
            },
            |pos, distance, remaining| {
                self.sim.vibration_particle(
                    pos.map(|n| f64::from(n) + 0.5),
                    distance,
                    eyes,
                    Some((mob.id, offset)),
                    remaining,
                );
            },
        );
        if listener.note.is_none() && listener.liked.is_none() {
            mob.allay.listener = None;
        }
    }

    fn destination(&mut self, mob: &Mob) -> Option<Point> {
        if let Some(at) = mob.allay.listener.as_ref().and_then(|l| l.liked) {
            let mut above = at.pos.map(|n| f64::from(n) + 0.5);
            above[1] += 1.;
            return Some(above);
        }
        let uuid = mob.allay.liked?;
        let map = self
            .owners
            .get_or_insert_with(|| self.sim.players.shot_owners());
        let id = *map.get(&uuid)?;
        let p = self.players.iter().find(|p| p.id == id)?;
        if distance(mob.pose.pos, p.pos) >= 64. * 64.
            || self.sim.players.shot_player(id, self.live) != Some(uuid)
        {
            return None;
        }
        Some([p.pos[0], p.eye, p.pos[2]])
    }

    fn wanted(&mut self, chunks: &Chunks, mob: &mut Mob) -> Option<Point> {
        if mob.allay.held.is_none()
            || !self.sim.clock.rules().mob_griefing
            || mob.allay.pickup_delay != 0
        {
            mob.allay.wanted = None;
            mob.allay.scan = 0;
            return None;
        }
        let items = self
            .items
            .get_or_insert_with(|| self.ground.village_items(chunks));
        let at = mob.pose.chunk();
        mob.allay.scan = mob.allay.scan.saturating_sub(1);
        if mob.allay.scan == 0 {
            mob.allay.scan = 20;
            let mut proposed = None;
            let mut best = 32. * 32.;
            for item in nearby(items, at, 2) {
                let d = distance(mob.pose.pos, item.pos());
                if d >= best
                    || !self.live.owns(item.chunk())
                    || !touches(mob, item, [32., 16., 32.])
                    || item.item().and_then(|s| room(self.sim, mob, s)).is_none()
                {
                    continue;
                }
                let mut eye = item.pos();
                eye[1] += 0.2125;
                if crate::targeting::clear_path(&self.sim.registry, mob.eyes(), eye, |[x, y, z]| {
                    (self.block)(x, y, z)
                }) == Some(true)
                {
                    best = d;
                    proposed = Some(item);
                }
            }
            mob.allay.wanted = if let Some(item) = proposed {
                if let Some(handler) = &self.sim.target_events {
                    let chunk = chunks.get(&at)?.chunk.read().unwrap().clone();
                    let Some(selected) = handler(events::TargetEvent {
                        creaking: [None; 3],
                        source: events::HitMob {
                            kind: mob.kind.id(),
                            pose: mob.pose,
                            uuid: mob.uuid,
                            health: mob.health,
                        },
                        source_id: mob.id,
                        previous: None,
                        previous_mob: None,
                        proposed: Some(item.id()),
                        target_mob: None,
                        target_item: Some(Box::new(item.clone())),
                        reason: crate::mobs::TargetReason::ClosestEntity,
                        chunk,
                        owner: self.sim.owner.upgrade()?,
                    }) else {
                        mob.allay.scan = 0;
                        return None;
                    };
                    selected.filter(|&id| self.ground.plugin_position(id, self.live).is_some())
                } else {
                    Some(item.id())
                }
            } else {
                None
            };
        }
        let id = mob.allay.wanted?;
        if self.sim.target_events.is_some() {
            return self.ground.plugin_position(id, self.live);
        }
        let item = nearby(items, at, 2).find(|item| item.id() == id)?;
        room(self.sim, mob, item.item()?)?;
        (distance(mob.pose.pos, item.pos()) < 32. * 32.).then(|| item.pos())
    }

    pub(in crate::play::world::mobs) fn steer(
        &mut self,
        chunks: &Chunks,
        mob: &mut Mob,
    ) -> ([f32; 2], bool) {
        mob.allay.cooldown = (mob.allay.cooldown - 1).max(0);
        mob.allay.pickup_delay = mob.allay.pickup_delay.saturating_sub(1);
        if mob.ticks % 10 == 0 && mob.health < mob.max_health() {
            self.sim.regain(chunks, mob, 1., "REGEN");
        }
        self.listen(mob);
        let deposit = self.destination(mob);
        let wanted = self.wanted(chunks, mob);
        let mut rng = mob.brain.rng();
        let mut target = None;
        if mob.hurt_ticks == 9 {
            mob.brain.panic = rng.next_int_inclusive(100, 120);
            mob.brain.target = None;
        }
        if mob.allay.dancing
            && (mob.brain.panic > 0
                || mob.ticks % 20 == 0
                    && mob.allay.jukebox.is_none_or(|pos @ [x, y, z]| {
                        distance(mob.pose.pos, pos.map(|v| f64::from(v) + 0.5)) >= 100.
                            || (self.block)(x, y, z)
                                .and_then(|id| self.sim.registry.block_state(id))
                                .is_none_or(|state| state.name != crate::chunk::JUKEBOX)
                    }))
        {
            mob.allay.dancing = false;
            mob.allay.jukebox = None;
        }
        if mob.brain.panic > 0 {
            mob.brain.panic -= 1;
        } else if let Some(dest) = deposit.filter(|_| mob.allay.cargo.is_some()) {
            target = Some((dest, 2.25, 3.));
        } else if let Some(item) = wanted {
            target = Some((item, 1.75, 0.8));
        } else if let Some(dest) = deposit {
            let d = distance(mob.pose.pos, dest);
            mob.allay.following = d > 16. * 16. || mob.allay.following && d > 4. * 4.;
            if mob.allay.following {
                target = Some((dest, 2.25, 4.));
            }
        }
        if target.is_none() {
            if mob
                .brain
                .target
                .is_some_and(|p| distance(mob.pose.pos, p) < 1.)
                || mob.brain.look_ticks <= 0
            {
                mob.brain.target = None;
            }
            mob.brain.look_ticks = mob.brain.look_ticks.saturating_sub(1);
            if mob.brain.look_ticks <= 0 || mob.brain.panic > 0 && mob.brain.target.is_none() {
                mob.brain.look_ticks = rng.next_int_inclusive(30, 60);
                let [x, y, z] = mob.pose.pos;
                let dest = [
                    x + f64::from(rng.next_int_inclusive(-6, 6)),
                    y + f64::from(rng.next_int_inclusive(-3, 3)),
                    z + f64::from(rng.next_int_inclusive(-6, 6)),
                ];
                if crate::targeting::clear_path(
                    &self.sim.registry,
                    mob.eyes(),
                    dest,
                    |[x, y, z]| (self.block)(x, y, z),
                ) == Some(true)
                {
                    mob.brain.target = Some(dest);
                }
            }
            target = mob
                .brain
                .target
                .map(|p| (p, if mob.brain.panic > 0 { 2.5 } else { 1. }, 1.));
        } else {
            mob.brain.target = None;
        }
        let [water, lava] = mob.immersion(&self.sim.registry, self.block);
        let jump = (water > mob.fluid_jump_threshold() || lava > 0.) && rng.next_float() < 0.8;
        mob.brain.random = rng.state().seed;
        let point = target
            .and_then(|(p, speed, r)| (distance(mob.eyes(), p) >= r * r).then_some((p, speed)));
        (mob.fly_to(point), jump)
    }

    pub(in crate::play::world::mobs) fn reached(&mut self, mob: &Mob) {
        let cell = mob.pose.chunk();
        if mob.allay.cargo.is_some()
            && let Some(dest) = self.destination(mob)
            && distance(mob.eyes(), dest) < 9.
        {
            self.pending.push((cell, mob.id, Action::Throw(dest)));
            return;
        }
        if mob.allay.pickup_delay != 0 {
            return;
        }
        let Some(items) = self.items.as_ref() else {
            return;
        };
        let mut candidates: Vec<_> = nearby(items, cell, 1)
            .filter(|i| {
                i.pickup_delay() == 0
                    && touches(mob, i, [1.; 3])
                    && i.item().and_then(|s| room(self.sim, mob, s)).is_some()
            })
            .cloned()
            .collect();
        candidates.sort_unstable_by_key(ground::pickup::order);
        for item in candidates {
            self.pending
                .push((cell, mob.id, Action::Pick(Box::new(item))));
        }
    }

    pub(in crate::play::world::mobs) fn deliver(mut self, chunks: &Chunks) -> io::Result<()> {
        self.items = None;
        for (key, id, action) in std::mem::take(&mut self.pending) {
            if !self.live.owns(key)
                || !chunks
                    .get(&key)
                    .is_some_and(|l| l.editable && !l.copied && l.writing.strong_count() == 0)
            {
                continue;
            }
            let snapshot = {
                let state = self.sim.state.lock().unwrap();
                state
                    .by_chunk
                    .get(&key)
                    .and_then(|group| {
                        group
                            .iter()
                            .find(|m| m.id == id && m.health > 0. && m.kind == Kind::Allay)
                    })
                    .cloned()
            };
            let Some(mob) = snapshot else { continue };
            match action {
                Action::Pick(item) => self.gather(chunks, &mob, &item)?,
                Action::Throw(dest) => self.throw(chunks, &mob, dest)?,
            }
        }
        Ok(())
    }

    fn commit(
        &self,
        old: &Mob,
        next: Option<Box<Item>>,
        throw: bool,
        publish: impl FnOnce() -> io::Result<bool>,
    ) -> io::Result<bool> {
        let _reward = self.sim.rewards.read().unwrap();
        let mut state = self.sim.state.lock().unwrap();
        let Some(group) = state.by_chunk.get_mut(&old.pose.chunk()) else {
            return Ok(false);
        };
        let Some(index) = group.iter().position(|m| {
            m.id == old.id
                && m.uuid == old.uuid
                && m.health > 0.
                && m.allay.held == old.allay.held
                && m.allay.cargo == old.allay.cargo
                && m.allay.liked == old.allay.liked
        }) else {
            return Ok(false);
        };
        if !publish()? {
            return Ok(false);
        }
        let mob = &mut Arc::make_mut(group)[index];
        mob.allay.cargo = next;
        mob.allay.wanted = None;
        mob.allay.scan = 0;
        if throw {
            mob.allay.pickup_delay = 60;
        }
        Ok(true)
    }

    fn gather(&self, chunks: &Chunks, mob: &Mob, item: &GroundItem) -> io::Result<()> {
        if !self.live.owns(item.chunk())
            || !self.sim.clock.rules().mob_griefing
            || mob.allay.pickup_delay != 0
            || !touches(mob, item, [1.; 3])
            || !self.ground.still_present(item)
        {
            return Ok(());
        }
        let Some(stack) = item.item() else {
            return Ok(());
        };
        let Some(room) = room(self.sim, mob, stack) else {
            return Ok(());
        };
        let count = stack.count.min(room);
        let remaining = stack.count - count;
        if !self
            .sim
            .carrier_event(chunks, mob, item, false, i32::from(remaining))
        {
            return Ok(());
        }
        let mut cargo = stack.clone();
        cargo.count = count + mob.allay.cargo.as_ref().map_or(0, |s| s.count);
        let left = (remaining > 0).then(|| {
            let mut left = stack.clone();
            left.count = remaining;
            left
        });
        self.commit(mob, Some(Box::new(cargo)), false, || {
            self.ground.villager_take(item, mob.id, left)
        })?;
        Ok(())
    }

    fn throw(&mut self, chunks: &Chunks, mob: &Mob, dest: Point) -> io::Result<()> {
        let Some(mut stack) = mob.allay.cargo.clone() else {
            return Ok(());
        };
        if self.destination(mob) != Some(dest) || distance(mob.eyes(), dest) >= 9. {
            return Ok(());
        }
        let mut one = (*stack).clone();
        one.count = 1;
        let cake = one.id == "minecraft:cake";
        stack.count -= 1;
        let next = (stack.count > 0).then_some(stack);
        let mut at = mob.eyes();
        at[1] -= f64::from(0.2f32);
        let mut drops = self
            .ground
            .prepare(chunks, ground::Source::Mob(at), vec![one])?;
        for item in &mut drops {
            item.allay_throw(mob.uuid, mob.pose.pos, dest);
        }
        drops.retain(|d| self.sim.carrier_event(chunks, mob, d, true, 0));
        if !self.commit(mob, next, true, || {
            self.ground.publish(drops);
            Ok(true)
        })? {
            return Ok(());
        }
        // The location predicate uses the block below the throw target,
        // including a player target standing over a note block.
        let [x, y, z] = dest.map(|v| v.floor() as i32);
        if cake
            && let Some(player) = mob.allay.liked
            && self.live.owns(ChunkPos::new(x >> 4, z >> 4))
            && chunks
                .get(&ChunkPos::new(x >> 4, z >> 4))
                .is_some_and(|loaded| {
                    loaded
                        .chunk
                        .read()
                        .unwrap()
                        .block(x, y - 1, z)
                        .is_some_and(|state| *state.name() == crate::redstone::music::NOTE)
                })
        {
            self.sim.players.allay_cake(player, mob.pose.pos);
        }
        if self.sim.clock.game_time() % 7 == 0 {
            const PITCHES: [f32; 16] = [
                0.5625, 0.625, 0.75, 0.9375, 1., 1., 1.125, 1.25, 1.5, 1.875, 2., 2.25, 2.5, 3.,
                3.75, 4.,
            ];
            let pitch = farming::precipitation::with_level_random(|rng| {
                Ok((rng.next_double() < 0.9).then(|| PITCHES[rng.next_bounded(16) as usize]))
            })?;
            if let Some(pitch) = pitch {
                self.sim.play_sound(
                    "minecraft:entity.allay.item_thrown",
                    6,
                    mob.pose.pos,
                    1.,
                    pitch,
                );
            }
        }
        Ok(())
    }
}

#[test]
fn allay_item_target_veto_and_replacement_control_pursuit() -> io::Result<()> {
    use crate::play::world::farming::dispense::tests::world;
    use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

    let dir = tempfile::tempdir()?;
    let decision = Arc::new(AtomicI32::new(-1));
    let (world, executor, _, _) = world(
        dir.path(),
        PlaySettings {
            target_events: Some(Arc::new({
                let decision = decision.clone();
                move |event| {
                    assert_eq!(event.source.kind, "minecraft:allay");
                    assert!(matches!(
                        event.reason,
                        crate::mobs::TargetReason::ClosestEntity
                    ));
                    let item = event.target_item.unwrap();
                    assert_eq!(event.proposed, Some(item.id()));
                    assert_eq!(item.item().unwrap().id, "minecraft:stone");
                    match decision.load(Relaxed) {
                        -1 => None,
                        0 => Some(None),
                        id => Some(Some(id)),
                    }
                }
            })),
            ..Default::default()
        },
    )?;
    let (view, _) = world.watch(CENTER)?;
    let (mobs, ground, live) = (world.mobs.clone(), world.ground.clone(), world.live.clone());
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        let ground = ground.get().unwrap();
        let mut drops = ground.prepare(
            chunks,
            ground::Source::Mob([42., 68., 40.]),
            vec![Item::new("stone", 1)?],
        )?;
        let primary = drops[0].id();
        let primary_pos = drops[0].pos();
        drops.extend(ground.prepare(
            chunks,
            ground::Source::Mob([43., 68., 40.]),
            vec![Item::new("emerald", 1)?],
        )?);
        let replacement = drops[1].id();
        let replacement_pos = drops[1].pos();
        let sensed = Arc::new(drops.clone());
        ground.publish(drops);
        let mut mob = Mob::new(
            sim.allocate()?,
            Kind::Allay,
            EntityPose {
                pos: primary_pos,
                ..Default::default()
            },
            false,
        )?;
        // The synthetic registry uses unit collision boxes for its palette.
        // Put the sensed item's eye at the allay's eye for a clear test ray.
        mob.pose.pos[1] += primary_pos[1] + 0.2125 - mob.eyes()[1];
        mob.allay.held = Some(Box::new(Item::new("stone", 1)?));
        let air = sim.registry.default_block_state("minecraft:air").unwrap();
        let block = |_, _, _| Some(air);
        let mut couriers = Couriers::new(sim, &live, ground, &[], &block);
        couriers.items = Some(HashMap::from([(CENTER, sensed)]));
        assert_eq!(couriers.wanted(chunks, &mut mob), None);
        assert_eq!(mob.allay.wanted, None);
        assert_eq!(mob.allay.scan, 0);

        decision.store(replacement, Relaxed);
        assert_eq!(couriers.wanted(chunks, &mut mob), Some(replacement_pos));
        assert_eq!(mob.allay.wanted, Some(replacement));

        decision.store(primary, Relaxed);
        mob.allay.scan = 0;
        assert!(couriers.wanted(chunks, &mut mob).is_some());
        assert_eq!(mob.allay.wanted, Some(primary));

        decision.store(0, Relaxed);
        mob.allay.scan = 0;
        assert_eq!(couriers.wanted(chunks, &mut mob), None);
        assert_eq!(mob.allay.wanted, None);
        Ok(())
    })??;
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
