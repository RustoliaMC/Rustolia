//! Gas reaches living eyes above source water. The upward plume also
//! moves vehicles, falling blocks and primed TNT. Passengers travel
//! with their vehicle.
use super::super::circuit::sulfur::Exposure;
use super::*;
use crate::play::game::command::mailbox::harm::Hit as ContactHit;
use crate::play::{HitMob, PlateEntity};
use crate::player_data::Item;

impl Simulation {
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
struct CubeItems {
    swallowable: HashSet<u32>,
    hot: HashSet<u32>,
}

impl CubeItems {
    fn load(registry: &Arc<RegistrySnapshot>) -> io::Result<Arc<Self>> {
        // Workers may serve multiple levels. Cache only immutable registry data.
        thread_local! {
            static CACHE: std::cell::RefCell<(Weak<RegistrySnapshot>, Arc<CubeItems>)> = Default::default();
        }
        CACHE.with(|cache| {
            let mut entry = cache.borrow_mut();
            if !entry.0.ptr_eq(&Arc::downgrade(registry)) {
                let swallowable = registry
                    .tag_ids("minecraft:item", "minecraft:sulfur_cube_swallowable")?
                    .unwrap_or_default()
                    .into_iter()
                    .collect();
                let hot = registry
                    .tag_ids("minecraft:item", "minecraft:sulfur_cube_archetype/hot")?
                    .unwrap_or_default()
                    .into_iter()
                    .collect();
                *entry = (
                    Arc::downgrade(registry),
                    Arc::new(Self { swallowable, hot }),
                );
            }
            Ok(entry.1.clone())
        })
    }

    fn split(&self, mob: &Mob, id: u32, item: &Item) -> Option<(Item, Option<Item>)> {
        if !self.swallowable.contains(&id)
            || mob.no_ai
            || mob.health <= 0.
            || mob.mouth.is_some()
            || mob.sulfur_cube.is_none_or(|cube| cube.size < 2)
            || item.count == 0
        {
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

    fn contact(&self, id: u32) -> Option<ContactHit> {
        self.hot.contains(&id).then_some(ContactHit {
            kind: "minecraft:sulfur_cube_hot",
            amount: 1.,
            kill: false,
            at: None,
            direct: None,
            cause: None,
        })
    }
}

impl Simulation {
    fn absorb_cube_item(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        mob: &Mob,
        rules: &CubeItems,
    ) -> io::Result<Option<Item>> {
        if !self.clock.rules().mob_griefing || mob.no_ai || mob.mouth.is_some() {
            return Ok(None);
        }
        let key = mob.pose.chunk();
        let mut area = mob.body(mob.pose.pos);
        for axis in [0, 2] {
            area.min[axis] -= 1.;
            area.max[axis] += 1.;
        }
        for group in ground.hook_items(key) {
            for drop in group.iter() {
                if drop.pickup_delay() != 0
                    || drop.target().is_some()
                    || !area.intersects_entity(&drop.bounds())
                    || !live.owns(drop.chunk())
                    || !chunks
                        .get(&drop.chunk())
                        .is_some_and(|c| c.editable && !c.copied)
                {
                    continue;
                }
                let Some(stack) = drop.item() else { continue };
                let Some(id) = self.registry.id("minecraft:item", &stack.id) else {
                    continue;
                };
                let Some((single, rest)) = rules.split(mob, id, stack) else {
                    continue;
                };
                if crate::targeting::clear_path(
                    &self.registry,
                    mob.eyes(),
                    drop.pos(),
                    |[x, y, z]| {
                        let data = chunks
                            .get(&ChunkPos::new(x >> 4, z >> 4))?
                            .chunk
                            .read()
                            .unwrap();
                        self.registry.block_id(data.block(x, y, z)?)
                    },
                ) != Some(true)
                    || !self.carrier_event(chunks, mob, drop, false, i32::from(stack.count) - 1)
                {
                    continue;
                }
                {
                    let _checkpoint = self.rewards.read().unwrap();
                    let mut state = self.state.lock().unwrap();
                    let Some(current) = state.by_chunk.get_mut(&key).and_then(|group| {
                        Arc::make_mut(group)
                            .iter_mut()
                            .find(|m| m.id == mob.id && m.uuid == mob.uuid)
                    }) else {
                        return Ok(None);
                    };
                    if current.pose.pos != mob.pose.pos || rules.split(current, id, stack).is_none()
                    {
                        return Ok(None);
                    }
                    if !ground.villager_take(drop, mob.id, rest)? {
                        continue;
                    }
                    current.mouth = Some(Box::new(single.clone()));
                    current.persistent = true;
                }
                self.play_sound(
                    "minecraft:entity.sulfur_cube.absorb",
                    6,
                    mob.pose.pos,
                    1.,
                    1.,
                );
                return Ok(Some(single));
            }
        }
        Ok(None)
    }

    fn cube_contacts(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        mob: &Mob,
        body: &crate::registry::CollisionBox,
    ) -> io::Result<Option<ContactHit>> {
        let rules = CubeItems::load(&self.registry)?;
        let absorbed = self.absorb_cube_item(chunks, live, ground, mob, &rules)?;
        let Some(stack) = mob.mouth.as_deref().or(absorbed.as_ref()) else {
            return Ok(None);
        };
        let Some(hit) = self
            .registry
            .id("minecraft:item", &stack.id)
            .and_then(|id| rules.contact(id))
        else {
            return Ok(None);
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
        Ok(bounds.intersects_entity(body).then_some(hit))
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
        let ground = self.ground.clone();
        self.call(center, move |chunks| {
            let mut hits = Vec::new();
            let (Some(sim), Some(ground)) = (simulation.get(), ground.get()) else {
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
                        if let Some(hit) = sim.cube_contacts(chunks, &live, ground, mob, &body)? {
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
fn absorbs_one_swallowable_block_and_emits_hot_damage() -> io::Result<()> {
    let rules = CubeItems {
        swallowable: HashSet::from([1, 2]),
        hot: HashSet::from([2]),
    };
    let mut mob = Mob::new(1, Kind::SulfurCube, Default::default(), false)?;
    let stack = Item::new("minecraft:magma_block", 3)?;
    assert!(rules.split(&mob, 2, &stack).is_none());
    mob.sulfur_cube.as_mut().unwrap().size = 2;
    assert!(rules.split(&mob, 3, &stack).is_none());
    let (single, left) = rules.split(&mob, 2, &stack).unwrap();
    assert_eq!((single.count, left.unwrap().count), (1, 2));
    mob.mouth = Some(Box::new(single));
    assert!(rules.split(&mob, 2, &stack).is_none());
    assert!(rules.contact(1).is_none());
    let hit = rules.contact(2).unwrap();
    let mut cow = Mob::new(2, Kind::Cow, Default::default(), false)?;
    assert!(cow.command_damage(
        &crate::registry::terrain_registry(&[]),
        hit.amount,
        hit.kind,
        None,
        None
    ));
    assert_eq!(cow.damage_type, "minecraft:sulfur_cube_hot");
    Ok(())
}

#[test]
fn fresh_cubes_are_unarmed_and_default_to_one_block() -> io::Result<()> {
    // A fresh sulfur cube defaults to a single block with no fuse (unarmed)
    // and must be too small to absorb or split blocks.
    let mut cube = Mob::new(1, Kind::SulfurCube, Default::default(), false)?;
    let state = cube.sulfur_cube.unwrap();
    assert_eq!((state.size, state.fuse, state.from_bucket), (1, -1, false));

    let rules = CubeItems {
        swallowable: HashSet::from([1]),
        hot: HashSet::from([1]),
    };
    let stack = Item::new("minecraft:sulfur", 1)?;
    // Too small to absorb while size stays below two.
    assert!(rules.split(&cube, 1, &stack).is_none());
    // Growth to two blocks unlocks absorption but leaves the fuse unarmed.
    cube.sulfur_cube.as_mut().unwrap().size = 2;
    let (single, _) = rules.split(&cube, 1, &stack).unwrap();
    assert_eq!(single.count, 1);
    assert_eq!(cube.sulfur_cube.unwrap().fuse, -1);
    // Contact damage from a hot cube is fixed at 1.0 via the hot damage type.
    let hit = rules.contact(1).unwrap();
    assert_eq!((hit.kind, hit.amount), ("minecraft:sulfur_cube_hot", 1.));
    Ok(())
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
