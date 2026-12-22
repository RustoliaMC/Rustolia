//! OozingMobEffect.onMobRemoved, normal slime sizing and AbstractCubeMob splits.
use super::*;
use crate::random::RandomSource;

// MobEffects.OOZING requests two, regardless of amplifier. A disabled
// cramming limit also skips the nearby entity query.
fn requested(max: i32, nearby: impl FnOnce(usize) -> usize) -> usize {
    let Some(limit) = crate::mobs::cramming_limit(max) else {
        return 2;
    };
    limit.saturating_sub(nearby(limit)).min(2)
}

fn local(chunks: &Chunks, live: &TickWorld, pos: ChunkPos) -> bool {
    chunks.get(&pos).is_some_and(|c| c.editable && !c.copied) && live.owns(pos)
}

fn spawn_size(random: &mut impl RandomSource, effective: f32) -> u8 {
    // Mob.finalizeSpawn draws the follow-range bonus and handedness
    // first. Slime disables AgeableMob's optional baby check.
    let _ = random.triangle(0., 0.11485000000000001);
    let _ = random.next_float();
    let mut scale = random.next_bounded(3);
    let special = ((effective - 2.) / 2.).clamp(0., 1.);
    if scale < 2 && random.next_float() < 0.5 * special {
        scale += 1;
    }
    1 << scale
}

impl Simulation {
    pub(super) fn finalize_slime(&self, random: &mut impl RandomSource) -> Kind {
        Kind::Slime(spawn_size(
            random,
            self.clock.effective_difficulty(self.difficulty()),
        ))
    }

    pub(super) fn finalize_magma_cube(&self, random: &mut impl RandomSource) -> Kind {
        Kind::MagmaCube(spawn_size(
            random,
            self.clock.effective_difficulty(self.difficulty()),
        ))
    }

    pub(super) fn summon_cube(&self, kind: Kind, pos: [f64; 3], egg: bool) -> io::Result<Mob> {
        farming::precipitation::with_level_random(|random| {
            // EntityType.create takes the yaw draw before finalizeSpawn.
            let yaw = if egg {
                let yaw = random.next_float() * 360.;
                if yaw >= 180. { yaw - 360. } else { yaw }
            } else {
                0.
            };
            let pose = EntityPose {
                pos,
                rotation: [yaw, 0.],
                ..Default::default()
            };
            let kind = match kind {
                Kind::Slime(_) => self.finalize_slime(random),
                Kind::MagmaCube(_) => self.finalize_magma_cube(random),
                _ => return Err(invalid("unsupported cube species")),
            };
            self.spawn_at(kind, pose, false)
        })
    }

    pub(super) fn approve_slime(
        &self,
        mob: &Mob,
        reason: SlimeSpawnReason,
        snapshot: impl FnOnce() -> Arc<ChunkData>,
    ) -> bool {
        let (Some(size), Some(listener)) = (mob.kind.cube_size(), &self.slime_spawn_events) else {
            return true;
        };
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let center = mob.pose.chunk();
        if !owner.owns(center) {
            return false;
        }
        let chunk = snapshot();
        chunk.pos() == center
            && listener(SlimeSpawnEvent {
                kind: mob.kind.id(),
                id: mob.id,
                uuid: mob.uuid,
                pose: mob.pose,
                health: mob.health,
                size,
                reason,
                chunk,
                owner,
            })
    }

    pub(super) fn ooze(&self, victim: &Mob, chunks: &Chunks, live: &TickWorld) -> io::Result<()> {
        let center = victim.pose.chunk();
        if !self.allowed(Kind::Slime(2)) || !local(chunks, live, center) {
            return Ok(());
        }
        let count = requested(self.clock.rules().max_entity_cramming, |limit| {
            let mut area = victim.body(victim.pose.pos);
            area.min = area.min.map(|x| x - 2.);
            area.max = area.max.map(|x| x + 2.);
            self.mob_snapshot(center)
                .iter()
                .filter(|group| {
                    group.first().is_some_and(|mob| {
                        let pos = mob.pose.chunk();
                        center.x.abs_diff(pos.x) <= 1
                            && center.z.abs_diff(pos.z) <= 1
                            && live
                                .tick_readiness(pos)
                                .is_some_and(|ready| ready.status != FullChunkStatus::Inaccessible)
                    })
                })
                .flat_map(|group| group.iter())
                .filter(|mob| {
                    matches!(mob.kind, Kind::Slime(_))
                        && mob.health > 0.
                        && mob.id != victim.id
                        && area.intersects_entity(&mob.body(mob.pose.pos))
                })
                .take(limit)
                .count()
        });
        if count == 0 {
            return Ok(());
        }
        let [x, y, z] = victim.pose.pos;
        let mut spawned = Vec::with_capacity(count);
        farming::precipitation::with_level_random(|random| {
            for _ in 0..count {
                let pose = EntityPose {
                    pos: [x, y + 0.5, z],
                    rotation: [random.next_float() * 360., 0.],
                    ..Default::default()
                };
                spawned.push(self.spawn_at(Kind::Slime(2), pose, false)?);
            }
            Ok(())
        })?;
        self.publish_slimes(spawned, chunks, SlimeSpawnReason::PotionEffect);
        Ok(())
    }

    fn publish_slimes(&self, mut spawned: Vec<Mob>, chunks: &Chunks, reason: SlimeSpawnReason) {
        // Do not retain the level random stream, a chunk guard, or the
        // mob publication lock through a synchronous listener.
        if self.slime_spawn_events.is_some() {
            spawned.retain(|mob| {
                self.approve_slime(mob, reason, || {
                    chunks[&mob.pose.chunk()].chunk.read().unwrap().clone()
                })
            });
        }
        let mut state = self.state.lock().unwrap();
        for mob in spawned {
            state.insert(mob);
        }
    }

    pub(super) fn split_slime(
        &self,
        victim: &Mob,
        child_size: u8,
        chunks: &Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        let child_size = match victim.kind.cube_size() {
            Some(0 | 1) => return Ok(()),
            Some(size) => size / 2,
            None => child_size,
        };
        let child_kind = match victim.kind {
            Kind::Slime(_) => Kind::Slime(child_size),
            Kind::MagmaCube(_) => Kind::MagmaCube(child_size),
            Kind::SulfurCube => Kind::SulfurCube,
            _ => return Err(invalid("unsupported cube split")),
        };
        if !self.allowed(child_kind) {
            return Ok(());
        }
        let [x, y, z] = victim.pose.pos;
        let spacing = victim.dimensions()[0] * 0.5;
        let mut random = victim.brain.rng();
        let mut count = victim.cube_split_count(&mut random);
        if count == 0 {
            return Ok(());
        }
        if let Some(listener) = &self.slime_split_events {
            let center = victim.pose.chunk();
            let Some(owner) = self.owner.upgrade() else {
                return Ok(());
            };
            if !local(chunks, live, center) {
                return Ok(());
            }
            let chunk = chunks[&center].chunk.read().unwrap().clone();
            let Some(edited) = listener(SlimeSplitEvent {
                kind: victim.kind.id(),
                id: victim.id,
                uuid: victim.uuid,
                pose: victim.pose,
                size: victim.kind.cube_size().unwrap_or(child_size * 2),
                count,
                chunk,
                owner,
            }) else {
                return Ok(());
            };
            if edited <= 0 {
                return Ok(());
            }
            count = edited;
        }
        // Paper permits any positive int. Never reserve memory from the
        // reply. The Z offset increases every two children, so stop once
        // no loaded local column can contain a later child.
        let end_z = if count > 4 {
            let center = victim.pose.chunk();
            let last = chunks
                .keys()
                .filter(|c| c.x.abs_diff(center.x) <= 1)
                .map(|c| c.z)
                .max()
                .unwrap_or(center.z);
            (f64::from(last) + 1.) * 16.
        } else {
            f64::INFINITY
        };
        let mut spawned = Vec::new();
        for i in 0..count {
            let dx = (f64::from(i % 2) - 0.5) * spacing;
            let dz = f64::from((i / 2) as f32 - 0.5) * spacing;
            if z + dz >= end_z {
                break;
            }
            let pose = EntityPose {
                pos: [x + dx, y + 0.5, z + dz],
                rotation: [random.next_float() * 360., 0.],
                ..Default::default()
            };
            if local(chunks, live, pose.chunk()) {
                // ConversionType.SPLIT_ON_DEATH copies active effects and
                // persistence before setSize(halfSize, true) restores full health.
                let mut child = self.spawn_at(child_kind, pose, victim.persistent)?;
                child.effects = victim.effects.clone();
                if child_kind == Kind::SulfurCube {
                    child.age = -24000;
                    child.resize_sulfur_cube(1);
                }
                child.health = child.max_health();
                spawned.push(child);
            }
        }
        self.publish_slimes(spawned, chunks, SlimeSpawnReason::SlimeSplit);
        Ok(())
    }
}

#[test]
fn slime_spawn_size_upgrades_only_non_maximal_draws() {
    use crate::random::LegacyRandomSource;
    let mut seen = [false; 5];
    for seed in 0..128 {
        let mut low = LegacyRandomSource::new(seed);
        let mut high = low.clone();
        let initial = spawn_size(&mut low, 1.);
        let upgraded = spawn_size(&mut high, 4.);
        assert_eq!(low.state().seed, high.state().seed);
        assert!(matches!(
            (initial, upgraded),
            (1, 1 | 2) | (2, 2 | 4) | (4, 4)
        ));
        seen[usize::from(initial)] = true;
        if initial != upgraded {
            seen[0] = true;
        }
    }
    assert_eq!(seen, [true, true, true, false, true]);
}

#[test]
fn oozing_cramming_and_slime_checkpoint() -> io::Result<()> {
    use crate::nbt::Tag;
    assert_eq!(requested(0, |_| unreachable!()), 2);
    for (limit, nearby, expected) in [(1, 0, 1), (24, 21, 2), (24, 23, 1), (24, 24, 0)] {
        assert_eq!(requested(limit, |_| nearby), expected);
    }
    let mut random = crate::random::XoroshiroRandomSource::new(1);
    for size in [1, 2, 4] {
        let mut mob = Mob::new(1, Kind::Slime(size), EntityPose::default(), false)?;
        mob.brain.was_on_ground = true;
        let mut tag = mob.save();
        assert_eq!(tag.get("Size"), Some(&Tag::Int(i32::from(size) - 1)));
        let restored = Mob::load(2, &tag)?;
        assert_eq!(mob.kind, restored.kind);
        assert!(restored.brain.was_on_ground);
        assert_eq!(restored.health, f32::from(size * size));
        assert_eq!(
            restored.dimensions(),
            [f64::from(0.52f32 * f32::from(size)); 2]
        );
        let (loot, xp) = restored.death_drops(
            &mut random,
            crate::mobs::LootCredit {
                player_kill: true,
                ..Default::default()
            },
            None,
        )?;
        assert_eq!(xp, i32::from(size));
        if size > 1 {
            assert!(loot.is_empty());
        }
        tag.insert("Size", Tag::Int(2));
        tag.insert("Health", Tag::Float(9f32.to_bits()));
        let mid = Mob::load(3, &tag)?;
        assert_eq!(mid.dimensions(), [f64::from(0.52f32 * 3.); 2]);
        tag.insert("Size", Tag::Int(128));
        assert!(Mob::load(4, &tag).is_err());
    }
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn oozing_removal_respects_cramming_and_splits_on_owner() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(80.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let mut settings = PlaySettings::default();
    settings.combat.remove_red_death_animation = false;
    let (send, events) = mpsc::channel();
    settings.slime_split_events = Some(Arc::new(move |event| {
        assert!(event.owner.owns(event.pose.chunk()));
        assert_eq!(event.chunk.pos(), event.pose.chunk());
        assert!((2..=4).contains(&event.count));
        send.send(event.id).unwrap();
        match (event.size, event.pose.pos[0] as i32) {
            (2, _) => Some(event.count),
            (4, 39) => None,
            (4, 41) => Some(-1),
            (4, 43) => Some(7),
            _ => unreachable!(),
        }
    }));
    let (send_spawn, spawns) = mpsc::channel();
    let siblings = std::sync::atomic::AtomicUsize::new(0);
    settings.slime_spawn_events = Some(Arc::new(move |event| {
        assert!(event.owner.owns(event.pose.chunk()));
        assert_eq!(event.chunk.pos(), event.pose.chunk());
        assert_eq!(event.health, f32::from(event.size * event.size));
        send_spawn
            .send((event.reason, event.size, event.id))
            .unwrap();
        match event.reason {
            SlimeSpawnReason::PotionEffect => true,
            SlimeSpawnReason::SlimeSplit => {
                event.size == 1 || siblings.fetch_add(1, std::sync::atomic::Ordering::Relaxed) != 0
            }
            _ => false,
        }
    }));
    let roster = Roster::default();
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    let (_other, _) = world.watch(ChunkPos::new(3, 2))?;
    world.time.as_ref().unwrap().edit_rules(
        &world,
        0,
        vec![
            (Rule::MobGriefing, Value::Bool(false)),
            (Rule::SpawnMobs, Value::Bool(false)),
            (Rule::MaxEntityCramming, Value::Int(1)),
        ],
        true,
    )?;
    let wait = |id| -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(3);
        while world.removed_mob(id).is_none() {
            world.call(CENTER, |_| ())?;
            assert!(Instant::now() < deadline, "victim not removed");
        }
        world.call(CENTER, |_| ())
    };
    let mobs = world.mobs.clone();
    let ids = world.call(CENTER, move |_| -> io::Result<[i32; 2]> {
        let sim = mobs.get().unwrap();
        let mut cow = sim.spawn(Kind::Cow, [46.5, 64., 40.], false)?;
        cow.effects.drink(&[crate::brewing::Effect {
            effect: "minecraft:oozing".into(),
            duration: 1,
            amplifier: 0,
            instant: false,
            ambient: false,
            visible: true,
            icon: true,
        }])?;
        cow.health = 0.;
        cow.death_ticks = 19;
        // Two removals in one tick. The first spawn must count against
        // the second victim's cramming check, even across a chunk seam.
        let mut other = sim.spawn(Kind::Cow, [48.25, 64., 40.], false)?;
        other.effects = cow.effects.clone();
        other.health = 0.;
        other.death_ticks = 19;
        let ids = [cow.id, other.id];
        let mut state = sim.state.lock().unwrap();
        state.insert(cow);
        state.insert(other);
        Ok(ids)
    })??;
    for id in ids {
        wait(id)?;
    }
    // Keep the split children alive while checking their count and size.
    world.time.as_ref().unwrap().edit_rules(
        &world,
        0,
        vec![(Rule::MaxEntityCramming, Value::Int(0))],
        true,
    )?;
    let mobs = world.mobs.clone();
    let id = world.call(CENTER, move |_| {
        let mut state = mobs.get().unwrap().state.lock().unwrap();
        let group = state.by_chunk.get_mut(&CENTER).unwrap();
        let slime = Arc::make_mut(group)
            .iter_mut()
            .find(|m| matches!(m.kind, Kind::Slime(_)))
            .unwrap();
        assert_eq!((slime.kind, slime.health), (Kind::Slime(2), 4.));
        slime.health = 0.;
        slime.death_ticks = 19;
        slime.id
    })?;
    wait(id)?;
    let groups = world.mob_snapshot(CENTER);
    let children = groups
        .iter()
        .flat_map(|group| group.iter())
        .filter(|mob| matches!(mob.kind, Kind::Slime(_)))
        .collect::<Vec<_>>();
    assert!((2..=4).contains(&children.len()));
    assert!(
        children
            .iter()
            .all(|child| child.kind == Kind::Slime(1) && child.health == 1.)
    );
    assert_eq!(events.try_recv().unwrap(), id);
    let mobs = world.mobs.clone();
    let parents = world.call(CENTER, move |_| -> io::Result<Vec<i32>> {
        let sim = mobs.get().unwrap();
        let mut ids = Vec::new();
        for x in [39., 41., 43.] {
            let mut mob = sim.spawn(Kind::Slime(4), [x, 64., 40.], false)?;
            mob.health = 0.;
            mob.death_ticks = 19;
            ids.push(mob.id);
            sim.state.lock().unwrap().insert(mob);
        }
        Ok(ids)
    })??;
    wait(*parents.last().unwrap())?;
    assert_eq!(events.try_iter().collect::<Vec<_>>(), parents);
    let groups = world.mob_snapshot(CENTER);
    let split = groups
        .iter()
        .flat_map(|group| group.iter())
        .filter(|mob| mob.kind == Kind::Slime(2))
        .count();
    assert_eq!(split, 6);
    let attempts: Vec<_> = spawns.try_iter().collect();
    assert_eq!(attempts[0], (SlimeSpawnReason::PotionEffect, 2, id));
    assert_eq!(
        attempts
            .iter()
            .filter(|(reason, size, _)| *reason == SlimeSpawnReason::SlimeSplit && *size == 2)
            .count(),
        7
    );
    let origin = [40., 64., 40.];
    let vetoed = world.summon(&view, "slime", origin)?;
    assert!(world.summon_egg(&view, "minecraft:slime", origin).is_err());
    let attempts: Vec<_> = spawns.try_iter().collect();
    assert_eq!(attempts.len(), 2);
    assert_eq!(
        (attempts[0].0, attempts[0].2),
        (SlimeSpawnReason::Command, vetoed)
    );
    assert_eq!(attempts[1].0, SlimeSpawnReason::SpawnerEgg);
    assert!(
        world
            .mob_snapshot(CENTER)
            .iter()
            .flat_map(|group| group.iter())
            .all(|mob| attempts.iter().all(|entry| entry.2 != mob.id))
    );
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn odd_sized_cube_children_use_floor_of_half_parent_size() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let (send, events) = mpsc::channel();
    let mut settings = PlaySettings::default();
    settings.slime_split_events = Some(Arc::new(move |event| {
        send.send((event.size, event.count)).unwrap();
        Some(event.count)
    }));
    let roster = Roster::default();
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let (_view, _) = world.watch(CENTER)?;
    let mobs = world.mobs.clone();
    world.call(CENTER, move |_| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        for kind in [Kind::Slime(1), Kind::Slime(3), Kind::MagmaCube(7)] {
            let mut parent = sim.spawn(kind, [40., 64., 40.], true)?;
            parent.health = 0.;
            parent.death_ticks = 19;
            sim.state.lock().unwrap().insert(parent);
        }
        Ok(())
    })??;
    for _ in 0..2 {
        let (size, count) = events.recv_timeout(Duration::from_secs(4)).unwrap();
        assert!((2..=4).contains(&count));
        let expected = match size {
            3 => Kind::Slime(1),
            7 => Kind::MagmaCube(3),
            _ => panic!("unexpected size {size}"),
        };
        world.call(CENTER, |_| ())?;
        let groups = world.mob_snapshot(CENTER);
        assert_eq!(
            groups
                .iter()
                .flat_map(|g| g.iter())
                .filter(|m| m.kind == expected && m.persistent && m.health > 0.)
                .count(),
            count as usize
        );
    }
    assert!(events.try_recv().is_err());
    executor.shutdown().unwrap();
    Ok(())
}
