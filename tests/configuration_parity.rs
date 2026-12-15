//! Replay Java configuration task decisions through real Rustolia logins.
use rustolia::config::CanvasConfig;
use rustolia::play::{LocalServer, PlaySettings};
use rustolia::properties::ServerProperties;
use rustolia::protocol::{Connection, Packet};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

const CASES: &[(&str, &str)] = &[
    ("empty", "require-resource-pack=true\n"),
    (
        "invalid",
        "resource-pack=https://example.invalid/pack\nresource-pack-id=broken\n",
    ),
    (
        "legacy",
        "resource-pack=https://example.invalid/old\nresource-pack-hash=123abc\nresource-pack-id=1-2-3-4-5\nresource-pack-prompt=bad json\n",
    ),
    (
        "long",
        "resource-pack=https://example.invalid/over\nresource-pack-sha1=12345678901234567890123456789012345678901\n",
    ),
    ("default", "enable-code-of-conduct=true\n"),
    (
        "fallback",
        "enable-code-of-conduct=true\ntrace-language=fr_ca\n",
    ),
    (
        "plain",
        "resource-pack=https://example.invalid/no-hash\nresource-pack-prompt=\"📦\"\n",
    ),
    (
        "translate",
        "resource-pack=https://example.invalid/i18n\nresource-pack-prompt={\"translate\":\"example.key\",\"fallback\":\"Add %s\",\"with\":[\"🍪\"],\"color\":\"#ba123d\",\"italic\":true}\n",
    ),
    (
        "arguments",
        r#"resource-pack=https://example.invalid/args
resource-pack-prompt={"translate":"format.example","with":[12,true,"hi",1.25,65537,0.3,2147483648,128]}
"#,
    ),
    (
        "style",
        r##"resource-pack=https://example.invalid/style
resource-pack-prompt={"keybind":"key.jump","insertion":"ok","color":"#f","obfuscated":true,"strikethrough":false,"underlined":true}
"##,
    ),
    (
        "partial",
        r#"resource-pack=https://example.invalid/partial
resource-pack-prompt={"text":"x","color":"invalid","extra":[]}
"#,
    ),
    (
        "shadow",
        r#"resource-pack=https://example.invalid/shadow
resource-pack-prompt={"text":"blue","font":"uniform","shadow_color":[0.1,0.2,0.3,0.5]}
"#,
    ),
    (
        "matrix-optional",
        "resource-pack=https://example.invalid/démo.zip\nresource-pack-prompt={\"text\":\"Try this\",\"color\":\"red\",\"bold\":true,\"extra\":[\" É\"]}\n",
    ),
    (
        "matrix-required",
        "resource-pack=https://example.invalid/pack\nresource-pack-id=ABCD9876-EC71-47E9-BAA2-2c4b2e0f0730\nresource-pack-sha1=0123456789abcdef0123456789abcdef01234567\nresource-pack-hash=deprecated\nrequire-resource-pack=true\nresource-pack-prompt={\"text\":\"Required!\"}\n",
    ),
    (
        "server",
        "enable-code-of-conduct=true\ntrace-language=Fr_Fr\nresource-pack=https://example.invalid/cli\nresource-pack-prompt=[\"a\",\"b\",{\"text\":\"c\",\"color\":\"blue\"}]\n",
    ),
];

fn trace(root: &Path) {
    let codes = root.join("codeofconduct");
    fs::create_dir(&codes).unwrap();
    fs::write(codes.join("fr_FR.txt"), "§cBonjour 🚀\r\n§K§z§é\rSuite\n\n").unwrap();
    fs::write(codes.join("EN_us.txt"), "Hello§r\n").unwrap();
    fs::write(codes.join("ignore.TXT"), "Wrong text").unwrap();
    for (i, (name, properties)) in CASES.iter().enumerate() {
        let threshold = [-1, 0, 256][i % 3];
        fs::write(
            root.join(format!("{name}.properties")),
            format!("online-mode=false\nnetwork-compression-threshold={threshold}\n{properties}"),
        )
        .unwrap();
    }
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/configuration/trace.gradle",
        ":canvas-server:rustoliaConfigurationTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", root.display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn packet(hex: &str) -> Packet {
    let (bytes, tail) = hex.as_bytes().as_chunks::<2>();
    assert!(tail.is_empty());
    let mut data = bytes
        .iter()
        .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap());
    Packet {
        id: u32::from(data.next().unwrap()),
        payload: data.collect(),
    }
}

fn login(address: SocketAddr, threshold: i32, index: usize) -> Connection<TcpStream> {
    let socket = TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    socket.set_nodelay(true).unwrap();
    let mut peer = Connection::new(socket);
    let mut handshake = b"\x89\x06\x09localhost".to_vec();
    handshake.extend(address.port().to_be_bytes());
    handshake.push(2);
    peer.send(0, &handshake).unwrap();
    let name = format!("Config{index}");
    let mut hello = vec![name.len() as u8];
    hello.extend(name.bytes());
    hello.extend([0; 16]);
    peer.send(0, &hello).unwrap();
    if threshold >= 0 {
        assert_eq!(peer.receive().unwrap().id, 3);
        peer.set_compression(threshold);
    }
    assert_eq!(peer.receive().unwrap().id, 2);
    peer.send(3, &[]).unwrap();
    for id in [1, 13, 15] {
        assert_eq!(peer.receive().unwrap().id, id);
    }
    peer
}

fn next_task_packet(peer: &mut Connection<TcpStream>) -> Packet {
    for _ in 0..10 {
        let packet = peer.receive().unwrap();
        if packet.id != 4 {
            return packet;
        }
        assert_eq!(packet.payload.len(), 8);
        peer.send(4, &packet.payload).unwrap();
    }
    panic!("configuration did not advance");
}

fn challenge(peer: &mut Connection<TcpStream>) -> Vec<u8> {
    let packet = peer.receive().unwrap();
    assert_eq!(packet.id, 4);
    assert_eq!(packet.payload.len(), 8);
    packet.payload
}

fn invalid_keepalives(address: SocketAddr, threshold: i32, root: &Path) {
    let timeout = packet(&fs::read_to_string(root.join("timeout.trace")).unwrap());
    for index in [100, 101] {
        let mut peer = login(address, threshold, index);
        let reply = if index == 100 {
            (-1_i64).to_be_bytes().to_vec()
        } else {
            let first = challenge(&mut peer);
            let second = challenge(&mut peer);
            assert_ne!(first, second);
            second
        };
        peer.send(4, &reply).unwrap();
        assert_eq!(peer.receive().unwrap(), timeout);
        assert_eq!(peer.stream().peek(&mut [0]).unwrap(), 0);
    }
}

fn replay(address: SocketAddr, threshold: i32, scenario: &str, index: usize, line: &str) {
    let mut peer = login(address, threshold, index);
    let mut steps = line.split_whitespace().peekable();
    if let Some(input) = steps.next_if(|s| s.starts_with(">00")) {
        peer.send(0, &packet(&input[1..]).payload).unwrap();
    }
    if scenario == "empty" {
        // Leave the last byte of the known-pack reply pending. A challenge
        // must still arrive on a server with neither optional task enabled.
        let mut writer = Connection::new(std::io::Cursor::new(Vec::new()));
        writer.set_compression(threshold);
        writer.send(7, &[0]).unwrap();
        let frame = writer.into_inner().into_inner();
        let (head, tail) = frame.split_at(frame.len() - 1);
        peer.stream().write_all(head).unwrap();
        let id = challenge(&mut peer);
        peer.stream().write_all(tail).unwrap();
        // The keepalive reply can be in flight when the server sends finish.
        peer.send(4, &id).unwrap();
    } else {
        peer.send(7, &[0]).unwrap();
    }
    let mut count = 0;
    loop {
        let received = next_task_packet(&mut peer);
        match received.id {
            7 => count += 1,
            14 => break,
            _ => panic!("unexpected packet {} before tags", received.id),
        }
    }
    assert_eq!(count, 32);
    while let Some(step) = steps.next() {
        if let Some(request) = step.strip_prefix('>') {
            let request = packet(request);
            peer.send(request.id, &request.payload).unwrap();
            // A second, matching success appears only if Java kept the task open.
            // Wait for the next keepalive on one such path in each mode.
            if steps.peek().is_some_and(|s| s.starts_with(">06")) && index == 6 {
                let id = challenge(&mut peer);
                peer.send(4, &id).unwrap();
            }
        } else {
            let expected = packet(step);
            let actual = next_task_packet(&mut peer);
            assert_eq!(actual, expected, "{scenario} #{index}");
            if expected.id == 2 {
                assert!(steps.next().is_none());
                assert_eq!(peer.stream().peek(&mut [0]).unwrap(), 0);
                return;
            }
        }
    }
    assert_eq!(line.split_whitespace().last(), Some("03"));
    if scenario == "server" {
        // FinishConfiguration is terminal. A second of silence must not
        // cause another configuration keepalive to cross into play.
        peer.stream()
            .set_read_timeout(Some(Duration::from_millis(1250)))
            .unwrap();
        let error = peer.stream().peek(&mut [0]).unwrap_err();
        assert!(matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ));
        peer.stream()
            .set_read_timeout(Some(Duration::from_secs(15)))
            .unwrap();
    }
    if matches!(scenario, "server" | "empty") {
        peer.send(3, &[]).unwrap();
        assert_eq!(peer.receive().unwrap().id, 50, "play login after finish");
    }
}

fn configured_cli(root: &Path, threshold: i32, script: &str) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rustolia"))
        .arg("play")
        .arg(root.join("cli-world"))
        .arg("0")
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    assert!(line.contains("offline local test"), "{line}");
    let address = line.split(" | ").nth(2).unwrap().parse().unwrap();
    replay(address, threshold, "server", 0, script);
    child.stdin.take().unwrap().write_all(b"stop\n").unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the registry snapshot"]
fn canvas_optional_configuration_tasks_gate_the_play_transition() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    trace(root);
    let snapshot = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    for (name, _) in CASES {
        let properties = ServerProperties::load(root.join(format!("{name}.properties"))).unwrap();
        let threshold = properties.network_compression_threshold;
        let script = fs::read_to_string(root.join(format!("{name}.properties.trace"))).unwrap();
        assert_eq!(
            script.lines().count(),
            if name.starts_with("matrix") { 16 } else { 1 }
        );
        if *name == "server" {
            configured_cli(root, threshold, &script);
            continue;
        }
        let mut settings =
            PlaySettings::from_config_at(&properties, &CanvasConfig::default(), root).unwrap();
        settings.alternative_keepalive = *name == "matrix-required";
        let server = LocalServer::with_settings(
            root.join(format!("world-{name}")),
            0,
            Arc::clone(&snapshot),
            settings,
        )
        .unwrap();
        if *name == "empty" {
            invalid_keepalives(server.address(), threshold, root);
        }
        for (i, line) in script.lines().enumerate() {
            replay(server.address(), threshold, name, i, line);
        }
        server.shutdown().unwrap();
    }
}
