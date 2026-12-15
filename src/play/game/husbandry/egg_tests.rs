use super::*;
use std::io::Cursor;

fn interact(id: i32, offhand: bool, shift: bool) -> Packet {
    let mut payload = Vec::new();
    put_varint(&mut payload, id as usize);
    payload.extend([u8::from(offhand), 0, u8::from(shift)]);
    Packet { id: 26, payload }
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn spawn_egg_matches_live_species_and_keeps_the_parent_coat() -> io::Result<()> {
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let root = tempfile::tempdir()?;
    let mut settings = PlaySettings::default();
    let retry = std::sync::atomic::AtomicBool::new(false);
    settings.slime_spawn_events = Some(Arc::new(move |event| {
        event.reason != crate::play::SlimeSpawnReason::SpawnerEgg
            || retry.swap(true, std::sync::atomic::Ordering::Relaxed)
    }));
    let retry_sheep = std::sync::atomic::AtomicBool::new(false);
    settings.creature_spawn_events = Some(Arc::new(move |event| {
        event.reason != crate::play::CreatureSpawnReason::SpawnerEgg
            || event.kind != "minecraft:sheep"
            || retry_sheep.swap(true, std::sync::atomic::Ordering::Relaxed)
    }));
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
    world.install_mobs(
        root.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let profile = Profile {
        name: "Alex".into(),
        id: [3; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (view, _) = world.watch(CENTER)?;
    let clock = world.live.control(CENTER).unwrap();
    clock.post(crate::tick::Action::Pause).unwrap();
    // The first callback can arrive during an owner pass already in flight.
    slot.on_owner(&world.live, || ())?;
    let pos = [40.5, 64., 42.5];
    let parent = world.summon(&view, "minecraft:sheep", pos)?;
    assert!(clock.is_frozen());
    let herd = || {
        world
            .mob_snapshot(CENTER)
            .into_iter()
            .find(|group| group.iter().any(|m| m.id == parent))
            .unwrap()
    };
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player {
        waiting: false,
        ..Default::default()
    };
    player.client_load.confirm();
    player.abilities.change_mode(GameMode::Survival, true);
    player.pose.pos = [40.5, 64., 40.5];
    session.refresh(&player)?;

    player.inventory[0] = Some(Item::new("cow_spawn_egg", 2)?);
    player.handle(interact(parent, false, false), &mut session)?;
    assert_eq!(player.inventory[0].as_ref().unwrap().count, 2);
    let mut egg = Item::new("sheep_spawn_egg", 2)?;
    egg.set_custom_name(Some("Lamb"))?;
    player.inventory[0] = Some(egg.clone());
    player.handle(interact(parent, false, false), &mut session)?;
    egg.count -= 1;
    assert_eq!(player.inventory[0].as_ref(), Some(&egg));
    assert_eq!(herd().len(), 1);

    player.inventory[0] = Some(Item::new("blue_dye", 1)?);
    player.handle(interact(parent, false, false), &mut session)?;
    player.inventory[0] = Some(Item::new("sheep_spawn_egg", 2)?);
    player.handle(interact(parent, false, true), &mut session)?;
    assert_eq!(player.inventory[0].as_ref().unwrap().count, 1);
    let group = herd();
    assert_eq!(group.len(), 2);
    assert_eq!(
        (group[0].id, group[0].age, group[0].wool_color),
        (parent, 0, 11)
    );
    let child = &group[1];
    assert_eq!(child.kind, Kind::Sheep);
    assert_eq!((child.pose.pos, child.pose.rotation), (pos, [0.; 2]));
    assert_eq!(
        (child.age, child.wool_color, child.in_love),
        (-24_000, 11, 0)
    );
    assert!(!child.sheared && !child.persistent && !child.age_locked);

    player.abilities.change_mode(GameMode::Creative, true);
    player.inventory[40] = Some(Item::new("sheep_spawn_egg", 1)?);
    player.handle(interact(child.id, true, false), &mut session)?;
    assert_eq!(player.inventory[40].as_ref().unwrap().count, 1);
    let group = herd();
    assert_eq!(group.len(), 3);
    assert_eq!((group[2].age, group[2].wool_color), (-24_000, 11));
    // The normal block use path spawns an independently sized slime.
    // Both summon spellings resolve through the same owner while paused.
    player.abilities.change_mode(GameMode::Survival, true);
    player.inventory[0] = Some(Item::new("slime_spawn_egg", 2)?);
    let mut payload = vec![0];
    payload.extend(crate::protocol::pack_position([42, 63, 40]).to_be_bytes());
    payload.push(1);
    for offset in [0.5f32, 1., 0.5] {
        payload.extend(offset.to_be_bytes());
    }
    payload.extend([0, 0, 1]);
    player.handle(
        Packet {
            id: 66,
            payload: payload.clone(),
        },
        &mut session,
    )?;
    assert_eq!(player.inventory[0].as_ref().unwrap().count, 2);
    assert_eq!(herd().len(), 3);
    *payload.last_mut().unwrap() = 2;
    player.handle(Packet { id: 66, payload }, &mut session)?;
    assert_eq!(player.inventory[0].as_ref().unwrap().count, 1);
    for name in ["slime", "minecraft:slime"] {
        world.summon(&session.view, name, [43., 64., 41.])?;
    }
    let group = herd();
    let slimes = &group[3..];
    assert_eq!(slimes.len(), 3);
    assert_eq!(slimes[0].pose.pos, [42.5, 64., 40.5]);
    assert!((-180.0..180.0).contains(&slimes[0].pose.rotation[0]));
    for mob in slimes {
        assert!(matches!(mob.kind, Kind::Slime(1 | 2 | 4)));
        assert_eq!(mob.health, mob.kind.max_health());
    }
    executor.shutdown().unwrap();
    Ok(())
}
