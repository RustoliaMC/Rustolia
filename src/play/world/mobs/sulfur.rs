//! Gas reaches living eyes above source water. The upward plume also
//! moves vehicles, falling blocks and primed TNT. Passengers travel
//! with their vehicle.
use super::super::circuit::sulfur::Exposure;
use super::*;
use crate::play::game::command::mailbox::harm::Hit as ContactHit;
use crate::play::{HitMob, PlateEntity};
use crate::player_data::Item;
use crate::random::RandomSource;

struct CubeVehicle {
    pose: EntityPose,
    height: f64,
    controlled_by_player: bool,
}

impl CubeVehicle {
    fn mob(mob: &Mob, player: i32) -> Self {
        let controls = if mob.kind.equine() || mob.kind.nautilus() {
            mob.saddle.is_some()
        } else {
            mob.brain.controlled
        };
        Self {
            pose: mob.pose,
            height: mob.dimensions()[1],
            controlled_by_player: controls && mob.passenger() == Some(player),
        }
    }
}

impl Simulation {
    pub(in crate::play::world) fn sulfur_hit_source(
        &self,
        attacker: i32,
    ) -> Option<crate::mobs::sulfur::SulfurHitSource> {
        use crate::mobs::sulfur::SulfurHitSource;

        if let Some(player) = self.players.state(attacker) {
            let feet = player.location.pos;
            let eye = [feet[0], feet[1] + player.eye_height, feet[2]];
            return Some(SulfurHitSource::new(feet, eye, player.location.rotation));
        }
        let state = self.state.try_lock().ok()?;
        let mob = state
            .by_chunk
            .values()
            .flat_map(|group| group.iter())
            .find(|mob| mob.id == attacker && mob.health > 0.)?;
        Some(SulfurHitSource::new(
            mob.pose.pos,
            mob.eyes(),
            [mob.brain.head_yaw, mob.pose.rotation[1]],
        ))
    }

    pub(in crate::play::world) fn plugin_sulfur_body_item(
        &self,
        view: &PluginEntityView,
    ) -> Option<Item> {
        self.state
            .lock()
            .unwrap()
            .by_chunk
            .get(&view.pose.chunk())?
            .iter()
            .find(|mob| mob.id == view.id && mob.uuid == view.uuid)?
            .sulfur_body_item()
            .cloned()
    }

    pub(in crate::play::world) fn sulfur(
        &self,
        live: &TickWorld,
        chunks: &Chunks,
        vent: &Exposure<'_>,
    ) -> io::Result<()> {
        for cell in vent.cells(live, chunks, 2.) {
            let snapshot = self.state.lock().unwrap().by_chunk.get(&cell).cloned();
            let Some(group) = snapshot else { continue };
            let mut changes = Vec::new();
            for (index, mob) in group.iter().enumerate() {
                if mob.health <= 0. || !mob.body(mob.pose.pos).intersects_entity(&vent.bounds) {
                    continue;
                }
                let boost = if let Some(max) = vent.limit {
                    let boost = mob.brain.cart.is_none()
                        && mob.brain.mob_mount.is_none()
                        && mob.pose.motion[1] < max;
                    if boost {
                        vent.launch(|| {
                            PlateEntity::Mob(
                                mob.id,
                                HitMob {
                                    uuid: mob.uuid,
                                    kind: mob.kind.id(),
                                    pose: mob.pose,
                                    health: mob.health,
                                },
                            )
                        });
                    } else if mob.fall_distance <= 1. || mob.pose.motion[1] <= -0.5 {
                        continue;
                    }
                    boost
                } else {
                    if !(vent.affected)(mob.eyes()) {
                        continue;
                    }
                    false
                };
                changes.push((index, boost));
            }
            if changes.is_empty() {
                continue;
            }
            let mut state = self.state.lock().unwrap();
            let Some(current) = state
                .by_chunk
                .get_mut(&cell)
                .filter(|v| Arc::ptr_eq(v, &group))
            else {
                continue;
            };
            drop(group);
            let members = Arc::make_mut(current);
            for (index, boost) in changes {
                let mob = &mut members[index];
                if vent.limit.is_none() {
                    mob.effects.give(
                        crate::effects::Kind::Nausea,
                        crate::effects::Details {
                            duration: 80,
                            amplifier: 0,
                            ambient: true,
                            visible: true,
                            icon: true,
                        },
                    )?;
                } else {
                    if mob.pose.motion[1] > -0.5 {
                        mob.fall_distance = mob.fall_distance.min(1.);
                    }
                    if boost {
                        mob.pose.motion[1] += f64::from(0.2f32);
                    }
                }
            }
        }
        let Some(max) = vent.limit else { return Ok(()) };
        for cell in vent.cells(live, chunks, 0.7) {
            self.launch_blocks(cell, vent, max);
            let stands = self
                .stands
                .lock()
                .unwrap()
                .get(&cell)
                .into_iter()
                .flatten()
                .filter(|s| {
                    !s.appearance.marker()
                        && s.pose.motion[1] < max
                        && s.body().intersects_entity(&vent.bounds)
                })
                .cloned()
                .collect::<Vec<_>>();
            for stand in stands {
                vent.launch(|| stand.contact_actor());
                if let Some(active) = self
                    .stands
                    .lock()
                    .unwrap()
                    .get_mut(&cell)
                    .and_then(|group| {
                        group
                            .iter_mut()
                            .find(|s| s.id == stand.id && s.uuid == stand.uuid)
                    })
                {
                    active.pose.motion[1] += f64::from(0.2f32);
                }
            }
            let hits = {
                let boats = self.boats.lock().unwrap();
                let Some(group) = boats.get(&cell) else {
                    continue;
                };
                group
                    .iter()
                    .filter(|b| b.pose.motion[1] < max && b.body().intersects_entity(&vent.bounds))
                    .map(|b| b.snapshot())
                    .collect::<Vec<_>>()
            };
            for hit in hits {
                let id = hit.id;
                vent.launch(|| PlateEntity::Vehicle(hit));
                if let Some(boat) = self
                    .boats
                    .lock()
                    .unwrap()
                    .get_mut(&cell)
                    .and_then(|group| group.iter_mut().find(|b| b.id == id))
                {
                    boat.pose.motion[1] += f64::from(0.2f32);
                }
            }
        }
        Ok(())
    }

    fn launch_blocks(&self, cell: ChunkPos, vent: &Exposure<'_>, max: f64) {
        let force = f64::from(0.2_f32);
        // A launch is observable before velocity changes. Do not keep
        // entity table locks over a plugin callback.
        let hits = self
            .tnt
            .lock()
            .unwrap()
            .get(&cell)
            .into_iter()
            .flatten()
            .filter(|t| t.pose.motion[1] < max && t.body().intersects_entity(&vent.bounds))
            .copied()
            .collect::<Vec<_>>();
        for t in hits {
            vent.launch(|| t.contact_actor());
            if let Some(active) = self
                .tnt
                .lock()
                .unwrap()
                .get_mut(&cell)
                .and_then(|group| group.iter_mut().find(|a| a.id == t.id && a.uuid == t.uuid))
            {
                active.pose.motion[1] += force;
            }
        }
        let Some(group) = self.falls.lock().unwrap().get(&cell).cloned() else {
            return;
        };
        let mut hits = Vec::new();
        for (i, fall) in group.iter().enumerate() {
            if !fall.body().intersects_entity(&vent.bounds) {
                continue;
            }
            let velocity = fall.pose.motion[1];
            let launch = velocity < max;
            if launch && let Some(actor) = fall.contact_actor(&self.registry) {
                vent.launch(|| actor);
            }
            if launch || (velocity > -0.5 && fall.distance > 1.) {
                hits.push((i, launch));
            }
        }
        if hits.is_empty() {
            return;
        }
        let mut falls = self.falls.lock().unwrap();
        let Some(current) = falls.get_mut(&cell).filter(|v| Arc::ptr_eq(v, &group)) else {
            return;
        };
        drop(group);
        let members = Arc::make_mut(current);
        for (i, launch) in hits {
            let fall = &mut members[i];
            if fall.pose.motion[1] > -0.5 {
                fall.distance = fall.distance.min(1.);
            }
            if launch {
                fall.pose.motion[1] += force;
            }
        }
    }
}

impl World {
    pub(in crate::play) fn use_sulfur_cube(
        &self,
        view: &View,
        slot: &roster::Slot,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
        offhand: bool,
        held: Item,
    ) -> io::Result<Option<super::husbandry::AnimalAction>> {
        if self.ground.get().is_none() || self.staged_copy() {
            return Ok(None);
        }
        let live = self.live.clone();
        let sim = self.mobs.clone();
        let center = view.center;
        let player = slot.id;
        let actor = slot.actor();
        let interactions = self.player_action_events.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = sim.get() else {
                return claim.respond(None);
            };
            let Some((key, index, mut mob)) = sim
                .target(chunks, center, entity, eye, reach)
                .filter(|(key, _, mob)| {
                    live.owns(*key)
                        && sim.gameplay_editable(&chunks[key])
                        && mob.sulfur_cube.is_some()
                })
            else {
                return claim.respond(None);
            };
            let Some(id) = sim.registry.id("minecraft:item", &held.id) else {
                return claim.respond(None);
            };
            let rules = CubeItems::load(&sim.registry)?;
            rules.refresh(&sim.registry, &mut mob);
            mob.sulfur_cube.as_mut().unwrap().tnt_explodes = sim.clock.rules().tnt_explodes;
            let old_item = mob.mouth.clone();
            let Some((action, dropped, sound)) = rules.use_item(&mut mob, id, &held) else {
                return claim.respond(None);
            };
            if sound == "minecraft:entity.sulfur_cube.absorb"
                && let Some(hook) = &interactions
                && !super::super::with_sulfur_swallow(
                    actor,
                    entity,
                    old_item.as_deref(),
                    &held,
                    || {
                        hook(
                            actor,
                            events::PlayerAction::InteractEntity {
                                target: entity,
                                offhand,
                            },
                        )
                    },
                )
            {
                return claim.respond(None);
            }
            let mut stacks: Vec<_> = dropped.into_iter().collect();
            if matches!(action, super::husbandry::AnimalAction::Shear(_))
                && let Some(hook) = &sim.shear_entity_events
            {
                let Some(approved) = hook(events::ShearEntityEvent {
                    dispenser: None,
                    player,
                    hand: offhand.into(),
                    tool: held,
                    entity,
                    mob: HitMob {
                        uuid: mob.uuid,
                        kind: mob.kind.id(),
                        pose: mob.pose,
                        health: mob.health,
                    },
                    wool_color: 0,
                    drops: stacks,
                    chunk: chunks[&key].chunk.read().unwrap().clone(),
                    owner: live.clone(),
                }) else {
                    return claim.respond(None);
                };
                if approved
                    .iter()
                    .any(|item| crate::drops::stack_limit(item, &sim.registry).is_err())
                {
                    return claim.respond(None);
                }
                stacks = approved;
            }
            let mut origin = mob.pose.pos;
            origin[1] += mob.dimensions()[1];
            let drops = ground.prepare(chunks, ground::Source::Mob(origin), stacks)?;
            rules.refresh(&sim.registry, &mut mob);
            let _checkpoint = sim.rewards.read().unwrap();
            claim.commit(|| {
                let mut state = sim.state.lock().unwrap();
                let Some(current) = state
                    .by_chunk
                    .get_mut(&key)
                    .and_then(|group| Arc::make_mut(group).get_mut(index))
                    .filter(|current| {
                        current.id == entity
                            && current.uuid == mob.uuid
                            && current.health > 0.
                            && current.mouth == old_item
                    })
                else {
                    return Ok(None);
                };
                if mob.sulfur_primed() {
                    mob.sulfur_cube.as_mut().unwrap().just_primed = false;
                }
                *current = mob;
                let at = current.pose.pos;
                let actor = matches!(action, super::husbandry::AnimalAction::Ignite(_))
                    .then(|| current.clone());
                drop(state);
                ground.publish(drops);
                sim.play_sound(sound, 6, at, 1., 1.);
                if let Some(actor) = actor {
                    sim.mob_event(&actor, "minecraft:prime_fuse");
                }
                Ok(Some(action))
            })
        })
    }

    pub(in crate::play) fn catch_sulfur_cube(
        &self,
        view: &View,
        slot: &roster::Slot,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
    ) -> io::Result<Option<Item>> {
        if self.ground.get().is_none() || self.staged_copy() {
            return Ok(None);
        }
        let live = self.live.clone();
        let simulation = self.mobs.clone();
        let center = view.center;
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(None);
            };
            let Some((pos, index, mob)) = sim.target(chunks, center, entity, eye, reach) else {
                return claim.respond(None);
            };
            if !live.owns(pos)
                || !sim.gameplay_editable(&chunks[&pos])
                || mob.sulfur_cube.is_none_or(|cube| cube.size < 2)
                || mob.leash.is_some()
                || mob.brain.cart.is_some()
                || mob.brain.mob_mount.is_some()
                || mob.mob_passenger().is_some()
                || mob.front_rider().is_some()
            {
                return claim.respond(None);
            }
            let filled = Item::filled_fish_bucket(&mob)?;
            if crate::drops::stack_limit(&filled, &ground.registry).is_err() {
                return claim.respond(None);
            }
            let _checkpoint = sim.rewards.read().unwrap();
            claim.commit(|| {
                let mut state = sim.state.lock().unwrap();
                let Some(group) = state.by_chunk.get_mut(&pos) else {
                    return Ok(None);
                };
                if !group.get(index).is_some_and(|current| {
                    current.id == entity && current.uuid == mob.uuid && current.health > 0.
                }) {
                    return Ok(None);
                }
                Arc::make_mut(group).remove(index);
                Ok(Some(filled))
            })
        })
    }

    pub(in crate::play) fn release_sulfur_cube(
        &self,
        view: &View,
        slot: &roster::Slot,
        at: [i32; 3],
        bucket: Item,
    ) -> io::Result<bool> {
        if self.ground.get().is_none() || self.staged_copy() || bucket.id != Item::SULFUR_BUCKET {
            return Ok(false);
        }
        let live = self.live.clone();
        let simulation = self.mobs.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(false);
            };
            let [x, y, z] = at;
            let key = ChunkPos::new(x >> 4, z >> 4);
            let Some(loaded) = chunks
                .get(&key)
                .filter(|c| live.owns(key) && sim.gameplay_editable(c))
            else {
                return claim.respond(false);
            };
            let base = loaded.chunk.read().unwrap().clone();
            if !base
                .block(x, y, z)
                .and_then(|b| sim.registry.chunk_metadata(b))
                .is_some_and(|meta| meta.is_air)
                || crate::drops::stack_limit(&bucket, &ground.registry).is_err()
            {
                return claim.respond(false);
            }
            let Some(pos) = sim.spawn_center(&base, at, Kind::SulfurCube, true) else {
                return claim.respond(false);
            };
            let mut mob = sim.spawn(Kind::SulfurCube, pos, false)?;
            mob.spawn_origin = Some(crate::mobs::SpawnOrigin::Bucket);
            bucket.restore_fish(&mut mob);
            if !sim.approve_creature(&mob, events::CreatureSpawnReason::Bucket, || base) {
                return claim.respond(false);
            }
            let _checkpoint = sim.rewards.read().unwrap();
            claim.commit(|| {
                sim.state.lock().unwrap().insert(mob);
                Ok(true)
            })
        })
    }
}

#[derive(Default)]
pub(super) struct CubeItems {
    swallowable: HashSet<u32>,
    food: HashSet<u32>,
    archetypes: HashMap<u32, u16>,
}

impl CubeItems {
    pub(super) fn load(registry: &Arc<RegistrySnapshot>) -> io::Result<Arc<Self>> {
        thread_local! {
            static CACHE: std::cell::RefCell<(Weak<RegistrySnapshot>, Arc<CubeItems>)> = Default::default();
        }
        CACHE.with(|cache| {
            let mut entry = cache.borrow_mut();
            if !entry.0.ptr_eq(&Arc::downgrade(registry)) {
                let tag = |name| {
                    registry
                        .tag_ids("minecraft:item", name)
                        .map(Option::unwrap_or_default)
                };
                let mut archetypes = HashMap::new();
                for (index, (_, data)) in crate::mobs::sulfur::archetypes().iter().enumerate() {
                    use crate::entity_core::sulfur_cube::ArchetypeItems;
                    let ids = match &data.items {
                        ArchetypeItems::Tag(name) => tag(name)?,
                        ArchetypeItems::Items(items) => items
                            .iter()
                            .filter_map(|name| registry.id("minecraft:item", name))
                            .collect(),
                    };
                    for id in ids {
                        *archetypes.entry(id).or_insert(0) |= 1 << index;
                    }
                }
                *entry = (
                    Arc::downgrade(registry),
                    Arc::new(Self {
                        swallowable: tag("minecraft:sulfur_cube_swallowable")?
                            .into_iter()
                            .collect(),
                        food: tag("minecraft:sulfur_cube_food")?.into_iter().collect(),
                        archetypes,
                    }),
                );
            }
            Ok(entry.1.clone())
        })
    }

    pub(super) fn refresh(&self, registry: &RegistrySnapshot, mob: &mut Mob) {
        let id = mob
            .mouth
            .as_ref()
            .and_then(|item| registry.id("minecraft:item", &item.id));
        if let Some(cube) = &mut mob.sulfur_cube {
            cube.archetypes = id
                .and_then(|id| self.archetypes.get(&id).copied())
                .unwrap_or(0);
        }
    }

    fn split(&self, mob: &Mob, id: u32, item: &Item) -> Option<(Item, Option<Item>)> {
        if !self.swallowable.contains(&id) || !mob.sulfur_can_seek() || item.count == 0 {
            return None;
        }
        let mut single = item.clone();
        single.count = 1;
        let rest = (item.count > 1).then(|| {
            let mut rest = item.clone();
            rest.count -= 1;
            rest
        });
        Some((single, rest))
    }

    fn use_item(
        &self,
        mob: &mut Mob,
        id: u32,
        held: &Item,
    ) -> Option<(super::husbandry::AnimalAction, Option<Item>, &'static str)> {
        use super::husbandry::AnimalAction;
        if mob.sulfur_cube.is_none() || mob.sulfur_primed() {
            return None;
        }
        if mob.baby() {
            if !mob.age_locked
                && self.food.contains(&id)
                && mob.age_up(((mob.age.wrapping_neg() / 20) as f32 * 0.1) as i32, true)
            {
                return Some((
                    AnimalAction::Feed,
                    None,
                    "minecraft:entity.small_sulfur_cube.eat",
                ));
            }
            return None;
        }
        match held.id.as_str() {
            "minecraft:shears" => {
                let ejected = mob.mouth.take()?;
                mob.sulfur_cube.as_mut().unwrap().pickup_timer = 100;
                Some((
                    AnimalAction::Shear(false),
                    Some(*ejected),
                    "minecraft:entity.sulfur_cube.eject",
                ))
            }
            "minecraft:flint_and_steel" | "minecraft:fire_charge"
                if mob.prime_sulfur_cube(false) =>
            {
                Some((
                    AnimalAction::Ignite(held.id == "minecraft:fire_charge"),
                    None,
                    "minecraft:entity.tnt.primed",
                ))
            }
            _ if self.swallowable.contains(&id)
                && mob.mouth.as_ref().is_none_or(|item| item.id != held.id) =>
            {
                let mut single = held.clone();
                single.count = 1;
                let replaced = mob.mouth.replace(Box::new(single)).map(|item| *item);
                Some((
                    AnimalAction::Feed,
                    replaced,
                    "minecraft:entity.sulfur_cube.absorb",
                ))
            }
            _ => None,
        }
    }
}

fn sulfur_own_power(state: &crate::registry::BlockState) -> bool {
    use crate::redstone::{Kind, kind, powered};
    match kind(&state.name) {
        Kind::Block => true,
        Kind::Torch => state
            .pairs()
            .any(|(key, value)| key == "lit" && value == "true"),
        Kind::Wire | Kind::Daylight | Kind::Target | Kind::Plate(_) | Kind::Sensor => {
            powered(state)
                || state
                    .pairs()
                    .any(|(key, value)| key == "power" && value != "0")
        }
        Kind::Lever
        | Kind::Button(_)
        | Kind::Observer
        | Kind::Repeater
        | Kind::Comparator
        | Kind::Hook
        | Kind::LightningRod
        | Kind::Lectern => powered(state),
        Kind::Rail if state.name == "minecraft:detector_rail" => powered(state),
        Kind::Jukebox => state
            .pairs()
            .any(|(key, value)| key == "has_record" && value == "true"),
        _ => false,
    }
}

pub(super) struct CubePickup {
    cube: i32,
    uuid: [u8; 16],
    drop: crate::drops::GroundItem,
    single: Item,
    rest: Option<Item>,
}

pub(super) fn hot_contact(mob: &Mob) -> Option<ContactHit> {
    let damage = mob
        .sulfur_archetypes()
        .find_map(|data| data.contact_damage.as_ref())?;
    Some(ContactHit {
        kind: "minecraft:sulfur_cube_hot",
        amount: damage.amount,
        kill: false,
        at: None,
        direct: None,
        cause: None,
    })
}

impl Simulation {
    pub(super) fn tick_sulfur_cube(&self, chunks: &Chunks, mob: &mut Mob) -> bool {
        let rules = self.clock.rules();
        let cube = mob.sulfur_cube.as_mut().unwrap();
        cube.tnt_explodes = rules.tnt_explodes;
        cube.pickup_timer = cube.pickup_timer.saturating_sub(1);
        cube.push_sound_cooldown = cube.push_sound_cooldown.saturating_sub(1);
        if std::mem::take(&mut cube.hit_sound) && !mob.silent {
            let sound = mob
                .sulfur_archetypes()
                .next_back()
                .map_or("minecraft:entity.sulfur_cube.regular.hit", |data| {
                    data.sound_settings.hit_sound.as_str()
                });
            self.play_sound(sound, 6, mob.pose.pos, 1., 1.);
        }
        if mob.advance_sulfur_fuse() {
            return true;
        }
        if !mob.sulfur_primed()
            && rules.tnt_explodes
            && mob.sulfur_archetypes().any(|data| data.explosion.is_some())
        {
            let read = |[x, y, z]: [i32; 3]| {
                let chunk = chunks.get(&ChunkPos::new(x >> 4, z >> 4))?;
                self.registry
                    .block_id(chunk.chunk.read().unwrap().block(x, y, z)?)
            };
            let cell = mob.pose.pos.map(|coord| coord.floor() as i32);
            let power = self.circuit.upgrade();
            let neighbors = power
                .as_ref()
                .and_then(|p| p.get())
                .and_then(|c| c.supply_at(chunks, cell));
            let own_power = read(cell)
                .and_then(|id| self.registry.block_state(id))
                .is_some_and(sulfur_own_power);
            let signals_disabled = self
                .reload
                .get(self.disable_signals, |settings| settings.disable_signals);
            if neighbors == Some(true) || (own_power && !signals_disabled) {
                mob.prime_sulfur_cube(false);
            }
        }
        if std::mem::take(&mut mob.sulfur_cube.as_mut().unwrap().just_primed) {
            if !mob.silent {
                self.play_sound("minecraft:entity.tnt.primed", 6, mob.pose.pos, 1., 1.);
            }
            self.mob_event(mob, "minecraft:prime_fuse");
        }
        false
    }

    pub(super) fn detonate_sulfur_cube(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        cube: &Mob,
    ) -> io::Result<()> {
        if cube.leash.is_some() {
            let lead = Item::new("minecraft:lead", 1)?;
            ground.publish(ground.prepare(
                chunks,
                ground::Source::Mob(cube.pose.pos),
                vec![lead],
            )?);
        }
        let Some(explosion) = cube
            .sulfur_archetypes()
            .filter_map(|data| data.explosion)
            .next_back()
        else {
            return Ok(());
        };
        let rules = self.clock.rules();
        if rules.tnt_explodes {
            let mut center = cube.pose.pos;
            center[1] += cube.dimensions()[1] * 0.0625;
            farming::blast::explode(
                self,
                chunks,
                ground,
                flow,
                center,
                farming::blast::BlastSource::Plugin {
                    source: None,
                    sulfur_cube: Some(cube.id),
                    radius: explosion.power as f32,
                    fire: explosion.causes_fire,
                    terrain: rules.mob_griefing,
                    visual: true,
                },
            )?;
        }
        Ok(())
    }

    pub(super) fn sulfur_ai(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        mob: &mut Mob,
        rules: &CubeItems,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[crate::mobs::Target],
        pickup_intents: &mut Vec<CubePickup>,
    ) -> io::Result<([f32; 2], bool, Option<crate::mobs::Strike>)> {
        if mob.filled_sulfur_cube() {
            return Ok(([0.; 2], false, None));
        }
        let distance = |pos: [f64; 3]| {
            pos.into_iter()
                .zip(mob.pose.pos)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
        };
        let food = if mob.baby() {
            &rules.food
        } else {
            &rules.swallowable
        };
        let tempted = players
            .iter()
            .filter(|player| distance(player.pos) <= player.tempt_range.powi(2))
            .filter(|player| {
                self.players
                    .plugin_player_uuid(player.id)
                    .and_then(|uuid| self.players.loot_player(uuid))
                    .is_some_and(|player| {
                        player.equipment[..2].iter().flatten().any(|item| {
                            self.registry
                                .id("minecraft:item", &item.id)
                                .is_some_and(|id| food.contains(&id))
                        })
                    })
            })
            .min_by(|a, b| distance(a.pos).total_cmp(&distance(b.pos)));
        let mut sought = None;
        if mob.sulfur_can_seek() && self.clock.rules().mob_griefing {
            let groups = ground.hook_items(mob.pose.chunk());
            let target = groups
                .iter()
                .flat_map(|group| group.iter())
                .filter_map(|drop| {
                    let stack = drop.item()?;
                    let id = self.registry.id("minecraft:item", &stack.id)?;
                    let distance = distance(drop.pos());
                    (distance <= 64.
                        && drop.pickup_delay() == 0
                        && drop.target().is_none()
                        && rules.swallowable.contains(&id)
                        && crate::targeting::clear_path(
                            &self.registry,
                            mob.eyes(),
                            drop.pos(),
                            |[x, y, z]| block(x, y, z),
                        ) == Some(true))
                    .then_some((distance, drop, id, stack))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, drop, id, stack)) = target {
                sought = Some(drop.pos());
                let mut pickup = mob.body(mob.pose.pos);
                for axis in [0, 2] {
                    pickup.min[axis] -= 1.;
                    pickup.max[axis] += 1.;
                }
                if pickup.intersects_entity(&drop.bounds())
                    && live.owns(drop.chunk())
                    && chunks
                        .get(&drop.chunk())
                        .is_some_and(|chunk| self.gameplay_editable(chunk))
                    && let Some((single, rest)) = rules.split(mob, id, stack)
                    && self.carrier_event(chunks, mob, drop, false, i32::from(stack.count) - 1)
                {
                    pickup_intents.push(CubePickup {
                        cube: mob.id,
                        uuid: mob.uuid,
                        drop: drop.clone(),
                        single,
                        rest,
                    });
                    return Ok(([0.; 2], false, None));
                }
            }
        }
        let [water, lava] = mob.immersion(&self.registry, block);
        let wet = water.max(lava) > mob.dimensions()[1] * 0.2;
        let mut rng = mob.brain.rng();
        if let Some(pos) = tempted.map(|player| player.pos).or(sought) {
            let [x, _, z] = mob.pose.pos;
            mob.brain.head_yaw = ((pos[2] - z).atan2(pos[0] - x).to_degrees() - 90.) as f32;
        } else if mob.pose.grounded || wet {
            mob.brain.look_ticks -= 1;
            if mob.brain.look_ticks <= 0 {
                mob.brain.look_ticks = 40 + rng.next_bounded(60);
                mob.brain.head_yaw = rng.next_bounded(360) as f32;
            }
        }
        mob.pose.rotation[0] = mob.brain.head_yaw;
        let mut jump = wet && rng.next_float() < 0.8;
        let mut forward = if wet { 1.2 } else { 1. };
        if mob.pose.grounded {
            if mob.brain.cooldown <= 0 {
                mob.brain.cooldown = 10 + rng.next_bounded(20);
                jump = true;
            } else {
                mob.brain.cooldown -= 1;
                forward = 0.;
            }
        }
        mob.brain.random = rng.state().seed;
        if jump && mob.pose.grounded {
            self.voice(mob, "jump");
        }
        Ok(([0., forward], jump, None))
    }

    pub(super) fn take_sulfur_pickups(
        &self,
        ground: &ground::Ground,
        rules: &CubeItems,
        pickups: Vec<CubePickup>,
    ) -> io::Result<()> {
        for pickup in pickups {
            let _checkpoint = self.rewards.read().unwrap();
            let mut state = self.state.lock().unwrap();
            let Some((key, index)) = grid(pickup.drop.chunk()).find_map(|key| {
                let index = state.by_chunk.get(&key)?.iter().position(|mob| {
                    mob.id == pickup.cube && mob.uuid == pickup.uuid && mob.sulfur_can_seek()
                })?;
                Some((key, index))
            }) else {
                continue;
            };
            if !ground.villager_take(&pickup.drop, pickup.cube, pickup.rest)? {
                continue;
            }
            let mob = &mut Arc::make_mut(state.by_chunk.get_mut(&key).unwrap())[index];
            mob.mouth = Some(Box::new(pickup.single));
            rules.refresh(&self.registry, mob);
            let pos = mob.pose.pos;
            drop(state);
            self.play_sound("minecraft:entity.sulfur_cube.absorb", 6, pos, 1., 1.);
        }
        Ok(())
    }

    pub(super) fn sulfur_push_players(
        &self,
        mob: &mut Mob,
        live: &TickWorld,
        players: &[crate::mobs::Target],
    ) {
        for player in players {
            let vehicle = self
                .players
                .living_state(player.id)
                .is_some_and(|state| state.riding);
            let player_motion = || {
                self.players
                    .witch_target(player.id, live)
                    .map(|(_, movement)| movement)
                    .or_else(|| self.players.plugin_player_velocity(player.id))
                    .unwrap_or_default()
            };
            let (pos, height, motion) = if vehicle {
                let Some(pusher) = self.sulfur_vehicle(mob.pose.chunk(), player.id) else {
                    continue;
                };
                let motion = if pusher.controlled_by_player {
                    player_motion()
                } else {
                    pusher.pose.motion
                };
                (pusher.pose.pos, pusher.height, motion)
            } else {
                (
                    player.pos,
                    player.body.max[1] - player.body.min[1],
                    player_motion(),
                )
            };
            let speed = motion.into_iter().map(|v| v * v).sum::<f64>().sqrt();
            if let Some(sound) = mob.sulfur_push(pos, height, speed, vehicle)
                && !mob.silent
            {
                self.play_sound(sound, 6, mob.pose.pos, 1., 1.);
            }
        }
    }

    fn sulfur_vehicle(&self, center: ChunkPos, player: i32) -> Option<CubeVehicle> {
        let state = self.state.lock().unwrap();
        let residents = || {
            grid(center)
                .filter_map(|key| state.by_chunk.get(&key))
                .flat_map(|group| group.iter())
        };
        let mut mount = residents().find(|mob| mob.rider_ids().contains(&Some(player)));
        // Each edge is a passenger-to-vehicle link. Bound the walk even if a
        // malformed saved passenger graph contains a cycle.
        for _ in 0..16 {
            match mount.and_then(|mob| mob.brain.mob_mount) {
                Some(parent) => mount = Some(residents().find(|mob| mob.id == parent)?),
                None => break,
            }
        }
        if let Some(mob) = mount
            && mob.brain.cart.is_none()
            && mob.brain.mob_mount.is_none()
        {
            return Some(CubeVehicle::mob(mob, player));
        }
        let passenger = mount.map_or(player, |mob| mob.id);
        drop(state);
        let boats = self.boats.lock().unwrap();
        grid(center)
            .filter_map(|key| boats.get(&key))
            .flatten()
            .find(|boat| boat.passengers().contains(&passenger))
            .map(|boat| {
                let bounds = boat.body();
                CubeVehicle {
                    pose: boat.pose,
                    height: bounds.max[1] - bounds.min[1],
                    controlled_by_player: !boat.is_cart()
                        && boat
                            .driver_seats()
                            .next()
                            .is_some_and(|seat| seat.player == player),
                }
            })
    }

    pub(super) fn cube_contacts(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        mob: &Mob,
    ) -> io::Result<()> {
        let Some(hit) = hot_contact(mob) else {
            return Ok(());
        };
        let bounds = mob.body(mob.pose.pos);
        let mut impacts = Vec::new();
        for pos in grid(mob.pose.chunk())
            .filter(|p| live.owns(*p) && chunks.get(p).is_some_and(|c| self.gameplay_editable(c)))
        {
            let Some(group) = self.state.lock().unwrap().by_chunk.get(&pos).cloned() else {
                continue;
            };
            for (index, target) in group.iter().enumerate() {
                if target.id == mob.id
                    || target.health <= 0.
                    || !bounds.intersects_entity(&target.body(target.pose.pos))
                {
                    continue;
                }
                let mut target = target.clone();
                let sequence = target.damage_sequence;
                if target.command_damage(&self.registry, hit.amount, hit.kind, None, None) {
                    impacts.push(Impact {
                        pos,
                        index,
                        mob: target,
                        sequence,
                    });
                }
            }
        }
        self.commit_impacts(chunks, Some(ground), None, impacts)?;
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn nearby_contacts(
        &self,
        view: &View,
        player: i32,
        eye: [f64; 3],
        body: crate::registry::CollisionBox,
    ) -> io::Result<Vec<ContactHit>> {
        let center = view.center;
        let relevant = move |m: &Mob| {
            m.health > 0.
                && (m.sulfur_cube.is_some()
                    || m.brain.prey == Some(player)
                        && matches!(
                            m.kind,
                            Kind::Zombie | Kind::Husk | Kind::Piglin | Kind::ZombifiedPiglin
                        ))
                && (0..3).all(|i| (m.pose.pos[i] - eye[i]).abs() < 8.)
        };
        if self.staged_copy()
            || !self
                .mob_snapshot(center)
                .iter()
                .any(|g| g.iter().any(relevant))
        {
            return Ok(Vec::new());
        }
        let live = self.live.clone();
        let simulation = self.mobs.clone();
        self.call(center, move |chunks| {
            let mut hits = Vec::new();
            let Some(sim) = simulation.get() else {
                return Ok(hits);
            };
            for key in grid(center).filter(|p| {
                live.owns(*p) && chunks.get(p).is_some_and(|c| sim.gameplay_editable(c))
            }) {
                let Some(group) = sim.state.lock().unwrap().by_chunk.get(&key).cloned() else {
                    continue;
                };
                for mob in group.iter().filter(|m| relevant(m)) {
                    if mob.sulfur_cube.is_some() {
                        if mob.body(mob.pose.pos).intersects_entity(&body)
                            && let Some(hit) = hot_contact(mob)
                        {
                            hits.push(hit);
                        }
                    } else if let Some(hit) = sim.spear_contact(chunks, mob, &group, player, eye) {
                        hits.push(hit);
                    }
                }
            }
            Ok(hits)
        })?
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn valid_ground_accepts_only_open_sulfur_cave_columns() -> io::Result<()> {
    use crate::chunk::{BlockState, ChunkData};
    use crate::region::ChunkPos;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let species = "sulfur_cube";
    let pos = ChunkPos::new(0, 0);

    // Stone floor at y=0 with two air cells above: feet and head clear.
    let open = ChunkData::new_flat(
        pos,
        0,
        16,
        &[(1, BlockState::new("minecraft:stone"))],
        "minecraft:sulfur_caves",
    )
    .unwrap();
    assert!(super::population::valid_ground(
        &open,
        &registry,
        species,
        [8, 1, 8]
    )?);

    // A solid block at the head cell (y=2) obstructs the cube.
    let blocked = ChunkData::new_flat(
        pos,
        0,
        16,
        &[
            (1, BlockState::new("minecraft:stone")),
            (1, BlockState::new("minecraft:air")),
            (1, BlockState::new("minecraft:stone")),
        ],
        "minecraft:sulfur_caves",
    )
    .unwrap();
    assert!(!super::population::valid_ground(
        &blocked,
        &registry,
        species,
        [8, 1, 8]
    )?);

    // Lava floor is not a valid standing surface for a sulfur cube.
    let flooded = ChunkData::new_flat(
        pos,
        0,
        16,
        &[(1, BlockState::new("minecraft:lava"))],
        "minecraft:sulfur_caves",
    )
    .unwrap();
    assert!(!super::population::valid_ground(
        &flooded,
        &registry,
        species,
        [8, 1, 8]
    )?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attributes::{Attributes, Key};
    use crate::entity_core::sulfur_cube::ArchetypeItems;

    fn registry() -> io::Result<Arc<RegistrySnapshot>> {
        RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).map(Arc::new)
    }

    fn adult() -> io::Result<Mob> {
        let mut mob = Mob::new(1, Kind::SulfurCube, Default::default(), false)?;
        mob.resize_sulfur_cube(2);
        Ok(mob)
    }

    #[test]
    fn sulfur_mob_mount_uses_vehicle_bounds_and_passenger_speed_scale() -> io::Result<()> {
        let mut cube = adult()?;
        cube.mouth = Some(Box::new(Item::new("minecraft:stone", 1)?));
        cube.pose.pos = [0., 0., 0.];
        cube.pose.grounded = true;
        let mut horse = Mob::new(
            2,
            Kind::Horse,
            EntityPose {
                pos: [-1., 0., 0.],
                motion: [0.5, 0., 0.],
                ..EntityPose::default()
            },
            false,
        )?;
        let saddle = Arc::new(crate::mobs::Seat::new(horse.id, 42, [42; 16]));
        horse.brain.rider = Arc::downgrade(&saddle);
        let vehicle = CubeVehicle::mob(&horse, 42);
        assert!(!vehicle.controlled_by_player);
        cube.sulfur_push(vehicle.pose.pos, vehicle.height, 0.5, true);
        assert_eq!(cube.pose.motion[0], f64::from(0.16f32));
        assert_eq!(cube.pose.motion[1], f64::from(0.16f32) * f64::from(0.3f32));
        horse.saddle = Some(Item::new("minecraft:saddle", 1)?);
        assert!(CubeVehicle::mob(&horse, 42).controlled_by_player);
        assert!(!CubeVehicle::mob(&horse, 43).controlled_by_player);
        Ok(())
    }

    #[test]
    fn sulfur_swallow_and_shear_event_vetoes_preserve_body_item() -> io::Result<()> {
        use crate::play::{CENTER, Roster, time};
        use std::sync::atomic::{AtomicBool, Ordering};

        let sheared = Arc::new(AtomicBool::new(false));
        let swallowed = Arc::new(AtomicBool::new(false));
        let settings = PlaySettings {
            shear_entity_events: Some(Arc::new({
                let sheared = sheared.clone();
                move |event| {
                    assert_eq!(event.mob.kind, "minecraft:sulfur_cube");
                    assert_eq!(event.drops[0].id, "minecraft:stone");
                    sheared.store(true, Ordering::Relaxed);
                    None
                }
            })),
            player_action_events: Some(Arc::new({
                let swallowed = swallowed.clone();
                move |actor, event| {
                    let events::PlayerAction::InteractEntity { target, offhand } = event else {
                        panic!("expected Sulfur Cube interaction");
                    };
                    assert!(offhand);
                    let (old, held) =
                        super::super::super::WorldAccess::sulfur_swallow_items(actor, target)
                            .unwrap();
                    assert_eq!(old.unwrap(), Item::new("minecraft:stone", 1).unwrap());
                    assert_eq!(held, Item::new("minecraft:magma_block", 3).unwrap());
                    swallowed.store(true, Ordering::Relaxed);
                    false
                }
            })),
            ..Default::default()
        };
        let directory = tempfile::tempdir()?;
        let registry = registry()?;
        let (mut world, executor) = World::configured(directory.path(), &settings)?;
        world.registry = Some(registry.clone());
        world.install_ground(
            directory.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(time::Time::start(
            directory.path(),
            &registry,
            &world,
            None,
        )?);
        let roster = Roster::default();
        world.install_mobs(
            directory.path(),
            registry,
            roster.entities(),
            &settings,
            false,
        )?;
        let slot = roster
            .reserve(
                &world,
                &crate::protocol::online::AuthenticatedProfile {
                    name: "Alex".into(),
                    id: [3; 16],
                    properties: Vec::new(),
                },
            )?
            .unwrap();
        let (view, _) = world.watch(CENTER)?;
        world
            .live
            .control(CENTER)
            .unwrap()
            .post(crate::tick::Action::Pause)
            .unwrap();
        slot.on_owner(&world.live, || ())?;
        let mobs = world.mobs.clone();
        let id = world.call(CENTER, move |_| -> io::Result<i32> {
            let sim = mobs.get().unwrap();
            let mut cube = sim.spawn(Kind::SulfurCube, [40.5, 64., 42.5], true)?;
            cube.mouth = Some(Box::new(Item::new("minecraft:stone", 1)?));
            let id = cube.id;
            sim.state.lock().unwrap().insert(cube);
            Ok(id)
        })??;
        for item in ["minecraft:shears", "minecraft:magma_block"] {
            assert!(
                world
                    .use_sulfur_cube(
                        &view,
                        &slot,
                        id,
                        [40.5, 65.6, 40.5],
                        6.,
                        true,
                        Item::new(item, 3)?
                    )?
                    .is_none()
            );
        }
        assert!(sheared.load(Ordering::Relaxed));
        assert!(swallowed.load(Ordering::Relaxed));
        let groups = world.mob_snapshot(CENTER);
        let cube = groups
            .iter()
            .flat_map(|group| group.iter())
            .find(|mob| mob.id == id)
            .unwrap();
        assert_eq!(cube.sulfur_body_item().unwrap().id, "minecraft:stone");
        assert_eq!(cube.sulfur_cube.unwrap().pickup_timer, 0);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn sulfur_live_weapon_damage_uses_player_look_for_impulse() -> io::Result<()> {
        use crate::play::{CENTER, Roster, time};

        let directory = tempfile::tempdir()?;
        let registry = registry()?;
        let settings = PlaySettings::default();
        let (mut world, executor) = World::configured(directory.path(), &settings)?;
        let roster = Roster::default();
        world.registry = Some(registry.clone());
        world.install_ground(
            directory.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(time::Time::start(
            directory.path(),
            &registry,
            &world,
            None,
        )?);
        world.install_mobs(
            directory.path(),
            registry,
            roster.entities(),
            &settings,
            false,
        )?;
        let slot = roster
            .reserve(
                &world,
                &crate::protocol::online::AuthenticatedProfile {
                    name: "Alex".into(),
                    id: [3; 16],
                    properties: Vec::new(),
                },
            )?
            .unwrap();
        let (view, _) = world.watch(CENTER)?;
        world
            .live
            .control(CENTER)
            .unwrap()
            .post(crate::tick::Action::Pause)
            .unwrap();
        let mobs = world.mobs.clone();
        let targets = world.call(CENTER, move |_| -> io::Result<_> {
            let sim = mobs.get().unwrap();
            let mut ids = Vec::new();
            for _ in 0..2 {
                let mut cube = sim.spawn(Kind::SulfurCube, [42.5, 64., 40.5], true)?;
                cube.mouth = Some(Box::new(Item::new("minecraft:stone", 1)?));
                ids.push(cube.id);
                sim.state.lock().unwrap().insert(cube);
            }
            Ok(ids)
        })??;
        let mut impulses = Vec::new();
        for (entity, yaw) in targets.into_iter().zip([-90., 0.]) {
            slot.stage(
                roster::Pose {
                    pos: [40.5, 64., 40.5],
                    rotation: [yaw, 20.],
                    grounded: true,
                },
                Default::default(),
                crate::properties::GameMode::Survival,
                Default::default(),
            );
            let attacker = roster.entities().state(slot.id).unwrap();
            let mut eye = attacker.location.pos;
            eye[1] += attacker.eye_height;
            world.hit_mob_with_weapon(
                &view,
                Hit {
                    entity,
                    player: slot.id,
                    uuid: slot.profile_id,
                    eye,
                    reach: 5.,
                    damage: 4.,
                    critical: false,
                    cooled: 1.,
                    disable_shield: false,
                    knockback: [0.; 2],
                    sweep: None,
                },
                "minecraft:player_attack",
                0,
                0,
            )?;
            let groups = world.mob_snapshot(CENTER);
            impulses.push(
                groups
                    .iter()
                    .flat_map(|group| group.iter())
                    .find(|mob| mob.id == entity)
                    .unwrap()
                    .pose
                    .motion,
            );
        }
        assert!(
            impulses[0][0] > 0. && impulses[0][2].abs() < 1e-5,
            "{impulses:?}"
        );
        assert!(impulses[1][2].abs() > 0.05, "{impulses:?}");
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn sulfur_archetypes_apply_and_clear_live_attributes() -> io::Result<()> {
        let registry = registry()?;
        let items = CubeItems::load(&registry)?;
        let definitions = crate::mobs::sulfur::archetypes();
        assert_eq!(definitions.len(), 12);
        let attributes = Attributes::default();
        let keys = [
            Key::Resistance,
            Key::Explosion,
            Key::Bounce,
            Key::Friction,
            Key::Drag,
        ];
        let mut mob = adult()?;
        for (index, (kind, definition)) in definitions.iter().enumerate() {
            let ArchetypeItems::Tag(tag) = &definition.items else {
                panic!("missing tag for {kind:?}")
            };
            let entries = registry
                .tag_ids("minecraft:item", tag)?
                .expect("archetype item tag");
            let id = entries
                .into_iter()
                .find(|id| items.archetypes[id] == 1 << index)
                .expect("representative item for archetype");
            mob.mouth = Some(Box::new(Item::new(
                registry.name("minecraft:item", id).unwrap(),
                1,
            )?));
            items.refresh(&registry, &mut mob);
            assert_eq!(mob.sulfur_archetypes().next_back(), Some(definition));
            for (key, modifier) in keys.into_iter().zip(&definition.attribute_modifiers) {
                let value = attributes.value(key, &mob.native_attribute(key).unwrap());
                let expected = match key {
                    Key::Resistance => modifier.amount,
                    Key::Explosion => modifier.amount.max(0.),
                    Key::Bounce => modifier.amount,
                    Key::Friction | Key::Drag => 1. + modifier.amount,
                    _ => unreachable!(),
                };
                assert!(
                    (value - expected).abs() < 1e-6,
                    "{kind:?} {key:?}: {value} != {expected}"
                );
            }
        }
        mob.mouth = None;
        assert_eq!(mob.sulfur_archetypes().count(), 0);
        assert_eq!(mob.knockback_scale(), 1.);
        Ok(())
    }

    #[test]
    fn sulfur_equip_replacement_shear_and_juvenile_growth() -> io::Result<()> {
        let registry = registry()?;
        let rules = CubeItems::load(&registry)?;
        let mut mob = adult()?;
        let item = |name, count| -> io::Result<(u32, Item)> {
            Ok((
                registry.id("minecraft:item", name).unwrap(),
                Item::new(name, count)?,
            ))
        };
        let (stone_id, stone) = item("minecraft:white_concrete_powder", 4)?;
        let (magma_id, magma) = item("minecraft:magma_block", 2)?;
        assert!(mob.sulfur_can_seek());
        let (single, remaining) = rules.split(&mob, stone_id, &stone).unwrap();
        assert_eq!((single.count, remaining.unwrap().count), (1, 3));
        assert!(rules.use_item(&mut mob, stone_id, &stone).is_some());
        assert!(rules.use_item(&mut mob, stone_id, &stone).is_none());
        assert!(!mob.sulfur_can_seek());
        assert_eq!(
            rules.use_item(&mut mob, magma_id, &magma).unwrap().1,
            Some(single)
        );
        rules.refresh(&registry, &mut mob);
        assert_eq!(hot_contact(&mob).unwrap().amount, 1.);
        let saved = Mob::load(2, &mob.save())?;
        assert_eq!(saved.sulfur_body_item(), mob.sulfur_body_item());
        let (shears_id, shears) = item("minecraft:shears", 1)?;
        let (_, dropped, sound) = rules.use_item(&mut mob, shears_id, &shears).unwrap();
        assert_eq!(dropped.unwrap().id, magma.id);
        assert_eq!(sound, "minecraft:entity.sulfur_cube.eject");
        assert!(hot_contact(&mob).is_none());
        assert_eq!(mob.sulfur_cube.unwrap().pickup_timer, 100);
        assert!(!mob.sulfur_can_seek());
        assert_eq!(
            Mob::load(2, &mob.save())?.sulfur_cube.unwrap().pickup_timer,
            100
        );
        assert!(rules.use_item(&mut mob, stone_id, &stone).is_some());

        let mut juvenile = adult()?;
        juvenile.age = -200;
        juvenile.resize_sulfur_cube(1);
        let (food_id, food) = item("minecraft:slime_ball", 1)?;
        assert!(rules.use_item(&mut juvenile, food_id, &food).is_some());
        assert_eq!(
            (juvenile.age, juvenile.health, juvenile.sulfur_split_count()),
            (-180, 4., 0)
        );
        for _ in 0..180 {
            juvenile.age_tick();
        }
        assert_eq!(
            (juvenile.age, juvenile.health, juvenile.sulfur_split_count()),
            (0, 8., 2)
        );
        Ok(())
    }

    #[test]
    fn sulfur_immunity_impulse_fuse_and_experience() -> io::Result<()> {
        let registry = registry()?;
        let rules = CubeItems::load(&registry)?;
        let mut mob = adult()?;
        assert!(mob.command_damage(
            &registry,
            2.,
            "minecraft:player_attack",
            Some([-1., 0., 0.]),
            Some(42)
        ));
        assert_eq!(mob.health, 6.);
        mob.mouth = Some(Box::new(Item::new("minecraft:tnt", 1)?));
        rules.refresh(&registry, &mut mob);
        mob.pose.motion = [0.; 3];
        assert!(mob.command_damage(
            &registry,
            5.,
            "minecraft:player_attack",
            Some([-1., 0., 0.]),
            Some(42)
        ));
        assert_eq!(mob.health, 6.);
        assert!(mob.pose.motion[0] > 0. && mob.pose.motion[1] > 0.);
        let sound = mob.sulfur_push([-1., 0., 0.], 1.8, 2., false);
        assert_eq!(sound, Some("minecraft:entity.sulfur_cube.explosive.push"));
        assert_eq!(mob.sulfur_push([-1., 0., 0.], 1.8, 2., true), None);
        let before = mob.pose.motion;
        assert_eq!(mob.sulfur_push([-1.31, 0., 0.], 1.8, 2., false), None);
        assert_eq!(mob.pose.motion, before);
        mob.sulfur_cube.as_mut().unwrap().tnt_explodes = false;
        assert!(!mob.prime_sulfur_cube(false));
        mob.sulfur_cube.as_mut().unwrap().tnt_explodes = true;
        assert!(!mob.command_damage(&registry, 4., "minecraft:on_fire", None, None));
        assert_eq!(
            (
                mob.sulfur_cube.unwrap().fuse,
                mob.health,
                mob.sulfur_split_count()
            ),
            (120, 6., 0)
        );
        for _ in 0..119 {
            assert!(!mob.advance_sulfur_fuse());
        }
        assert!(mob.advance_sulfur_fuse());

        let mut rng = crate::random::XoroshiroRandomSource::new(42);
        let credit = crate::mobs::LootCredit {
            player_kill: true,
            ..Default::default()
        };
        let mut seen = HashSet::new();
        for _ in 0..20 {
            let (drops, xp) = mob.death_drops(&mut rng, credit, Some(vec![]))?;
            assert_eq!(drops, vec![Item::new("minecraft:tnt", 1)?]);
            seen.insert(xp);
        }
        assert_eq!(seen, HashSet::from([1, 2]));
        mob.age = -24000;
        assert_eq!(mob.death_drops(&mut rng, credit, Some(vec![]))?.1, 0);
        Ok(())
    }

    #[test]
    fn sulfur_resident_tick_applies_hot_contact_fuse_and_split() -> io::Result<()> {
        let registry = registry()?;
        let directory = tempfile::tempdir()?;
        let (mut world, executor) = World::open(directory.path(), TickRate::new(80.).unwrap())?;
        world.registry = Some(registry.clone());
        world.install_ground(
            directory.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(time::Time::start(
            directory.path(),
            &registry,
            &world,
            None,
        )?);
        let roster = Roster::default();
        world.install_mobs(
            directory.path(),
            registry,
            roster.entities(),
            &PlaySettings::default(),
            false,
        )?;
        use crate::gamerules::{Rule, Value};
        world.time.as_ref().unwrap().edit_rules(
            &world, 0,
            vec![(Rule::TntExplodes, Value::Bool(false)), (Rule::SpawnMobs, Value::Bool(false))],
            true,
        )?;
        let (_view, _) = world.watch(CENTER)?;
        let mobs = world.mobs.clone();
        let (cow, explosive) = world.call(CENTER, move |_| -> io::Result<(i32, i32)> {
            let sim = mobs.get().unwrap();
            let at = [40.5, 64., 40.5];
            let mut cube = sim.spawn(Kind::SulfurCube, at, true)?;
            assert_eq!(cube.health, 8.);
            cube.no_ai = true;
            cube.mouth = Some(Box::new(Item::new("minecraft:magma_block", 1)?));
            let mut cow = sim.spawn(Kind::Cow, at, true)?;
            cow.no_ai = true;
            let mut explosive = sim.spawn(Kind::SulfurCube, [44.5, 64., 40.5], false)?;
            explosive.mouth = Some(Box::new(Item::new("minecraft:tnt", 1)?));
            explosive.sulfur_cube.as_mut().unwrap().fuse = 2;
            explosive.leash = Some(crate::mobs::Leash::new([42; 16], None));
            let mut adult = sim.spawn(Kind::SulfurCube, [42.5, 64., 40.5], false)?;
            adult.health = 0.;
            adult.death_ticks = 19;
            let ids = (cow.id, explosive.id);
            let mut state = sim.state.lock().unwrap();
            for mob in [cube, cow, explosive, adult] {
                state.insert(mob);
            }
            Ok(ids)
        })??;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut hit = false;
        let mut split = 0;
        let mut discarded = false;
        while std::time::Instant::now() < deadline {
            world.call(CENTER, |_| ())?;
            let groups = world.mob_snapshot(CENTER);
            let residents = || groups.iter().flat_map(|group| group.iter());
            hit |= residents().any(|mob| mob.id == cow
                && mob.damage_type == "minecraft:sulfur_cube_hot"
                && mob.health < 10.);
            split = residents().filter(|mob| mob.sulfur_cube.is_some() && mob.baby() && mob.health == 4.).count();
            discarded = world.removed_mob(explosive).is_some();
            if hit && split == 2 && discarded {
                break;
            }
        }
        executor.shutdown().unwrap();
        assert!(hit, "hot cube should damage an overlapping mob without any connected player");
        assert_eq!(split, 2, "a dead adult should split into two healthy juveniles");
        assert!(discarded, "a primed cube should expire even when TNT explosions are disabled");
        Ok(())
    }
}
