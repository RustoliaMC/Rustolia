use rustolia::{
    network_core::PacketWriter,
    play::{LocalServer, PlaySettings},
    protocol::{Connection, Packet, VERSION},
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    rust_plugins::has_components,
};
use rustolia_wasm_host::Host;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

fn plugin(root: &Path, name: &str, fields: &str) {
    let dir = root.join("plugins");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{name}.wasm")), []).unwrap();
    fs::write(
        dir.join(format!("{name}.plugin.toml")),
        format!("name = \"{name}\"\nversion = \"1\"\napi_version = \"0.1.0\"\nfolia_supported = true\n{fields}\n"),
    ).unwrap();
}

#[test]
fn discovery_orders_dependencies_and_rejects_cycles_and_traversal() {
    let root = tempfile::tempdir().unwrap();
    assert!(!has_components(root.path()).unwrap());
    fs::create_dir_all(root.path().join("plugins/nested")).unwrap();
    fs::write(root.path().join("plugins/nested/ignored.wasm"), []).unwrap();
    fs::write(root.path().join("plugins/ignored.jar"), []).unwrap();
    assert!(!has_components(root.path()).unwrap());

    plugin(root.path(), "A", "depend = [\"B\"]");
    plugin(root.path(), "B", "soft_depend = [\"C\", \"Missing\"]");
    plugin(root.path(), "C", "");
    plugin(root.path(), "Z", "load_before = [\"A\"]");
    assert!(has_components(root.path()).unwrap());
    let host = Host::new().unwrap();
    let names: Vec<_> = host
        .discover(root.path())
        .unwrap()
        .into_iter()
        .map(|candidate| candidate.metadata().name.clone())
        .collect();
    assert_eq!(names, ["C", "B", "Z", "A"]);

    plugin(root.path(), "B", "depend = [\"A\"]");
    assert!(
        host.discover(root.path())
            .err()
            .unwrap()
            .to_string()
            .contains("circular")
    );
    plugin(root.path(), "B", "soft_depend = [\"C\"]");
    plugin(root.path(), "C", "load_before = [\"Z\"]");
    plugin(root.path(), "Z", "load_before = [\"A\", \"C\"]");
    assert!(
        host.discover(root.path())
            .err()
            .unwrap()
            .to_string()
            .contains("circular")
    );

    let root = tempfile::tempdir().unwrap();
    plugin(root.path(), "Escape", "");
    let sidecar = root.path().join("plugins/Escape.plugin.toml");
    let manifest = fs::read_to_string(&sidecar)
        .unwrap()
        .replace("\"Escape\"", "\"../escape\"");
    fs::write(sidecar, manifest).unwrap();
    assert!(
        host.discover(root.path())
            .err()
            .unwrap()
            .to_string()
            .contains("invalid plugin name")
    );
    assert!(!root.path().join("escape").exists());
}

#[test]
fn empty_and_disabled_servers_have_no_component_manager() {
    let root = tempfile::tempdir().unwrap();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    for enabled in [true, false] {
        if !enabled {
            // If scanned, this invalid component would fail startup.
            plugin(root.path(), "Disabled", "");
        }
        let server = LocalServer::with_settings(
            root.path().join("world"),
            0,
            registry.clone(),
            PlaySettings {
                config_root: Some(root.path().into()),
                rust_plugins_enabled: enabled,
                ..PlaySettings::default()
            },
        )
        .unwrap();
        assert!(server.rust_plugins().is_none());
        server.shutdown().unwrap();
    }
}

struct ServerProcess(Child);

impl Drop for ServerProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn until_output(output: &mpsc::Receiver<String>, seen: &mut Vec<String>, expected: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let line = output
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|error| panic!("waiting for {expected:?}: {error}"));
        eprintln!("{line}");
        seen.push(line.clone());
        if line.contains(expected) {
            return line;
        }
    }
}

type Client = Connection<TcpStream>;

fn until_packet(client: &mut Client, mut ready: impl FnMut(&Packet) -> bool) -> Packet {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(Instant::now() < deadline, "waiting for play packet");
        let packet = client.receive().unwrap();
        if ready(&packet) {
            return packet;
        }
        match packet.id {
            11 => client.send(11, &32_f32.to_be_bytes()).unwrap(),
            45 => client.send(28, &packet.payload).unwrap(),
            _ => {}
        }
    }
}

fn connect(address: SocketAddr) -> Client {
    let socket = TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    let mut client = Connection::new(socket);
    let mut handshake = Vec::new();
    let mut writer = PacketWriter::new(&mut handshake);
    writer.write_var_i32(VERSION as i32);
    writer.write_utf("localhost", 255).unwrap();
    handshake.extend(address.port().to_be_bytes());
    handshake.push(2);
    client.send(0, &handshake).unwrap();

    let mut hello = Vec::new();
    PacketWriter::new(&mut hello).write_utf("Alex", 16).unwrap();
    hello.extend([0; 16]);
    client.send(0, &hello).unwrap();
    assert_eq!(client.receive().unwrap().id, 2);
    client.send(3, &[]).unwrap();
    for id in [1, 13, 15] {
        assert_eq!(client.receive().unwrap().id, id);
    }
    client.send(7, &[0]).unwrap();
    loop {
        let packet = client.receive().unwrap();
        match packet.id {
            3 => break,
            4 => client.send(4, &packet.payload).unwrap(),
            7 | 14 => {}
            other => panic!("unexpected configuration packet {other}"),
        }
    }
    client.send(3, &[]).unwrap();
    let teleport = until_packet(&mut client, |p| p.id == 73);
    let id_len = teleport
        .payload
        .iter()
        .position(|byte| byte & 128 == 0)
        .unwrap()
        + 1;
    let mut reply = teleport.payload[..id_len + 24].to_vec();
    reply.extend(&teleport.payload[id_len + 48..id_len + 56]);
    client.send(0, &reply).unwrap();
    client.send(44, &[]).unwrap();
    client
}

#[test]
#[ignore = "requires the built HelloFolia wasm32-wasip2 component"]
fn hello_folia_component_runs_the_live_server_lifecycle() {
    let artifact =
        std::env::var_os("HELLO_FOLIA_WASM").expect("set HELLO_FOLIA_WASM to the built component");
    let ordered = tempfile::tempdir().unwrap();
    for (name, fields) in [
        ("A", "depend = [\"B\"]"),
        ("B", "soft_depend = [\"C\"]"),
        ("C", ""),
        ("Z", "load_before = [\"A\"]"),
    ] {
        plugin(ordered.path(), name, fields);
        fs::copy(
            &artifact,
            ordered.path().join("plugins").join(format!("{name}.wasm")),
        )
        .unwrap();
    }
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let server = LocalServer::with_settings(
        ordered.path().join("world"),
        0,
        registry.clone(),
        PlaySettings {
            config_root: Some(ordered.path().into()),
            ..PlaySettings::default()
        },
    )
    .unwrap();
    assert_eq!(server.rust_plugins().unwrap().names(), ["C", "B", "Z", "A"]);
    server.rust_plugins().unwrap().shutdown();
    assert!(server.rust_plugins().unwrap().names().is_empty());
    server.shutdown().unwrap();

    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("plugins");
    fs::create_dir(&dir).unwrap();
    fs::copy(artifact, dir.join("hello_folia.wasm")).unwrap();
    fs::write(
        root.path().join("server.properties"),
        "online-mode=false\nnetwork-compression-threshold=-1\n",
    )
    .unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), dir.join("HelloFolia")).unwrap();
        let result = LocalServer::with_settings(
            root.path().join("escape-world"),
            0,
            registry,
            PlaySettings {
                config_root: Some(root.path().into()),
                ..PlaySettings::default()
            },
        );
        assert!(
            result
                .err()
                .unwrap()
                .to_string()
                .contains("HelloFolia instantiation")
        );
        assert!(fs::read_dir(outside.path()).unwrap().next().is_none());
        fs::remove_file(dir.join("HelloFolia")).unwrap();
    }

    let mut process = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_rustolia"))
            .arg("play")
            .arg(root.path().join("world"))
            .arg("0")
            .arg(root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let mut input = process.0.stdin.take().unwrap();
    let stdout = process.0.stdout.take().unwrap();
    let (send, output) = mpsc::channel();
    let reader = thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if send.send(line.unwrap()).is_err() {
                break;
            }
        }
    });

    let mut seen = Vec::new();
    until_output(&output, &mut seen, "Loading HelloFolia");
    let running = until_output(&output, &mut seen, "local test");
    let address = running.split(" | ").nth(2).unwrap().parse().unwrap();
    writeln!(input, "/plugins\n/hello").unwrap();
    until_output(&output, &mut seen, "Rust plugins (1): HelloFolia");
    while seen
        .iter()
        .filter(|line| line.contains("Hello from Folia!"))
        .count()
        < 2
    {
        until_output(&output, &mut seen, "Hello from Folia!");
    }
    let mut client = connect(address);
    until_packet(&mut client, |p| {
        p.payload.windows(8).any(|w| w == b"Visit #1")
    });
    until_output(&output, &mut seen, "Arrival block: stone");
    let mut command = Vec::new();
    PacketWriter::new(&mut command)
        .write_utf("hello", 256)
        .unwrap();
    client.send(7, &command).unwrap();
    until_packet(&mut client, |p| {
        p.payload.windows(5).any(|w| w == b"Hello")
            && p.payload.windows(12).any(|w| w == b" from Folia!")
            && p.payload.windows(4).any(|w| w == b"gold")
            && p.payload.windows(4).any(|w| w == b"aqua")
    });
    drop(client);
    writeln!(input, "stop").unwrap();
    drop(input);
    until_output(&output, &mut seen, "HelloFolia disabled");
    assert!(process.0.wait().unwrap().success());
    reader.join().unwrap();

    let player = rustolia::protocol::Profile::offline("Alex").unwrap();
    let saved = rustolia::player_data::PlayerStore::open_disposable(root.path().join("world"))
        .unwrap()
        .load(player.id)
        .unwrap()
        .unwrap();
    let Some(rustolia::nbt::Tag::Compound(data)) = saved.as_nbt().get("BukkitValues") else {
        panic!("missing saved persistent data");
    };
    assert_eq!(
        data.get("hello_folia:visits"),
        Some(&rustolia::nbt::Tag::Long(1))
    );
}
