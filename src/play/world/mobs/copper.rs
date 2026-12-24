//! CopperGolemAi and TransportItemsBetweenContainers. Navigation runs
//! with the ordinary mob goals. Tick the actual transport after publishing
//! movement so a failed cross-chunk move cannot repeat an item transfer.
use super::*;
use crate::chunk::statue;
use crate::mobs::CopperGolem;
use crate::player_data::Item;
use crate::random::RandomSource;
use crate::registry::CollisionBox;
use std::sync::atomic::Ordering;

mod chest;
use chest::Target;

type Pos = [i32; 3];
type Changes = HashMap<ChunkPos, (Arc<ChunkData>, Arc<ChunkData>)>;

fn key([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

fn near(mob: &Mob, positions: &[Pos], reach: f64) -> bool {
    let body = mob.body(mob.pose.pos);
    positions.iter().any(|&p| {
        let [x, y, z] = p.map(f64::from);
        let inset = |axis: usize, offset: i32| {
            if positions.iter().any(|q| q[axis] == p[axis] + offset) {
                0.
            } else {
                0.0625
            }
        };
        let range = CollisionBox {
            min: [x + inset(0, -1) - reach, y - 0.5, z + inset(2, -1) - reach],
            max: [
                x + 1. - inset(0, 1) + reach,
                y + 1.375,
                z + 1. - inset(2, 1) + reach,
            ],
        };
        range.intersects_entity(&body)
    })
}

fn visible_chest(sim: &Simulation, chunks: &Chunks, mob: &Mob, at: Pos) -> bool {
    let mut from = mob.pose.pos;
    from[1] += mob.dimensions()[1] * 0.5;
    crate::redstone::DIRECTIONS.into_iter().any(|side| {
        let end = std::array::from_fn(|i| f64::from(at[i]) + 0.5 + f64::from(side[i]) * 0.5);
        crate::targeting::clip_path(&sim.registry, from, end, |p @ [x, y, z]| {
            let data = chunks.get(&key(p))?.chunk.read().unwrap();
            sim.registry.block_id(data.block(x, y, z)?)
        })
        .flatten()
        .is_some_and(|hit| hit.pos == at)
    })
}

fn exchange(
    hand: &mut Option<Item>,
    slots: &mut [Option<Item>],
    registry: &RegistrySnapshot,
) -> io::Result<bool> {
    let Some(held) = hand.as_mut() else {
        for slot in slots {
            if let Some(stack) = slot {
                let mut take = stack.clone();
                take.count = take.count.min(16);
                stack.count -= take.count;
                *hand = Some(take);
                if stack.count == 0 {
                    *slot = None;
                }
                return Ok(true);
            }
        }
        return Ok(false);
    };
    // First empty slot wins even if a matching partial stack is later.
    let max = crate::drops::stack_limit(held, registry)?;
    let old = held.count;
    for slot in slots {
        let Some(stack) = slot else {
            *slot = hand.take();
            return Ok(true);
        };
        if stack.id == held.id && stack.components() == held.components() {
            let n = held.count.min(max.saturating_sub(stack.count));
            stack.count += n;
            held.count -= n;
            if held.count == 0 {
                *hand = None;
                return Ok(true);
            }
        }
    }
    Ok(old != held.count)
}

fn unreachable(copper: &mut CopperGolem, at: Pos) {
    copper.visited.retain(|&p| p != at);
    copper.unreachable.push(at);
    copper.expires = 6000;
    copper.stop();
    if copper.unreachable.len() > 50 {
        copper.reset_search();
        copper.cooldown = 140;
    }
}

impl Simulation {
    pub(super) fn copper_sort(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        live: &TickWorld,
        chunk: ChunkPos,
        id: i32,
    ) -> io::Result<()> {
        if !live.owns(chunk) {
            return Ok(());
        }
        let Some(world) = self.gateway_world.get().and_then(Weak::upgrade) else {
            return Ok(());
        };
        let Some(source) = self.state.lock().unwrap().by_chunk.get(&chunk).cloned() else {
            return Ok(());
        };
        let Some(index) = source.iter().position(|m| m.id == id && m.health > 0.) else {
            return Ok(());
        };
        let mob = &source[index];
        let Some(mut copper) = mob.copper.clone() else {
            return Ok(());
        };
        let mut changes = Changes::new();
        let mut signals = Vec::new();
        self.transport(chunks, &world, mob, &mut copper, &mut changes, &mut signals)?;
        let opened = mob.copper.as_ref().unwrap().lids.is_none() && copper.lids.is_some();
        let stopped = copper.action != 0 || copper.waiting;
        let arrived = mob.copper.as_ref().unwrap().target.is_some() && copper.target.is_none();
        // Both callback sites run on immutable, unconsumed snapshots. Fold
        // the final hand and all changed halves under one checkpoint fence.
        {
            let _save = self.rewards.read().unwrap();
            if changes.iter().any(|(key, (before, _))| {
                chunks.get(key).is_none_or(|c| {
                    c.writing.strong_count() != 0 || !Arc::ptr_eq(&c.chunk.read().unwrap(), before)
                })
            }) {
                return Ok(());
            }
            let mut state = self.state.lock().unwrap();
            let Some(group) = state.by_chunk.get_mut(&chunk) else {
                return Ok(());
            };
            if !Arc::ptr_eq(&source, group) {
                return Ok(());
            }
            drop(source);
            let mob = &mut Arc::make_mut(group)[index];
            mob.copper = Some(copper);
            if stopped || arrived {
                mob.brain.path.clear();
                mob.brain.target = None;
            }
            if stopped {
                mob.pose.motion[0] = 0.;
                mob.pose.motion[2] = 0.;
            }
            for (key, (_, next)) in changes {
                let loaded = chunks.get_mut(&key).unwrap();
                *loaded.chunk.write().unwrap() = next;
                self.dirty.mark(key, loaded);
            }
        }
        for pos in &signals {
            chunks.get_mut(&key(*pos)).unwrap().container_changed(*pos);
        }
        if (opened || !signals.is_empty())
            && let Some(circuit) = self.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            power.flush_container_changes(chunks, ground)?;
        }
        Ok(())
    }

    fn transport(
        &self,
        chunks: &mut Chunks,
        world: &World,
        mob: &Mob,
        copper: &mut CopperGolem,
        changes: &mut Changes,
        signals: &mut Vec<Pos>,
    ) -> io::Result<()> {
        if mob.no_ai
            || mob.leash.is_some()
            || mob.brain.panic > 0
            || mob.hurt_ticks > 0
            || mob.protectors.as_ref().is_some_and(|p| p[0].is_some())
        {
            copper.stop();
            return Ok(());
        }
        if copper.cooldown > 0 {
            copper.cooldown -= 1;
            if copper.cooldown > 0 {
                return Ok(());
            }
        }
        if copper.expires > 0 {
            copper.expires -= 1;
            if copper.expires == 0 {
                copper.visited.clear();
                copper.unreachable.clear();
            }
        }
        let Some(target) = copper
            .target
            .and_then(|pos| Target::resolve(chunks, world, mob, pos))
        else {
            copper.stop();
            if copper.visited.len() < 10
                && let Some(next) = Target::select(self, chunks, world, mob, copper)
            {
                copper.target = Some(next.pos);
                copper.visited.push(next.pos);
                copper.expires = 6000;
            } else {
                copper.reset_search();
                copper.cooldown = 140;
            }
            return Ok(());
        };
        let positions = target.positions();
        if let Some(lids) = &copper.lids {
            if !near(mob, &positions, 2.)
                || lids.len() != positions.len()
                || lids.iter().any(|l| l.load(Ordering::Acquire))
            {
                copper.stop();
                return Ok(());
            }
        } else {
            copper.waiting = near(mob, &positions, 3.)
                && positions.iter().any(|&p| openers::has_viewers(chunks, p));
            if copper.waiting {
                return Ok(());
            }
            let done = mob.brain.path.is_empty() && copper.travel > 0;
            let reached = near(mob, &positions, if done { 1. } else { 0.5 });
            if !reached || !visible_chest(self, chunks, mob, target.pos) {
                copper.travel += 1;
                if (done && copper.travel > 3) || copper.travel > 600 {
                    unreachable(copper, target.pos);
                }
                return Ok(());
            }
            let Some(slots) = target.read(self, chunks, world, signals) else {
                copper.stop();
                return Ok(());
            };
            let accepted = target.accepts(self, chunks, mob, &slots);
            copper.action = match (copper.held.is_some(), accepted) {
                (false, true) => 1,
                (false, false) => 2,
                (true, true) => 3,
                (true, false) => 4,
            };
            copper.lids = Some(openers::open_for_golem(chunks, &self.registry, &positions)?);
        }
        copper.progress += 1;
        if copper.progress == 9 && !mob.silent {
            let sound = match copper.action {
                1 => "minecraft:entity.copper_golem.no_item_get",
                2 => "minecraft:entity.copper_golem.no_item_no_get",
                3 => "minecraft:entity.copper_golem.item_drop",
                _ => "minecraft:entity.copper_golem.item_no_drop",
            };
            self.play_sound(sound, 6, mob.pose.pos, 1., 1.);
        }
        if copper.progress >= 60 {
            copper.stop();
            let Some(mut slots) = target.read(self, chunks, world, signals) else {
                return Ok(());
            };
            let before: Changes = positions
                .iter()
                .map(|&p| {
                    let source = chunks[&key(p)].chunk.read().unwrap().clone();
                    (key(p), (source.clone(), source))
                })
                .collect();
            if target.accepts(self, chunks, mob, &slots) {
                let pickup = copper.held.is_none();
                if exchange(&mut copper.held, &mut slots, &self.registry)? {
                    *changes = before;
                    target.stage(self, &slots, changes)?;
                    signals.extend(positions);
                    if pickup || copper.held.is_none() {
                        copper.reset_search()
                    }
                }
            }
        }
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn reclaim_copper_stack(
        &self,
        view: &View,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
        target: [f64; 3],
    ) -> io::Result<bool> {
        let center = view.center;
        let residents = self.mobs.clone();
        let ground = self.ground.clone();
        self.call(center, move |chunks| {
            let (Some(sim), Some(ground)) = (residents.get(), ground.get()) else {
                return Ok(false);
            };
            let Some((pos, index, mut mob)) = sim.target(chunks, center, entity, eye, reach) else {
                return Ok(false);
            };
            if !sim.gameplay_editable(&chunks[&pos]) {
                return Ok(false);
            }
            let Some(stack) = mob.copper.as_ref().and_then(|copper| copper.held.clone()) else {
                return Ok(false);
            };
            let _guard = sim.rewards.read().unwrap();
            let mut origin = mob.pose.pos;
            origin[1] = mob.eyes()[1] - f64::from(0.3f32);
            let mut drops = ground.prepare(chunks, ground::Source::Mob(origin), vec![stack])?;
            for drop in &mut drops {
                drop.villager_throw(mob.uuid, mob.pose.pos, target);
            }
            if drops.is_empty()
                || !drops
                    .iter()
                    .all(|drop| sim.carrier_event(chunks, &mob, drop, true, 0))
            {
                return Ok(false);
            }
            let copper = mob.copper.as_mut().unwrap();
            copper.held = None;
            copper.reset_search();
            let mut state = sim.state.lock().unwrap();
            let group = Arc::make_mut(state.by_chunk.get_mut(&pos).unwrap());
            group[index] = mob;
            drop(state);
            ground.publish(drops);
            Ok(true)
        })?
    }

    pub(in crate::play) fn use_statue(
        &self,
        view: &View,
        player: &roster::Slot,
        pos @ [x, y, z]: Pos,
        expected: BlockState,
        reanimate: bool,
    ) -> io::Result<bool> {
        let key = key(pos);
        let uuid = player.profile_id;
        if self.copied() && !self.in_place_java()
            || !visible(view.center, key)
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|p| p.applies(pos, uuid))
        {
            return Ok(false);
        }
        let mobs = self.mobs.clone();
        let flow = self.liquid.clone();
        let owner = self.live.clone();
        let actor = player.id;
        self.ground_call(view, Some(player), move |ground, chunks, claim| {
            let Some(sim) = mobs.get() else {
                return claim.respond(false);
            };
            let Some(before) = sim.statue_column(chunks, &owner, pos) else {
                return claim.respond(false);
            };
            if before.block(x, y, z) != Some(&expected)
                || !statue::named(&expected.name().to_string_lossy())
                || reanimate && *expected.name() != statue::ID
            {
                return claim.respond(false);
            }
            let Ok(item) = before.statue_item(pos) else {
                return claim.respond(false);
            };
            let point = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
            let new = if reanimate {
                if expected
                    .property("waterlogged")
                    .is_some_and(|v| *v == "true")
                {
                    BlockState::new("minecraft:water").with_property("level", "0")
                } else {
                    BlockState::new("minecraft:air")
                }
            } else {
                expected.clone().with_property(
                    statue::POSE,
                    statue::POSES[(statue::pose(&expected)? + 1) % statue::POSES.len()],
                )
            };
            let revived = if reanimate {
                let yaw = match expected.property("facing") {
                    Some(facing) if *facing == "west" => 90.,
                    Some(facing) if *facing == "north" => 180.,
                    Some(facing) if *facing == "east" => 270.,
                    _ => 0.,
                };
                let mut golem = sim.spawn_at(
                    Kind::CopperGolem,
                    EntityPose {
                        pos: point,
                        rotation: [yaw, 0.],
                        ..Default::default()
                    },
                    false,
                )?;
                golem.custom_name = item.custom_name();
                Some(golem)
            } else {
                None
            };
            if !sim.allow_statue_change(
                pos,
                &before,
                &expected,
                &new,
                events::EntityChangeSource::Player(uuid),
            ) || revived.as_ref().is_some_and(|mob| {
                !sim.approve_creature(mob, events::CreatureSpawnReason::Reanimate, || {
                    before.clone()
                })
            }) {
                return claim.respond(false);
            }

            let mut after = (*before).clone();
            if reanimate {
                after.remove_statue(pos)?;
            }
            after
                .set_block(x, y, z, new.clone())
                .map_err(io::Error::other)?;
            let mut accepted = false;
            claim.commit(|| {
                let loaded = chunks.get_mut(&key).unwrap();
                if loaded.writing.strong_count() != 0
                    || !Arc::ptr_eq(&loaded.chunk.read().unwrap(), &before)
                {
                    return Ok(false);
                }
                let _save = sim.rewards.read().unwrap();
                let mut state = sim.state.lock().unwrap();
                if let Some(mob) = revived {
                    state.insert(mob);
                }
                loaded.replace(Arc::new(after));
                sim.dirty.mark(key, loaded);
                accepted = true;
                Ok(true)
            })?;
            if !accepted {
                return Ok(());
            }
            if reanimate {
                sim.play_sound("minecraft:entity.copper_golem.spawn", 6, point, 1., 1.);
            } else {
                sim.play_sound(
                    "minecraft:entity.copper_golem_become_statue",
                    4,
                    point,
                    1.,
                    1.,
                );
            }
            sim.publish_statue(chunks, ground, flow.get(), pos, &expected, &new)?;
            if !reanimate
                && let Some(circuit) = sim.circuit.upgrade()
                && let Some(power) = circuit.get()
            {
                power.game_event(
                    chunks,
                    [point[0], point[1] + 0.5, point[2]],
                    "minecraft:block_change",
                    Some(actor),
                );
            }
            Ok(())
        })
    }
}

impl Simulation {
    fn statue_column(
        &self,
        chunks: &Chunks,
        owner: &TickWorld,
        pos: Pos,
    ) -> Option<Arc<ChunkData>> {
        let key = key(pos);
        let loaded = chunks.get(&key)?;
        (owner.owns(key)
            && self.dimension.build_range().contains(&pos[1])
            && self.gameplay_editable(loaded)
            && loaded.writing.strong_count() == 0)
            .then(|| loaded.chunk.read().unwrap().clone())
    }

    fn allow_statue_change(
        &self,
        pos: Pos,
        chunk: &Arc<ChunkData>,
        old: &BlockState,
        new: &BlockState,
        source: events::EntityChangeSource,
    ) -> bool {
        self.entity_change_block_events
            .as_ref()
            .is_none_or(|handler| {
                self.owner.upgrade().is_some_and(|owner| {
                    handler(EntityChangeBlockEvent {
                        source,
                        default_cancelled: false,
                        pos,
                        old: old.clone(),
                        new: new.clone(),
                        chunk: chunk.clone(),
                        owner,
                    })
                })
            })
    }

    fn publish_statue(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        pos: Pos,
        old: &BlockState,
        new: &BlockState,
    ) -> io::Result<()> {
        if let Some(circuit) = self.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            chunks
                .get_mut(&key(pos))
                .unwrap()
                .broadcast(pos, old, new, false);
            let old_id = self.registry.block_id(old);
            power.notify(chunks, ground, pos, old_id)?;
            if (*new.name() == "minecraft:air" || *new.name() == "minecraft:water")
                && let Some(id) = old_id
            {
                power.support_loss(chunks, ground, pos, id)?;
            }
        } else {
            chunks.get_mut(&key(pos)).unwrap().publish(pos, old, new);
        }
        if old.name() != new.name()
            && let Some(flow) = flow
        {
            flow.notify(chunks, ground, pos)?;
        }
        Ok(())
    }

    pub(super) fn copper_weather(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        live: &TickWorld,
        key: ChunkPos,
        id: i32,
    ) -> io::Result<()> {
        if !live.owns(key) {
            return Ok(());
        }
        let (mob, turn) = {
            let mut state = self.state.lock().unwrap();
            let Some(group) = state.by_chunk.get_mut(&key) else {
                return Ok(());
            };
            let Some(mob) = Arc::make_mut(group)
                .iter_mut()
                .find(|m| m.id == id && m.health > 0.)
            else {
                return Ok(());
            };
            let Some(copper) = &mut mob.copper else {
                return Ok(());
            };
            let turn = farming::precipitation::with_level_random(|random| {
                Ok(copper.weather_tick(self.clock.game_time(), random))
            })?;
            (mob.clone(), turn)
        };
        if !turn {
            return Ok(());
        }
        let pos @ [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
        let Some(before) = self.statue_column(chunks, live, pos) else {
            return Ok(());
        };
        let Some(old) = before.block(x, y, z) else {
            return Ok(());
        };
        if !self.registry.is_air(old)
            || !before.bed_space(pos)
            || !farming::precipitation::with_level_random(|random| {
                Ok(random.next_float() <= 0.0058)
            })?
        {
            return Ok(());
        }
        let mut random = mob.brain.rng();
        let pose = statue::POSES[random.next_bounded(statue::POSES.len() as i32) as usize];
        let facing = ["south", "west", "north", "east"]
            [((mob.pose.rotation[0] / 90. + 0.5).floor() as i32 & 3) as usize];
        let new = BlockState::new(statue::OXIDIZED)
            .with_property(statue::POSE, pose)
            .with_property("facing", facing)
            .with_property("waterlogged", "false");
        let approved = self.allow_statue_change(pos, &before, old, &new, powder::source(&mob));
        {
            let mut state = self.state.lock().unwrap();
            if let Some(group) = state.by_chunk.get_mut(&key)
                && let Some(actual) = Arc::make_mut(group)
                    .iter_mut()
                    .find(|m| m.id == mob.id && m.uuid == mob.uuid)
            {
                actual.brain.random = random.state().seed;
            }
        }
        if !approved {
            return Ok(());
        }
        let mut after = (*before).clone();
        after
            .set_block(x, y, z, new.clone())
            .map_err(io::Error::other)?;
        after.place_statue(pos, mob.custom_name.as_deref())?;
        let equipment = mob
            .carried_item()
            .into_iter()
            .chain(mob.saddle.iter())
            .cloned()
            .collect();
        let mut drops = ground.prepare(chunks, ground::Source::Mob(mob.pose.pos), equipment)?;
        {
            let _save = self.rewards.read().unwrap();
            let loaded = chunks.get_mut(&key).unwrap();
            if loaded.writing.strong_count() != 0
                || !Arc::ptr_eq(&loaded.chunk.read().unwrap(), &before)
            {
                return Ok(());
            }
            let mut state = self.state.lock().unwrap();
            let Some(group) = state.by_chunk.get_mut(&key) else {
                return Ok(());
            };
            let Some(index) = group.iter().position(|actual| {
                actual.id == mob.id
                    && actual.uuid == mob.uuid
                    && actual.health > 0.
                    && actual.pose == mob.pose
                    && actual.carried_item() == mob.carried_item()
                    && actual.saddle == mob.saddle
                    && actual.custom_name == mob.custom_name
                    && actual
                        .copper
                        .as_ref()
                        .is_some_and(|c| c.weather == 3 && c.next_weather_age != -2)
            }) else {
                return Ok(());
            };
            Arc::make_mut(group).remove(index);
            if group.is_empty() {
                state.by_chunk.remove(&key);
            }
            loaded.replace(Arc::new(after));
            self.dirty.mark(key, loaded);
        }
        let publication = self.publish_statue(chunks, ground, flow, pos, old, &new);
        drops.retain(|item| self.carrier_event(chunks, &mob, item, true, 0));
        ground.publish(drops);
        if !mob.silent {
            self.play_sound(
                "minecraft:entity.copper_golem_become_statue",
                6,
                mob.pose.pos,
                1.,
                1.,
            );
        }
        if mob.leash.is_some() {
            let mut lead = Vec::new();
            self.death_lead(chunks, ground, &mob, &mut lead)?;
            ground.publish(lead);
        }
        publication
    }
}

/// CopperGolem uses -2 for paused oxidation and -1 to schedule a fresh interval.
pub(super) fn treat(mob: &mut Mob, wax: bool) -> Option<i32> {
    let copper = mob.copper.as_mut()?;
    if wax {
        if copper.next_weather_age == -2 {
            return None;
        }
        copper.next_weather_age = -2;
        return Some(3003);
    }
    let event = if copper.next_weather_age == -2 {
        3004
    } else {
        copper.weather = copper.weather.checked_sub(1)?;
        3005
    };
    copper.next_weather_age = -1;
    Some(event)
}

#[test]
fn copper_golem_wax_pauses_weather_and_axe_unwaxes_before_scraping() -> io::Result<()> {
    let mut mob = Mob::new(1, Kind::CopperGolem, Default::default(), false)?;
    mob.copper.as_mut().unwrap().weather = 3;
    assert_eq!(treat(&mut mob, true), Some(3003));
    assert_eq!(treat(&mut mob, true), None);
    let mut mob = Mob::load(1, &mob.save())?;
    let state = mob.copper.as_mut().unwrap();
    assert!(!state.weather_tick(999999, &mut crate::random::LegacyRandomSource::new(1)));
    assert_eq!(state.next_weather_age, -2);
    assert_eq!(treat(&mut mob, false), Some(3004));
    assert_eq!(mob.copper.as_ref().unwrap().weather, 3);
    for stage in (0..3).rev() {
        assert_eq!(treat(&mut mob, false), Some(3005));
        let state = mob.copper.as_ref().unwrap();
        assert_eq!(state.weather, stage);
        assert_eq!(state.next_weather_age, -1);
    }
    assert_eq!(treat(&mut mob, false), None);
    Ok(())
}
