//! InfestedMobEffect.onMobHurt. The victim supplies the count and angular
//! offsets from its own RNG. Only the initial yaw uses the level RNG.
use super::*;
use crate::random::RandomSource;

fn launch(rotation: [f32; 2], angle: f32) -> [f64; 3] {
    let [x, y, z] = crate::targeting::view_vector(rotation).map(|v| v as f32 * 0.3);
    // JOML Vector3f.rotateY derives its cosine from the rounded sine. The
    // sampled angles are in [-pi/2, pi/2], so the cosine is nonnegative.
    let sin = f64::from(angle).sin() as f32;
    let cos = (1. - sin * sin).sqrt();
    [x * cos + z * sin, y * 1.5, -x * sin + z * cos].map(f64::from)
}

impl World {
    pub(in crate::play) fn infested_silverfish(
        &self,
        [x, y, z]: [f64; 3],
        rotation: [f32; 2],
        height: f64,
        angles: &[f32],
    ) -> io::Result<usize> {
        if (self.copied() && !self.in_place_java())
            || self.mobs.get().is_none()
            || angles.is_empty()
        {
            return Ok(0);
        }
        if angles.len() > 2
            || angles
                .iter()
                .any(|a| !a.is_finite() || a.abs() > std::f32::consts::FRAC_PI_2)
        {
            return Err(invalid("invalid infested launch angles"));
        }
        let pose = EntityPose {
            pos: [x, y + height * 0.5, z],
            rotation,
            ..Default::default()
        };
        pose.validate()?;
        if !self.mounted_spawn_chunk_editable(pose.chunk())? {
            return Ok(0);
        }
        let angles = angles.to_vec();
        let mobs = self.mobs.clone();
        // Damage may occur after a pearl transfer before the connection has
        // switched views. Take a short ticket on the actual victim position.
        crate::play::roster::Slot::on_region(&self.live, pose.chunk(), move || {
            let sim = mobs.get().unwrap();
            // TRIGGERED checks peaceful difficulty, without natural spawn rules.
            if !sim.allowed(Kind::Silverfish) {
                return Ok(0);
            }
            let mut spawned = Vec::new();
            sim.stage_silverfish(pose, &angles, &mut spawned)?;
            let count = spawned.len();
            sim.publish_silverfish(sim.state.lock().unwrap(), spawned);
            Ok(count)
        })?
    }
}

impl Simulation {
    fn stage_silverfish(
        &self,
        pose: EntityPose,
        angles: &[f32],
        spawned: &mut Vec<Mob>,
    ) -> io::Result<()> {
        farming::precipitation::with_level_random(|random| {
            for &angle in angles {
                let spawn = EntityPose {
                    motion: launch(pose.rotation, angle),
                    rotation: [random.next_float() * 360., 0.],
                    ..pose
                };
                spawned.push(self.spawn_at(Kind::Silverfish, spawn, false)?);
            }
            Ok(())
        })
    }

    pub(super) fn hurt_effects(
        &self,
        chunks: &Chunks,
        mob: &mut Mob,
        previous: u32,
        spawned: &mut Vec<Mob>,
    ) -> io::Result<()> {
        self.check_mob_protection(chunks, mob);
        if mob.damage_sequence != previous {
            self.hit_sound(mob);
        }
        if std::mem::take(&mut mob.golem.cracked) {
            self.play_sound(
                "minecraft:entity.iron_golem.damage",
                6,
                mob.pose.pos,
                1.,
                1.,
            );
        }
        let hits = std::mem::take(&mut mob.brain.infested_hits);
        if hits > 0 {
            let mut random = mob.brain.rng();
            let difficulty = self.difficulty();
            for _ in 0..hits {
                let angles = mob.effects.infested_angles(&mut random, difficulty);
                if !angles.is_empty() {
                    let mut pose = mob.pose;
                    pose.pos[1] += mob.dimensions()[1] * 0.5;
                    pose.grounded = false;
                    self.stage_silverfish(pose, &angles, spawned)?;
                }
            }
            mob.brain.random = random.state().seed;
        }
        if !mob.brain.reinforcement_targets.is_empty() {
            self.reinforce(chunks, mob, spawned)?;
        }
        Ok(())
    }

    // Publish after replacing the old groups, under the same lock. A new
    // silverfish or reinforcement cannot be overwritten by its source group
    // or ticked twice.
    pub(super) fn publish_silverfish(
        &self,
        mut state: std::sync::MutexGuard<'_, State>,
        spawned: Vec<Mob>,
    ) {
        let mut sounds = Vec::with_capacity(spawned.len());
        for mob in spawned {
            if mob.kind == Kind::Silverfish {
                sounds.push(mob.pose.pos);
            }
            state.insert(mob);
        }
        drop(state);
        for pos in sounds {
            self.infested_sound(pos);
        }
    }
}

#[test]
fn infested_silverfish_motion_and_storage() -> io::Result<()> {
    use std::f32::consts::FRAC_PI_2;
    let speed = f64::from(0.3f32);
    assert_eq!(launch([0., 0.], 0.), [0., 0., speed]);
    assert_eq!(launch([0., 0.], -FRAC_PI_2), [-speed, 0., 0.]);
    assert_eq!(launch([0., -90.], 0.)[1], f64::from(0.3f32 * 1.5));
    let mob = Mob::new(1, Kind::Silverfish, EntityPose::default(), false)?;
    let loaded = Mob::load(2, &mob.save())?;
    assert_eq!(
        (loaded.kind, loaded.health, loaded.kind.speed()),
        (Kind::Silverfish, 8., 0.25)
    );
    let mut rng = crate::random::XoroshiroRandomSource::new(42);
    assert_eq!(
        loaded.death_drops(
            &mut rng,
            crate::mobs::LootCredit {
                player_kill: true,
                ..Default::default()
            },
            None
        )?,
        (vec![], 5)
    );
    Ok(())
}

#[cfg(test)]
fn infest(mob: &mut Mob) -> io::Result<()> {
    mob.effects.drink(&[crate::brewing::Effect {
        effect: "minecraft:infested".into(),
        duration: 100,
        amplifier: 0,
        ambient: false,
        visible: true,
        icon: true,
        instant: false,
    }])?;
    Ok(())
}

#[test]
fn infested_mob_counts_accepted_hits_only() -> io::Result<()> {
    let mut mob = Mob::new(1, Kind::Cow, EntityPose::default(), false)?;
    infest(&mut mob)?;
    assert!(mob.hurt_thrown(&crate::registry::terrain_registry(&[]), 2, None, [0.; 2]));
    assert!(!mob.hurt_thrown(&crate::registry::terrain_registry(&[]), 3, None, [0.; 2]));
    assert!(mob.hurt_magic(
        &crate::registry::terrain_registry(&[]),
        1.,
        4,
        None,
        |_| unreachable!()
    ));
    assert!(mob.hurt_void(&crate::registry::terrain_registry(&[])));
    assert!(!mob.hurt_void(&crate::registry::terrain_registry(&[])));
    assert_eq!((mob.damage_sequence, mob.brain.infested_hits), (1, 3));
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn infested_mob_melee_and_lethal_followup_publish_once() -> io::Result<()> {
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
    let (view, _) = world.watch(CENTER)?;
    let clock = world.live.control(CENTER).unwrap();
    clock.post(crate::tick::Action::Pause).unwrap();
    let simulation = world.mobs.clone();
    let entity = world.call(CENTER, move |_| -> io::Result<i32> {
        let sim = simulation.get().unwrap();
        let mut mob = sim.spawn(Kind::Cow, [40.5, 64., 42.5], false)?;
        let id = mob.id;
        mob.age = -100;
        infest(&mut mob)?;
        // java.util.Random seed 25. After the two hurt-pitch draws the
        // first roll is 0.0537256 (two), the second is 0.0744767 (one).
        mob.brain.random = crate::random::LegacyRandomSource::new(25).state().seed;
        sim.state.lock().unwrap().insert(mob);
        Ok(id)
    })??;
    assert!(clock.is_frozen());
    let mut hit = Hit {
        entity,
        player: 1,
        uuid: [7; 16],
        eye: [40.5, 65.62, 40.5],
        reach: 3.,
        damage: 1.,
        knockback: [0.; 2],
        sweep: None,
        critical: false,
        cooled: 1.,
        disable_shield: false,
    };
    for (damage, accepted, count) in [(1., true, 2), (1., false, 2), (20., true, 3)] {
        hit.damage = damage;
        let (outcome, kills) = world.hit_mob(&view, hit.clone())?.unwrap();
        assert_eq!(
            (outcome.hurt, kills),
            (accepted, usize::from(damage == 20.))
        );
        let groups = world.mob_snapshot(CENTER);
        let group = &groups[0];
        assert_eq!(group.len(), count + 1);
        assert_eq!((group[0].id, group[0].brain.infested_hits), (entity, 0));
        for fish in &group[1..] {
            assert_eq!((fish.kind, fish.ticks), (Kind::Silverfish, 0));
            assert_eq!(fish.pose.pos, [40.5, 64. + f64::from(0.7f32) * 0.5, 42.5]);
        }
    }
    executor.shutdown().unwrap();
    Ok(())
}
