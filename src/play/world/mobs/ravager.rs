//! Attack, stun and roar counters advance after travel. Resolve the roar
//! against the staged tick so later movement cannot undo an earlier push.
use super::*;
use crate::mobs::{Strike, Target, roar_area};
use crate::random::RandomSource;

#[derive(Default)]
pub(super) struct Batch {
    roars: Vec<Strike>,
    ore_steps: Vec<(i32, crate::play::HitMob)>,
    terrain_contacts: Vec<(
        i32,
        crate::play::HitMob,
        crate::registry::CollisionBox,
        bool,
    )>,
}

impl Batch {
    pub(super) fn tick(&mut self, sim: &Simulation, mob: &mut Mob) {
        if mob.kind != Kind::Ravager {
            return;
        }
        let dimensions = mob.dimensions();
        let Some(r) = &mut mob.ravager else { return };
        if r.immobile() {
            r.speed = 0.;
        } else {
            let goal = if mob.brain.prey.is_some() { 0.35 } else { 0.3 };
            r.speed += (goal - r.speed) * 0.1;
        }
        if r.roar > 0 {
            r.roar -= 1;
            if r.roar == 10 {
                r.events[2] = r.events[2].wrapping_add(1);
                self.roars.push(Strike {
                    dimensions,
                    kind: Kind::Ravager,
                    source: mob.id,
                    uuid: mob.uuid,
                    target: 0,
                    pose: mob.pose,
                    health: mob.health,
                    damage: 6.,
                    burning: false,
                    armed: false,
                    trial_knockback: false,
                    baby_zombie: false,
                });
            }
        }
        r.attack = r.attack.saturating_sub(1);
        if r.stun > 0 {
            r.stun -= 1;
            // The client handles the visible stun particles. Consume the
            // same server RNG draws for its otherwise discarded particles.
            let mut random = mob.brain.rng();
            if random.next_bounded(6) == 0 {
                random.next_double();
                random.next_double();
            }
            mob.brain.random = random.state().seed;
            if r.stun == 0 {
                r.roar = 20;
                sim.play_sound("minecraft:entity.ravager.roar", 5, mob.pose.pos, 1., 1.);
            }
        }
        let collided = std::mem::take(&mut r.collided);
        if sim.clock.rules().mob_griefing && travels(collided, mob.pose.motion) {
            self.terrain_contacts
                .push((mob.id, actor(mob), mob.body(mob.pose.pos), collided));
        }
    }

    pub(super) fn roar(
        &mut self,
        chunks: &Chunks,
        sim: &Simulation,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        deaths: &mut Vec<Mob>,
        silverfish: &mut Vec<Mob>,
    ) -> io::Result<()> {
        for hit in &self.roars {
            let area = roar_area(hit.pose.pos);
            for cell in grid(hit.pose.chunk()) {
                let Some(victims) = next.get_mut(&cell) else {
                    continue;
                };
                for mob in victims {
                    if mob.kind == Kind::Ravager
                        || mob.health <= 0.
                        || !area.intersects_entity(&mob.body(mob.pose.pos))
                    {
                        continue;
                    }
                    if !matches!(mob.kind, Kind::Evoker | Kind::Vindicator | Kind::Pillager) {
                        let [x, _, z] = mob.pose.pos;
                        let push = sweep::push(mob, [x - hit.pose.pos[0], z - hit.pose.pos[2]]);
                        let prior = mob.damage_sequence;
                        if mob.hurt_by_mob(&sim.registry, 6., push, hit.source) {
                            if mob.kind == Kind::Villager {
                                mob.villager.hurt_by(hit.uuid);
                            }
                            sim.hurt_effects(chunks, mob, prior, silverfish)?;
                            if mob.health <= 0. {
                                deaths.push(mob.clone());
                            }
                        }
                    }
                    if mob.kind != Kind::Shulker {
                        let push = strong(hit.pose.pos, mob.pose.pos);
                        for (v, d) in mob.pose.motion.iter_mut().zip(push) {
                            *v += d;
                        }
                        mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
                    }
                }
            }
        }
        // The previous poses are still live here. Capture genuine steps,
        // then defer block callbacks until the movement batch is published.
        for (key, group) in next.iter() {
            let Some(loaded) = chunks
                .get(key)
                .filter(|c| sim.gameplay_editable(c) && c.writing.strong_count() == 0)
            else {
                continue;
            };
            let terrain = loaded.chunk.read().unwrap().clone();
            for mob in group.iter().filter(|m| m.health > 0. && m.pose.grounded) {
                let [x, y, z] = mob.pose.pos;
                let Some(block) =
                    terrain.block(x.floor() as i32, (y - 0.2).floor() as i32, z.floor() as i32)
                else {
                    continue;
                };
                if (*block.name() == "minecraft:redstone_ore"
                    || *block.name() == "minecraft:deepslate_redstone_ore")
                    && farming::light_ore(block).is_some()
                    && !sim
                        .state
                        .lock()
                        .unwrap()
                        .by_chunk
                        .get(key)
                        .is_some_and(|old| {
                            old.iter().any(|m| {
                                m.id == mob.id && m.pose.grounded && m.pose.pos == mob.pose.pos
                            })
                        })
                {
                    self.ore_steps.push((mob.id, actor(mob)));
                }
            }
        }
        Ok(())
    }

    pub(super) fn publish(
        self,
        sim: &Simulation,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        players: &[Target],
    ) -> io::Result<()> {
        for hit in self.roars {
            let area = roar_area(hit.pose.pos);
            for target in players {
                if target.vulnerable
                    && area.intersects_entity(&target.body)
                    && live.owns(ChunkPos::new(
                        (target.pos[0].floor() as i32) >> 4,
                        (target.pos[2].floor() as i32) >> 4,
                    ))
                {
                    sim.players.mob_contact(
                        roster::MobContact::RavagerRoar,
                        Strike {
                            target: target.id,
                            ..hit
                        },
                    );
                }
            }
        }
        if !self.ore_steps.is_empty() {
            let mut steps = self.ore_steps;
            steps.sort_unstable_by_key(|(id, _)| *id);
            sim.ore_steps(chunks, ground, flow, steps)?;
        }
        // Sample launches before the projectile pass, including flights
        // that can reach the target in their first tick.
        if let Some(circuit) = sim.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            sim.trident_contacts(chunks, live, ground, power)?;
        }
        for (id, source, body, collided) in self.terrain_contacts {
            let pos = source.pose.chunk();
            if !live.owns(pos) || !sim.clock.rules().mob_griefing {
                continue;
            }
            let uuid = source.uuid;
            sim.trample_crops(chunks, ground, flow, (id, &source), body)?;
            if collided && !farming::ravager_leaves(sim, chunks, ground, flow, id, source, body)? {
                let mut state = sim.state.lock().unwrap();
                if let Some(group) = state.by_chunk.get_mut(&pos)
                    && let Some(i) = group.iter().position(|m| {
                        m.id == id && m.uuid == uuid && m.health > 0. && m.pose.grounded
                    })
                {
                    let mob = &mut Arc::make_mut(group)[i];
                    let power = mob.jump_power(1.);
                    mob.pose.motion[1] = mob.pose.motion[1].max(f64::from(power));
                    mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
                }
            }
        }
        Ok(())
    }
}

fn strong(from: [f64; 3], to: [f64; 3]) -> [f64; 3] {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    let dd = (dx * dx + dz * dz).max(0.001);
    [dx / dd * 4., 0.2, dz / dd * 4.]
}

pub(super) fn bite_impulse(victim: &mut Mob, yaw: f32, strength: f64) {
    let power = strength * victim.knockback_scale();
    if power == 0. {
        return;
    }
    let (s, c) = crate::physics::sin_cos_degrees(yaw);
    let [x, y, z] = victim.pose.motion;
    let scale = power / f64::from(s).hypot(f64::from(c));
    victim.pose.motion = [
        x * 0.5 - f64::from(s) * scale,
        if victim.pose.grounded {
            (y * 0.5 + power).min(0.4)
        } else {
            y
        },
        z * 0.5 + f64::from(c) * scale,
    ];
    victim.brain.impulse_revision = victim.brain.impulse_revision.wrapping_add(1);
}

impl World {
    /// The connection resolves the actual block (including plugin vetoes).
    /// Recheck the same live attacker on its owner before consuming its RNG.
    pub(in crate::play) fn block_ravager(
        &self,
        view: &View,
        hit: &Strike,
        defender: [f64; 3],
    ) -> io::Result<Option<[f64; 3]>> {
        let simulation = self.mobs.clone();
        let center = view.center;
        let live = self.live.clone();
        let (id, uuid) = (hit.source, hit.uuid);
        self.call(center, move |chunks| {
            let sim = simulation.get()?;
            let mut state = sim.state.lock().unwrap();
            for key in grid(center) {
                if !live.owns(key)
                    || !chunks
                        .get(&key)
                        .is_some_and(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
                {
                    continue;
                }
                let Some(group) = state.by_chunk.get_mut(&key) else {
                    continue;
                };
                let Some(i) = group.iter().position(|mob| {
                    mob.id == id && mob.uuid == uuid && mob.health > 0. && mob.kind == Kind::Ravager
                }) else {
                    continue;
                };
                let mob = &mut Arc::make_mut(group)[i];
                let r = mob.ravager.as_mut()?;
                if r.roar != 0 {
                    return None;
                }
                let pos = mob.pose.pos;
                let mut random = mob.brain.rng();
                let stun = random.next_double() < 0.5;
                mob.brain.random = random.state().seed;
                if !stun {
                    return Some(strong(pos, defender));
                }
                r.stun = 40;
                r.events[1] = r.events[1].wrapping_add(1);
                let mut push = [0.; 3];
                let dx = defender[0] - pos[0];
                let dz = defender[2] - pos[2];
                let distance = dx.abs().max(dz.abs());
                if distance >= f64::from(0.01f32) {
                    let root = distance.sqrt();
                    for (axis, d) in [(0, dx), (2, dz)] {
                        push[axis] = d / root * (1. / root).min(1.) * f64::from(0.05f32);
                        mob.pose.motion[axis] -= push[axis];
                    }
                    mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
                }
                drop(state);
                sim.play_sound("minecraft:entity.ravager.stunned", 5, pos, 1., 1.);
                return Some(push);
            }
            None
        })
    }
}

/// Reconcile against the live groups, never a copy of the rider kept by
/// the vehicle. Dead or absent partners release their seat this tick.
pub(super) fn position_riders_with_players(
    next: &mut HashMap<ChunkPos, Vec<Mob>>,
    players: &[crate::mobs::Target],
    owner: &TickWorld,
) {
    position_riders_at(next, |id| players.iter().find(|player| player.id == id).filter(|player| {
        owner.owns(EntityPose { pos: player.pos, ..Default::default() }.chunk())
    }));
}

#[cfg(test)]
pub(super) fn position_riders(next: &mut HashMap<ChunkPos, Vec<Mob>>) {
    position_riders_at(next, |_| None);
}

fn position_riders_at<'a>(
    next: &mut HashMap<ChunkPos, Vec<Mob>>,
    player: impl Fn(i32) -> Option<&'a crate::mobs::Target>,
) {
    let mut riders = std::collections::BTreeMap::new();
    for group in next.values_mut() {
        for mut rider in group.extract_if(.., |m| m.brain.mob_mount.is_some()) {
            let previous = rider.brain.previous_rider_id.take().unwrap_or(rider.id);
            riders.insert(previous, rider);
        }
    }
    let mut positioned = Vec::new();
    for mount in next.values_mut().flatten() {
        place_riders(mount, &mut riders, &mut positioned);
    }
    // A rider whose mount died can still carry its own passengers.
    while let Some((&id, _)) = riders
        .iter()
        .find(|(_, rider)| {
            rider
                .brain
                .mob_mount
                .is_none_or(|mount| !riders.contains_key(&mount))
        })
        .or_else(|| riders.first_key_value())
    {
        let mut rider = riders.remove(&id).unwrap();
        if let Some(target) = rider.brain.mob_mount.and_then(&player) {
            rider.pose.pos = target.pos;
            rider.pose.pos[1] = target.body.max[1];
            rider.pose.motion = [0.; 3];
            rider.pose.grounded = false;
            rider.fall_distance = 0.;
        } else {
            rider.brain.mob_mount = None;
            rider.brain.boarding_cooldown = 60;
        }
        place_riders(&mut rider, &mut riders, &mut positioned);
        positioned.push(rider);
    }
    for rider in positioned {
        next.entry(rider.pose.chunk()).or_default().push(rider);
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn plugin_rider_follows_player_and_detaches_when_player_leaves() -> io::Result<()> {
    alerts::ground_test(true, |sim, live, _, key, _| {
        let players = sim.players.mob_targets();
        let player = &players[0];
        let mut rider = sim.spawn(Kind::Cow, [40.5, 64., 40.5], false)?;
        rider.brain.mob_mount = Some(player.id);
        let mut next = HashMap::from([(key, vec![rider])]);
        position_riders_with_players(&mut next, &players, live);
        let rider = &next[&key][0];
        assert_eq!(rider.brain.mob_mount, Some(player.id));
        assert_eq!(rider.pose.pos, [player.pos[0], player.body.max[1], player.pos[2]]);
        position_riders_with_players(&mut next, &[], live);
        assert_eq!(next[&key][0].brain.mob_mount, None);
        Ok(())
    })
}

fn place_riders(
    mount: &mut Mob,
    remaining: &mut std::collections::BTreeMap<i32, Mob>,
    positioned: &mut Vec<Mob>,
) {
    let seats = [mount.mob_passenger(), mount.camel.rear_mob.take()];
    mount.set_mob_passenger(None);
    for id in seats.into_iter().flatten() {
        if !remaining.get(&id).is_some_and(|rider| {
            mount.health > 0. && rider.health > 0. && rider.brain.mob_mount == Some(mount.id)
        }) {
            continue;
        }
        let mut rider = remaining.remove(&id).unwrap();
        if mount.mob_passenger().is_none() {
            mount.set_mob_passenger(Some(rider.id));
        } else {
            mount.camel.rear_mob = Some(rider.id);
        }
        rider.ride_jockey(mount);
        place_riders(&mut rider, remaining, positioned);
        positioned.push(rider);
    }
}

fn actor(mob: &Mob) -> crate::play::HitMob {
    crate::play::HitMob {
        uuid: mob.uuid,
        kind: mob.kind.id(),
        pose: mob.pose,
        health: mob.health,
    }
}

fn travels(collided: bool, [x, _, z]: [f64; 3]) -> bool {
    collided || x != 0. || z != 0.
}

#[test]
fn horizontal_travel_includes_blocked_attempts_but_not_vertical_falls() {
    assert!(travels(true, [0.; 3]));
    assert!(travels(false, [0., 0., -0.1]));
    assert!(!travels(false, [0., -1., 0.]));
    assert!(farming::leaf_name("minecraft:flowering_azalea_leaves"));
    assert!(!farming::leaf_name("minecraft:oak_log"));
}

impl Simulation {
    pub(in crate::play::world) fn ravager_crop(state: &BlockState) -> bool {
        matches!(
            state.name().to_string_lossy().as_str(),
            "minecraft:wheat"
                | "minecraft:carrots"
                | "minecraft:potatoes"
                | "minecraft:beetroots"
                | "minecraft:torchflower_crop"
                | "minecraft:pitcher_crop"
                | "minecraft:melon_stem"
                | "minecraft:pumpkin_stem"
                | "minecraft:nether_wart"
        )
    }

    pub(in crate::play::world) fn snifflet(
        &self,
        [x, y, z]: [i32; 3],
        chunk: &Arc<ChunkData>,
    ) -> io::Result<Option<Mob>> {
        let mut baby = self.spawn(
            Kind::Sniffer,
            [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
            true,
        )?;
        baby.age = -48_000;
        baby.spawn_origin = Some(crate::mobs::SpawnOrigin::Egg);
        Ok(self
            .approve_creature(&baby, crate::play::CreatureSpawnReason::Egg, || {
                chunk.clone()
            })
            .then_some(baby))
    }

    pub(in crate::play::world) fn frogspawn_contacts(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
    ) -> Vec<crate::registry::CollisionBox> {
        let active = |key| {
            live.owns(key)
                && live
                    .tick_readiness(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
        };
        let mut bodies = Vec::new();
        {
            let falls = self.falls.lock().unwrap();
            if !falls.is_empty() {
                for group in chunks
                    .entity_ticking_keys()
                    .iter()
                    .filter(|&&key| active(key))
                    .filter_map(|key| falls.get(key))
                {
                    for fall in group.iter() {
                        let mut body = fall.body();
                        // The falling pass has already applied drag. Include
                        // cells crossed between samples on fast descents.
                        if fall.ticks > 0 && !fall.pose.grounded && fall.pose.motion[1] < 0. {
                            body.max[1] -= (fall.pose.motion[1] / f64::from(0.98f32)).max(-4.);
                        }
                        bodies.push(body);
                    }
                }
            }
        }
        let boats = self.boats.lock().unwrap();
        if !boats.is_empty() {
            for boat in chunks
                .entity_ticking_keys()
                .iter()
                .filter(|&&key| active(key))
                .filter_map(|key| boats.get(key))
                .flatten()
            {
                if !boat.is_cart() {
                    bodies.push(boat.body());
                }
            }
        }
        bodies
    }

    pub(in crate::play::world) fn trident_contacts(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        power: &circuit::Simulation,
    ) -> io::Result<()> {
        let groups = {
            let shots = self.shots.lock().unwrap();
            chunks.entity_groups(live, &shots)
        };
        for (_, group) in groups {
            for flight in group.iter() {
                let shot = &flight.shot;
                if flight.pending_launch
                    || !matches!(shot.kind, crate::thrown::Kind::Arrow(a) if a.trident)
                {
                    continue;
                }
                let Some(hit) = farming::pointed::impact(self, chunks, shot) else {
                    continue;
                };
                if !self.trident_may_shatter(chunks, shot, flight.shooter, hit.pos) {
                    continue;
                }
                let source = if self.entity_change_block_events.is_some() {
                    let contact = crate::thrown::Hit::Block(hit.pos, hit.face as usize);
                    self.projectile_snapshot(chunks, shot, flight.shooter, contact)
                        .map(|event| crate::play::EntityChangeSource::Projectile(Box::new(event)))
                } else {
                    None
                };
                farming::pointed::shatter(self, chunks, ground, power, hit.pos, source)?;
            }
        }
        Ok(())
    }
}

#[test]
fn ravager_crops_include_mature_plants_and_exclude_soil() {
    assert!(Simulation::ravager_crop(
        &BlockState::new("minecraft:wheat").with_property("age", "7")
    ));
    assert!(!Simulation::ravager_crop(&BlockState::new(
        "minecraft:farmland"
    )));
}

#[test]
fn ravager_crop_contact_leaves_hedges_intact_and_collision_still_jumps() -> io::Result<()> {
    thrown::projectile_region(|sim, chunks, live, ground| {
        let mut ravager = sim.spawn(Kind::Ravager, [39.9, 70., 40.5], false)?;
        ravager.pose.grounded = true;
        ravager.pose.motion = [0., 0., 0.1];
        let key = ravager.pose.chunk();
        let body = ravager.body(ravager.pose.pos);
        let hedge_x = (body.max[0] + 0.2).floor() as i32;
        assert!(f64::from(hedge_x) > body.max[0]);
        let leaf = BlockState::new("minecraft:oak_leaves")
            .with_property("distance", "7")
            .with_property("persistent", "true")
            .with_property("waterlogged", "false");
        let crop = BlockState::new("minecraft:wheat").with_property("age", "7");
        let crop_at = [40, 70, 40];
        let hedge_at = [hedge_x, 71, 40];
        let set = |chunks: &Chunks, [x, y, z]: [i32; 3], block: BlockState| -> io::Result<()> {
            let mut chunk = chunks[&key].chunk.write().unwrap();
            Arc::make_mut(&mut chunk)
                .set_block(x, y, z, block)
                .map_err(io::Error::other)?;
            Ok(())
        };
        let name = |chunks: &Chunks, [x, y, z]: [i32; 3]| {
            chunks[&key]
                .chunk
                .read()
                .unwrap()
                .block(x, y, z)
                .unwrap()
                .name()
                .to_string_lossy()
        };
        set(chunks, crop_at, crop.clone())?;
        set(chunks, hedge_at, leaf.clone())?;
        let mut batch = Batch::default();
        batch.tick(sim, &mut ravager);
        sim.state.lock().unwrap().insert(ravager.clone());
        batch.publish(sim, chunks, live, ground, None, &[])?;
        assert_eq!(name(chunks, crop_at), "minecraft:air");
        assert_eq!(name(chunks, hedge_at), "minecraft:oak_leaves");

        // A collision with a crop but no leaves must still attempt the jump.
        set(chunks, crop_at, crop)?;
        set(chunks, hedge_at, BlockState::new("minecraft:air"))?;
        ravager.ravager.as_mut().unwrap().collided = true;
        ravager.pose.motion = [0.; 3];
        let mut batch = Batch::default();
        batch.tick(sim, &mut ravager);
        batch.publish(sim, chunks, live, ground, None, &[])?;
        assert_eq!(name(chunks, crop_at), "minecraft:air");
        let motion = || sim.state.lock().unwrap().by_chunk[&key][0].pose.motion[1];
        assert!(motion() > 0.);

        // Destroying a leaf suppresses the fallback jump.
        {
            let mut state = sim.state.lock().unwrap();
            Arc::make_mut(state.by_chunk.get_mut(&key).unwrap())[0]
                .pose
                .motion[1] = 0.;
        }
        set(chunks, hedge_at, leaf)?;
        ravager.ravager.as_mut().unwrap().collided = true;
        let mut batch = Batch::default();
        batch.tick(sim, &mut ravager);
        batch.publish(sim, chunks, live, ground, None, &[])?;
        assert_eq!(name(chunks, hedge_at), "minecraft:air");
        assert_eq!(motion(), 0.);
        Ok(())
    })
}

#[test]
fn fast_trident_respects_projectile_breaking_and_entity_change_cancellation() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};
    use crate::nbt::Compound;
    for (enabled, veto, breaks) in [
        (false, false, false),
        (true, true, false),
        (true, false, true),
    ] {
        let called = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = called.clone();
        let settings = PlaySettings {
            entity_change_block_events: Some(Arc::new(move |_| {
                observed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                !veto
            })),
            ..PlaySettings::default()
        };
        thrown::projectile_region_with(
            settings,
            |world| {
                world.install_circuit(false, 4096, None);
                world.time.as_ref().unwrap().edit_rules(
                    world,
                    -1,
                    vec![(Rule::ProjectilesCanBreakBlocks, Value::Bool(enabled))],
                    false,
                )?;
                Ok(())
            },
            move |sim, chunks, live, ground| {
                let power = sim.circuit.upgrade().unwrap();
                let power = power.get().unwrap();
                let at = [40, 70, 40];
                let state = BlockState::new("minecraft:pointed_dripstone")
                    .with_property("vertical_direction", "up")
                    .with_property("thickness", "tip")
                    .with_property("waterlogged", "false");
                {
                    let mut chunk = chunks[&CENTER].chunk.write().unwrap();
                    Arc::make_mut(&mut chunk)
                        .set_block(40, 70, 40, state)
                        .map_err(io::Error::other)?;
                }
                sim.summon_record(
                    chunks,
                    Some(ground),
                    "minecraft:trident",
                    EntityPose {
                        pos: [39.5, 70.25, 40.5],
                        motion: [1.5, 0., 0.],
                        ..Default::default()
                    },
                    Compound::new(),
                )?;
                sim.trident_contacts(chunks, live, ground, power)?;
                sim.tick_shots(chunks, live, ground, None)?;
                sim.trident_contacts(chunks, live, ground, power)?;
                let chunk = chunks[&CENTER].chunk.read().unwrap();
                let [x, y, z] = at;
                assert_eq!(
                    *chunk.block(x, y, z).unwrap().name() == "minecraft:air",
                    breaks
                );
                assert_eq!(
                    called.load(std::sync::atomic::Ordering::Relaxed),
                    usize::from(enabled)
                );
                Ok(())
            },
        )?;
    }
    Ok(())
}
