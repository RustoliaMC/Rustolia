//! The client has no admin privileges. Build both frames as owner-backed
//! writes, then let ordinary contact, client movement and cooldowns drive it.
use super::*;
use crate::experience::Experience;
use crate::gamerules::{Rule, Value};
use crate::level::BuiltinDimension::{Nether, Overworld};
use crate::player_data::{PlayerData, PlayerPose, PlayerStore};
use crate::properties::ServerProperties;
use crate::protocol::Profile;
use crate::registry::VANILLA_SNAPSHOT;

fn frame(world: &World, x: i32) -> io::Result<()> {
    let (view, _) = world.watch(ChunkPos::new(x >> 4, x >> 4))?;
    let obsidian = BlockState::new("minecraft:obsidian");
    let portal = BlockState::new("minecraft:nether_portal").with_property("axis", "x");
    for dx in -1..=2 {
        for dy in -1..=3 {
            if dx == -1 || dx == 2 || dy == -1 || dy == 3 {
                world.set_block(&view, [x + dx, 150 + dy, x], obsidian.clone())?;
            }
        }
    }
    for dx in 0..2 {
        for dy in 0..3 {
            world.set_block(&view, [x + dx, 150 + dy, x], portal.clone())?;
        }
    }
    world.set_block(&view, [x, 149, x + 1], obsidian)?;
    for y in 150..152 {
        world.set_block(&view, [x, y, x + 1], BlockState::new("minecraft:air"))?;
    }
    world.save_chunks()
}

#[test]
#[ignore = "requires the Canvas registry and generated terrain snapshots"]
fn nether_ignition_publishes_complete_frame_across_a_chunk_seam() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let properties = ServerProperties::from_bytes(
        b"server-port=0\nlevel-name=world\nonline-mode=false\nwhite-list=false\nlevel-seed=-123456771\n\
          generate-structures=false\nview-distance=2\nsimulation-distance=2\n",
    )?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let server = LocalServer::with_properties(
        DedicatedWorld::resolve(root.path(), &properties)?,
        registry,
        PlaySettings::default(),
    )?;
    let world = &server.worlds.get(Nether).unwrap().world;
    let roster = Roster::default();
    let offline = Profile::offline("NetherIgniter")?;
    let actor = roster
        .reserve(
            world,
            &crate::protocol::online::AuthenticatedProfile {
                id: offline.id,
                name: offline.name,
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let center = ChunkPos::new(0, 0);
    let (view, _) = world.watch(center)?;
    actor.move_to(center)?;
    let obsidian = BlockState::new("minecraft:obsidian");
    let air = BlockState::new("minecraft:air");
    let portal = BlockState::new("minecraft:nether_portal").with_property("axis", "x");
    for (z, item) in [(5, "flint_and_steel"), (8, "fire_charge")] {
        for x in 14..=17 {
            for y in 149..=153 {
                let state = if x == 14 || x == 17 || y == 149 || y == 153 {
                    &obsidian
                } else {
                    &air
                };
                world.set_block(&view, [x, y, z], state.clone())?;
            }
        }
        let against = [15, 149, z];
        let placement = crate::play::BlockPlacement {
            against,
            hand: 0,
            door: None,
            item: crate::player_data::Item::new(item, 1)?,
        };
        assert!(matches!(
            world.ignite(&view, obsidian.clone(), &actor, 1, placement)?,
            world::Ignition::Lit { pos, .. } if pos == [15, 150, z]
        ));
        for y in 150..=152 {
            for x in 15..=16 {
                assert_eq!(view.block([x, y, z]), Some(portal.clone()));
            }
        }
        assert!(
            crate::portal::complete(
                [15, 150, z],
                crate::portal::Axis::X,
                Nether.build_range(),
                |pos| view.block(pos)
            )
            .unwrap()
        );
    }
    drop((actor, view));
    server.shutdown()
}

#[test]
#[ignore = "requires Java 25, Canvas, registry and generated terrain snapshots"]
fn canvas_nether_portal_roundtrip_retains_player_and_streams_each_view() -> io::Result<()> {
    roundtrip(false)
}

#[test]
#[ignore = "requires Java 25, Canvas, registry and generated terrain snapshots"]
fn canvas_end_roundtrip_holds_credits_and_returns_alive() -> io::Result<()> {
    roundtrip(true)
}

fn end_pair(server: &LocalServer) -> io::Result<()> {
    let overworld = server.worlds.primary();
    let end = &server.worlds.get(BuiltinDimension::End).unwrap().world;
    let portal = BlockState::new("minecraft:end_portal");
    let obsidian = BlockState::new("minecraft:obsidian");
    let (source, _) = overworld.watch(ChunkPos::new(2, 2))?;
    overworld.set_block(&source, [40, 149, 40], obsidian.clone())?;
    overworld.set_block(&source, [40, 150, 40], portal.clone())?;
    overworld.set_block(&source, [40, 149, 42], obsidian.clone())?;
    overworld.set_spawn([40, 150, 42], [0.; 2])?;
    overworld.save_chunks()?;
    let (exit, _) = end.watch(ChunkPos::new(6, 0))?;
    end.set_block(&exit, [103, 48, 0], obsidian)?;
    end.set_block(&exit, [103, 49, 0], portal)?;
    end.set_block(&exit, [103, 50, 0], BlockState::new("minecraft:air"))?;
    end.save_chunks()
}

fn roundtrip(end: bool) -> io::Result<()> {
    let root = tempfile::tempdir()?;
    // This seed's creature generation roll exceeds 0.1 in every
    // column of both frames' 5x5 windows. No animal bundle can
    // interleave with the initial teleport and first portal contact.
    let properties = ServerProperties::from_bytes(
        b"server-port=0\nlevel-name=world\nonline-mode=false\nwhite-list=false\nlevel-seed=-123456771\n\
          generate-structures=false\nview-distance=2\nsimulation-distance=2\n",
    )?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    // Both frames are prebuilt. Keep live liquid ticks out of the packet trace.
    let server = LocalServer::with_properties(
        DedicatedWorld::resolve(root.path(), &properties)?,
        registry,
        PlaySettings::default(),
    )?;
    for level in &server.worlds.levels {
        let world = &level.world;
        world.time.as_ref().unwrap().edit_rules(
            world,
            0,
            vec![
                (Rule::RandomTickSpeed, Value::Int(0)),
                (Rule::SpawnMobs, Value::Bool(false)),
                (Rule::RespawnRadius, Value::Int(0)),
            ],
            false,
        )?;
    }
    let world = server.worlds.primary();
    let case = if end {
        end_pair(&server)?;
        "endRoundtrip"
    } else {
        frame(world, 40)?;
        frame(&server.worlds.get(Nether).unwrap().world, 5)?;
        "portalRoundtrip"
    };
    let [x, y, z] = world.spawn().pos.map(|v| v.floor() as i32);
    let compass = format!("{x},{y},{z}");
    let visit = format!("{case},{compass},{compass}");
    let profile = Profile::offline("RustoliaProbe")?;
    let store = PlayerStore::open_disposable(root.path().join("world"))?;
    let mut data = PlayerData::new_creative(
        &profile.name,
        profile.id,
        PlayerPose {
            pos: [40.5, 150., 40.5],
            grounded: true,
            ..Default::default()
        },
    )?;
    data.set_inventory(0, Some("minecraft:apple"), 3)?;
    data.set_experience(Experience {
        level: 1,
        total: 7,
        ..Default::default()
    })?;
    store.save(&data)?;
    let client = std::process::Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/play/trace.gradle",
        ":canvas-server:rustoliaLocalClient",
    ])
    .arg(format!("-PrustoliaPort={}", server.address().port()))
    .arg(format!("-PrustoliaVisit={visit}"))
    .output()?;
    let stdout = String::from_utf8_lossy(&client.stdout);
    assert!(
        client.status.success()
            && stdout.contains(&format!(
                "TRACE LocalClient {visit} verified 75 core chunks and both view resets"
            )),
        "{stdout}\n{}",
        String::from_utf8_lossy(&client.stderr)
    );
    server.check_health()?;
    let target = if end {
        world.spawn().pos
    } else {
        data.pose.pos
    };
    server.shutdown()?;
    let saved = store.load(profile.id)?.unwrap();
    assert_eq!(saved.builtin_dimension()?, Overworld);
    assert_eq!(saved.pose.pos, target);
    assert_eq!(saved.seen_credits(), end);
    assert_eq!(saved.experience()?.total, 7);
    assert_eq!(saved.inventory(0), data.inventory(0));
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn live_credits_echo_ping_and_reject_wrong_body_lengths() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let properties = ServerProperties::from_bytes(
        b"server-port=0\nlevel-name=world\nonline-mode=false\nwhite-list=false\nlevel-seed=-123456771\n\
          generate-structures=false\nview-distance=2\nsimulation-distance=2\n",
    )?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let server = LocalServer::with_properties(
        DedicatedWorld::resolve(root.path(), &properties)?,
        registry,
        PlaySettings {
            threshold: -1,
            ..PlaySettings::default()
        },
    )?;
    end_pair(&server)?;
    let end = &server.worlds.get(BuiltinDimension::End).unwrap().world;
    let (view, _) = end.watch(ChunkPos::new(6, 0))?;
    end.set_block(&view, [100, 48, 0], BlockState::new("minecraft:obsidian"))?;
    end.set_block(&view, [100, 49, 0], BlockState::new("minecraft:air"))?;
    end.set_block(&view, [100, 50, 0], BlockState::new("minecraft:air"))?;
    end.save_chunks()?;
    let store = PlayerStore::open_disposable(root.path().join("world"))?;

    for (name, size) in [("CreditsShort", 7), ("CreditsLong", 9)] {
        let profile = Profile::offline(name)?;
        let mut data = PlayerData::new_creative(
            name,
            profile.id,
            PlayerPose {
                pos: [100.5, 49., 0.5],
                grounded: true,
                ..Default::default()
            },
        )?;
        data.set_dimension(BuiltinDimension::End);
        store.save(&data)?;
        let socket = std::net::TcpStream::connect(server.address())?;
        socket.set_read_timeout(Some(Duration::from_secs(20)))?;
        let mut client = Connection::new(socket);
        let mut handshake = b"\x89\x06\x09localhost".to_vec();
        handshake.extend(server.address().port().to_be_bytes());
        handshake.push(2);
        client.send(0, &handshake)?;
        let mut hello = vec![name.len() as u8];
        hello.extend(name.as_bytes());
        hello.extend([0; 16]);
        client.send(0, &hello)?;
        assert_eq!(client.receive()?.id, 2);
        client.send(3, &[])?;
        loop {
            let packet = client.receive()?;
            match packet.id {
                3 => break,
                4 => client.send(4, &packet.payload)?,
                15 => client.send(7, &[0])?,
                _ => (),
            }
        }
        client.send(3, &[])?;
        let teleport = receive_until(&mut client, |packet| packet.id == 73)?;
        let id_len = teleport
            .payload
            .iter()
            .position(|byte| byte & 128 == 0)
            .unwrap()
            + 1;
        let mut reply = teleport.payload[..id_len + 24].to_vec();
        reply.extend(&teleport.payload[id_len + 48..id_len + 56]);
        client.send(0, &reply)?;
        client.send(44, &[])?;
        let mut movement = Vec::new();
        for coordinate in [103.5_f64, 49., 0.5] {
            movement.extend(coordinate.to_be_bytes());
        }
        movement.push(1);
        client.send(30, &movement)?;
        receive_until(&mut client, |packet| {
            packet.id == 39 && packet.payload == [4, 0, 0, 0, 0]
        })?;

        let ping = (-123_456_789_i64).to_be_bytes();
        client.send(38, &ping)?;
        assert_eq!(
            receive_until(&mut client, |packet| packet.id == 63)?.payload,
            ping
        );
        client.send(38, &vec![0; size])?;
        loop {
            match client.receive() {
                Ok(packet) => assert_ne!(packet.id, 63),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset
                    ) =>
                {
                    break;
                }
                Err(error) => return Err(error),
            }
        }
    }
    server.shutdown()
}

fn receive_until(
    client: &mut Connection<std::net::TcpStream>,
    matches: impl Fn(&Packet) -> bool,
) -> io::Result<Packet> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for play packet"
        );
        let packet = client.receive()?;
        if matches(&packet) {
            return Ok(packet);
        }
        match packet.id {
            11 => client.send(11, &32_f32.to_be_bytes())?,
            45 => client.send(28, &packet.payload)?,
            _ => (),
        }
    }
}
