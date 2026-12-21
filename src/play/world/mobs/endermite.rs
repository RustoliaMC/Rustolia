//! ThrownEnderpearl's successful player teleport callback.
use super::*;
use crate::queue::Priority;
use crate::random::RandomSource;
use std::sync::OnceLock;

impl World {
    /// Called from the connection before pearl damage. Roll on the destination
    /// owner, but spawn at the original position with the final rotation.
    pub(in crate::play) fn pearl_endermite(
        &self,
        destination: ChunkPos,
        origin: [f64; 3],
        rotation: [f32; 2],
    ) -> io::Result<bool> {
        if (self.copied() && !self.in_place_java())
            || self.mobs.get().is_none()
            || !game::allowed(origin)
        {
            return Ok(false);
        }
        let mobs = self.mobs.clone();
        let pose = EntityPose {
            pos: origin,
            rotation,
            ..Default::default()
        };
        if !self.mounted_spawn_chunk_editable(pose.chunk())? {
            return Ok(false);
        }
        // A listener can redirect the teleport beyond the pearl's ticket.
        // The player keeps the old view until the position is acknowledged.
        crate::play::roster::Slot::on_region(&self.live, destination, move || {
            let draw = farming::precipitation::with_level_random(|rng| Ok(rng.next_float()))?;
            spawn_on_pearl(mobs, pose, draw)
        })?
    }
}

fn spawn_on_pearl(
    mobs: Arc<OnceLock<Simulation>>,
    pose: EntityPose,
    draw: f32,
) -> io::Result<bool> {
    if draw >= 0.05 {
        return Ok(false);
    }
    let Some(sim) = mobs.get() else {
        return Ok(false);
    };
    // ServerLevel.isSpawningMonsters. TRIGGERED does not run the natural
    // spawn rules, which would reject a nearby player or bright light.
    let rules = sim.clock.rules();
    if !rules.spawn_mobs || !rules.spawn_monsters || !sim.allowed(Kind::Endermite) {
        return Ok(false);
    }
    let Some(live) = sim.owner.upgrade() else {
        return Ok(false);
    };
    let mite = sim.spawn_at(Kind::Endermite, pose, false)?;
    // The destination draw may have to cross regions. Retain the origin
    // publication through the handoff, and read it only on its owner.
    // No plugin means even a dormant origin can accept a new resident.
    let origin = if sim.creature_spawn_events.is_some() {
        let Some(published) = sim
            .published
            .lock()
            .unwrap()
            .get(&mite.pose.chunk())
            .and_then(Weak::upgrade)
        else {
            return Ok(false);
        };
        Some(published)
    } else {
        None
    };
    // A tick ticket follows the origin across splits. The dormant group
    // starts ageing only on activation.
    match live.queue_or_execute(mite.pose.chunk(), Priority::Normal, move || {
        let sim = mobs.get().unwrap();
        if !sim.allowed(Kind::Endermite) {
            return;
        }
        if let Some(origin) = origin
            && !sim.approve_creature(&mite, events::CreatureSpawnReason::EnderPearl, || {
                // A reactivated origin may already have a newer publication.
                let current = sim
                    .published
                    .lock()
                    .unwrap()
                    .get(&mite.pose.chunk())
                    .and_then(Weak::upgrade)
                    .unwrap_or(origin);
                current.read().unwrap().clone()
            })
        {
            return;
        }
        sim.state.lock().unwrap().insert(mite);
    }) {
        Ok(_) => Ok(true),
        // Saturating the optional remote spawn must not cancel pearl damage.
        Err(crate::scheduler::ScheduleError::QueueFull) => Ok(false),
        Err(error) => Err(io::Error::other(error)),
    }
}

#[test]
fn pearl_endermite_lifetime_pauses_and_round_trips() -> io::Result<()> {
    use crate::nbt::Tag;
    let mut mite = Mob::new(1, Kind::Endermite, EntityPose::default(), false)?;
    assert_eq!((mite.health, mite.kind.speed()), (8., 0.25));
    let mut rng = crate::random::XoroshiroRandomSource::new(42);
    assert_eq!(
        mite.death_drops(
            &mut rng,
            crate::mobs::LootCredit {
                player_kill: true,
                ..Default::default()
            },
            None
        )?,
        (vec![], 3)
    );
    assert_eq!(
        mite.death_drops(
            &mut rng,
            crate::mobs::LootCredit {
                player_kill: false,
                ..Default::default()
            },
            None
        )?,
        (vec![], 0)
    );
    for _ in 0..2399 {
        assert!(!mite.endermite_expired());
    }
    mite.persistent = true;
    assert!(!mite.endermite_expired());
    let mut tag = mite.save();
    assert_eq!(tag.get("Lifetime"), Some(&Tag::Int(2399)));
    let mut resumed = Mob::load(2, &tag)?;
    assert!(!resumed.endermite_expired());
    resumed.persistent = false;
    assert!(resumed.endermite_expired());
    tag.insert("Lifetime", Tag::Int(-1));
    assert!(Mob::load(3, &tag).is_err());
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn pearl_endermite_obeys_rules_and_returns_to_unwatched_origin() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};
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
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let pose = EntityPose {
        pos: [4096.5, 64., -4096.5],
        rotation: [30., -10.],
        ..Default::default()
    };
    let roll = |draw| {
        let mobs = world.mobs.clone();
        world.call(CENTER, move |_| spawn_on_pearl(mobs, pose, draw))?
    };
    assert!(!roll(0.05)?);
    let time = world.time.as_ref().unwrap();
    for rule in [Rule::SpawnMobs, Rule::SpawnMonsters] {
        time.edit_rules(&world, 0, vec![(rule, Value::Bool(false))], true)?;
        assert!(!roll(0.)?);
        if rule == Rule::SpawnMobs {
            // A listener redirected the pearl before the client switched
            // views. Infested still triggers here with natural spawns off.
            let destination = ChunkPos::new(-256, 256);
            assert!(!world.pearl_endermite(destination, pose.pos, pose.rotation)?);
            let pos = [-4095.5, 64., 4096.5];
            let angles = [0., std::f32::consts::FRAC_PI_2];
            assert_eq!(world.infested_silverfish(pos, [0., 0.], 1.5, &angles)?, 2);
            let groups = world.mob_snapshot(destination);
            assert_eq!(groups.len(), 1);
            let fish = &groups[0];
            assert_eq!(fish.len(), 2);
            assert_ne!(fish[0].id, fish[1].id);
            let speed = f64::from(0.3f32);
            assert_eq!(fish[0].pose.motion, [0., 0., speed]);
            assert_eq!(fish[1].pose.motion, [speed, 0., 0.]);
            for mob in fish.iter() {
                assert_eq!((mob.kind, mob.ticks), (Kind::Silverfish, 0));
                assert_eq!(mob.pose.pos, [-4095.5, 64.75, 4096.5]);
                assert!((0.0..360.0).contains(&mob.pose.rotation[0]));
                assert!(!mob.persistent);
            }
        }
        time.edit_rules(&world, 0, vec![(rule, Value::Bool(true))], true)?;
    }
    assert!(roll(0.0499)?);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let groups = world.mob_snapshot(pose.chunk());
        if let Some(group) = groups.first() {
            assert_eq!(group.len(), 1);
            let mite = &group[0];
            assert_eq!(
                (mite.kind, mite.pose, mite.ticks),
                (Kind::Endermite, pose, 0)
            );
            assert!(!mite.persistent);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "missing endermite on the original owner"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    executor.shutdown().unwrap();
    Ok(())
}
