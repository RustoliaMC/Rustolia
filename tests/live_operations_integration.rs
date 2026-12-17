#![forbid(unsafe_code)]

use rustolia::{
    paper_server_runtime::antixray::Environment,
    play::LocalServer,
    queue::{Priority, QueueKind},
    region::ChunkPos,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    scheduler::{GuardError, GuardOutcome},
};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Output, Stdio},
    sync::{Arc, mpsc},
    thread,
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
    assert!(scheduler.set_overloaded_log_millis(0).is_err());
    assert!(scheduler.set_overloaded_log_millis(u64::MAX).is_err());
    assert_eq!(scheduler.overloaded_log_millis(), 5000);
    let chunk = ChunkPos::new(2, 2);
    scheduler.load(chunk).unwrap();
    let guard_distant_chunk = || {
        let (send, receive) = mpsc::channel();
        let access = access.clone();
        scheduler
            .queue_task(chunk, QueueKind::Tick, Priority::Normal, move || {
                send.send(access.guard_chunk(ChunkPos::new(1024, 1024), "test edit"))
                    .unwrap();
            })
            .unwrap();
        receive.recv_timeout(Duration::from_secs(5)).unwrap()
    };
    assert_eq!(
        guard_distant_chunk(),
        Err(GuardError::WrongOwner("test edit".into()))
    );
    put(
        world.path(),
        "paper-world.yml",
        "_version: 31\nanticheat: {anti-xray: {enabled: true, engine-mode: 1}}\n",
    );
    put(
        world.path(),
        "config/canvas-server.yml",
        "region-scheduler: {default-tick-rate: 32, overloaded-log-millis: 7500, guard-severity: LOG}\nlogs: {strip-ansi: true}\n",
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
    assert_eq!(scheduler.overloaded_log_millis(), 7500);
    assert!(matches!(guard_distant_chunk(), Ok(GuardOutcome::Warned(_))));

    put(world.path(), "paper-world.yml", "_version: 99\n");
    put(
        world.path(),
        "config/canvas-server.yml",
        "region-scheduler: {default-tick-rate: 12, overloaded-log-millis: 9000}\n",
    );
    let error = server
        .reload_config()
        .err()
        .expect("invalid version accepted");
    assert!(error.to_string().contains("paper-world.yml"), "{error}");
    assert!(Arc::ptr_eq(&controller, &access.anti_xray().unwrap()));
    assert_eq!(scheduler.ticking_state(chunk).unwrap().0.tps(), 32.);
    assert_eq!(scheduler.overloaded_log_millis(), 7500);
    assert!(matches!(guard_distant_chunk(), Ok(GuardOutcome::Warned(_))));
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
    write_pack(world.path(), "stone");
    let server = LocalServer::start(world.path(), 0, registry()).unwrap();
    assert!(world.path().join("rustolia.flat").is_file());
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
    write_pack(world.path(), "gravel");
    put(world.path(), "datapacks/rejected/pack.mcmeta", "{}");
    assert!(Arc::ptr_eq(&old, &access.datapacks()));
    let list = server.reload_datapacks().unwrap();
    assert!(
        list.contains("Rejected \"file/rejected\" (InvalidMetadata, pack.mcmeta)"),
        "{list}"
    );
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

#[test]
fn datapacks_do_not_make_a_directory_with_unexpected_entries_fresh() {
    for unexpected in ["notes.txt", "level.dat", "rustolia.terrain"] {
        let world = tempfile::tempdir().unwrap();
        write_pack(world.path(), "stone");
        put(world.path(), unexpected, "");
        assert!(LocalServer::start(world.path(), 0, registry()).is_err());
        assert!(!world.path().join("rustolia.flat").exists());
    }
    let world = tempfile::tempdir().unwrap();
    put(world.path(), "datapacks", "not a directory");
    assert!(LocalServer::start(world.path(), 0, registry()).is_err());
    assert!(!world.path().join("rustolia.flat").exists());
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
        b"/reload-config\n/profiler\nstop\n",
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Reloaded configuration."), "{stdout}");
    assert!(stdout.contains("policy=Edf workers=2"), "{stdout}");
}

#[test]
fn live_console_reloads_overload_threshold_and_resizes_configured_schedulers() {
    for (mode, config_policy, policy, ready) in [
        (
            "serve",
            "AFFINITY",
            "Affinity",
            "Rustolia 26.3 | status only",
        ),
        ("play", "WORK_STEALING", "WorkStealing", "Rustolia 26.3 |"),
        ("server", "AFFINITY", "Affinity", "Ready on "),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        let properties = path.join("server.properties");
        let world = path.join("world");
        let config = "config/canvas-server.yml";
        let old_log = path.join("logs/old.log");
        let write_old_log = || {
            fs::create_dir_all(old_log.parent().unwrap()).unwrap();
            fs::File::create(&old_log)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(std::time::SystemTime::UNIX_EPOCH))
                .unwrap();
        };
        write_old_log();
        put(
            path,
            "server.properties",
            "server-port=0\nonline-mode=false\nlevel-type=minecraft:flat\nlevel-seed=7\ngenerate-structures=false\n",
        );
        put(
            path,
            config,
            &format!(
                "region-scheduler: {{policy: {config_policy}, overloaded-log-millis: 6000}}\nlogs: {{enable-log-cleaner: true, cleaner-time-span: 1w}}\n"
            ),
        );
        if mode == "server" {
            write_pack(&world, "stone");
        }
        let mut command = Command::new(env!("CARGO_BIN_EXE_rustolia"));
        command.arg(mode);
        match mode {
            "serve" => command.arg(&properties),
            "play" => command.arg(&world).arg("0").arg(path),
            _ => command.arg(path),
        };
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (started, startup) = mpsc::channel();
        let reader = thread::spawn(move || {
            let mut lines = Vec::new();
            for line in BufReader::new(stdout).lines() {
                let line = line.unwrap();
                if line.starts_with(ready) {
                    let _ = started.send(());
                }
                lines.push(line);
            }
            lines.join("\n")
        });
        if let Err(error) = startup.recv_timeout(Duration::from_secs(60)) {
            let _ = child.kill();
            let output = child.wait_with_output().unwrap();
            panic!(
                "{mode} failed to start ({error})\n{}\n{}",
                reader.join().unwrap(),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let cleaned_at_startup = !old_log.exists();
        write_old_log();
        put(
            path,
            config,
            &format!(
                "region-scheduler: {{policy: {config_policy}, overloaded-log-millis: 8000}}\nlogs: {{enable-log-cleaner: true, cleaner-time-span: 2d}}\n"
            ),
        );
        let mut input = child.stdin.take().unwrap();
        if mode == "server" {
            writeln!(input, "datapack list").unwrap();
        }
        input
            .write_all(b"reload-config\nworkers 4\nprofiler\nworkers 0\nworkers invalid\nworkers 1\nspark\nstop\n")
            .unwrap();
        drop(input);
        let deadline = Instant::now() + Duration::from_secs(60);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("{mode} console timed out\n{}", reader.join().unwrap());
            }
            thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        let stdout = reader.join().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{mode}\n{stdout}\n{stderr}");
        assert_eq!(cleaned_at_startup, mode == "server", "{stdout}");
        assert!(old_log.is_file(), "{mode} reload removed the old log");
        assert_eq!(
            stdout
                .matches("Log cleaner removed 1 old log files")
                .count(),
            usize::from(mode == "server"),
            "{stdout}"
        );
        assert!(
            stdout.contains("overloaded-log-millis 6000 → 8000"),
            "{stdout}"
        );
        assert!(!stdout.contains("restart required"), "{stdout}");
        assert!(stdout.contains("Worker count: 4"), "{stdout}");
        assert!(stdout.contains("Worker count: 1"), "{stdout}");
        assert_eq!(
            stderr
                .matches("Worker count must be a positive integer.")
                .count(),
            2,
            "{stderr}"
        );
        assert!(!stderr.contains("failed"), "{stderr}");
        for workers in [4, 1] {
            assert!(
                stdout.contains(&format!("policy={policy} workers={workers} regions=")),
                "{stdout}"
            );
        }
        for field in [
            "global_tps=",
            "target_tps=20",
            "pending=",
            "global_frozen=false",
            "sprinting=false",
        ] {
            assert_eq!(stdout.matches(field).count(), 2, "{stdout}");
        }
        if mode == "server" {
            assert!(stdout.contains("vanilla, file/custom_pack"), "{stdout}");
        }
    }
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
    receive_matching(peer, |packet| packet.id == wanted)
}

fn receive_matching(
    peer: &mut Connection<TcpStream>,
    mut wanted: impl FnMut(&Packet) -> bool,
) -> Packet {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for play packet"
        );
        let packet = peer.receive().unwrap();
        if wanted(&packet) {
            return packet;
        }
        match packet.id {
            11 => peer.send(11, &32_f32.to_be_bytes()).unwrap(),
            45 => peer.send(28, &packet.payload).unwrap(),
            _ => {}
        }
    }
}

#[test]
fn regionbar_commands_deliver_protocol_777_updates_and_reload_cleanup() {
    use rustolia::chat::ComponentSerialization;
    use rustolia::nbt::{Limits, read_network_prefix};
    use rustolia::protocol::boss::{BOSS_EVENT, Color};

    const ACTION_BAR: u32 = 89;
    let title = |payload: &[u8]| {
        let (component, len) = read_network_prefix(payload, Limits::default()).unwrap();
        let component = ComponentSerialization::from_nbt(&component).unwrap();
        (component.get_string(), len)
    };
    let command = |peer: &mut Connection<TcpStream>, input: &str| {
        let len = u8::try_from(input.len()).unwrap();
        assert!(len < 128);
        let mut payload = vec![len];
        payload.extend(input.as_bytes());
        peer.send(7, &payload).unwrap();
    };
    let boss = |peer: &mut Connection<TcpStream>, id: &[u8], operation| {
        receive_matching(peer, |packet| {
            packet.id == BOSS_EVENT
                && (id.is_empty() || &packet.payload[..16] == id)
                && packet.payload[16] == operation
        })
    };
    let add = |peer: &mut Connection<TcpStream>, color: Color| {
        let packet = boss(peer, &[], 0);
        let (name, len) = title(&packet.payload[17..]);
        assert_eq!(&packet.payload[17 + len + 4..], &[color as u8, 0, 0]);
        (<[u8; 16]>::try_from(&packet.payload[..16]).unwrap(), name)
    };
    let verify_tps = |name: &str, label: &str| {
        let fields = name.split('|').collect::<Vec<_>>();
        assert_eq!(fields.len(), 5, "{name}");
        assert_eq!(fields[0], label);
        assert!(fields[1].parse::<f64>().unwrap() > 0.0, "{name}");
        assert!(fields[2].parse::<f64>().unwrap() >= 0.0, "{name}");
        assert!(
            fields[3].strip_suffix('%').unwrap().parse::<f64>().unwrap() >= 0.0,
            "{name}"
        );
        assert_eq!(fields[4], "1", "{name}");
    };

    let dir = tempfile::tempdir().unwrap();
    let write_config = |label, ram| {
        put(
            dir.path(),
            "config/canvas-worlds.yml",
            &format!(
                "region-bars:\n  tps-bar-format: '{label}|<tps>|<mspt>|<util>|<players>'\n  ram-bar-format: 'RAM|<used>|<xmx>|<percent>%'\n  enable-ram-bar: {ram}\n"
            ),
        );
    };
    let registry = registry();
    let mut settings = anchor_settings(&registry);
    settings.region_bars.tps_bar_format = "TPS|<tps>|<mspt>|<util>|<players>".into();
    settings.region_bars.ram_bar_format = "RAM|<used>|<xmx>|<percent>%".into();
    let server = LocalServer::with_settings(dir.path(), 0, registry, settings).unwrap();
    let mut peer = play_client(&server);

    command(&mut peer, "canvas regionbar tps_bar Tester boss_bar");
    command(&mut peer, "regionbar tps_bar");
    let (tps, initial_name) = add(&mut peer, Color::Blue);
    let added = Instant::now();
    assert_eq!(initial_name, "Waiting for region update...");
    let packet = boss(&mut peer, &tps, 3);
    verify_tps(&title(&packet.payload[17..]).0, "TPS");
    let packet = boss(&mut peer, &tps, 2);
    let initial_progress = f32::from_be_bytes(packet.payload[17..].try_into().unwrap());
    assert!(initial_progress > 0.0);

    // Force a distinct report while the first five-second window is still live.
    write_config("Reloaded TPS", true);
    command(&mut peer, "canvas reload");
    server
        .world_access()
        .scheduler()
        .queue_task(
            ChunkPos::new(2, 2),
            QueueKind::Tick,
            Priority::Normal,
            || {
                thread::sleep(Duration::from_millis(150));
            },
        )
        .unwrap();
    let packet = boss(&mut peer, &tps, 3);
    assert!(added.elapsed() >= Duration::from_millis(800));
    verify_tps(&title(&packet.payload[17..]).0, "Reloaded TPS");
    let packet = boss(&mut peer, &tps, 2);
    assert_ne!(
        f32::from_be_bytes(packet.payload[17..].try_into().unwrap()),
        initial_progress
    );

    command(&mut peer, "canvas regionbar tps_bar Tester action_bar");
    let packet = receive_matching(&mut peer, |packet| {
        matches!(packet.id, ACTION_BAR | BOSS_EVENT)
    });
    assert_eq!(packet.id, BOSS_EVENT);
    assert_eq!(packet.payload, [&tps[..], &[1]].concat());
    let packet = receive(&mut peer, ACTION_BAR);
    verify_tps(&title(&packet.payload).0, "Reloaded TPS");

    command(&mut peer, "canvas regionbar tps_bar Tester boss_bar");
    let (shown_again, retained_name) = add(&mut peer, Color::Blue);
    assert_ne!(tps, shown_again);
    verify_tps(&retained_name, "Reloaded TPS");
    command(&mut peer, "regionbar tps_bar");
    assert_eq!(boss(&mut peer, &shown_again, 1).payload.len(), 17);

    command(&mut peer, "regionbar ram_bar");
    let (ram, _) = add(&mut peer, Color::Green);
    assert_ne!(ram, shown_again);
    let packet = boss(&mut peer, &ram, 3);
    let name = title(&packet.payload[17..]).0;
    if cfg!(target_os = "linux") {
        let fields = name.split('|').collect::<Vec<_>>();
        assert_eq!(fields.len(), 4, "{name}");
        assert_eq!(fields[0], "RAM");
        for field in &fields[1..3] {
            let mib = field.strip_suffix(" MiB").unwrap().replace(',', "");
            assert!(mib.parse::<f64>().unwrap() > 0.0);
        }
        assert!(
            fields[3]
                .strip_suffix('%')
                .unwrap()
                .replace(',', "")
                .parse::<f64>()
                .unwrap()
                >= 0.0
        );
    } else {
        assert_eq!(name, "RAM: N/A");
    }

    write_config("Reloaded TPS", false);
    command(&mut peer, "canvas reload");
    assert_eq!(boss(&mut peer, &ram, 1).payload.len(), 17);
    command(&mut peer, "regionbar tps_bar");
    // Observe the next owner sample while RAM is still enabled in the
    // player's preferences. Only TPS should be shown.
    let (tps, _) = add(&mut peer, Color::Blue);
    let packet = boss(&mut peer, &tps, 3);
    verify_tps(&title(&packet.payload[17..]).0, "Reloaded TPS");
    write_config("Reloaded TPS", true);
    command(&mut peer, "canvas reload");
    let (restored, _) = add(&mut peer, Color::Green);
    assert_ne!(ram, restored);

    drop(peer);
    server.shutdown().unwrap();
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
        let anchor = chunk.block(40, 64, 42).unwrap();
        let anchor_name = anchor.name().to_string_lossy();
        if wet {
            // Water from the adjacent waterlogged stairs may already flow into
            // the cleared anchor cell before shutdown stops ticking.
            assert!(
                matches!(anchor_name.as_str(), "minecraft:air" | "minecraft:water"),
                "unexpected anchor cell after wet blast: {anchor_name}"
            );
        } else {
            assert_eq!(anchor_name, "minecraft:air");
        }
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
