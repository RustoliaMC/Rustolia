//! Apply a resolved splash or cloud dose on the receiving connection. Instant
//! harm uses ServerPlayer.hurtServer. Timed effects use addEffect directly.
use super::*;
use crate::effects::{Delivery, Event, splash_intensity, water_bottle_contact};
use crate::protocol::sound;
use crate::random::RandomSource;

impl Player {
    pub(super) fn tick_splashes(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let slot = session.slot;
        for hit in slot.splashes.try_iter().take(roster::THROWN_CAPACITY) {
            if self.waiting
                || self.dead()
                || !self.client_load.ready()
                || self.abilities.mode == GameMode::Spectator
            {
                continue;
            }
            let Some(cell) = slot.entity_handle().attached_chunk() else {
                continue;
            };
            let Some(region) = session.world.live.owner(cell) else {
                continue;
            };
            let [x, _, z] = hit.point;
            if session
                .world
                .live
                .owner(ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4))
                != Some(region)
            {
                continue;
            }
            let body = self.geometry().body(self.pose.pos);
            if hit.extinguish
                && self.life.exposure.fire > 0
                && water_bottle_contact(hit.point, body, self.pose.pos)
            {
                self.life.exposure.fire = 0;
                let pitch = 1.6 + (self.random.next_float() - self.random.next_float()) * 0.4;
                if let Some(id) = session.registry.id(
                    "minecraft:sound_event",
                    "minecraft:entity.generic.extinguish_fire",
                ) {
                    session.world.effects.sound_at(
                        self.pose.pos,
                        id,
                        sound::PLAYERS,
                        0.7,
                        pitch,
                        None,
                    );
                }
            }
            // Recheck geometry at receipt, but keep the approved dose. Cloud
            // contact uses its original radius before any recipient shrank it.
            let delivery = match hit.dose {
                Some(roster::PotionDose::Splash {
                    ticks,
                    intensity,
                    duration_scale,
                }) if splash_intensity(hit.point, ticks, body).is_some() => {
                    Delivery::Splash(intensity, duration_scale)
                }
                Some(roster::PotionDose::Cloud {
                    radius,
                    duration_scale,
                    approved,
                }) if approved || crate::effects::cloud::contact(hit.point, radius, body, self.pose.pos) => {
                    Delivery::Cloud(duration_scale)
                }
                _ => continue,
            };
            let events = self.potion_events(
                session,
                &hit.effects,
                delivery,
                hit.shooter.as_ref().map(|p| p.id),
                hit.cause,
            )?;
            for event in events {
                if self.dead() {
                    break;
                }
                if let Event::Harm(amount) = event {
                    if let Some(owner) = &hit.shooter {
                        let teams = session.time.teams();
                        let team = teams.by_member(&owner.name);
                        if !players::allowed_by_team(
                            session.level_time.rules().pvp,
                            team.map(|t| t.friendly_fire),
                            team.is_some_and(|t| t.players.contains(&slot.name)),
                        ) {
                            continue;
                        }
                    }
                    self.hurt_from(
                        session,
                        "indirect_magic",
                        amount as f32,
                        Some(Impact::Potion(&hit)),
                    )?;
                } else {
                    self.effect_events(session, vec![event])?;
                }
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires the vanilla registry and brewing snapshots"]
fn splash_water_and_timed_effects_work_with_pvp_disabled_but_harm_needs_pvp() -> io::Result<()> {
    use crate::auxiliary::EntityPose;
    use crate::brewing::{Brewing, VANILLA_BREWING};
    use crate::gamerules::{Rule, Value};
    use crate::player_data::Item;
    use crate::random::LegacyRandomSource;
    use crate::thrown::Thrown;
    use std::io::Cursor;

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    world.registry = Some(registry.clone());
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Alex".into(),
                id: [8; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let (view, _) = world.watch(CENTER)?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    let instant = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = instant.clone();
    let listener: PlayerControls = Arc::new(move |_, action| {
        let mut reply = ControlReply::default();
        if let PlayerControl::EffectTick {
            kind: Kind::InstantDamage,
            amplifier: 0,
        } = action
        {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            reply.cancelled = true;
        } else if let PlayerControl::EffectChange {
            source,
            cause,
            new: Some(effect),
            ..
        } = action
        {
            log.lock().unwrap().push((source, cause, effect.duration));
            reply.cancelled = true;
        }
        reply
    });
    let settings = PlaySettings::default();
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player {
        waiting: false,
        ..Default::default()
    };
    player.abilities.change_mode(GameMode::Survival, true);
    player.client_load.confirm();
    player.life.exposure.fire = 40;
    session.refresh(&player)?;
    slot.set_mob_active(true);
    let (tx, rx) = std::sync::mpsc::channel();
    assert!(slot.entity_handle().execute(
        2,
        move |_| {
            let _ = tx.send(());
        },
        None
    ));
    rx.recv_timeout(Duration::from_secs(5)).unwrap();

    let pos = player.pose.pos;
    let brewing = Brewing::load(VANILLA_BREWING, &registry)?;
    let splash = |name: &str, lingering: bool| -> io::Result<()> {
        let mut item = Item::new(
            if lingering {
                "lingering_potion"
            } else {
                "splash_potion"
            },
            1,
        )?;
        item.set_potion(name, &registry)?;
        let mut shot = Thrown::launch(
            66,
            slot.id,
            item,
            EntityPose {
                pos,
                ..Default::default()
            },
            1.,
            &mut LegacyRandomSource::new(31),
        )?;
        shot.hit = Some(crate::thrown::Hit::Entity(slot.id));
        let players = roster.entities();
        let live = world.live.clone();
        let water = name == "water";
        let effects = brewing
            .effects(&shot.item.potion().unwrap())
            .unwrap()
            .to_vec();
        let cloud = lingering.then_some(crate::play::CloudProposal {
            id: 67,
            uuid: [5; 16],
            pos,
        });
        let create = lingering && !effects.is_empty();
        assert_eq!(
            slot.on_owner(&world.live, move || players
                .splash(&shot, &effects, &live, water, None, cloud))?,
            (true, true, create, None, None)
        );
        Ok(())
    };
    let pvp = |value| {
        time.edit_rules(
            &world,
            slot.id,
            vec![(Rule::Pvp, Value::Bool(value))],
            false,
        )
    };
    pvp(false)?;
    splash("poison", true)?;
    assert!(slot.splashes.try_recv().is_err());
    splash("water", true)?;
    let water = slot.splashes.try_recv().unwrap();
    assert!(water.extinguish && water.dose.is_none());
    splash("water", false)?;
    splash("poison", false)?;
    splash("harming", false)?;
    player.tick_splashes(&mut session)?;
    assert_eq!(player.life.exposure.fire, 0);
    let poison = player.life.effects.get(Kind::Poison).unwrap();
    assert_eq!(poison.current().duration, 900);
    assert_eq!(player.life.state.health, 20.);
    assert_eq!(player.life.last_hurt_by_player, None);

    let dose = |name: &str| -> io::Result<()> {
        use crate::effects::cloud::{Cloud, Step};
        let players = roster.entities();
        let live = world.live.clone();
        let effects = Arc::from(brewing.effects(&format!("minecraft:{name}")).unwrap());
        let potion = registry
            .id("minecraft:potion", &format!("minecraft:{name}"))
            .unwrap();
        let (id, shooter) = (slot.id, slot.profile_id);
        slot.on_owner(&world.live, move || {
            let mut cloud = Cloud::default();
            for _ in 1..10 {
                assert_eq!(cloud.tick(), Step::Idle);
            }
            assert_eq!(cloud.tick(), Step::Apply);
            assert_eq!(players.cloud_candidates(&live, &cloud, pos), [id]);
            let source = crate::play::world::CloudSnapshot {
                id: 67,
                uuid: [5; 16],
                pos,
                radius: cloud.radius,
                age: cloud.age,
                waiting: cloud.waiting,
                color: 0,
            };
            assert!(players.dose_cloud(&live, id, &source, shooter, &effects, potion));
            cloud.applied(id);
            assert!(players.cloud_candidates(&live, &cloud, pos).is_empty());
        })
    };
    dose("swiftness")?;
    dose("harming")?;
    player.tick_splashes(&mut session)?;
    assert_eq!(
        player
            .life
            .effects
            .get(Kind::Speed)
            .unwrap()
            .current()
            .duration,
        900
    );
    assert_eq!(player.life.state.health, 20.);
    // The receiving player can have left the half-block slice by now.
    dose("night_vision")?;
    player.pose.pos[1] += 1.;
    player.tick_splashes(&mut session)?;
    player.pose.pos = pos;
    assert!(player.life.effects.get(Kind::NightVision).is_none());

    pvp(true)?;
    splash("harming", false)?;
    player.tick_splashes(&mut session)?;
    assert_eq!(player.life.state.health, 14.);
    assert_eq!(
        player.life.last_hurt_by_player,
        Some((slot.profile_id, 100))
    );
    player.life.cooldown = Default::default();
    dose("harming")?;
    player.tick_splashes(&mut session)?;
    assert_eq!(player.life.state.health, 11.);
    session.controls = Some(&listener);
    player.life.cooldown = Default::default();
    splash("harming", false)?;
    dose("harming")?;
    player.tick_splashes(&mut session)?;
    assert_eq!(instant.load(std::sync::atomic::Ordering::Relaxed), 2);
    assert_eq!(player.life.state.health, 11.);
    splash("night_vision", false)?;
    dose("night_vision")?;
    player.tick_splashes(&mut session)?;
    assert!(player.life.effects.get(Kind::NightVision).is_none());
    assert!(matches!(seen.lock().unwrap().as_slice(), [
        (Some(owner), EffectCause::PotionSplash {id:66,..}, 3600),
        (Some(second), EffectCause::AreaEffectCloud {id:67,..}, 900)
    ] if *owner == slot.id && *second == slot.id));
    splash("harming", false)?;
    slot.set_mob_active(false);
    assert!(slot.splashes.try_recv().is_err());
    drop(session);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
