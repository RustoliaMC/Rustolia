use rustolia::{
    network_core::PacketReader,
    play::{LocalServer, PlaySettings},
    protocol::{Connection, Packet, VERSION},
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
};
use std::{
    io::{self, ErrorKind},
    net::TcpStream,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const PUNCH: u32 = 46;
const SWING_ANIMATION: u32 = 123;

type Client = Connection<TcpStream>;

fn start(world: &tempfile::TempDir) -> LocalServer {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let settings = PlaySettings {
        threshold: -1,
        ..PlaySettings::default()
    };
    LocalServer::with_settings(world.path(), 0, registry, settings).unwrap()
}

fn connect(server: &LocalServer, name: &str) -> Client {
    let socket = TcpStream::connect(server.address()).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    socket.set_nodelay(true).unwrap();
    let mut client = Connection::new(socket);
    assert_eq!(VERSION, 777);
    let mut handshake = b"\x89\x06\x09localhost".to_vec();
    handshake.extend(server.address().port().to_be_bytes());
    handshake.push(2);
    client.send(0, &handshake).unwrap();

    let mut hello = vec![name.len() as u8];
    hello.extend(name.as_bytes());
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
    accept_teleport(&mut client);
    client.send(44, &[]).unwrap();
    barrier(&mut client, false);
    client
}

fn until(client: &mut Client, mut matches: impl FnMut(&Packet) -> bool) -> Packet {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for play packet"
        );
        let packet = client.receive().unwrap();
        if matches(&packet) {
            return packet;
        }
        match packet.id {
            11 => client.send(11, &32_f32.to_be_bytes()).unwrap(),
            45 => client.send(28, &packet.payload).unwrap(),
            _ => {}
        }
    }
}

fn accept_teleport(client: &mut Client) {
    let packet = until(client, |packet| packet.id == 73);
    let id_len = packet
        .payload
        .iter()
        .position(|byte| byte & 128 == 0)
        .unwrap()
        + 1;
    let mut reply = packet.payload[..id_len + 24].to_vec();
    reply.extend(&packet.payload[id_len + 48..id_len + 56]);
    client.send(0, &reply).unwrap();
}

fn barrier(client: &mut Client, reject_swings: bool) {
    let ping = [42; 8];
    client.send(38, &ping).unwrap();
    until(client, |packet| {
        if reject_swings {
            assert_ne!(packet.id, SWING_ANIMATION, "unexpected swing: {packet:?}");
        }
        packet.id == 63 && packet.payload == ping
    });
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn live_play_accepts_pong_and_echoes_ping_but_rejects_wrong_body_lengths() {
    let world = tempfile::tempdir().unwrap();
    let server = start(&world);
    let ping = i64::MIN.to_be_bytes();
    let mut client = connect(&server, "Probe");
    client.send(45, &i32::MIN.to_be_bytes()).unwrap();
    client.send(38, &ping).unwrap();
    let response = until(&mut client, |packet| packet.id == 63);
    assert_eq!(response.payload, ping);
    drop(client);

    for (index, (id, size)) in [(45, 3), (45, 5), (38, 7), (38, 9)].into_iter().enumerate() {
        let mut client = connect(&server, &format!("Malformed{index}"));
        client.send(id, &vec![0; size]).unwrap();
        loop {
            match client.receive() {
                Ok(packet) => assert_ne!(packet.id, 63),
                Err(error) => {
                    assert!(
                        matches!(
                            error.kind(),
                            ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset
                        ),
                        "{error}"
                    );
                    break;
                }
            }
        }
    }
    server.shutdown().unwrap();
}

fn expect_swing(client: &mut Client, entity: i32, hand: i32, animation: i32, duration: i32) {
    let packet = until(client, |packet| packet.id == SWING_ANIMATION);
    let mut body = PacketReader::new(&packet.payload);
    for expected in [entity, hand, animation, duration] {
        assert_eq!(body.read_var_i32().unwrap(), expected);
    }
    assert_eq!(body.remaining(), 0);
}

fn player_id(server: &LocalServer, name: &str) -> i32 {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(player) = server
            .players()
            .into_iter()
            .find(|player| player.name == name)
        {
            return player.id;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for player {name} to publish pose"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn expect_pairing(client: &mut Client, entity: i32) {
    until(client, |packet| {
        packet.id == 1 && PacketReader::new(&packet.payload).read_var_i32().unwrap() == entity
    });
}

fn expect_unpairing(client: &mut Client, entity: i32) {
    until(client, |packet| {
        if packet.id != 78 {
            return false;
        }
        let mut body = PacketReader::new(&packet.payload);
        let count = body.read_var_i32().unwrap();
        (0..count).any(|_| body.read_var_i32().unwrap() == entity)
    });
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn punches_and_offhand_interactions_reach_only_tracking_observers() {
    let world = tempfile::tempdir().unwrap();
    let server = start(&world);
    let mut actor = connect(&server, "SwingActor");
    let mut viewer = connect(&server, "SwingViewer");
    let entity = player_id(&server, "SwingActor");
    let viewer_id = player_id(&server, "SwingViewer");
    expect_pairing(&mut viewer, entity);
    expect_pairing(&mut actor, viewer_id);

    actor.send(PUNCH, &[]).unwrap();
    expect_swing(&mut viewer, entity, 0, 1, 6);
    barrier(&mut actor, true);
    thread::sleep(Duration::from_millis(300));

    server
        .world_command("item replace entity SwingActor weapon.offhand with minecraft:snowball")
        .unwrap();
    let mut use_offhand = vec![1, 0]; // UseItem hand and sequence.
    use_offhand.extend([0; 8]); // Yaw and pitch.
    actor.send(67, &use_offhand).unwrap();
    expect_swing(&mut viewer, entity, 1, 1, 6);
    barrier(&mut actor, true);
    thread::sleep(Duration::from_millis(300));

    server
        .world_command("item replace entity SwingActor weapon.mainhand with minecraft:wooden_spear")
        .unwrap();
    thread::sleep(Duration::from_millis(750));
    // ServerboundPlayerAction.STAB, BlockPos.ZERO, DOWN, sequence zero.
    actor.send(41, &[8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
    expect_swing(&mut viewer, entity, 0, 2, 13);
    barrier(&mut actor, true);
    thread::sleep(Duration::from_millis(500));

    server.world_command("swing SwingActor offhand").unwrap();
    expect_swing(&mut actor, entity, 1, 1, 6);
    expect_swing(&mut viewer, entity, 1, 1, 6);
    thread::sleep(Duration::from_millis(300));

    let players = server.player_entities();
    assert!(players.set_visibility_inverted(viewer_id, entity, true));
    expect_unpairing(&mut viewer, entity);
    actor.send(PUNCH, &[]).unwrap();
    barrier(&mut actor, true);
    thread::sleep(Duration::from_millis(500));
    barrier(&mut viewer, true);
    assert!(players.set_visibility_inverted(viewer_id, entity, false));
    expect_pairing(&mut viewer, entity);

    server.world_command("tp SwingActor 512.5 64 40.5").unwrap();
    // Cross-region transfer with default transfer_screen sends a pre-transfer
    // and post-transfer ClientboundPlayerPositionPacket.
    accept_teleport(&mut actor);
    accept_teleport(&mut actor);
    barrier(&mut actor, true);
    expect_unpairing(&mut viewer, entity);
    actor.send(PUNCH, &[]).unwrap();
    barrier(&mut actor, true);
    thread::sleep(Duration::from_millis(300));
    barrier(&mut viewer, true);

    drop((actor, viewer));
    server.shutdown().unwrap();
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn predicted_block_placement_sends_protocol_777_swing_to_both_observers() {
    let world = tempfile::tempdir().unwrap();
    let server = start(&world);
    let mut actor = connect(&server, "Builder");
    let mut first = connect(&server, "FirstViewer");
    let mut second = connect(&server, "SecondViewer");
    let id = player_id(&server, "Builder");
    expect_pairing(&mut first, id);
    expect_pairing(&mut second, id);
    server
        .world_command("item replace entity Builder weapon.offhand with minecraft:stone")
        .unwrap();

    let mut use_on = vec![1]; // Offhand.
    let clicked = (42_i64 << 38) | (40_i64 << 12) | 63;
    use_on.extend(clicked.to_be_bytes());
    use_on.push(1); // Up.
    for fraction in [0.5_f32, 1., 0.5] {
        use_on.extend(fraction.to_be_bytes());
    }
    use_on.extend([0, 0, 1]); // Inside, world border, sequence.
    actor.send(66, &use_on).unwrap();
    expect_swing(&mut first, id, 1, 1, 6);
    expect_swing(&mut second, id, 1, 1, 6);
    barrier(&mut actor, true);

    drop((actor, first, second));
    server.shutdown().unwrap();
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn punch_rejects_payload_bytes_without_broadcasting() {
    let world = tempfile::tempdir().unwrap();
    let server = start(&world);
    let mut viewer = connect(&server, "SwingViewer");
    for (name, payload) in [("InvalidHand", &[2][..]), ("TrailingBytes", &[0, 0][..])] {
        let mut actor = connect(&server, name);
        expect_pairing(&mut viewer, player_id(&server, name));

        // Punch has a unit codec, so even a legacy hand field is invalid.
        actor.send(PUNCH, payload).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            assert!(
                Instant::now() < deadline,
                "malformed punch left socket open"
            );
            match actor.receive() {
                Err(error) if disconnected(&error) => break,
                Ok(packet) => assert_ne!(packet.id, SWING_ANIMATION),
                Err(error) => panic!("expected disconnect after malformed punch: {error}"),
            }
        }
        barrier(&mut viewer, true);
    }
    drop(viewer);
    server.shutdown().unwrap();
}

fn disconnected(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset
    )
}
