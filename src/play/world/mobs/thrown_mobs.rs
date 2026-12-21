//! Snowball.onHitEntity and ThrownEgg.onHitEntity. The player-only
//! Canvas knockback switches do not apply to non-player living entities.
use super::*;
use crate::thrown::{Hit as Contact, Thrown};

impl Simulation {
    // A mob has no player mailbox. Commit the move only while both endpoints
    // and the same live UUID are still owned by this region.
    pub(super) fn land_mob_pearl(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        id: i32,
        uuid: [u8; 16],
        destination: [f64; 3],
    ) {
        let to = EntityPose {
            pos: destination,
            ..Default::default()
        }
        .chunk();
        let editable = |pos| {
            live.owns(pos)
                && chunks
                    .get(&pos)
                    .is_some_and(|c| self.gameplay_editable(c) && c.writing.strong_count() == 0)
        };
        if !editable(to) || !crate::play::game::allowed(destination) {
            return;
        }
        let mut state = self.state.lock().unwrap();
        let Some((from, index)) = state.by_chunk.iter().find_map(|(&key, group)| {
            group
                .iter()
                .position(|m| {
                    m.id == id
                        && m.uuid == uuid
                        && m.health > 0.
                        && m.kind != Kind::Shulker
                        && m.brain.cart.is_none()
                        && m.brain.mob_mount.is_none()
                        && !m.rider_ids().iter().any(Option::is_some)
                })
                .map(|i| (key, i))
        }) else {
            return;
        };
        if !editable(from) {
            return;
        }
        let group = Arc::make_mut(state.by_chunk.get_mut(&from).unwrap());
        let mut mob = group.remove(index);
        if group.is_empty() {
            state.by_chunk.remove(&from);
        }
        mob.pose.pos = destination;
        mob.pose.grounded = false;
        mob.fall_distance = 0.;
        mob.pose.motion[1] = 0.;
        state.insert(mob);
    }

    pub(super) fn spit_hit(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        shot: &Thrown,
        llama: &Mob,
        victim: i32,
    ) -> io::Result<()> {
        if self.players.shot_player(victim, live).is_some() {
            self.players.mob_contact(
                crate::play::roster::MobContact::Spit(shot.id, shot.uuid, shot.pose),
                crate::mobs::Strike {
                    source: llama.id,
                    kind: llama.kind,
                    uuid: llama.uuid,
                    pose: llama.pose,
                    health: llama.health,
                    dimensions: llama.dimensions(),
                    target: victim,
                    damage: 1.,
                    armed: false,
                    burning: false,
                    trial_knockback: false,
                    baby_zombie: false,
                },
            );
            return Ok(());
        }
        self.thrown_hit(chunks, Some(ground), shot, victim)
    }

    pub(super) fn hit_with_shot(
        &self,
        chunks: &Chunks,
        shot: &Thrown,
        victim: i32,
    ) -> io::Result<()> {
        self.thrown_hit(chunks, None, shot, victim)
    }

    pub(super) fn hit_with_snowball(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        shot: &Thrown,
        victim: i32,
    ) -> io::Result<()> {
        self.thrown_hit(chunks, Some(ground), shot, victim)
    }

    fn thrown_hit(
        &self,
        chunks: &Chunks,
        ground: Option<&ground::Ground>,
        shot: &Thrown,
        victim: i32,
    ) -> io::Result<()> {
        if shot.hit != Some(Contact::Entity(victim)) {
            return Ok(());
        }
        // The clip margin grows to 0.3 along each axis. Its far corner
        // still lies within a block of the real body, including at a seam.
        // Spit advances to the end of its movement vector after contact.
        let spit = shot.kind == crate::thrown::Kind::Spit;
        let reach = if spit { 3. } else { 1. };
        let Some((pos, index, mut mob)) =
            self.target(chunks, shot.pose.chunk(), victim, shot.pose.pos, reach)
        else {
            return Ok(());
        };
        let Some(live) = self.owner.upgrade() else {
            return Ok(());
        };
        if chunks[&pos].copied || !live.owns(pos) {
            return Ok(());
        }
        let shooter = self.players.shot_player(shot.owner, &live);
        let attacker = (shooter.is_some() || ((shot.snow_golem || spit) && shot.owner != 0))
            .then_some(shot.owner);
        if shooter.is_some_and(|player| mob.likes(player)) {
            return Ok(());
        }
        let sequence = mob.damage_sequence;
        if mob.kind == Kind::Enderman {
            mob.brain.enderman.escape = Some("INDIRECT");
            self.publish_impacts(
                vec![Impact {
                    pos,
                    index,
                    mob,
                    sequence,
                }],
                Vec::new(),
            );
            return Ok(());
        }
        // Projectile returns its current velocity. LivingEntity negates
        // that direction before knockback, then subtracts the impulse.
        let [x, _, z] = shot.pose.motion;
        let impulse = sweep::push(&mut mob, [-x, -z]).map(|v| -v);
        if let Some(ground) = ground
            && (spit || mob.kind == Kind::Blaze)
        {
            let accepted = if spit {
                mob.projectile_contact(
                    &self.registry,
                    1.,
                    shot.id,
                    attacker,
                    impulse,
                    "minecraft:spit",
                )
            } else {
                mob.thrown_damage(&self.registry, 3., shot.id, attacker, impulse)
            };
            if !accepted {
                return Ok(());
            }
            mob.record_direct(shot.id, shot.kind.id(), shot.pose.pos);
            if let Some(uuid) = shooter {
                mob.kill_credit = Some((uuid, 100));
            }
            let killed = mob.health <= 0.;
            // tick_shots already holds the rewards checkpoint guard.
            self.publish_area_impacts(
                chunks,
                ground,
                vec![Impact {
                    pos,
                    index,
                    mob,
                    sequence,
                }],
            )?;
            if killed
                && let Some(uuid) = shooter
                && let Some(name) = self.players.shooter_name(shot.owner, uuid)
            {
                self.clock.score_mob_kill(&name);
            }
        } else if mob.hurt_thrown(&self.registry, shot.id, attacker, impulse) {
            // A zero hit cannot produce a death or require a ground store.
            self.commit_impacts(
                chunks,
                None,
                shooter,
                vec![Impact {
                    pos,
                    index,
                    mob,
                    sequence,
                }],
            )?;
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn thrown_hits_react_across_a_chunk_edge_without_losing_health() -> io::Result<()> {
    use crate::player_data::Item;
    use crate::random::LegacyRandomSource;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Alex".into(),
                id: [9; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let owner = slot.id;
    let simulation = world.mobs.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = simulation.get().unwrap();
        let mut cow = sim.spawn(Kind::Cow, [48.2, 64., 40.5], false)?;
        let victim = cow.id;
        cow.pose.grounded = true;
        cow.in_love = 200;
        cow.love_cause = Some([3; 16]);
        let target = cow.body(cow.pose.pos);
        let health = cow.health;
        sim.state.lock().unwrap().insert(cow);
        let mut random = LegacyRandomSource::new(41);
        let air = sim
            .registry
            .block_id(&BlockState::new("minecraft:air"))
            .unwrap();
        for (id, name) in [(77, "snowball"), (78, "egg")] {
            let mut shot = Thrown::launch(
                id,
                owner,
                Item::new(name, 1)?,
                EntityPose {
                    pos: [47., 64., 40.5],
                    ..Default::default()
                },
                0.7,
                &mut random,
            )?;
            shot.pose.motion = [1.5, 0., 0.];
            assert!(shot.step(&sim.registry, None, |_| Some(air), [(victim, target)]));
            assert_eq!(shot.pose.chunk(), CENTER);
            assert_eq!(shot.hit, Some(Contact::Entity(victim)));
            sim.hit_with_shot(chunks, &shot, victim)?;
        }
        let (_, _, mut cow) = sim
            .target(chunks, CENTER, victim, [48.2, 64., 40.5], 1.)
            .unwrap();
        assert_eq!(cow.health, health);
        assert_eq!((cow.in_love, cow.love_cause), (0, Some([3; 16])));
        assert_eq!(cow.pose.motion, [f64::from(0.4f32), 0.4, 0.]);
        assert_eq!(cow.kill_credit, Some(([9; 16], 100)));
        assert_eq!((cow.hurt_ticks, cow.damage_sequence), (10, 1));
        assert_eq!(cow.damage_type, "minecraft:thrown");
        assert_eq!(
            (cow.attacker, cow.damage_projectile),
            (Some(owner), Some(77))
        );
        // A stronger hit can follow immediately, preserving the paired
        // damage event, until the next full hit replaces the source.
        assert!(cow.hurt(&sim.registry, 1., [0.; 2], Some(owner)));
        assert_eq!(cow.health, health - 1.);
        assert_eq!(cow.damage_projectile, Some(77));
        for _ in 0..10 {
            cow.advance_damage();
        }
        assert!(cow.hurt(&sim.registry, 1., [0.; 2], Some(owner)));
        assert_eq!(cow.damage_projectile, None);
        Ok(())
    })??;
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
