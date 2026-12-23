//! InventoryCarrier pickup, WorkAtComposter bread and TradeWithVillager gifts.
//! Stage from the actor's post-movement state. Never run a listener under a
//! chunk, reward, entity or ground lock.
use super::*;
use crate::drops::GroundItem;
use crate::player_data::Item;
mod compost;

fn distance_sq(a: Point, b: Point) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn within_reach(mob: &Mob, item: &GroundItem) -> bool {
    let mut bounds = mob.body(mob.pose.pos);
    for i in [0, 2] {
        bounds.min[i] -= 1.;
        bounds.max[i] += 1.;
    }
    bounds.intersects_entity(&item.bounds())
}

#[derive(Default)]
pub(super) struct Meals {
    items: HashMap<ChunkPos, Arc<Vec<GroundItem>>>,
    pending: Vec<(ChunkPos, i32, Action)>,
}

enum Action {
    Firework(u8, u8),
    Ring(Pos),
    Gift(i32, Point),
    Plot(Pos),
    Bread(Pos),
    Share,
    Gather(Box<GroundItem>),
}

impl Meals {
    pub(super) fn new(sim: &Simulation, chunks: &Chunks, ground: &ground::Ground) -> Self {
        if !sim.clock.rules().mob_griefing {
            return Self::default();
        }
        Self {
            items: ground.village_items(chunks),
            pending: Vec::new(),
        }
    }

    fn nearby(&self, cell: ChunkPos) -> impl Iterator<Item = &GroundItem> {
        // Both the four-block walk target and pickup box fit inside 3x3.
        (-1..=1)
            .flat_map(move |dz| (-1..=1).map(move |dx| ChunkPos::new(cell.x + dx, cell.z + dz)))
            .filter_map(|key| self.items.get(&key))
            .flat_map(|group| group.iter())
    }

    pub(super) fn wanted(
        &self,
        now: i64,
        sim: &Simulation,
        block: &Read<'_>,
        mob: &mut Mob,
    ) -> Option<Point> {
        if self.items.is_empty() {
            return None;
        }
        // NearestItemSensor updates at the sensor cadence. GoToWantedItem
        // only walks to a visible item within four blocks.
        if now >= mob.villager.ai.plan().wanted_scan {
            let mut nearest = None;
            let mut limit = 16.;
            for item in self.nearby(mob.pose.chunk()) {
                let d = distance_sq(mob.pose.pos, item.pos());
                if d >= limit || !item.item().is_some_and(|s| mob.villager.wants_item(s)) {
                    continue;
                }
                let mut eyes = item.pos();
                eyes[1] += 0.2125;
                if crate::targeting::clear_path(&sim.registry, mob.eyes(), eyes, |[x, y, z]| {
                    block(x, y, z)
                }) == Some(true)
                {
                    limit = d;
                    nearest = Some(item.id());
                }
            }
            let plan = mob.villager.ai.plan();
            plan.wanted = nearest;
            plan.wanted_scan = now + 20;
        }
        let id = mob.villager.ai.plan().wanted?;
        let item = self.nearby(mob.pose.chunk()).find(|item| item.id() == id)?;
        if within_reach(mob, item)
            || distance_sq(mob.pose.pos, item.pos()) >= 16.
            || !mob.villager.wants_item(item.item()?)
        {
            return None;
        }
        let mut p = item.pos();
        let [x, y, z] = p.map(|v| v.floor() as i32);
        if block(x, y, z)
            .and_then(|id| sim.registry.block_state(id))
            .is_some_and(|s| s.name == "minecraft:farmland")
        {
            p[1] = f64::from(y + 1);
        }
        Some(p)
    }
}

impl Village {
    pub(in crate::play::world::mobs) fn collect_meal(&mut self, mob: &mut Mob) {
        if mob.health <= 0. {
            return;
        }
        let cell = mob.pose.chunk();
        let plan = mob.villager.ai.plan();
        if let Some((color, duration)) = plan.rocket.take() {
            self.meals
                .pending
                .push((cell, mob.id, Action::Firework(color, duration)));
        }
        if let Some(pos) = plan.ring.take() {
            self.meals.pending.push((cell, mob.id, Action::Ring(pos)));
        }
        if let Some((target, pos)) = plan.gift.take() {
            self.meals
                .pending
                .push((cell, mob.id, Action::Gift(target, pos)));
        }
        let activity = plan.activity;
        let free = mob.brain.panic <= 0
            && plan.giving.is_none()
            && !mob.villager.ai.hiding(self.now)
            && mob.villager.ai.plan().pair.is_none()
            && mob.villager.ai.sleeping.is_none()
            && mob.villager.trades.customer().is_none()
            && mob.brain.cart.is_none();
        if free && activity == activity::WORK && mob.villager.profession == farmer::FARMER {
            if let Some(job) = mob.villager.job
                && mob.villager.last_worked == Some(self.now)
            {
                self.meals.pending.push((cell, mob.id, Action::Bread(job)));
            }
            let plan = mob.villager.ai.plan();
            if let Some(plot) = plan.plot
                && self.now > plan.farm_next
                && self.now <= plan.farm_until
                && distance(mob.pose.pos, plot) < 1.
            {
                self.meals.pending.push((cell, mob.id, Action::Plot(plot)));
            }
        } else if free
            && matches!(activity, activity::MEET | activity::IDLE)
            && mob.ticks.wrapping_add(mob.id) % 20 == 0
            && mob.villager.can_share()
        {
            self.meals.pending.push((cell, mob.id, Action::Share));
        }
        if self.meals.items.is_empty() {
            return;
        }
        let mut candidates: Vec<_> = self
            .meals
            .nearby(cell)
            .filter(|item| {
                item.pickup_delay() == 0
                    && within_reach(mob, item)
                    && item.item().is_some_and(|i| mob.villager.wants_item(i))
            })
            .cloned()
            .collect();
        candidates.sort_unstable_by_key(ground::pickup::order);
        for item in candidates {
            self.meals
                .pending
                .push((cell, mob.id, Action::Gather(Box::new(item))));
        }
    }

    pub(in crate::play::world::mobs) fn apply_meals(
        &mut self,
        sim: &Simulation,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        self.meals.items.clear();
        let mut ctx = Context {
            sim,
            live,
            chunks,
            ground,
            flow,
        };
        for (cell, id, action) in self.meals.pending.drain(..) {
            if !ctx.writable(cell) {
                continue;
            }
            let mob = {
                let state = sim.state.lock().unwrap();
                state
                    .by_chunk
                    .get(&cell)
                    .and_then(|group| {
                        group
                            .iter()
                            .find(|m| m.id == id && m.kind == Kind::Villager && m.health > 0.)
                    })
                    .cloned()
            };
            let Some(mob) = mob else { continue };
            match action {
                Action::Gather(item) => ctx.gather(&mob, &item)?,
                _ if mob.villager.ai.sleeping.is_some()
                    || mob.villager.trades.customer().is_some() => {}
                Action::Firework(color, duration) => ctx
                    .sim
                    .celebration_rocket(&mob, ctx.chunks, color, duration)?,
                Action::Ring(pos) => {
                    ctx.sim
                        .ring_from(ctx.chunks, pos, 0, None, None, Some((mob.id, hit(&mob))));
                }
                Action::Gift(id, pos) => ctx.gift(&mob, id, pos)?,
                Action::Plot(pos) => farmer::work(&mut ctx, &mob, pos)?,
                Action::Bread(pos) => ctx.bread(&mob, pos)?,
                Action::Share => ctx.share(&mob)?,
            }
        }
        Ok(())
    }
}

pub(super) struct Context<'a> {
    pub sim: &'a Simulation,
    pub chunks: &'a mut Chunks,
    pub ground: &'a ground::Ground,
    pub flow: Option<&'a liquid::Simulation>,
    live: &'a TickWorld,
}

pub(super) fn hit(mob: &Mob) -> events::HitMob {
    events::HitMob {
        uuid: mob.uuid,
        kind: mob.kind.id(),
        pose: mob.pose,
        health: mob.health,
    }
}

/// Keep item, inventory and crop changes on the same side of a mob/ground
/// checkpoint. The closure revalidates the other half before publishing.
pub(super) fn commit(
    sim: &Simulation,
    mob: &Mob,
    slots: Vec<Option<Item>>,
    publish: impl FnOnce() -> io::Result<bool>,
) -> io::Result<bool> {
    let _guard = sim.rewards.read().unwrap();
    let mut state = sim.state.lock().unwrap();
    let Some(group) = state.by_chunk.get_mut(&mob.pose.chunk()) else {
        return Ok(false);
    };
    let Some(i) = group.iter().position(|m| {
        m.id == mob.id
            && m.uuid == mob.uuid
            && m.health > 0.
            && m.kind == Kind::Villager
            && m.pose.pos == mob.pose.pos
            && m.villager.inventory == mob.villager.inventory
            && m.villager.profession == mob.villager.profession
    }) else {
        return Ok(false);
    };
    if !publish()? {
        return Ok(false);
    }
    if slots != mob.villager.inventory {
        Arc::make_mut(group)[i].villager.inventory = slots;
    }
    Ok(true)
}

impl Context<'_> {
    pub(super) fn writable(&self, cell: ChunkPos) -> bool {
        self.live.owns(cell)
            && self
                .chunks
                .get(&cell)
                .is_some_and(|l| l.editable && !l.copied && l.writing.strong_count() == 0)
    }

    fn approve(&self, mob: &Mob, item: &GroundItem, drop: bool, remaining: i32) -> bool {
        self.sim
            .carrier_event(self.chunks, mob, item, drop, remaining)
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn carrier_event(
        &self,
        loaded: &Chunks,
        mob: &Mob,
        item: &GroundItem,
        drop: bool,
        remaining: i32,
    ) -> bool {
        let Some(handler) = &self.villager_item_events else {
            return true;
        };
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let mut chunks = HashMap::new();
        for cell in [mob.pose.chunk(), item.chunk()] {
            let Some(snapshot) = loaded.get(&cell).filter(|l| {
                owner.owns(cell) && l.editable && !l.copied && l.writing.strong_count() == 0
            }) else {
                return false;
            };
            chunks
                .entry(cell)
                .or_insert_with(|| snapshot.chunk.read().unwrap().clone());
        }
        handler(events::VillagerItemEvent {
            entity: mob.id,
            mob: hit(mob),
            biome: mob.villager.biome,
            profession: mob.villager.profession,
            level: mob.villager.level,
            item: Box::new(item.clone()),
            held: if mob.kind == Kind::Piglin {
                mob.offhand().map(Box::new)
            } else if matches!(mob.kind, Kind::Fox | Kind::Panda | Kind::Dolphin) {
                mob.mouth.clone()
            } else {
                mob.allay.held.clone()
            },
            drop,
            remaining,
            chunks,
            owner,
        })
    }
}

impl Context<'_> {
    fn gather(&self, mob: &Mob, item: &GroundItem) -> io::Result<()> {
        if !self.writable(item.chunk())
            || !self.sim.clock.rules().mob_griefing
            || !within_reach(mob, item)
            || self.sim.villager_item_events.is_some() && !self.ground.still_present(item)
        {
            return Ok(());
        }
        let Some(stack) = item.item().filter(|s| mob.villager.wants_item(s)) else {
            return Ok(());
        };
        let mut slots = mob.villager.inventory.clone();
        let left = Villager::add_food(&mut slots, stack.clone());
        if self.approve(
            mob,
            item,
            false,
            left.as_ref().map_or(0, |s| i32::from(s.count)),
        ) {
            commit(self.sim, mob, slots, || {
                self.ground.villager_take(item, mob.id, left)
            })?;
        }
        Ok(())
    }

    fn bread(&mut self, mob: &Mob, job @ [x, y, z]: Pos) -> io::Result<()> {
        if !self.writable(key(job))
            || mob.villager.job != Some(job)
            || !self.chunks[&key(job)]
                .chunk
                .read()
                .unwrap()
                .block(x, y, z)
                .is_some_and(|s| *s.name() == "minecraft:composter")
        {
            return Ok(());
        }
        let mut baker = mob.villager.clone();
        let overflow = baker.bake_bread()?;
        if baker.inventory != mob.villager.inventory {
            let mut pos = mob.pose.pos;
            pos[1] += 0.5;
            let mut drops = self.ground.prepare(
                self.chunks,
                ground::Source::Mob(pos),
                overflow.into_iter().collect(),
            )?;
            drops.retain(|d| self.approve(mob, d, true, 0));
            if !commit(self.sim, mob, baker.inventory.clone(), || {
                self.ground.publish(drops);
                Ok(true)
            })? {
                return Ok(());
            }
        }
        let mut farmer = mob.clone();
        farmer.villager.inventory = baker.inventory;
        compost::work(self, &mut farmer, job)
    }

    fn throw_items(
        &self,
        mob: &Mob,
        gifts: Vec<Item>,
        target: Point,
    ) -> io::Result<Vec<GroundItem>> {
        let mut hand = mob.pose.pos;
        hand[1] = mob.eyes()[1] - f64::from(0.3f32);
        let mut drops = self
            .ground
            .prepare(self.chunks, ground::Source::Mob(hand), gifts)?;
        for item in &mut drops {
            item.villager_throw(mob.uuid, mob.pose.pos, target);
        }
        drops.retain(|d| self.approve(mob, d, true, 0));
        Ok(drops)
    }

    fn gift(&self, mob: &Mob, id: i32, target: Point) -> io::Result<()> {
        if !self.sim.players.is_hero(id) || self.sim.players.shot_player(id, self.live).is_none() {
            return Ok(());
        }
        let Some(world) = self.sim.gateway_world.get().and_then(|w| w.upgrade()) else {
            return Ok(());
        };
        let gifts =
            world
                .treasure
                .hero_gifts(&self.sim.registry, mob.villager.profession, mob.baby())?;
        if !gifts.is_empty() {
            let drops = self.throw_items(mob, gifts, target)?;
            self.ground.publish(drops);
        }
        Ok(())
    }

    fn share(&self, mob: &Mob) -> io::Result<()> {
        let groups = self.sim.mob_snapshot(mob.pose.chunk());
        let Some(target) = groups
            .iter()
            .flat_map(|g| g.iter())
            .filter(|m| {
                m.kind == Kind::Villager
                    && m.id != mob.id
                    && m.health > 0.
                    && self.writable(m.pose.chunk())
                    && distance_sq(mob.pose.pos, m.pose.pos) <= 5.
                    && crate::targeting::clear_path(
                        &self.sim.registry,
                        mob.eyes(),
                        m.eyes(),
                        |p @ [x, y, z]| {
                            let loaded = self
                                .chunks
                                .get(&key(p))
                                .filter(|l| l.editable && !l.copied)?;
                            self.sim
                                .registry
                                .block_id(loaded.chunk.read().unwrap().block(x, y, z)?)
                        },
                    ) == Some(true)
            })
            .min_by(|a, b| {
                distance_sq(mob.pose.pos, a.pose.pos)
                    .total_cmp(&distance_sq(mob.pose.pos, b.pose.pos))
            })
        else {
            return Ok(());
        };
        let mut donor = mob.villager.clone();
        let gifts = donor.share_food(&target.villager);
        if gifts.is_empty() {
            return Ok(());
        }
        let drops = self.throw_items(mob, gifts, target.pose.pos)?;
        commit(self.sim, mob, donor.inventory, || {
            self.ground.publish(drops);
            Ok(true)
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod fertilizer_tests {
    use super::*;

    #[test]
    fn farmer_spends_bone_meal_on_a_zero_beetroot_roll_and_fires_block_growth() -> io::Result<()> {
        use crate::play::{FireAction, FireReply, PlaySettings};
        use crate::random::RandomSource;
        use farming::precipitation::{WorkerRandom, with_level_random};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let pos @ [x, y, z] = [40, 94, 40];
        let beet = BlockState::new("minecraft:beetroots").with_property("age", "1");
        let proposal = beet.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let events = calls.clone();
        let settings = PlaySettings {
            fire_events: Some(Arc::new(move |event| {
                assert_eq!((event.source, event.pos), (pos, pos));
                assert!(matches!(event.action, FireAction::Grow(state) if state == proposal));
                events.fetch_add(1, Ordering::Relaxed);
                FireReply::Allow
            })),
            entity_change_block_events: Some(Arc::new(|_| {
                panic!("fertilizing used entity-change approval")
            })),
            ..Default::default()
        };
        farming::crops::with_loaded_owner(settings, move |sim, chunks, ground| {
            let cell = key(pos);
            let live = sim.owner.upgrade().unwrap();
            {
                let mut loaded = chunks[&cell].chunk.write().unwrap();
                let chunk = Arc::make_mut(&mut loaded);
                chunk
                    .set_block(x, y - 1, z, BlockState::new("minecraft:farmland"))
                    .map_err(io::Error::other)?;
                chunk
                    .set_block(x, y, z, beet.clone())
                    .map_err(io::Error::other)?;
            }
            let mut mob = sim.spawn(Kind::Villager, [40.5, 94.5, 40.5], false)?;
            mob.villager.profession = farmer::FARMER;
            mob.villager.inventory[0] =
                Some(crate::player_data::Item::new("minecraft:bone_meal", 1)?);
            sim.state.lock().unwrap().insert(mob.clone());
            with_level_random(|rng| {
                while WorkerRandom::from_state(rng.state())
                    .unwrap()
                    .next_int_inclusive(2, 5)
                    != 2
                {
                    rng.next_int_inclusive(2, 5);
                }
                Ok(())
            })?;
            let mut ctx = Context {
                sim,
                live: &live,
                chunks,
                ground,
                flow: None,
            };
            farmer::work(&mut ctx, &mob, pos)?;
            let state = sim.state.lock().unwrap();
            let farmer = state.by_chunk[&cell]
                .iter()
                .find(|current| current.id == mob.id)
                .unwrap();
            assert!(farmer.villager.inventory[0].is_none());
            assert_eq!(
                ctx.chunks[&cell].chunk.read().unwrap().block(x, y, z),
                Some(&beet)
            );
            assert_eq!(calls.load(Ordering::Relaxed), 1);
            Ok(())
        })
    }
}
