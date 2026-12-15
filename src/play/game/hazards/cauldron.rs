//! Layered cauldrons and powder snow in Entity.applyEffectsFromBlocks.
use super::*;
use crate::protocol::sound;
use crate::random::RandomSource;

impl Player {
    pub(super) fn cauldron_burn_sound(&mut self, session: &Session<'_>) -> io::Result<()> {
        let pitch = 2.0 + self.random.next_float() * 0.4;
        self.cauldron_player_sound(session, "minecraft:entity.generic.burn", 0.4, pitch)
    }

    pub(super) fn extinguish_contacts(
        &mut self,
        session: &Session<'_>,
        contact: &Contact,
        before_fire: i32,
    ) -> io::Result<()> {
        if self.life.exposure.fire > 0 {
            // Player.fireImmune() is false. Fire resistance and fireDamage
            // gate hurtServer, not the cauldron's isOnFire check.
            let mut clear = contact.water || contact.powder;
            for (pos, block) in &contact.extinguishers {
                match block {
                    // PowderSnowBlock schedules the clear independently of
                    // permission and the block event, after all callbacks.
                    Extinguisher::Powder => {
                        session.world.melt_player_powder(
                            &session.view,
                            *pos,
                            session.slot,
                            session.level_time.game_time(),
                        )?;
                    }
                    Extinguisher::Layered(state, level) => {
                        if session.world.extinguish_cauldron(
                            &session.view,
                            *pos,
                            state.clone(),
                            *level,
                            session.slot,
                            session.level_time.game_time(),
                        )? {
                            clear = true;
                            break;
                        }
                    }
                }
            }
            // Entity.applyEffectsFromBlocks runs rain after inside-block
            // actions, including a cancelled cauldron level change.
            if clear
                || session.world.rain_on_player(
                    &session.view,
                    self.pose.pos,
                    self.geometry().body(self.pose.pos).max[1],
                )
            {
                // A new ignition from a negative cooldown followed by
                // clearFire leaves zero until the next inside-block pass.
                self.life.exposure.fire = if before_fire < 0 { 0 } else { -20 };
            }
        }
        // Java samples wasOnFire after the base tick decrements the timer.
        // A fresh ignition extinguished in the same pass makes no hiss.
        let exposure = &self.life.exposure;
        let thawed = contact.lava_cauldron && exposure.frozen > 0 && !exposure.freeze_locked;
        if (before_fire > 1 && exposure.fire <= 0) || thawed {
            let pitch = 1.6 + (self.random.next_float() - self.random.next_float()) * 0.4;
            self.cauldron_player_sound(
                session,
                "minecraft:entity.generic.extinguish_fire",
                0.7,
                pitch,
            )?;
        }
        Ok(())
    }

    fn cauldron_player_sound(
        &self,
        session: &Session<'_>,
        name: &str,
        volume: f32,
        pitch: f32,
    ) -> io::Result<()> {
        let id = session
            .registry
            .id("minecraft:sound_event", name)
            .ok_or_else(|| invalid("missing player cauldron sound"))?;
        session
            .world
            .effects
            .sound_at(self.pose.pos, id, sound::PLAYERS, volume, pitch, None);
        Ok(())
    }
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn burning_player_melts_powder_per_block_before_extinguishing() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};
    use std::io::Cursor;
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::new(50.).unwrap())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.effects.attach(roster.entities())?;
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let time = time::Time::start(root.path(), &registry, &world, None)?;
    world.time = Some(time.clone());
    let (sender, hits) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        entity_change_block_events: Some(Arc::new(move |event| {
            assert!(matches!(event.source, EntityChangeSource::Player(uuid) if uuid == [3; 16]));
            assert!(event.owner.owns(event.chunk.pos()));
            assert!(!event.default_cancelled);
            assert_eq!(*event.old.name(), "minecraft:powder_snow");
            assert_eq!(*event.new.name(), "minecraft:air");
            sender.send(event.pos).unwrap();
            event.pos[0] == 48
        })),
        ..Default::default()
    };
    world.install_mobs(
        root.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let profile = Profile {
        name: "Ember".into(),
        id: [3; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (view, _) = world.watch(CENTER)?;
    time.edit_rules(
        &world,
        0,
        vec![(Rule::MobGriefing, Value::Bool(false))],
        true,
    )?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player::default();
    player.abilities.change_mode(GameMode::Survival, true);
    player.client_load.confirm();
    player.pose.pos = [47.875, 64., 40.5];
    session.refresh(&player)?;
    let snow = BlockState::new("minecraft:powder_snow");
    let left = [47, 64, 40];
    let right = [48, 64, 40];
    for pos in [left, right] {
        assert!(world.set_block(&session.view, pos, snow.clone())?);
    }
    player.life.exposure.fire = 1; // expires in baseTick
    player.tick_hazards(&mut session, false)?;
    assert!(hits.try_recv().is_err());
    player.life.exposure.fire = 3;
    player.tick_hazards(&mut session, false)?;
    assert_eq!(hits.try_iter().collect::<Vec<_>>(), [left, right]);
    assert_eq!(session.view.block(left), Some(snow));
    assert_eq!(*session.view.block(right).unwrap().name(), "minecraft:air");
    assert_eq!(player.life.exposure.fire, -20);
    assert_eq!(player.life.exposure.frozen, 2);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn cauldron_contact_checks_fill_height_veto_powder_and_lava() {
    use crate::fluids::containers::Reason;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = tempfile::tempdir().unwrap();
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap());
    let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap()).unwrap();
    world.registry = Some(registry.clone());
    let roster = Roster::default();
    world.effects.attach(roster.entities()).unwrap();
    let profile = Profile {
        name: "Ember".into(),
        id: [3; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile).unwrap().unwrap();
    let veto = AtomicBool::new(true);
    world.cauldron_events = Some(Arc::new(move |event, reason| {
        assert_eq!(reason, Reason::Extinguish);
        assert_eq!(event.source, events::CauldronSource::Player([3; 16]));
        (!veto.swap(false, Ordering::Relaxed)).then_some(event.new)
    }));
    let time = time::Time::start(dir.path(), &registry, &world, None).unwrap();
    let (view, _) = world.watch(CENTER).unwrap();
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let settings = PlaySettings::default();
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player::default();
    player.abilities.change_mode(GameMode::Survival, true);
    player.client_load.confirm();
    let pos = [42, 64, 40];
    player.pose.pos = [42.5, 64.9375, 40.5];
    session.refresh(&player).unwrap();
    let snow = BlockState::new("minecraft:powder_snow_cauldron").with_property("level", "3");
    let water = BlockState::new("minecraft:water_cauldron").with_property("level", "2");
    assert!(world.set_block(&session.view, pos, snow.clone()).unwrap());
    player.life.exposure.fire = 4;
    player.tick_hazards(&mut session, false).unwrap(); // exactly at surface
    player.pose.pos[1] = 64.25;
    player.tick_hazards(&mut session, false).unwrap(); // veto
    assert_eq!(session.view.block(pos), Some(snow));
    assert_eq!(player.life.exposure.fire, 2);
    assert!(slot.effects.drain(true).unwrap().is_empty());
    player.tick_hazards(&mut session, false).unwrap();
    assert_eq!(session.view.block(pos), Some(water.clone()));
    assert_eq!(player.life.exposure.fire, -20);
    let packets = slot.effects.drain(true).unwrap();
    assert_eq!(packets.len(), 1);
    let mut payload = packets[0].payload.as_slice();
    let id = registry
        .id(
            "minecraft:sound_event",
            "minecraft:entity.generic.extinguish_fire",
        )
        .unwrap();
    assert_eq!(varint(&mut payload, 5).unwrap(), id + 1);
    assert_eq!(payload[0], sound::PLAYERS);
    assert_eq!(&payload[13..17], &0.7f32.to_be_bytes());

    player.abilities.change_mode(GameMode::Spectator, true);
    player.life.exposure.fire = 3;
    player.tick_hazards(&mut session, false).unwrap();
    assert_eq!(session.view.block(pos), Some(water));
    assert!(
        world
            .set_block(
                &session.view,
                pos,
                BlockState::new("minecraft:lava_cauldron")
            )
            .unwrap()
    );
    player.abilities.change_mode(GameMode::Creative, true);
    player.tick_hazards(&mut session, false).unwrap();
    assert_eq!(player.life.exposure.fire, 1);
    assert_eq!(player.life.state.health, 20.);
    assert!(slot.effects.drain(true).unwrap().is_empty());
    player.abilities.change_mode(GameMode::Survival, true);
    player.life.exposure.frozen = 20;
    player.tick_hazards(&mut session, false).unwrap();
    assert_eq!(player.life.exposure.fire, 300);
    assert_eq!(player.life.exposure.frozen, 0);
    assert_eq!(player.life.state.health, 16.);
    assert_eq!(slot.effects.drain(true).unwrap().len(), 2);
    executor.shutdown().unwrap();
}
