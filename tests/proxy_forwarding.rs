//! Login forwarding through the dedicated listener, including admission and play.

use hmac::{Hmac, KeyInit, Mac};
use rustolia::nbt::{Limits, Tag, read_network};
use rustolia::network_core::{PacketReader, PacketWriter};
use rustolia::play::{
    DedicatedWorld, LocalServer, LoginDenialKind, LoginEvent, PlaySettings, install_login_events,
};
use rustolia::properties::ServerProperties;
use rustolia::protocol::online::{AuthenticatedProfile, ProfileProperty};
use rustolia::protocol::proxy::ProxyForwarding;
use rustolia::protocol::{Connection, VERSION};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use sha2::Sha256;
use std::fs;
use std::net::{IpAddr, Shutdown, TcpStream};
use std::path::Path;
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

const HOST: &str = "play.example.test";
const ADDRESS: &str = "192.0.2.17";
const BANNED_ADDRESS: &str = "2001:db8::17";
const SECRET: &str = "loopback-only forwarding secret";
const UUID: &str = "00112233445566778899aabbccddeeff";
const ID: [u8; 16] = 0x00112233445566778899aabbccddeeff_u128.to_be_bytes();
const NAME: &str = "ProxyPlayer";
const TEXTURE: &str = "dGV4dHVyZQ==";
const SIGNATURE: &str = "c2lnbmF0dXJl";
const TIMEOUT: Duration = Duration::from_secs(10);
const COMPRESSION: i32 = 64;

type Client = Connection<TcpStream>;

fn packet(write: impl FnOnce(&mut PacketWriter<'_>)) -> Vec<u8> {
    let mut bytes = Vec::new();
    write(&mut PacketWriter::new(&mut bytes));
    bytes
}

fn configure_velocity(root: &Path) {
    fs::create_dir(root.join("config")).unwrap();
    fs::write(
        root.join("config/paper-global.yml"),
        format!("proxies:\n  velocity:\n    enabled: true\n    secret: {SECRET}\n"),
    )
    .unwrap();
}

fn start(root: &Path, online_mode: bool) -> (LocalServer, mpsc::Receiver<LoginEvent>) {
    static REGISTRY: OnceLock<Arc<RegistrySnapshot>> = OnceLock::new();
    let registry = REGISTRY
        .get_or_init(|| Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap()))
        .clone();
    let properties = ServerProperties::from_bytes(
        format!(
            "server-ip=127.0.0.1\nserver-port=0\nonline-mode={online_mode}\n\
             level-type=minecraft:flat\ngenerate-structures=false\nview-distance=2\n\
             white-list=false\n"
        )
        .as_bytes(),
    )
    .unwrap();
    let settings = PlaySettings {
        proxy_forwarding: ProxyForwarding::load(root).unwrap(),
        threshold: COMPRESSION,
        ..PlaySettings::default()
    };
    let world = DedicatedWorld::resolve(root, &properties).unwrap();
    let server = LocalServer::with_properties(world, registry, settings).unwrap();
    let (send, receive) = mpsc::channel();
    assert!(install_login_events(
        &server.world_access().scheduler(),
        Arc::new(move |event| {
            let denial = event.denial.clone();
            send.send(event).unwrap();
            Ok(denial)
        })
    ));
    (server, receive)
}

fn hello(server: &LocalServer, hostname: &str, name: &str) -> Client {
    let socket = TcpStream::connect(server.address()).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    let mut client = Connection::new(socket);
    let handshake = packet(|out| {
        out.write_var_i32(VERSION as i32);
        out.write_utf(hostname, 32767).unwrap();
        out.write_u16(server.address().port());
        out.write_var_i32(2);
    });
    client.send(0, &handshake).unwrap();
    let hello = packet(|out| {
        out.write_utf(name, 16).unwrap();
        out.write_bytes(&[0; 16]);
    });
    client.send(0, &hello).unwrap();
    client
}

fn velocity_query(client: &mut Client) -> i32 {
    let query = client.receive().unwrap();
    assert_eq!(query.id, 4);
    let mut reader = PacketReader::new(&query.payload);
    let transaction = reader.read_var_i32().unwrap();
    assert_eq!(reader.read_utf(32).unwrap(), "velocity:player_info");
    assert_eq!(reader.unread_bytes(), &[4]);
    transaction
}

fn velocity_answer(client: &mut Client, transaction: i32, address: &str, secret: &str) {
    let profile = packet(|out| {
        out.write_u8(4);
        out.write_utf(address, 64).unwrap();
        out.write_bytes(&ID);
        out.write_utf(NAME, 16).unwrap();
        out.write_var_i32(1);
        out.write_utf("textures", 64).unwrap();
        out.write_utf(TEXTURE, 32767).unwrap();
        out.write_bool(true);
        out.write_utf(SIGNATURE, 1024).unwrap();
    });
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(&profile);
    let answer = packet(|out| {
        out.write_var_i32(transaction);
        out.write_bool(true);
        out.write_bytes(&mac.finalize().into_bytes());
        out.write_bytes(&profile);
    });
    client.send(2, &answer).unwrap();
}

fn expect_success(client: &mut Client) {
    let compression = client.receive().unwrap();
    assert_eq!(compression.id, 3);
    assert_eq!(
        PacketReader::new(&compression.payload)
            .read_var_i32()
            .unwrap(),
        COMPRESSION
    );
    client.set_compression(COMPRESSION);
    let success = client.receive().unwrap();
    assert_eq!(success.id, 2);
    let mut reader = PacketReader::new(&success.payload);
    expect_profile(&mut reader);
    assert_eq!(reader.remaining(), 16); // server session ID
    client.send(3, &[]).unwrap();
}

fn expect_profile(reader: &mut PacketReader<'_>) {
    assert_eq!(reader.read_array::<16>().unwrap(), ID);
    assert_eq!(reader.read_utf(16).unwrap(), NAME);
    assert_eq!(reader.read_var_i32().unwrap(), 1);
    assert_eq!(reader.read_utf(64).unwrap(), "textures");
    assert_eq!(reader.read_utf(32767).unwrap(), TEXTURE);
    assert!(reader.read_bool().unwrap());
    assert_eq!(reader.read_utf(1024).unwrap(), SIGNATURE);
}

fn expect_event(
    events: &mpsc::Receiver<LoginEvent>,
    address: &str,
    has_player: bool,
) -> LoginEvent {
    let event = events.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(
        event.profile,
        AuthenticatedProfile {
            id: ID,
            name: NAME.into(),
            properties: vec![ProfileProperty {
                name: "textures".into(),
                value: TEXTURE.into(),
                signature: Some(SIGNATURE.into()),
            }],
        }
    );
    assert_eq!(
        event.connection.remote.ip(),
        address.parse::<IpAddr>().unwrap()
    );
    assert_eq!(event.connection.host, HOST);
    assert_eq!(event.player.is_some(), has_player);
    event
}

fn expect_play(server: &LocalServer, client: &mut Client, events: &mpsc::Receiver<LoginEvent>) {
    assert!(expect_event(events, ADDRESS, false).denial.is_none());
    let event = expect_event(events, ADDRESS, true);
    assert!(event.denial.is_none());
    let (entity, _) = event.player.unwrap();
    let players = server.player_entities();
    let connection = players.connection_info(entity).unwrap();
    assert_eq!(connection.remote, event.connection.remote);
    assert_eq!(connection.host, HOST);
    assert_eq!(players.plugin_player_uuid(entity), Some(ID));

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
    let login = client.receive().unwrap();
    assert_eq!(login.id, 50);
    assert_eq!(
        PacketReader::new(&login.payload).read_i32().unwrap(),
        entity
    );
    let tab = play_packet(client, 71);
    assert_eq!(&tab[..2], &[0b1101, 1]);
    expect_profile(&mut PacketReader::new(&tab[2..]));
}

fn play_packet(client: &mut Client, id: u32) -> Vec<u8> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for play packet {id}"
        );
        let packet = client.receive().unwrap();
        if packet.id == id {
            return packet.payload;
        }
    }
}

fn expect_login_disconnect(client: &mut Client, reason: &str) {
    let disconnect = client.receive().unwrap();
    assert_eq!(disconnect.id, 0);
    let text = PacketReader::new(&disconnect.payload)
        .read_utf(32767)
        .unwrap();
    let message: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(message["text"], reason);
    assert_eq!(
        client.receive().unwrap_err().kind(),
        std::io::ErrorKind::UnexpectedEof
    );
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn velocity_forwards_profile_to_play_and_checks_forwarded_ip_ban() {
    let root = tempfile::tempdir().unwrap();
    configure_velocity(root.path());
    fs::write(
        root.path().join("banned-ips.json"),
        format!(r#"[{{"ip":"{BANNED_ADDRESS}","reason":"forwarded IP ban"}}]"#),
    )
    .unwrap();
    let (server, events) = start(root.path(), true);
    let mut banned = hello(&server, HOST, "HelloName");
    let transaction = velocity_query(&mut banned);
    velocity_answer(&mut banned, transaction, BANNED_ADDRESS, SECRET);
    expect_success(&mut banned);
    let event = expect_event(&events, BANNED_ADDRESS, false);
    assert_eq!(event.denial.unwrap().kind, LoginDenialKind::Ip);
    let disconnect = banned.receive().unwrap();
    assert_eq!(disconnect.id, 2);
    let Tag::String(reason) = read_network(&disconnect.payload, Limits::default()).unwrap() else {
        panic!("expected IP ban reason");
    };
    assert!(reason.to_string_lossy().contains("forwarded IP ban"));

    let mut client = hello(&server, HOST, "HelloName");
    let transaction = velocity_query(&mut client);
    velocity_answer(&mut client, transaction, ADDRESS, SECRET);
    expect_success(&mut client);
    expect_play(&server, &mut client, &events);
    drop(client);
    server.shutdown().unwrap();
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn velocity_rejects_bad_signature_and_missing_forwarding() {
    let root = tempfile::tempdir().unwrap();
    configure_velocity(root.path());
    let (server, events) = start(root.path(), false);
    let mut forged = hello(&server, HOST, NAME);
    let transaction = velocity_query(&mut forged);
    velocity_answer(&mut forged, transaction, ADDRESS, "wrong secret");
    expect_login_disconnect(&mut forged, "Unable to verify player details");

    let mut declined = hello(&server, HOST, NAME);
    let transaction = velocity_query(&mut declined);
    declined
        .send(
            2,
            &packet(|out| {
                out.write_var_i32(transaction);
                out.write_bool(false);
            }),
        )
        .unwrap();
    expect_login_disconnect(
        &mut declined,
        "This server requires you to connect with Velocity.",
    );

    let mut missing = hello(&server, HOST, NAME);
    velocity_query(&mut missing);
    missing.stream().shutdown(Shutdown::Write).unwrap();
    expect_login_disconnect(
        &mut missing,
        "This server requires you to connect with Velocity.",
    );
    assert!(events.try_recv().is_err());
    server.shutdown().unwrap();
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn bungeecord_forwards_legacy_handshake_and_requires_forwarding() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("spigot.yml"),
        "settings:\n  bungeecord: true\n",
    )
    .unwrap();
    let (server, events) = start(root.path(), false);
    let mut direct = hello(&server, HOST, NAME);
    expect_login_disconnect(
        &mut direct,
        "If you wish to use IP forwarding, please enable it in your BungeeCord config as well!",
    );
    assert!(events.try_recv().is_err());

    let properties = serde_json::json!([{
        "name": "textures",
        "value": TEXTURE,
        "signature": SIGNATURE,
    }]);
    let mut client = hello(
        &server,
        &format!("{HOST}\0{ADDRESS}\0{UUID}\0{properties}"),
        NAME,
    );
    expect_success(&mut client);
    expect_play(&server, &mut client, &events);
    drop(client);
    server.shutdown().unwrap();
}
