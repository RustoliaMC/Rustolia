use super::*;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn regionbar_permission_tracks_grants_without_polling_the_player_owner() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let mut roster = Roster::default();
    roster.operators = Some(Arc::new(Operators::empty(3)));
    let profile = Profile {
        name: "Bars".into(),
        id: [7; 16],
        properties: vec![],
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let id = slot.id;
    let center = world.spawn().chunk();
    let (view, _) = world.watch(center)?;
    let owner = world.live.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let settings = PlaySettings {
        player_permissions: Some(Arc::new(move |actor, node| {
            assert_eq!(actor, id);
            assert!(owner.owns(center));
            if node != "canvas.command.regionbar" {
                return None;
            }
            match count.fetch_add(1, Ordering::Relaxed) {
                0 | 1 | 3 => Some(true),
                2 => Some(false),
                _ => None,
            }
        })),
        ..Default::default()
    };
    let (mut player, _) = Player::load(&world, &profile, &settings, &registry)?;
    player.confirmed = Some(player.pose);
    player.waiting = false;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    session.publish(&player);
    assert_eq!(slot.operator_level(), Some(0));
    session.refresh_permissions(false)?;
    assert!(!session.sent_commands.contains(CommandKind::RegionBar));
    assert!(
        session
            .permitted(Some(3), true)?
            .contains(CommandKind::RegionBar)
    );
    assert!(!available(&world, Some(2), false).contains(CommandKind::RegionBar));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    session.send_plugin_commands()?;
    assert!(session.sent_commands.contains(CommandKind::RegionBar));
    for _ in 0..20 {
        session.refresh_permissions(true)?;
    }
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    let command = |player: &mut Player, session: &mut Session<'_>, name: &str| {
        let mut body = Vec::new();
        put_string(&mut body, name);
        player.command(session, &body)
    };
    command(&mut player, &mut session, "regionbar tps_bar")?;
    assert!(player.bars.tps.enabled);
    command(&mut player, &mut session, "canvas:regionbar tps_bar")?;
    assert!(player.bars.tps.enabled && !session.sent_commands.contains(CommandKind::RegionBar));
    session.suggest(1, "/canvas r", true)?;
    assert!(session.sent_commands.contains(CommandKind::RegionBar));
    command(&mut player, &mut session, "canvas regionbar tps_bar")?;
    assert!(player.bars.tps.enabled && !session.sent_commands.contains(CommandKind::RegionBar));
    assert_eq!(calls.load(Ordering::Relaxed), 5);
    let transport::Transport::Memory(stream) = session.conn.stream() else {
        unreachable!()
    };
    let mut client = Connection::new(Cursor::new(stream.get_ref().clone()));
    let mut trees = Vec::new();
    while client.stream().position() < stream.get_ref().len() as u64 {
        let packet = client.receive()?;
        if packet.id == 16 {
            trees.push(packet.payload);
        }
    }
    assert_eq!(
        trees,
        [false, true, false, true, false].map(|grant| available(&world, Some(0), grant).tree())
    );
    executor.shutdown().unwrap();
    Ok(())
}
