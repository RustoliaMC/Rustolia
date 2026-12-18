//! MaceItem.hurtEnemy and the extra burst in ServerPlayer.checkFallDamage.
use super::*;
use crate::drops::wire;
use crate::play::world::farming::trample;

impl Player {
    pub(in crate::play::game::attack) fn smash(
        &mut self,
        session: &mut Session<'_>,
        grounded: bool,
        distance: f64,
    ) -> io::Result<()> {
        self.attack.impulse.smash(self.pose.pos);
        // The client drives horizontal movement. Its most recent position
        // delta is not server velocity. Only the attacker gets this packet.
        session.conn.send(
            wire::SET_ENTITY_MOTION,
            &wire::motion(session.slot.id, [0., f64::from(0.01f32), 0.]),
        )?;
        let name = if grounded {
            self.attack.smash_particles = true;
            if distance > 5. {
                "minecraft:item.mace.smash_ground_heavy"
            } else {
                "minecraft:item.mace.smash_ground"
            }
        } else {
            "minecraft:item.mace.smash_air"
        };
        let id = sound_id(session, name)?;
        session
            .world
            .effects
            .sound_at(self.pose.pos, id, sound::PLAYERS, 1., 1., None);
        session.flush_effects(true)
    }

    pub(in crate::play::game) fn smash_landing(
        &mut self,
        session: &mut Session<'_>,
        old: Pose,
    ) -> io::Result<()> {
        // ServerPlayer tests the accumulated fall before Entity adds the
        // landing movement. Suppressing particles still consumes the flag.
        let distance = self.life.state.fall_distance;
        if !self.pose.grounded || distance <= 0. || !self.attack.smash_particles {
            return Ok(());
        }
        self.attack.smash_particles = false;
        if session
            .world
            .visual_settings()
            .particles
            .disable_fall_particles
        {
            return Ok(());
        }
        let registry = session.registry;
        let block = |x, y, z| {
            let chunk = session.view.chunk(ChunkPos::new(x >> 4, z >> 4))?;
            registry.block_id(chunk.block(x, y, z)?)
        };
        let [x, y, z] = self.pose.pos;
        let legacy_y = (y - f64::from(0.2f32)).floor() as i32;
        let body = self.geometry().body(self.pose.pos);
        let [sx, sy, sz] = trample::support(registry, body, self.pose.pos, old.pos, &block)
            .unwrap_or([x.floor() as i32, legacy_y, z.floor() as i32]);
        // Entity.getOnPosLegacy retains the support Y for tall blocks.
        let tall = block(sx, sy, sz)
            .and_then(|id| registry.block_state(id))
            .is_some_and(|s| {
                s.name.ends_with("_fence")
                    || s.name.ends_with("_wall")
                    || s.name.ends_with("_fence_gate")
            });
        let y = if tall { sy } else { legacy_y };
        let Some(state) = block(sx, y, sz) else {
            return Ok(());
        };
        particles(
            session,
            "minecraft:block",
            Some(state),
            [f64::from(sx) + 0.5, f64::from(y) + 1., f64::from(sz) + 0.5],
            [0.3, 0.3, 0.3, 0.15, 0.15, 0.15],
            (50. * distance).min(200.) as usize,
        )
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn mace_feedback_orders_motion_sound_and_one_landing_burst() -> io::Result<()> {
    use std::io::Cursor;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let particle = registry
        .id("minecraft:particle_type", "minecraft:block")
        .unwrap();
    let settings = PlaySettings::default();
    for disabled in [false, true] {
        let dir = tempfile::tempdir()?;
        let (mut world, executor) = World::open(dir.path(), TickRate::new(20.).unwrap())?;
        world.registry = Some(registry.clone());
        world.visuals.particles.disable_fall_particles = disabled;
        world.visuals.particles.disable_new_combat_particles = !disabled;
        let roster = Roster::default();
        world.effects.attach(roster.entities())?;
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let profile = Profile {
            name: "Alex".into(),
            id: [3; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let (view, _) = world.watch(CENTER)?;
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player {
            pose: Pose {
                pos: [40.5, 64., 40.5],
                rotation: [0.; 2],
                grounded: false,
            },
            waiting: false,
            ..Default::default()
        };
        session.refresh(&player)?;
        slot.set_mob_active(true);
        player.smash(&mut session, false, 6.)?;
        assert!(!player.attack.smash_particles);
        let old = player.pose;
        for (distance, fall) in [(5., 2.5), (5.001, 9.)] {
            player.smash(&mut session, true, distance)?;
            player.life.state.fall_distance = 0.;
            player.pose.grounded = true;
            player.smash_landing(&mut session, old)?;
            assert!(player.attack.smash_particles);
            player.life.state.fall_distance = fall;
            player.smash_landing(&mut session, old)?;
            assert!(!player.attack.smash_particles);
            player.smash_landing(&mut session, old)?;
        }
        session.conn.flush_packets()?;
        let transport::Transport::Memory(stream) = session.conn.stream() else {
            unreachable!()
        };
        let mut client = Connection::new(Cursor::new(stream.get_ref().clone()));
        for (kind, count) in [("air", 0), ("ground", 125), ("ground_heavy", 200)] {
            let update = client.receive()?;
            assert_eq!(update.id, wire::SET_ENTITY_MOTION);
            assert_eq!(
                update.payload,
                wire::motion(slot.id, [0., f64::from(0.01f32), 0.])
            );
            let sound = client.receive()?;
            assert_eq!(sound.id, sound::SOUND);
            let name = format!("minecraft:item.mace.smash_{kind}");
            assert_eq!(
                varint(&mut sound.payload.as_slice(), 5)?,
                sound_id(&session, &name)? + 1
            );
            if count == 0 || disabled {
                continue;
            }
            let burst = client.receive()?;
            assert_eq!(burst.id, LEVEL_PARTICLES);
            let mut expected = Vec::new();
            put_varint(&mut expected, particle as usize);
            put_varint(
                &mut expected,
                registry
                    .default_block_state("minecraft:grass_block")
                    .unwrap() as usize,
            );
            expected.extend([0, 0]);
            for value in [40.5f64, 64., 40.5] {
                expected.extend(value.to_be_bytes());
            }
            for value in [0.3f32, 0.3, 0.3, 0.15, 0.15, 0.15] {
                expected.extend(value.to_be_bytes());
            }
            put_varint(&mut expected, count);
            expected.push(0);
            assert_eq!(burst.payload, expected);
        }
        assert_eq!(client.stream().position(), stream.position());
        // From a ten-block descent, only five blocks lie below the impact
        // point. Invulnerability rejects the first hit, then a successful
        // hit clears the cap so the third landing charges all ten blocks.
        player.attack.impulse.clear();
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        player.client_load.confirm();
        player.pose.pos[1] = 69.;
        player.pose.grounded = false;
        player.smash(&mut session, false, 6.)?;
        let mut from = player.pose;
        from.pos[1] = 67.;
        player.pose.pos[1] = 64.;
        player.pose.grounded = true;
        assert!(player.life.cooldown.apply(3.).is_some());
        for expected in [20., 18., 11.] {
            player.life.state.fall_distance = 7.;
            player.fall(&mut session, from)?;
            assert_eq!(player.life.state.health, expected);
            assert_eq!(player.life.state.fall_distance, 0.);
            player.life.cooldown = Default::default();
        }
        executor.shutdown().unwrap();
    }
    Ok(())
}

struct SmashPush {
    world: std::sync::Weak<crate::scheduler::TickWorld>,
    player: i32,
    center: [f64; 3],
    heavy: bool,
    expires: std::time::Instant,
}

static SMASH_PUSHES: std::sync::Mutex<Vec<SmashPush>> = std::sync::Mutex::new(Vec::new());

impl Player {
    pub(in crate::play::game::attack) fn smash_radial(
        &mut self,
        session: &Session<'_>,
        victim: i32,
        center: [f64; 3],
        heavy: bool,
    ) -> io::Result<()> {
        let live = &session.world.live;
        session
            .world
            .mace_smash_push(center, victim, session.slot.profile_id, heavy)?;
        let players = session.slot.roster.entities_for(session.slot.dimension());
        let now = std::time::Instant::now();
        let mut pushes = SMASH_PUSHES.lock().unwrap();
        pushes.retain(|push| push.expires > now);
        for target in players.mob_targets() {
            if target.id == victim
                || target.id == session.slot.id
                || World::mace_smash_impulse(center, target.pos, 1., heavy).is_none()
            {
                continue;
            }
            pushes.push(SmashPush {
                world: Arc::downgrade(live),
                player: target.id,
                center,
                heavy,
                expires: now + Duration::from_millis(500),
            });
        }
        Ok(())
    }

    pub(in crate::play::game) fn tick_mace_smash_push(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let live = Arc::downgrade(&session.world.live);
        let now = std::time::Instant::now();
        let mut pending = Vec::new();
        SMASH_PUSHES.lock().unwrap().retain(|push| {
            if push.expires <= now {
                return false;
            }
            if push.player == session.slot.id && push.world.ptr_eq(&live) {
                pending.push((push.center, push.heavy));
                return false;
            }
            true
        });
        if self.waiting
            || self.dead()
            || self.abilities.mode == GameMode::Spectator
            || self.abilities.flying
        {
            return Ok(());
        }
        let scale = crate::living_combat::knockback_after_resistance(
            1.,
            f64::from(self.life.armor.knockback_resistance),
        );
        let mut motion = self.flight_motion();
        let mut pushed = false;
        for (center, heavy) in pending {
            if let Some(push) = World::mace_smash_impulse(center, self.pose.pos, scale, heavy) {
                for (velocity, delta) in motion.iter_mut().zip(push) {
                    *velocity += delta;
                }
                pushed = true;
            }
        }
        if pushed {
            self.set_flight_motion(motion);
            session.tracked_motion(motion, true)?;
        }
        Ok(())
    }
}

#[test]
fn radial_smash_uses_three_dimensional_range_and_resistance() {
    let center = [4., 64., 2.];
    let target = [5., 65., 2.];
    let impulse = World::mace_smash_impulse(center, target, 1., false).unwrap();
    let reduced = World::mace_smash_impulse(center, target, 0.5, false).unwrap();
    let heavy = World::mace_smash_impulse(center, target, 1., true).unwrap();
    assert_eq!(reduced, impulse.map(|v| v * 0.5));
    assert_eq!(heavy, impulse.map(|v| v * 2.));
    assert!(impulse[0] > 0. && impulse[1] > 0. && impulse[2] == 0.);
    let power = crate::living_combat::mace_smash_knockback_power(2., 3.5);
    assert_eq!(impulse[1], 0.7 * power);
    assert!(World::mace_smash_impulse(center, target, 0., false).is_none());
    assert!(World::mace_smash_impulse(center, [4., 67.5, 2.], 1., false).is_none());
}
