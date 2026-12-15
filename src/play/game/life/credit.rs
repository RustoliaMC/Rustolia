//! A kill can belong to a recent attacker even when the last damage
//! packet and death event describe a fall or a different entity.
use super::*;
use crate::region::RegionState;

impl Life {
    // LivingEntity.baseTick runs this after drowning and before effects.
    // A timer that just reached zero still has an EntityReference until the
    // next tick. getKillCredit uses that reference, unlike the XP predicate.
    pub(super) fn advance_credit(&mut self, elapsed: i64) {
        if elapsed > 0
            && let Some((uuid, ticks)) = self.last_hurt_by_player
        {
            self.last_hurt_by_player =
                (elapsed <= i64::from(ticks)).then(|| (uuid, ticks - elapsed as i32));
        }
    }

    // Folia only awards scores to a killer owned by this region. Resolve
    // again at death: the player may have moved, quit or rejoined.
    pub(super) fn kill_credit(&self, victim: &Slot, world: &World) -> Option<String> {
        let (uuid, _) = self.last_hurt_by_player?;
        Self::local_player(victim, world, uuid)
    }

    pub(super) fn local_player(victim: &Slot, world: &World, uuid: [u8; 16]) -> Option<String> {
        if uuid == victim.profile_id {
            return None;
        }
        let (name, killer) = victim.roster.credit_player(uuid, victim.dimension())?;
        let from = killer.attached_chunk()?;
        let to = victim.entity_handle().attached_chunk()?;
        let region = world.live.owner(to)?;
        if world.live.owner(from) != Some(region)
            || !matches!(
                world.live.state(region),
                RegionState::Ready | RegionState::Ticking
            )
        {
            return None;
        }
        killer.while_attached(from, || name)
    }
}

#[test]
fn player_kill_credit_expires_one_tick_after_zero_and_round_trips() -> io::Result<()> {
    use crate::player_data::{PlayerData, PlayerPose};
    let mut data = PlayerData::new_creative("Victim", [2; 16], PlayerPose::default())?;
    let id = [0x9a; 16];
    let mut life = Life {
        last_hurt_by_player: Some((id, 100)),
        ..Default::default()
    };
    life.advance_credit(99);
    assert_eq!(life.last_hurt_by_player, Some((id, 1)));
    life.advance_credit(1);
    data.set_last_hurt_by_player(life.last_hurt_by_player)?;
    let mut data = PlayerData::from_nbt(data.into_nbt(), [2; 16])?;
    life.last_hurt_by_player = data.last_hurt_by_player()?;
    assert_eq!(life.last_hurt_by_player, Some((id, 0)));
    life.advance_credit(1);
    data.set_last_hurt_by_player(life.last_hurt_by_player)?;
    assert!(data.as_nbt().get("last_hurt_by_player").is_none());
    assert!(
        data.as_nbt()
            .get("last_hurt_by_player_memory_time")
            .is_none()
    );
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn player_kill_credit_for_a_fall_keeps_the_environmental_source() -> io::Result<()> {
    use crate::nbt::Tag;
    use std::io::Cursor;
    use time::edit::BoardAction;

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.effects.attach(roster.entities())?;
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    world.time = Some(time.clone());
    let add = BoardAction::Add(
        "kills".into(),
        "playerKillCount".into(),
        Tag::String("Kills".into()),
    );
    assert!(time.change_scoreboard(&time.objectives(), add)?);

    let (events, seen) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        controls: Some(Arc::new(move |_, event| {
            if let PlayerControl::Death(death) = event {
                events.send((death.cause, death.attacker)).unwrap();
            }
            ControlReply::default()
        })),
        ..Default::default()
    };
    let login = |id, name: &str| {
        roster
            .reserve(
                &world,
                &Profile {
                    name: name.into(),
                    id: [id; 16],
                    properties: Vec::new(),
                },
            )
            .unwrap()
            .unwrap()
    };
    let killer = login(1, "Attacker");
    let victim = login(2, "Victim");
    let (view, _) = world.watch(CENTER)?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(
        &mut conn, &registry, &world, &victim, &time, &settings, view,
    );
    let mut player = Player {
        waiting: false,
        ..Default::default()
    };
    player.client_load.confirm();
    player.abilities.change_mode(GameMode::Survival, true);
    session.refresh(&player)?;
    let origin = [42.5, 64., 40.5];
    killer.stage(
        Pose {
            pos: origin,
            ..Default::default()
        },
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    for slot in [&killer, &victim] {
        slot.set_mob_active(true);
        let (done, ready) = std::sync::mpsc::channel();
        assert!(slot.entity_handle().execute(
            2,
            move |_| {
                let _ = done.send(());
            },
            None
        ));
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    let hit = world::Hit {
        player: killer.id,
        entity: victim.id,
        uuid: killer.profile_id,
        eye: [
            origin[0],
            origin[1] + roster::Stance::Standing.eye(),
            origin[2],
        ],
        damage: 2.,
        critical: false,
        cooled: 1.,
        disable_shield: false,
        reach: 6.,
        knockback: [0.; 2],
        sweep: None,
    };
    let mut pending = killer.offer_hit(hit, origin).unwrap();
    player.tick_player_hits(&mut session)?;
    assert!(pending.poll().unwrap().unwrap().hurt);
    assert_eq!(
        player.life.last_hurt_by_player,
        Some((killer.profile_id, 100))
    );

    // Moving away does not discard the reference, but a different owner
    // must not receive a score. Recheck ownership at the actual death.
    killer.move_to(ChunkPos::new(200, 200))?;
    assert_eq!(player.life.kill_credit(&victim, &world), None);
    killer.move_to(CENTER)?;
    player.life.advance_credit(100);
    player.hurt(&mut session, "fall", 40.)?;
    assert!(player.dead());
    assert_eq!(seen.try_recv().unwrap(), ("fall", None));
    assert_eq!(time.objectives().score("Attacker", "kills"), Some(1));
    drop(session);
    drop((killer, victim));
    executor.shutdown().unwrap();
    Ok(())
}
