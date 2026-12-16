use rustolia::{
    play::{LocalServer, PlaySettings},
    protocol::Connection,
    region::ChunkPos,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
};
use std::{
    collections::HashSet,
    io,
    net::TcpStream,
    sync::Arc,
    time::{Duration, Instant},
};

fn connect(server: &LocalServer) -> io::Result<Connection<TcpStream>> {
    let socket = TcpStream::connect(server.address())?;
    socket.set_read_timeout(Some(Duration::from_secs(15)))?;
    socket.set_nodelay(true)?;
    let mut peer = Connection::new(socket);
    let mut handshake = b"\x89\x06\x09localhost".to_vec(); // Protocol 777
    handshake.extend(server.address().port().to_be_bytes());
    handshake.push(2);
    peer.send(0, &handshake)?;
    let mut hello = b"\x06Tester".to_vec();
    hello.extend([0; 16]);
    peer.send(0, &hello)?;
    assert_eq!(peer.receive()?.id, 2);
    peer.send(3, &[])?;
    for id in [1, 13, 15] {
        assert_eq!(peer.receive()?.id, id);
    }
    // Advertise client view distance 5 so auto_distance does not clamp send to 3.
    peer.send(0, b"\x05en_us\x05\x00\x01\x7f\x01\x00\x01\x00")?;
    peer.send(7, &[0])?;
    loop {
        let packet = peer.receive()?;
        match packet.id {
            3 => break,
            4 => peer.send(4, &packet.payload)?,
            7 | 14 => {}
            other => panic!("unexpected configuration packet {other}"),
        }
    }
    peer.send(3, &[])?;
    Ok(peer)
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn viewer_receives_complete_unique_chunk_batches_and_server_shuts_down() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let settings = PlaySettings {
        threshold: -1,
        ..PlaySettings::default()
    };
    let server = LocalServer::with_settings(dir.path(), 0, registry, settings)?;
    let world = server.world_access();
    assert!(world.set_view_distance(5));
    assert!(world.set_send_view_distance(5));
    let radius = u32::from(world.send_view_distance());
    assert_eq!(radius, 5);

    let mut peer = connect(&server)?;
    let mut expected = HashSet::new();
    let mut received = HashSet::new();
    let mut batch = None;
    let mut batches = 0;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(
            Instant::now() < deadline,
            "received {} of {} chunks",
            received.len(),
            expected.len()
        );
        let packet = peer.receive()?;
        match packet.id {
            12 => {
                assert!(packet.payload.is_empty());
                assert!(batch.replace(0).is_none(), "nested chunk batch");
            }
            46 => {
                *batch.as_mut().expect("chunk outside a batch") += 1;
                let x = i32::from_be_bytes(packet.payload[..4].try_into().unwrap());
                let z = i32::from_be_bytes(packet.payload[4..8].try_into().unwrap());
                assert!(
                    received.insert(ChunkPos::new(x, z)),
                    "duplicate chunk at {x}, {z}"
                );
            }
            11 => {
                let count = batch.take().expect("chunk batch ended before it started");
                assert!(count > 0);
                assert_eq!(packet.payload, [count]);
                peer.send(11, &32_f32.to_be_bytes())?;
                batches += 1;
                if !expected.is_empty() && received == expected {
                    break;
                }
                if !expected.is_empty() {
                    assert!(received.is_subset(&expected));
                }
            }
            73 => {
                let data = &packet.payload;
                let id_len = data.iter().position(|byte| byte & 128 == 0).unwrap() + 1;
                let (x, z) = (0, 16);
                let coord = |offset| {
                    f64::from_be_bytes(
                        data[id_len + offset..id_len + offset + 8]
                            .try_into()
                            .unwrap(),
                    )
                    .floor() as i32
                        >> 4
                };
                let (cx, cz) = (coord(x), coord(z));
                let extent = radius as i32 + 1;
                for dx in -extent..=extent {
                    for dz in -extent..=extent {
                        if dx.unsigned_abs().saturating_sub(2).pow(2)
                            + dz.unsigned_abs().saturating_sub(2).pow(2)
                            < radius * radius
                        {
                            expected.insert(ChunkPos::new(cx + dx, cz + dz));
                        }
                    }
                }
                let mut reply = data[..id_len + 24].to_vec();
                reply.extend(&data[id_len + 48..id_len + 56]);
                peer.send(0, &reply)?;
                peer.send(44, &[])?;
            }
            45 => peer.send(28, &packet.payload)?,
            _ => assert!(batch.is_none(), "packet {} inside chunk batch", packet.id),
        }
    }
    assert!(batches > 2);
    assert!(received.len() > 25);
    drop(peer);
    server.shutdown()
}
