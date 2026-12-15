//! Piglin barter and item collection. Prepare rewards on the owning region
//! and transfer the gold only while both stores are behind the save barrier.
use super::*;
use crate::drops::GroundItem;
use crate::mobs::Target;
use crate::random::RandomSource;

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}
fn reach(mob: &Mob, item: &GroundItem) -> bool {
    let mut r = mob.body(mob.pose.pos);
    for axis in [0, 2] {
        r.min[axis] -= 1.;
        r.max[axis] += 1.;
    }
    r.intersects_entity(&item.bounds())
}

pub(super) struct Pickups {
    groups: HashMap<ChunkPos, Arc<Vec<GroundItem>>>,
    take: Vec<(i32, GroundItem)>,
}

impl Pickups {
    pub(super) fn new(chunks: &Chunks, ground: &ground::Ground, active: bool) -> Self {
        Self {
            groups: if active {
                ground.village_items(chunks)
            } else {
                HashMap::new()
            },
            take: Vec::new(),
        }
    }

    pub(super) fn wanted(
        &mut self,
        mob: &Mob,
        visible: impl Fn([f64; 3]) -> bool,
    ) -> Option<[f64; 3]> {
        if self.groups.is_empty() || !mob.accepts_ingot() {
            return None;
        }
        let cell = mob.pose.chunk();
        let item = (-1..=1)
            .flat_map(|dz| (-1..=1).map(move |dx| ChunkPos::new(cell.x + dx, cell.z + dz)))
            .filter_map(|p| self.groups.get(&p))
            .flat_map(|g| g.iter())
            .filter(|i| {
                i.pickup_delay() == 0
                    && i.item().is_some_and(|s| s.id == "minecraft:gold_ingot")
                    && distance(mob.pose.pos, i.pos()) < 81.
                    && visible(i.pos())
            })
            .min_by(|a, b| {
                distance(mob.pose.pos, a.pos()).total_cmp(&distance(mob.pose.pos, b.pos()))
            })?;
        if reach(mob, item) {
            self.take.push((mob.id, item.clone()));
        }
        Some(item.pos())
    }

    pub(super) fn mouth_item(&mut self, sim: &Simulation, mob: &Mob) -> Option<[f64; 3]> {
        if self.groups.is_empty() {
            return None;
        }
        let cell = mob.pose.chunk();
        let radius = if mob.kind == Kind::Fox { 8. } else { 6. };
        let item = (-1..=1)
            .flat_map(|dz| (-1..=1).map(move |dx| ChunkPos::new(cell.x + dx, cell.z + dz)))
            .filter_map(|p| self.groups.get(&p))
            .flat_map(|g| g.iter())
            .filter(|i| {
                i.pickup_delay() == 0
                    && distance(mob.pose.pos, i.pos()) <= radius * radius
                    && i.item().is_some_and(|s| sim.can_carry(mob, s))
            })
            .min_by(|a, b| {
                distance(mob.pose.pos, a.pos()).total_cmp(&distance(mob.pose.pos, b.pos()))
            })?;
        if reach(mob, item) {
            self.take.push((mob.id, item.clone()));
        }
        Some(item.pos())
    }

    pub(super) fn collect(
        self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        for (id, item) in self.take {
            let Some(stack) = item.item() else { continue };
            let center = item.chunk();
            let mob = {
                let state = sim.state.lock().unwrap();
                (-1..=1)
                    .flat_map(|dz| {
                        (-1..=1).map(move |dx| ChunkPos::new(center.x + dx, center.z + dz))
                    })
                    .filter(|key| chunks.contains_key(key))
                    .filter_map(|key| state.by_chunk.get(&key))
                    .flat_map(|group| group.iter())
                    .find(|m| m.id == id)
                    .cloned()
            };
            let Some(mob) = mob else { continue };
            let key = mob.pose.chunk();
            if matches!(mob.kind, Kind::Fox | Kind::Panda) {
                sim.pick_up_food(chunks, ground, &mob, &item)?;
                continue;
            }
            if !chunks.contains_key(&key)
                || !sim.clock.rules().mob_griefing
                || !mob.accepts_ingot()
                || !reach(&mob, &item)
                || !ground.still_present(&item)
                || !sim.carrier_event(chunks, &mob, &item, false, i32::from(stack.count) - 1)
            {
                continue;
            }
            let mut left = stack.clone();
            left.count -= 1;
            let _save = sim.rewards.read().unwrap();
            let mut state = sim.state.lock().unwrap();
            if let Some(group) = state.by_chunk.get_mut(&key)
                && let Some(mob) = Arc::make_mut(group).iter_mut().find(|m| m.id == id)
                && mob.accepts_ingot()
                && reach(mob, &item)
                && ground.villager_take(&item, id, (left.count > 0).then_some(left))?
            {
                mob.admire_ingot(stack.clone());
            }
        }
        Ok(())
    }
}

impl Simulation {
    pub(super) fn edible(&self, item: &crate::player_data::Item) -> bool {
        self.animal_foods
            .as_ref()
            .and_then(|tables| tables.get(item))
            .is_some_and(|c| c.food)
    }

    fn can_carry(&self, mob: &Mob, item: &crate::player_data::Item) -> bool {
        if mob.health <= 0. || mob.no_ai {
            return false;
        }
        match mob.kind {
            Kind::Fox => mob.mouth.as_deref().is_none_or(|held| {
                mob.fox.as_ref().is_some_and(|f| f.since_food > 0)
                    && self.edible(item)
                    && !self.edible(held)
            }),
            Kind::Panda => {
                !mob.baby()
                    && mob.mouth.is_none()
                    && matches!(item.id.as_str(), "minecraft:bamboo" | "minecraft:cake")
            }
            _ => false,
        }
    }

    fn pick_up_food(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        mob: &Mob,
        item: &GroundItem,
    ) -> io::Result<()> {
        let Some(stack) = item.item() else {
            return Ok(());
        };
        let key = mob.pose.chunk();
        let count = if mob.kind == Kind::Fox {
            1
        } else {
            stack.count
        };
        if !chunks.contains_key(&key)
            || !self.clock.rules().mob_griefing
            || !self.can_carry(mob, stack)
            || !reach(mob, item)
            || !ground.still_present(item)
            || !crate::menu::supported_with_registry(stack, &self.registry)
            || !self.carrier_event(chunks, mob, item, false, i32::from(stack.count - count))
        {
            return Ok(());
        }
        let mut spit = Vec::new();
        if let Some(old) = mob.mouth.as_deref() {
            let (sin, cos) = crate::physics::sin_cos_degrees(mob.pose.rotation[0]);
            let [x, y, z] = mob.pose.pos;
            let at = [x - f64::from(sin), y + 1., z + f64::from(cos)];
            let dest = ChunkPos::new(at[0].floor() as i32 >> 4, at[2].floor() as i32 >> 4);
            if !chunks.contains_key(&dest) {
                return Ok(());
            }
            spit = ground.prepare(chunks, ground::Source::Mob(at), vec![old.clone()])?;
            for drop in &mut spit {
                drop.fox_spit(mob.uuid);
            }
            if spit
                .iter()
                .any(|drop| !self.carrier_event(chunks, mob, drop, true, 0))
            {
                return Ok(());
            }
        }
        let mut left = stack.clone();
        left.count -= count;
        let mut carried = stack.clone();
        carried.count = count;
        let _save = self.rewards.read().unwrap();
        let mut state = self.state.lock().unwrap();
        let Some(group) = state.by_chunk.get_mut(&key) else {
            return Ok(());
        };
        let Some(actual) = Arc::make_mut(group)
            .iter_mut()
            .find(|m| m.id == mob.id && m.uuid == mob.uuid)
        else {
            return Ok(());
        };
        if actual.mouth != mob.mouth
            || !self.can_carry(actual, stack)
            || !reach(actual, item)
            || !ground.villager_take(item, mob.id, (left.count > 0).then_some(left))?
        {
            return Ok(());
        }
        actual.mouth = Some(Box::new(carried));
        actual.mouth_drop = true;
        actual.persistent = true;
        if let Some(fox) = &mut actual.fox {
            fox.since_food = 0;
        }
        drop(state);
        if !spit.is_empty() {
            ground.publish(spit);
            if !mob.silent {
                self.play_sound("minecraft:entity.fox.spit", 6, mob.pose.pos, 1., 1.);
            }
        }
        Ok(())
    }

    pub(in crate::play::world) fn anger_piglins(&self, chunks: &Chunks, actor: i32, opened: bool) {
        if !self.piglins_guard_chests {
            return;
        }
        let players = self.players.mob_targets();
        let Some(player) = players.iter().find(|p| p.id == actor && p.vulnerable) else {
            return;
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let mut bounds = player.body;
        bounds.min = bounds.min.map(|v| v - 16.);
        bounds.max = bounds.max.map(|v| v + 16.);
        let universal = self.clock.rules().universal_anger;
        let snapshots: Vec<_> = {
            let state = self.state.lock().unwrap();
            chunks
                .keys()
                .filter(|cell| owner.owns(**cell))
                .filter_map(|cell| state.by_chunk.get(cell).cloned())
                .collect()
        };
        for mob in snapshots.iter().flat_map(|g| g.iter()).filter(|m| {
            m.kind == Kind::Piglin
                && m.health > 0.
                && !m.no_ai
                && m.brain.prey.is_none()
                && bounds.intersects_entity(&m.body(m.pose.pos))
                && m.nether
                    .as_ref()
                    .is_some_and(|n| n.admiring == 0 && n.flee.is_none() && n.dancing == 0)
        }) {
            let visible = |p: &Target| {
                crate::targeting::clear_path(
                    &self.registry,
                    mob.eyes(),
                    [p.pos[0], p.eye, p.pos[2]],
                    |[x, y, z]| {
                        let chunk = chunks
                            .get(&ChunkPos::new(x >> 4, z >> 4))?
                            .chunk
                            .read()
                            .unwrap();
                        self.registry.block_id(chunk.block(x, y, z)?)
                    },
                ) == Some(true)
            };
            if opened && !visible(player) {
                continue;
            }
            let mut id = actor;
            if universal
                && let Some(t) = players
                    .iter()
                    .filter(|p| p.vulnerable && distance(mob.pose.pos, p.pos) <= 256. && visible(p))
                    .min_by(|a, b| {
                        distance(mob.pose.pos, a.pos).total_cmp(&distance(mob.pose.pos, b.pos))
                    })
            {
                id = t.id;
            }
            let Some((uuid, _)) = self.players.piglin_player(id) else {
                continue;
            };
            let mut state = self.state.lock().unwrap();
            if let Some(group) = state.by_chunk.get_mut(&mob.pose.chunk())
                && let Some(subject) = Arc::make_mut(group).iter_mut().find(|m| m.id == mob.id)
                && let Some(n) = &mut subject.nether
            {
                n.anger = 600;
                n.angry_at = Some(uuid);
            }
        }
    }

    pub(super) fn barter(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        mob: &mut Mob,
        nearest: Option<[f64; 3]>,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<()> {
        let Some(input) = mob.offhand() else {
            return Ok(());
        };
        let key = mob.pose.chunk();
        let Some(cell) = chunks.get(&key).filter(|l| l.editable && !l.copied) else {
            return Ok(());
        };
        let Some(world) = self.gateway_world.get().and_then(|w| w.upgrade()) else {
            return Ok(());
        };
        let mut outcome = world.treasure.piglin_barter(&self.registry)?;
        if let Some(handler) = &self.piglin_barter_events {
            let Some(owner) = self.owner.upgrade().filter(|o| o.owns(key)) else {
                return Ok(());
            };
            let chunk = cell.chunk.read().unwrap().clone();
            outcome = handler(events::PiglinBarterEvent {
                entity: mob.id,
                mob: events::HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                },
                input,
                outcome,
                chunk,
                owner,
            })
            .unwrap_or_default();
        }
        if !outcome.is_empty() {
            let mut target = nearest.unwrap_or_else(|| {
                let mut rng = mob.brain.rng();
                let [x, y, z] = mob.pose.pos;
                let point = [
                    x + f64::from(rng.next_int_inclusive(-4, 4)),
                    y,
                    z + f64::from(rng.next_int_inclusive(-4, 4)),
                ];
                mob.brain.random = rng.state().seed;
                point
            });
            target[1] += 1.;
            let mut hand = mob.eyes();
            hand[1] -= f64::from(0.3f32);
            let mut gifts = ground.prepare(chunks, ground::Source::Mob(hand), outcome)?;
            for item in &mut gifts {
                item.villager_throw(mob.uuid, mob.pose.pos, target);
            }
            gifts.retain(|item| self.carrier_event(chunks, mob, item, true, 0));
            drops.extend(gifts);
        }
        mob.nether.as_mut().unwrap().offhand = None;
        Ok(())
    }
}

impl crate::mobs::Strike {
    /// HoglinBase.throwTarget rotates a normalized horizontal vector by
    /// nextInt(21)-10 *radians*. The vertical roll is independent.
    pub(in crate::play) fn boar_push(
        &self,
        target: [f64; 3],
        resistance: f64,
        knockback: f64,
    ) -> io::Result<[f64; 3]> {
        let power = knockback - resistance;
        if power <= 0. || self.baby_zombie {
            return Ok([0.; 3]);
        }
        let mut x = target[0] - self.pose.pos[0];
        let mut z = target[2] - self.pose.pos[2];
        let len = x.hypot(z);
        if len < 1.0e-4 {
            x = 0.;
            z = 0.;
        } else {
            x /= len;
            z /= len;
        }
        farming::precipitation::with_level_random(|rng| {
            let angle = (rng.next_bounded(21) - 10) as f32;
            let (sin, cos) = crate::physics::sin_cos_radians(angle);
            let scale = power * f64::from(rng.next_float() * 0.5 + 0.2);
            Ok([
                (x * f64::from(cos) + z * f64::from(sin)) * scale,
                power * f64::from(rng.next_float()) * 0.5,
                (z * f64::from(cos) - x * f64::from(sin)) * scale,
            ])
        })
    }
}
