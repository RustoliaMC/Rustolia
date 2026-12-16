#![forbid(unsafe_code)]

use rustolia::{
    paper_server_runtime::antixray::Environment,
    play::LocalServer,
    region::ChunkPos,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
    sync::Arc,
};

fn put(root: &Path, name: &str, data: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn registry() -> Arc<RegistrySnapshot> {
    Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap())
}

#[test]
fn local_reload_publishes_mode_one_and_rejects_an_invalid_generation() {
    let world = tempfile::tempdir().unwrap();
    let registry = registry();
    let server = LocalServer::start(world.path(), 0, registry.clone()).unwrap();
    let access = server.world_access();
    assert!(access.anti_xray().is_none());

    let scheduler = access.scheduler();
    let chunk = ChunkPos::new(2, 2);
    scheduler.load(chunk).unwrap();
    put(
        world.path(),
        "paper-world.yml",
        "_version: 31\nanticheat: {anti-xray: {enabled: true, engine-mode: 1}}\n",
    );
    put(
        world.path(),
        "config/canvas-server.yml",
        "region-scheduler: {default-tick-rate: 32}\nlogs: {strip-ansi: true}\n",
    );
    let report = server.reload_config().unwrap();
    let controller = access.anti_xray().unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    assert_eq!(
        controller.preset_states(Environment::Overworld, 1),
        Some([stone].as_slice())
    );
    assert_eq!(report.anti_xray_changed, ["minecraft:overworld"]);
    assert!(report.console_strip_ansi.unwrap().current);
    assert_eq!(scheduler.ticking_state(chunk).unwrap().0.tps(), 32.);

    put(world.path(), "paper-world.yml", "_version: 99\n");
    put(
        world.path(),
        "config/canvas-server.yml",
        "region-scheduler: {default-tick-rate: 12}\n",
    );
    let error = server
        .reload_config()
        .err()
        .expect("invalid version accepted");
    assert!(error.to_string().contains("paper-world.yml"), "{error}");
    assert!(Arc::ptr_eq(&controller, &access.anti_xray().unwrap()));
    assert_eq!(scheduler.ticking_state(chunk).unwrap().0.tps(), 32.);
    server.shutdown().unwrap();
}

const META: &str =
    r#"{"pack":{"description":"Test pack","min_format":[121,0],"max_format":[121,1]}}"#;

fn write_pack(world: &Path, item: &str) {
    let pack = world.join("datapacks/custom_pack");
    put(&pack, "pack.mcmeta", META);
    put(
        &pack,
        "data/example/recipe/result.json",
        &format!(
            r#"{{"type":"minecraft:crafting_shapeless","result":{{"id":"minecraft:{item}"}}}}"#
        ),
    );
    put(
        &pack,
        "data/example/tags/item/result.json",
        &format!(r#"{{"values":["minecraft:{item}"]}}"#),
    );
    put(
        &pack,
        "data/example/function/run.mcfunction",
        &format!("say {item}\n"),
    );
}

#[test]
fn local_startup_and_reload_publish_complete_data_pack_overlays() {
    let world = tempfile::tempdir().unwrap();
    LocalServer::start(world.path(), 0, registry())
        .unwrap()
        .shutdown()
        .unwrap();
    write_pack(world.path(), "stone");
    put(world.path(), "datapacks/rejected/pack.mcmeta", "{}");
    let server = LocalServer::start(world.path(), 0, registry()).unwrap();
    let access = server.world_access();
    let old = access.datapacks();
    let assert_resources = |overlay: &rustolia::datapack::DataPackOverlay, item: &str| {
        assert_eq!(
            overlay.recipe_json("example:result").unwrap()["result"]["id"],
            format!("minecraft:{item}")
        );
        assert_eq!(
            overlay
                .resolve_tag("item", "example:result")
                .unwrap()
                .unwrap()[0]
                .to_string(),
            format!("minecraft:{item}")
        );
        assert_eq!(
            overlay.function_lines("example:run").unwrap(),
            [format!("say {item}")]
        );
    };
    assert_resources(&old, "stone");
    let list = server.datapack_list();
    assert!(list.contains("vanilla, file/custom_pack"), "{list}");
    assert!(
        list.contains("1 recipes, 0 loot tables, 1 tags, 1 functions, 0 predicates"),
        "{list}"
    );
    assert!(
        list.contains("Rejected \"file/rejected\" (InvalidMetadata, pack.mcmeta)"),
        "{list}"
    );

    write_pack(world.path(), "gravel");
    assert!(Arc::ptr_eq(&old, &access.datapacks()));
    server.reload_datapacks().unwrap();
    let new = access.datapacks();
    assert!(!Arc::ptr_eq(&old, &new));
    assert_resources(&new, "gravel");
    assert_resources(&old, "stone");

    fs::rename(
        world.path().join("datapacks"),
        world.path().join("old-packs"),
    )
    .unwrap();
    put(world.path(), "datapacks", "not a directory");
    assert!(server.reload_datapacks().is_err());
    assert!(Arc::ptr_eq(&new, &access.datapacks()));
    server.shutdown().unwrap();
}

fn console(mode: &str, path: &Path, commands: &[u8]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rustolia"));
    command.arg(mode).arg(path);
    if mode == "play" {
        command.arg("0");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(commands).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn live_console_dispatches_operations_in_play_and_serve() {
    let dir = tempfile::tempdir().unwrap();
    let world = dir.path().join("world");
    LocalServer::start(&world, 0, registry())
        .unwrap()
        .shutdown()
        .unwrap();
    write_pack(&world, "stone");
    let output = console(
        "play",
        &world,
        b" /datapack list\n/datapack   reload\n/reload-config\nstop\n",
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Enabled data packs (2): vanilla, file/custom_pack"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Reloaded data packs. Enabled data packs (2):"),
        "{stdout}"
    );
    assert!(stdout.contains("Reloaded configuration."), "{stdout}");

    put(dir.path(), "server.properties", "server-port=0\n");
    let output = console(
        "serve",
        &dir.path().join("server.properties"),
        b"/reload-config\nstop\n",
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Reloaded configuration."), "{stdout}");
}

use rustolia::{
    level::BuiltinDimension,
    play::{DedicatedWorld, PlaySettings},
    player_data::{PlayerData, PlayerPose, PlayerStore},
    properties::ServerProperties,
    protocol::{Connection, Packet, Profile},
    storage::RegionFile,
};
use std::{
    net::TcpStream,
    time::{Duration, Instant},
};

fn play_client(server: &LocalServer) -> Connection<TcpStream> {
    let socket = TcpStream::connect(server.address()).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    socket.set_nodelay(true).unwrap();
    let mut peer = Connection::new(socket);
    let mut handshake = b"\x89\x06\x09localhost".to_vec();
    handshake.extend(server.address().port().to_be_bytes());
    handshake.push(2);
    peer.send(0, &handshake).unwrap();
    let mut hello = b"\x06Tester".to_vec();
    hello.extend([0; 16]);
    peer.send(0, &hello).unwrap();
    assert_eq!(peer.receive().unwrap().id, 2);
    peer.send(3, &[]).unwrap();
    for id in [1, 13, 15] {
        assert_eq!(peer.receive().unwrap().id, id);
    }
    peer.send(7, &[0]).unwrap();
    loop {
        let packet = peer.receive().unwrap();
        match packet.id {
            3 => break,
            4 => peer.send(4, &packet.payload).unwrap(),
            7 | 14 => {}
            other => panic!("unexpected configuration packet {other}"),
        }
    }
    peer.send(3, &[]).unwrap();
    accept_teleport(&mut peer);
    peer
}

fn receive(peer: &mut Connection<TcpStream>, wanted: u32) -> Packet {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for packet {wanted}"
        );
        let packet = peer.receive().unwrap();
        match packet.id {
            id if id == wanted => return packet,
            11 => peer.send(11, &32_f32.to_be_bytes()).unwrap(),
            45 => peer.send(28, &packet.payload).unwrap(),
            _ => {}
        }
    }
}

fn accept_teleport(peer: &mut Connection<TcpStream>) {
    let packet = receive(peer, 73);
    let id_bytes = packet
        .payload
        .iter()
        .position(|byte| byte & 128 == 0)
        .unwrap()
        + 1;
    let mut reply = packet.payload[..id_bytes + 24].to_vec();
    reply.extend(&packet.payload[id_bytes + 48..id_bytes + 56]);
    peer.send(0, &reply).unwrap();
    peer.send(44, &[]).unwrap();
    // A pong confirms the server has processed both play-state replies.
    peer.send(38, &[0; 8]).unwrap();
    receive(peer, 63);
}

fn use_anchor(peer: &mut Connection<TcpStream>, [x, y, z]: [i32; 3], explodes: bool) {
    let pos = (i64::from(x) & 0x3ff_ffff) << 38
        | (i64::from(z) & 0x3ff_ffff) << 12
        | (i64::from(y) & 0xfff);
    let mut request = vec![0]; // Main hand.
    request.extend(pos.to_be_bytes());
    request.push(1); // Top face.
    for coordinate in [0.5_f32, 1., 0.5] {
        request.extend(coordinate.to_be_bytes());
    }
    request.extend([0, 0, 1]); // Outside the block and border, sequence 1.
    peer.send(66, &request).unwrap();
    if explodes {
        receive(peer, 36);
    } else {
        receive(peer, 4);
    }
}

fn anchor_settings(registry: &RegistrySnapshot) -> PlaySettings {
    let mut settings = PlaySettings {
        threshold: -1,
        ..PlaySettings::default()
    };
    rustolia::play::assets::load(&mut settings, registry, false).unwrap();
    settings
}

#[test]
fn dry_anchor_destroys_and_ignites_while_waterlogging_protects_terrain() {
    for wet in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry();
        let server =
            LocalServer::with_settings(dir.path(), 0, registry.clone(), anchor_settings(&registry))
                .unwrap();
        let mut peer = play_client(&server);
        for command in [
            "gamerule fire_spread_radius_around_player -1",
            "fill 36 63 36 46 63 46 minecraft:bedrock",
            "fill 36 64 43 46 64 46 minecraft:oak_planks",
            "fill 40 64 42 40 64 42 minecraft:respawn_anchor[charges=2]",
        ] {
            server.world_command(command).unwrap();
        }
        if wet {
            server
                .world_command("fill 41 64 42 41 64 42 minecraft:oak_stairs[waterlogged=true]")
                .unwrap();
        }
        use_anchor(&mut peer, [40, 64, 42], true);
        drop(peer);
        server.shutdown().unwrap();
        let pos = ChunkPos::new(2, 2);
        let mut file = RegionFile::open(dir.path(), pos.into()).unwrap();
        let chunk = file.read_chunk(pos).unwrap().unwrap();
        assert_eq!(*chunk.block(40, 64, 42).unwrap().name(), "minecraft:air");
        if wet {
            assert_eq!(
                *chunk
                    .block(41, 64, 42)
                    .unwrap()
                    .property("waterlogged")
                    .unwrap(),
                "true"
            );
            assert_eq!(
                *chunk.block(40, 64, 43).unwrap().name(),
                "minecraft:oak_planks"
            );
        } else {
            let destroyed = (36..=46)
                .flat_map(|x| (43..=46).map(move |z| (x, z)))
                .collect::<Vec<_>>();
            assert!(
                destroyed
                    .iter()
                    .any(|&(x, z)| *chunk.block(x, 64, z).unwrap().name() == "minecraft:air")
            );
            assert!(
                destroyed
                    .iter()
                    .any(|&(x, z)| *chunk.block(x, 64, z).unwrap().name() == "minecraft:fire")
            );
        }
    }
}

#[test]
fn charged_nether_anchor_binds_spawn_and_debits_after_death() {
    let dir = tempfile::tempdir().unwrap();
    let properties = ServerProperties::from_bytes(
        b"server-port=0\nonline-mode=false\nwhite-list=false\nspawn-protection=0\nlevel-type=minecraft:flat\nlevel-seed=7\ngenerate-structures=false\n",
    ).unwrap();
    let registry = registry();
    let start = || {
        let world = DedicatedWorld::resolve(dir.path(), &properties).unwrap();
        LocalServer::with_properties(world, registry.clone(), anchor_settings(&registry)).unwrap()
    };
    start().shutdown().unwrap();
    let world = dir.path().join("world");
    let profile = Profile::offline("Tester").unwrap();
    let players = PlayerStore::open_disposable(&world).unwrap();
    let mut player = PlayerData::new_creative(
        &profile.name,
        profile.id,
        PlayerPose {
            pos: [40.5, 150., 40.5],
            ..Default::default()
        },
    )
    .unwrap();
    player.set_dimension(BuiltinDimension::Nether);
    players.save(&player).unwrap();
    let server = start();
    let mut peer = play_client(&server);
    for command in [
        "execute in minecraft:the_nether run fill 37 149 37 44 149 44 minecraft:bedrock",
        "execute in minecraft:the_nether run fill 40 150 42 40 150 42 minecraft:respawn_anchor[charges=2]",
    ] {
        server.world_command(command).unwrap();
    }
    use_anchor(&mut peer, [40, 150, 42], false);
    server.world_command("kill Tester").unwrap();
    receive(&mut peer, 69); // Player combat kill.
    peer.send(12, &[0]).unwrap();
    receive(&mut peer, 84);
    accept_teleport(&mut peer);
    drop(peer);
    server.shutdown().unwrap();

    let nether = rustolia::level::dimension_path(&world, "minecraft:the_nether").unwrap();
    let pos = ChunkPos::new(2, 2);
    let mut file = RegionFile::open(nether.join("region"), pos.into()).unwrap();
    let chunk = file.read_chunk(pos).unwrap().unwrap();
    assert_eq!(
        *chunk
            .block(40, 150, 42)
            .unwrap()
            .property("charges")
            .unwrap(),
        "1"
    );
    let player = players.load(profile.id).unwrap().unwrap();
    assert_eq!(
        player.builtin_dimension().unwrap(),
        BuiltinDimension::Nether
    );
    let point = player.respawn_config().unwrap().unwrap();
    assert_eq!(point.pos, [40, 150, 42]);
    assert!(!point.forced);
}
