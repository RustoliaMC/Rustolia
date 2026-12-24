//! Play protocol regression without a listener, real client, or user save.
use super::*;
use std::collections::BTreeSet;
use std::io::Cursor;

#[test]
fn login_level_keys_round_trip_custom_namespaced_destinations() -> io::Result<()> {
    use crate::protocol::{read_string, varint};

    let custom = "demo:outer/sky";
    let levels = [OVERWORLD, custom];
    let mut bytes = Vec::new();
    assert!(write_level_keys(&mut bytes, custom, &[OVERWORLD]).is_err());
    assert!(write_level_keys(&mut bytes, custom, &[custom, custom]).is_err());
    assert!(bytes.is_empty());
    write_level_keys(&mut bytes, custom, &levels)?;
    let mut input = bytes.as_slice();
    assert_eq!(varint(&mut input, 5)?, levels.len() as u32);
    for level in levels {
        assert_eq!(read_string(&mut input, 64)?, level);
    }
    assert!(input.is_empty());
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn login_and_respawn_encode_destination_and_independent_last_death() -> io::Result<()> {
    use crate::protocol::{read_string, unpack_position, varint};
    use BuiltinDimension::{End, Nether, Overworld};
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut keys = Vec::new();
    assert!(write_level_keys(&mut keys, Nether.id(), &[Overworld.id()]).is_err());
    assert!(
        write_level_keys(&mut keys, Nether.id(), &[Nether.id(), Nether.id()]).is_err()
    );
    write_level_keys(&mut keys, Nether.id(), &[Overworld.id(), Nether.id(), End.id()])?;
    let mut input = keys.as_slice();
    assert_eq!(varint(&mut input, 5)?, 3);
    for key in [
        "minecraft:overworld",
        "minecraft:the_nether",
        "minecraft:the_end",
    ] {
        assert_eq!(read_string(&mut input, 64)?, key);
    }
    assert!(input.is_empty());

    let mut player = Player::default();
    player.life.previous_death = Some((OVERWORLD.into(), [-79, -23, 98]));
    player.life.portal_cooldown = 300;
    for (dimension, sea) in [(Nether, 32), (End, 0)] {
        let key = if dimension == Nether {
            "demo:outer/sky"
        } else {
            dimension.id()
        };
        let bytes = dimension_info(
            &player,
            &registry,
            SpawnDimension {
                key,
                dimension_type: dimension.id(),
                sea_level: dimension.sea_level(),
            },
            None,
            false,
        )?;
        let mut input = bytes.as_slice();
        let holder = varint(&mut input, 5)?;
        assert_eq!(
            registry.name("minecraft:dimension_type", holder),
            Some(dimension.id())
        );
        assert_eq!(read_string(&mut input, 64)?, key);
        assert_eq!(read::<8>(&mut input)?, [0; 8]);
        assert_eq!(read::<5>(&mut input)?, [1, 0, 0, 0, 1]);
        assert_eq!(read_string(&mut input, 64)?, OVERWORLD);
        assert_eq!(
            unpack_position(i64::from_be_bytes(read(&mut input)?)),
            [-79, -23, 98]
        );
        assert_eq!(varint(&mut input, 5)?, 300);
        assert_eq!(varint(&mut input, 5)?, sea);
        assert!(input.is_empty());
    }
    Ok(())
}

fn captured(conn: &mut Socket) -> &[u8] {
    conn.flush_packets().unwrap();
    let transport::Transport::Memory(stream) = conn.stream() else {
        unreachable!()
    };
    stream.get_ref()
}

fn decode(bytes: &[u8]) -> Vec<Packet> {
    let mut client = Connection::new(Cursor::new(bytes.to_vec()));
    client.set_compression(256);
    let mut packets = Vec::new();
    while client.stream().position() < bytes.len() as u64 {
        packets.push(client.receive().unwrap());
    }
    packets
}

pub(in crate::play) fn transfer_to_custom_for_test(
    server: &LocalServer,
    profile: &Profile,
    key: &str,
) -> io::Result<()> {
    use crate::protocol::{read_string, varint};

    let primary = server.worlds.primary();
    let mount = server.worlds.get_by_key(primary.dimension_key()).unwrap();
    let destination = &server.worlds.get_by_key(key).unwrap().world;
    let registry = primary.registry.as_ref().unwrap();
    let slot = server.roster.reserve(primary, profile)?.unwrap();
    let (mut player, mut data) = Player::load(primary, profile, &mount.settings, registry)?;
    player.waiting = false;
    player.confirmed = Some(player.pose);
    let (view, _) = primary.watch(player.pose.chunk())?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    conn.set_compression(256);
    conn.batch_play();
    let mut session = Session::new(
        &mut conn, registry, primary, &slot, &server.time, &mount.settings, view,
    );
    session.worlds = Some(&server.worlds);
    assert!(player.controlled_teleport_to_key(
        &mut session, key, destination.spawn().into(), TeleportCause::Plugin,
    )?);
    let packets = decode(captured(session.conn));
    let respawn = packets.iter().find(|packet| packet.id == 84).unwrap();
    let mut fields = respawn.payload.as_slice();
    assert_eq!(varint(&mut fields, 5)?, registry.id(
        "minecraft:dimension_type", destination.dimension_type_key(),
    ).unwrap());
    assert_eq!(read_string(&mut fields, 256)?, key);
    assert_eq!(session.world.dimension_key(), key);
    assert_eq!(server.player_entities().dimension_key(slot.id).as_deref(), Some(key));
    assert!(server.roster.entities_in(primary).dimension_key(slot.id).is_none());
    player.save(&primary.players, &mut data, registry)?;
    Ok(())
}

fn canvas_packets(script: &str, task: &str, id: i32) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("packets.bin");
    let result = std::process::Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--no-configuration-cache",
        "--console=plain",
        "-I",
        &format!("parity/client_load/{script}.gradle"),
        &format!(":canvas-server:rustolia{task}"),
    ])
    .arg(format!("-PrustoliaTrace={}", trace.display()))
    .arg(format!("-PrustoliaEntity={id}"))
    .output()
    .unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    std::fs::read(trace).unwrap()
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and assembled Canvas"]
fn death_events_reach_only_tracking_peers_and_follow_cancellation() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let veto = AtomicBool::new(true);
    let settings = PlaySettings {
        rate: TickRate::new(100.).unwrap(),
        default_mode: GameMode::Survival,
        controls: Some(Arc::new(move |_, action| {
            let mut reply = ControlReply::default();
            if let PlayerControl::Death(mut proposal) = action {
                proposal.revive_health = 9.;
                proposal.keep_inventory = true;
                proposal.screen_override = Some("Victim fell from a high place".into());
                reply.cancelled = veto.swap(false, Ordering::Relaxed);
                reply.death = Some(proposal);
            }
            reply
        })),
        ..Default::default()
    };
    let (world, executor) = World::configured(dir.path(), &settings).unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None).unwrap();
    let roster = Roster::default();
    let make_profile = |name: &str| Profile {
        name: name.into(),
        id: crate::protocol::Profile::offline(name).unwrap().id,
        properties: Vec::new(),
    };
    let profile = make_profile("Victim");
    let slot = roster.reserve(&world, &profile).unwrap().unwrap();
    let (mut player, _) = Player::load(&world, &profile, &settings, &registry).unwrap();
    let at = world.spawn();
    let (view, _) = world.watch(at.chunk()).unwrap();
    let remote = Pose {
        pos: [1576.5, 64., 40.5],
        ..at
    };
    let _remote_view = world.watch(remote.chunk()).unwrap();
    let socket = || {
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        conn.set_compression(256);
        conn.batch_play();
        conn
    };
    let mut conn = socket();
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    player.confirmed = Some(at);
    player.waiting = false;
    player.client_load.confirm();
    session.refresh(&player).unwrap();
    let mut viewers = [("Near", at), ("Far", remote)].map(|(name, pose)| {
        let peer = roster
            .reserve(&world, &make_profile(name))
            .unwrap()
            .unwrap();
        peer.move_to(pose.chunk()).unwrap();
        peer.stage(
            pose,
            Default::default(),
            GameMode::Creative,
            Default::default(),
        );
        (
            peer,
            pose.chunk(),
            socket(),
            tracking::Tracker::default(),
            chat::Chat::new(&settings),
        )
    });
    let until = Instant::now() + Duration::from_secs(5);
    while slot.others().len() != 2 || viewers.iter().any(|(peer, ..)| peer.others().len() != 2) {
        assert!(Instant::now() < until, "observers did not publish");
        std::thread::sleep(Duration::from_millis(5));
    }
    for (peer, center, conn, tracker, chat) in &mut viewers {
        tracker
            .sync(
                conn,
                &registry,
                peer,
                chat,
                |pose| world::visible(*center, pose.chunk()),
                None,
            )
            .unwrap();
        captured(conn);
    }
    let mut wire = Vec::new();
    let mut record = |packets: &[Packet]| {
        for packet in packets {
            let mut body = Vec::new();
            put_varint(&mut body, packet.id as usize);
            body.extend_from_slice(&packet.payload);
            wire.extend((body.len() as u32).to_be_bytes());
            wire.extend(body);
        }
    };
    let two_ticks = |player: &mut Player, session: &mut Session<'_>| {
        let start = captured(session.conn).len();
        for _ in 0..2 {
            player.tick_life(session, &settings).unwrap();
        }
        decode(&captured(session.conn)[start..])
    };
    record(&two_ticks(&mut player, &mut session));
    for cancelled in [true, false] {
        player.life.cooldown = Default::default();
        let start = captured(session.conn).len();
        player.hurt(&mut session, "fall", 40.).unwrap();
        let actual = decode(&captured(session.conn)[start..]);
        record(&actual);
        let ids = actual.iter().map(|p| p.id).collect::<Vec<_>>();
        let expected = if cancelled {
            vec![25, 106]
        } else {
            vec![25, 69, 34, 106]
        };
        assert_eq!(ids, expected);
        assert_eq!(player.life.state.health, if cancelled { 9. } else { 0. });
        assert_eq!(actual.last().unwrap().payload, player.life.state.packet());
        if !cancelled {
            let mut animation = slot.id.to_be_bytes().to_vec();
            animation.push(3);
            assert_eq!(actual[2].payload, animation);
        }
        for (peer, center, conn, tracker, chat) in &mut viewers {
            let start = captured(conn).len();
            tracker
                .sync(
                    conn,
                    &registry,
                    peer,
                    chat,
                    |pose| world::visible(*center, pose.chunk()),
                    None,
                )
                .unwrap();
            let events = decode(&captured(conn)[start..]);
            let seen = events
                .iter()
                .filter(|p| matches!(p.id, 25 | 34 | 69 | 106))
                .map(|p| (p.id, &p.payload))
                .collect::<Vec<_>>();
            if *center == at.chunk() {
                let broadcasts = actual
                    .iter()
                    .filter(|p| matches!(p.id, 25 | 34))
                    .map(|p| (p.id, &p.payload))
                    .collect::<Vec<_>>();
                assert_eq!(seen, broadcasts);
            } else {
                assert!(seen.is_empty());
            }
        }
    }
    // Placement itself is checked separately. The first tick must repeat
    // XP even at zero, without waiting for the position acknowledgement.
    player.respawn(&mut session).unwrap();
    assert!(player.waiting);
    record(&two_ticks(&mut player, &mut session));
    executor.shutdown().unwrap();
    assert_eq!(wire, canvas_packets("death", "Death", slot.id));
}

fn check_transition(bytes: &[u8], mut old: BTreeSet<ChunkPos>, spawn: Pose, teleport: u32) {
    let mut client = Connection::new(Cursor::new(bytes.to_vec()));
    client.set_compression(256);
    let mut take = |id| {
        let packet = client.receive().unwrap();
        assert_eq!(packet.id, id, "packet out of order after death");
        packet.payload
    };
    for _ in 0..old.len() {
        let pos = i64::from_be_bytes(take(38).try_into().unwrap());
        let pos = ChunkPos::from_packed(pos);
        assert!(old.remove(&pos), "unexpected forgotten chunk {pos:?}");
    }
    assert_eq!(take(84).last(), Some(&0)); // reset player data
    let default_spawn = take(99);
    assert_eq!(take(10), [1, 0]);
    assert_eq!(take(105), [0; 6]);
    assert_eq!(take(83), [0]); // empty post effects
    assert_eq!(take(44).len(), 40);
    assert_ne!(take(115)[8], 0, "must include full clock state");
    assert_eq!(take(99), default_spawn);
    for event in [1, 7, 8] {
        assert_eq!(take(39), [event, 0, 0, 0, 0]);
    }
    assert_eq!(take(39), [13, 0, 0, 0, 0]); // LEVEL_CHUNKS_LOAD_START
    assert_eq!(take(130), [0x42, 0xc8, 0, 0, 0]); // Destination runs at 100 TPS.
    assert_eq!(take(34).last(), Some(&28));
    take(16);
    assert_eq!(take(97), [2]);
    assert_eq!(take(113), [2]);
    let mut center = Vec::new();
    for value in [spawn.chunk().x, spawn.chunk().z] {
        put_varint(&mut center, value as u32 as usize);
    }
    assert_eq!(take(96), center);
    assert_eq!(take(73), position_packet(teleport, spawn));
    take(crate::menu::SET_CONTENT);
    assert_eq!(take(107), [0]);
    assert_eq!(take(34).last(), Some(&23));
    assert_eq!(take(39), [11, 0, 0, 0, 0]);
    take(65);
    assert_eq!(take(106), crate::player_data::Vitals::default().packet());
    assert!(take(12).is_empty());
    let mut next: BTreeSet<_> = world::grid(spawn.chunk()).collect();
    for i in 0..next.len() {
        let packet = take(46);
        let mut data = packet.as_slice();
        let pos = ChunkPos::new(
            i32::from_be_bytes(read(&mut data).unwrap()),
            i32::from_be_bytes(read(&mut data).unwrap()),
        );
        if i == 0 {
            assert_eq!(pos, spawn.chunk());
        }
        assert!(next.remove(&pos), "duplicate or stale chunk {pos:?}");
    }
    assert_eq!(take(11), [25]);
    assert_eq!(client.stream().position(), bytes.len() as u64);
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn respawn_reloads_the_complete_view_before_ack_even_with_overlap() {
    let dir = tempfile::tempdir().unwrap();
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let settings = PlaySettings {
        rate: TickRate::new(100.).unwrap(),
        default_mode: GameMode::Survival,
        ..Default::default()
    };
    let (world, executor) = World::configured(dir.path(), &settings).unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None).unwrap();
    let roster = Roster::default();
    let profile = Profile {
        name: "Respawn".into(),
        id: [7; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile).unwrap().unwrap();
    let (mut player, mut data) = Player::load(&world, &profile, &settings, &registry).unwrap();
    let spawn = world.spawn();
    let (view, chunks) = world.watch(spawn.chunk()).unwrap();
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    conn.set_compression(256);
    conn.batch_play();
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    session.relight(&chunks).unwrap();
    player.waiting = false;
    let loaded = || Packet {
        id: 44,
        payload: Vec::new(),
    };
    player.handle(loaded(), &mut session).unwrap();
    // Partial overlap with negative Z, no movement at all, then a region transfer.
    for pos in [[14.5, 64., -11.5], spawn.pos, [1576.5, 64., 40.5]] {
        player.pose.pos = pos;
        player.confirmed = Some(player.pose);
        player.life.exposure.fire = 30;
        player.life.exposure.frozen = 142;
        session.refresh(&player).unwrap();
        let from = session.view.center;
        assert_eq!(from, player.pose.chunk());
        player.hurt(&mut session, "fall", 40.).unwrap();
        assert!(player.dead());
        assert_eq!(session.view.center, from);
        assert_eq!(player.life.exposure.fire, 0);
        assert_eq!(player.life.exposure.frozen, 0);
        let old = world::grid(from)
            .chain(session.stream.sent_columns())
            .collect();
        let start = captured(session.conn).len();
        let request = || Packet {
            id: 12,
            payload: vec![0],
        };
        player.handle(request(), &mut session).unwrap();
        let bytes = &captured(session.conn)[start..];
        check_transition(bytes, old, spawn, player.teleport);
        assert!(!player.dead() && player.waiting);
        assert_eq!(session.view.center, spawn.chunk());
        assert_eq!(session.revisions.len(), 25);
        assert_eq!(session.lights.len(), 25);
        slot.require_location(spawn.chunk()).unwrap();

        // A disconnect during the loading screen must not revive the player
        // at the fatal location. The death marker still belongs there.
        player.save(&world.players, &mut data, &registry).unwrap();
        let saved = world.players.load(profile.id).unwrap().unwrap();
        assert_eq!(saved.pose.pos, spawn.pos);
        assert_eq!(saved.vitals().unwrap().health, 20.);
        assert_eq!(
            saved.last_death().unwrap().unwrap().1,
            pos.map(|v| v.floor() as i32)
        );

        let end = captured(session.conn).len();
        player.handle(request(), &mut session).unwrap();
        let mut payload = Vec::new();
        put_varint(&mut payload, player.teleport as usize);
        for coord in spawn.pos {
            payload.extend(coord.to_be_bytes());
        }
        for angle in spawn.rotation {
            payload.extend(angle.to_be_bytes());
        }
        player
            .handle(Packet { id: 0, payload }, &mut session)
            .unwrap();
        assert!(!player.waiting);
        assert!(!player.client_load.ready());
        player.hurt(&mut session, "fall", 40.).unwrap();
        assert!(!player.dead());
        let mut motion = Vec::new();
        for v in [spawn.pos[0] + 1., spawn.pos[1], spawn.pos[2]] {
            motion.extend(v.to_be_bytes());
        }
        motion.push(1);
        player
            .handle(
                Packet {
                    id: 30,
                    payload: motion,
                },
                &mut session,
            )
            .unwrap();
        assert_eq!(player.pose.pos, spawn.pos);
        player.handle(loaded(), &mut session).unwrap();
        assert!(player.client_load.ready());
        session.refresh(&player).unwrap();
        assert_eq!(
            captured(session.conn).len(),
            end,
            "unexpected second transition"
        );
    }
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn respawn_redirection_runs_detached_then_publishes_on_the_destination_owner() {
    let dir = tempfile::tempdir().unwrap();
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap()).unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None).unwrap();
    let roster = Roster::default();
    let original = world.spawn();
    let profile = Profile {
        name: "Redirect".into(),
        id: [8; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile).unwrap().unwrap();
    let death = Pose {
        pos: [1576.5, 64., 40.5],
        ..original
    };
    let target = Pose {
        pos: [3112.5, 64., 40.5],
        rotation: [31.5, -14.],
        ..original
    };
    let near = Pose {
        pos: [39.5, 64., 41.5],
        rotation: [-90., 30.],
        ..original
    };
    let invalid = Pose {
        rotation: [180., f32::NAN],
        ..original
    };
    let proposals = std::sync::Mutex::new([target, near, invalid].into_iter());
    let entities = roster.entities();
    let entity = entities.get(profile.id).unwrap();
    let live = world.live.clone();
    let (send, calls) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        default_mode: GameMode::Survival,
        player_details: true,
        controls: Some(Arc::new(move |id, action| {
            let mut reply = ControlReply::default();
            match action {
                PlayerControl::Respawn {
                    spawn,
                    source,
                    alive,
                    dimension,
                } => {
                    assert!(!alive);
                    assert_eq!(dimension, BuiltinDimension::Overworld);
                    assert_eq!(source, RespawnSource::World);
                    assert!(live.owns(original.chunk()));
                    assert_eq!(entity.attached_chunk(), None);
                    assert!(!entity.request_move(original.chunk()));
                    let details = entities.details(id).unwrap();
                    assert_eq!(details.vitals.health, 20.);
                    assert_eq!(details.experience.total, 0);
                    assert_eq!(details.xp_delay, 0);
                    send.send((false, spawn, None)).unwrap();
                    reply.destination = Some(proposals.lock().unwrap().next().unwrap().into());
                    reply.cancelled = true; // the API has no cancellation flag
                }
                PlayerControl::PostRespawn {
                    spawn,
                    source,
                    alive,
                    dimension,
                } => {
                    assert_eq!(dimension, BuiltinDimension::Overworld);
                    assert!(!alive);
                    assert_eq!(source, RespawnSource::World);
                    let chunk = entity.attached_chunk().unwrap();
                    let actual = entities.state(id).unwrap().location;
                    assert!(live.owns(chunk));
                    assert_eq!(entities.details(id).unwrap().vitals.health, 20.);
                    send.send((true, spawn, Some(actual))).unwrap();
                    reply.destination = Some(death.into()); // post is read-only
                }
                _ => {}
            }
            reply
        })),
        ..Default::default()
    };
    *world.default_mode.lock().unwrap() = settings.default_mode;
    let (mut player, mut data) = Player::load(&world, &profile, &settings, &registry).unwrap();
    let (view, _) = world.watch(death.chunk()).unwrap();
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    conn.set_compression(256);
    conn.batch_play();
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    for expected in [target, near, original] {
        player.pose = death;
        player.life.state.health = 0.;
        player.experience.total = 12;
        player.xp_delay = 2;
        player.client_load.died();
        player.confirmed = Some(death);
        session.refresh(&player).unwrap();
        let old = world::grid(death.chunk())
            .chain(session.stream.sent_columns())
            .collect();
        let start = captured(session.conn).len();
        player.respawn(&mut session).unwrap();
        check_transition(
            &captured(session.conn)[start..],
            old,
            expected,
            player.teleport,
        );
        assert_eq!(calls.try_recv().unwrap(), (false, original.into(), None));
        assert_eq!(
            calls.try_recv().unwrap(),
            (true, original.into(), Some(expected.into()))
        );
        assert_eq!(player.pose, expected);
        assert_eq!(world.spawn(), original);
        assert!(player.waiting && !player.client_load.ready());
        slot.require_location(expected.chunk()).unwrap();
        player.save(&world.players, &mut data, &registry).unwrap();
        let saved = world.players.load(profile.id).unwrap().unwrap();
        assert_eq!(saved.pose.pos, expected.pos);
        assert_eq!(saved.pose.rotation, expected.rotation);
        player.respawn(&mut session).unwrap();
        assert!(calls.try_recv().is_err());
    }
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn transfer_screen_uses_the_final_target_and_preserves_client_readiness() {
    let dir = tempfile::tempdir().unwrap();
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let (world, executor) = World::open(dir.path(), TickRate::default()).unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None).unwrap();
    let roster = Roster::default();
    let profile = Profile {
        name: "Transfer".into(),
        id: [13; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile).unwrap().unwrap();
    let origin = world.spawn();
    let at = |x| PlayerLocation {
        pos: [x, 64., 40.5],
        rotation: [31.5, -14.],
    };
    let near = at(42.5);
    let far = at(1576.5);
    let (view, _) = world.watch(origin.chunk()).unwrap();
    // A missing chunk in the padded collision bounds also requests an
    // async placement, even while the destination itself is in this view.
    assert!(view.chunk(ChunkPos::new(4, 2)).is_some());
    let (remote, _) = world.watch(ChunkPos::new(98, 2)).unwrap();
    assert_ne!(
        world.live.owner(origin.chunk()),
        world.live.owner(remote.center)
    );
    for (redirect, enabled, expected) in [
        (Some(near), true, vec![73]),
        (None, false, vec![73, 130, 130]),
        (Some(at(79.5)), true, vec![84, 73, 130, 130, 65, 73]),
        (None, true, vec![84, 73, 130, 130, 65, 73]),
    ] {
        let settings = PlaySettings {
            display_world_load_screen_for_cross_region_transfers: enabled,
            controls: Some(Arc::new(move |_, _| ControlReply {
                destination: redirect,
                ..Default::default()
            })),
            ..Default::default()
        };
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        conn.set_compression(256);
        conn.batch_play();
        let (window, _) = world.watch(origin.chunk()).unwrap();
        let mut session = Session::new(
            &mut conn, &registry, &world, &slot, &time, &settings, window,
        );
        let mut player = Player {
            waiting: false,
            confirmed: Some(origin),
            pose: origin,
            ..Default::default()
        };
        player.client_load.confirm();
        player.life.portal_cooldown = 300;
        player
            .controlled_teleport(&mut session, far, TeleportCause::Command)
            .unwrap();
        let packets = decode(captured(session.conn));
        let ids = packets.iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(player.pose.pos, redirect.unwrap_or(far).pos);
        if expected[0] == 84 {
            assert!(ids.starts_with(&expected));
            assert_eq!(packets[0].payload.last(), Some(&3));
            // CommonPlayerSpawnInfo cooldown, sea level, then KEEP_ALL.
            assert!(
                packets[0]
                    .payload
                    .ends_with(&[0xac, 2, 0xc1, 0xff, 0xff, 0xff, 0x0f, 3])
            );
            assert_eq!(packets[1].payload, position_packet(2, player.pose));
            assert_eq!(packets[5].payload, position_packet(3, player.pose));
            assert!(
                packets
                    .iter()
                    .any(|p| p.id == 39 && p.payload == [13, 0, 0, 0, 0])
            );
        } else {
            let mut expected = expected;
            if !enabled {
                expected.push(96); // destination chunk cache center
                expected.extend(std::iter::repeat_n(38, 25)); // old chunks
                expected.push(12); // chunk batch start
                expected.extend(std::iter::repeat_n(46, 25)); // destination chunks
                expected.push(11); // chunk batch finished
            }
            assert_eq!(ids, expected);
        }
        assert!(player.client_load.ready() && player.waiting);
        assert_eq!(player.confirmed, Some(origin));
        slot.require_location(player.pose.chunk()).unwrap();
    }
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and assembled Canvas"]
fn transfer_attributes_and_self_metadata_match_canvas() {
    let dir = tempfile::tempdir().unwrap();
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let (world, executor) = World::open(dir.path(), TickRate::default()).unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None).unwrap();
    let settings = PlaySettings::default();
    let roster = Roster::default();
    let profile = Profile {
        name: "Transfer".into(),
        id: [14; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile).unwrap().unwrap();
    let (view, chunks) = world.watch(world.spawn().chunk()).unwrap();
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    conn.set_compression(256);
    conn.batch_play();
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    session.send_view_settings().unwrap();
    session.relight(&chunks).unwrap();
    let mut wire = Vec::new();
    for changed in [false, true] {
        let mut player = Player {
            waiting: false,
            confirmed: Some(world.spawn()),
            ..Default::default()
        };
        if changed {
            let mut payload = Vec::new();
            put_string(&mut payload, "en_us");
            payload.extend([2, 0, 1, 113, 0, 0, 0, 0]);
            player
                .handle(Packet { id: 14, payload }, &mut session)
                .unwrap();
            player.abilities = PlayerAbilities::new(GameMode::Survival);
            player.motion.shift = true;
            player.motion.stance = roster::Stance::Crouching;
            player.life.exposure.frozen = 34;
            player.life.state.health = 13.25;
            player.experience.score = -3;
            player
                .life
                .effects
                .drink(&[crate::brewing::Effect {
                    effect: "minecraft:speed".into(),
                    duration: 120,
                    amplifier: 1,
                    ambient: true,
                    visible: true,
                    icon: true,
                    instant: false,
                }])
                .unwrap();
        }
        let start = captured(session.conn).len();
        let target = PlayerLocation {
            pos: [1576.5, 64., 40.5],
            rotation: [0.; 2],
        };
        player
            .controlled_teleport(&mut session, target, TeleportCause::Command)
            .unwrap();
        let packets = decode(&captured(session.conn)[start..]);
        let first = packets
            .iter()
            .position(|p| p.id == crate::menu::SET_CONTENT)
            .unwrap()
            + 1;
        let last = packets
            .iter()
            .position(|p| p.id == crate::experience::SET_EXPERIENCE)
            .unwrap();
        for packet in &packets[first..last] {
            let mut bytes = Vec::new();
            put_varint(&mut bytes, packet.id as usize);
            bytes.extend(&packet.payload);
            wire.extend((bytes.len() as u32).to_be_bytes());
            wire.extend(bytes);
        }
    }
    executor.shutdown().unwrap();
    let trace = canvas_packets("transfer", "TransferTrace", slot.id);
    assert_eq!(wire, &trace[..wire.len()]);
    let mut tail = &trace[wire.len()..];
    let mut compared = std::collections::HashSet::new();
    while !tail.is_empty() {
        let len = u16::from_be_bytes(read(&mut tail).unwrap());
        let name = std::str::from_utf8(tail.split_off(..usize::from(len)).unwrap()).unwrap();
        let size = u32::from_be_bytes(read(&mut tail).unwrap());
        let expected = tail.split_off(..size as usize).unwrap();
        let kind = crate::effects::Kind::lookup(name)
            .unwrap_or_else(|| panic!("missing registered effect {name}"));
        assert!(compared.insert(name), "duplicate reference effect {name}");
        let mut bytes = Vec::new();
        for ambient in [false, true] {
            transfer::particle(&mut bytes, &registry, kind, ambient).unwrap();
        }
        assert_eq!(bytes, expected, "{name}");
    }
    assert_eq!(compared.len(), crate::effects::Kind::ALL.len());
    let holders = registry.entries("minecraft:mob_effect").unwrap();
    assert_eq!(holders.len(), compared.len());
    assert!(holders.iter().all(|name| compared.contains(name.as_str())));
}
