//! A kill can belong to a recent attacker even when the last damage
//! packet and death event describe a fall or a different entity.
use super::*;
use crate::region::RegionState;

use crate::chat::Component;
use combat_tracker::Source;

pub(super) enum Killer {
    Player([u8; 16], String),
    Mob(&'static str, Option<String>),
}

impl Killer {
    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Player(..) => "minecraft:player",
            Self::Mob(kind, _) => kind,
        }
    }

    pub(super) fn display(&self) -> Component {
        match self {
            Self::Player(_, name) | Self::Mob(_, Some(name)) => Component::literal(name),
            Self::Mob(kind, None) => death::entity_name(kind),
        }
    }
}

pub(super) fn local_mob<T>(
    victim: &Slot,
    world: &World,
    uuid: [u8; 16],
    read: impl FnOnce(&crate::mobs::Mob) -> T,
) -> Option<T> {
    let center = victim.entity_handle().attached_chunk()?;
    let region = world.live.owner(center)?;
    if !matches!(
        world.live.state(region),
        RegionState::Ready | RegionState::Ticking
    ) {
        return None;
    }
    let group = world.attacker_group(center, region, uuid)?;
    let mob = group.iter().find(|m| m.uuid == uuid)?;
    (mob.health > 0. && world.live.owner(mob.pose.chunk()) == Some(region)).then(|| read(mob))
}

impl Life {
    pub(super) fn remember_attacker(
        &mut self,
        session: &Session<'_>,
        source: Option<Source>,
        no_anger: bool,
    ) {
        let Some(source) = source else { return };
        let (uuid, responsible) = match source {
            Source::Player(id) => (id, Some(id)),
            Source::Mob(id) => {
                let owner = local_mob(session.slot, session.world, id, |m| {
                    if m.kind == crate::mobs::Kind::Wolf {
                        m.wolf.owner
                    } else {
                        None
                    }
                })
                .flatten();
                (id, owner)
            }
            Source::Dragon => {
                let Some(dragon) = session.world.dragon() else {
                    return;
                };
                (dragon.uuid, None)
            }
        };
        self.remember_credit(uuid, responsible, no_anger);
    }

    fn remember_credit(&mut self, uuid: [u8; 16], responsible: Option<[u8; 16]>, no_anger: bool) {
        if !no_anger {
            self.last_hurt_by_mob = Some((uuid, 100));
        }
        if let Some(player) = responsible {
            self.last_hurt_by_player = Some((player, 100));
        }
    }

    // LivingEntity.baseTick runs this after drowning and before effects.
    // A timer that just reached zero still has an EntityReference until the
    // next tick. getKillCredit uses that reference, unlike the XP predicate.
    pub(super) fn advance_credit(&mut self, elapsed: i64) {
        if elapsed > 0 {
            for reference in [&mut self.last_hurt_by_player, &mut self.last_hurt_by_mob] {
                if let Some((uuid, ticks)) = *reference {
                    *reference =
                        (elapsed <= i64::from(ticks)).then(|| (uuid, ticks - elapsed as i32));
                }
            }
        }
    }

    // Folia only awards scores to a killer owned by this region. Resolve
    // again at death: the player may have moved, quit or rejoined.
    pub(super) fn kill_credit(&self, victim: &Slot, world: &World) -> Option<Killer> {
        if let Some((uuid, _)) = self.last_hurt_by_player
            && let Some(name) = Self::local_player(victim, world, uuid)
        {
            return Some(Killer::Player(uuid, name));
        }
        let (uuid, _) = self.last_hurt_by_mob?;
        if let Some(killer) = local_mob(victim, world, uuid, |m| {
            Killer::Mob(m.kind.id(), m.custom_name.clone())
        }) {
            return Some(killer);
        }
        let dragon = world.dragon()?;
        let region = world.live.owner(victim.entity_handle().attached_chunk()?)?;
        (dragon.uuid == uuid
            && dragon.health > 0.
            && world.live.owner(dragon.pose.chunk()) == Some(region))
        .then_some(Killer::Mob("minecraft:ender_dragon", None))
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
    assert!(player.life.kill_credit(&victim, &world).is_none());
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

#[test]
fn living_credit_expires_independently_and_no_anger_preserves_it() {
    let mut life = Life::default();
    life.remember_credit([1; 16], Some([2; 16]), false);
    life.advance_credit(75);
    life.remember_credit([3; 16], None, false);
    life.remember_credit([4; 16], None, true);
    assert_eq!(life.last_hurt_by_player, Some(([2; 16], 25)));
    assert_eq!(life.last_hurt_by_mob, Some(([3; 16], 100)));
    life.advance_credit(26);
    assert_eq!(life.last_hurt_by_player, None);
    life.advance_credit(74);
    assert_eq!(life.last_hurt_by_mob, Some(([3; 16], 0)));
    life.advance_credit(1);
    assert_eq!(life.last_hurt_by_mob, None);
}

#[test]
fn environmental_messages_resolve_live_mobs_and_tamed_wolf_owners() -> io::Result<()> {
    use crate::commands::{Command, CommandSet};
    use std::io::Cursor;
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::new(50.).unwrap())?;
    let settings = PlaySettings::default();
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
    world.install_mobs(
        root.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let login = |name: &str, id| {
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
    let victim = login("Victim", 2);
    let owner = login("Owner", 1);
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
    owner.stage(
        Pose {
            pos: [42.5, 64., 40.5],
            ..Default::default()
        },
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    for slot in [&victim, &owner] {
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
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    for (command, cause, name) in [
        ("summon zombie 42 64 40 {NoAI:1b}", "lava", "Zombie"),
        ("summon skeleton 42 64 40 {NoAI:1b}", "cactus", "Skeleton"),
        (
            "summon wolf 42 64 40 {NoAI:1b,Owner:[I;16843009,16843009,16843009,16843009]}",
            "on_fire",
            "Owner",
        ),
    ] {
        let Command::Summon { entity, pos } = CommandSet::all()
            .parse(command, [0.; 3], &registry)
            .unwrap()
        else {
            unreachable!()
        };
        let id = world.summon_command(&session.view, &entity, pos)?;
        let groups = world.mob_snapshot(CENTER);
        let mob = groups
            .iter()
            .flat_map(|g| g.iter())
            .find(|m| m.id == id)
            .unwrap();
        let region = world.live.owner(CENTER).unwrap();
        assert!(
            world
                .attacker_group(ChunkPos::new(7, 2), region, mob.uuid)
                .is_some()
        );
        player
            .life
            .remember_attacker(&session, Some(Source::Mob(mob.uuid)), false);
        if name == "Zombie" {
            let profile = Profile {
                name: "Victim".into(),
                id: [2; 16],
                properties: vec![],
            };
            let load = || Player::load(&world, &profile, &settings, &registry);
            let (_, mut data) = load()?;
            player.confirmed = Some(player.pose);
            player.life.advance_credit(73);
            player.save(&world.players, &mut data, &registry)?;
            let (mut restored, _) = load()?;
            restored.life.advance_credit(27);
            assert_eq!(
                restored.life.kill_credit(&victim, &world).unwrap().kind(),
                "minecraft:zombie"
            );
            restored.life.advance_credit(1);
            assert!(restored.life.kill_credit(&victim, &world).is_none());
        }
        let credit = player.life.kill_credit(&victim, &world).unwrap();
        let message = death::message(
            &session,
            &player.life.combat,
            cause,
            None,
            None,
            None,
            Some(credit.display()),
        );
        assert!(
            message.get_string().contains(name),
            "{}",
            message.get_string()
        );
        if name == "Owner" {
            owner.move_to(ChunkPos::new(200, 200))?;
            assert_eq!(
                player.life.kill_credit(&victim, &world).unwrap().kind(),
                "minecraft:wolf"
            );
        }
    }
    drop(session);
    drop((victim, owner));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn environmental_mob_credit_survives_logout_until_the_original_expiry() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let (world, executor) = World::open(root.path(), TickRate::default())?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let profile = Profile {
        name: "Victim".into(),
        id: [2; 16],
        properties: vec![],
    };
    let settings = PlaySettings::default();
    let load = || Player::load(&world, &profile, &settings, &registry);
    let (mut player, mut data) = load()?;
    player.confirmed = Some(player.pose);
    player.life.remember_credit([7; 16], None, false);
    player.life.advance_credit(73);
    player.save(&world.players, &mut data, &registry)?;
    drop(player);
    let (mut player, mut data) = load()?;
    assert_eq!(
        data.as_nbt().get("ticks_since_last_hurt_by_mob"),
        Some(&crate::nbt::Tag::Int(73))
    );
    assert_eq!(player.life.last_hurt_by_mob, Some(([7; 16], 27)));
    assert!(player.life.last_hurt_by_player.is_none());
    player.life.advance_credit(27);
    assert_eq!(player.life.last_hurt_by_mob, Some(([7; 16], 0)));
    player.life.advance_credit(1);
    player.confirmed = Some(player.pose);
    player.save(&world.players, &mut data, &registry)?;
    let (player, data) = load()?;
    assert!(player.life.last_hurt_by_mob.is_none());
    assert!(data.as_nbt().get("last_hurt_by_mob").is_none());
    assert!(data.as_nbt().get("ticks_since_last_hurt_by_mob").is_none());
    executor.shutdown().unwrap();
    Ok(())
}
