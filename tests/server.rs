use rustolia::properties::ServerProperties;
use rustolia::scheduler::Scheduler;
use rustolia::server::Server;
use rustolia::tick::TickRate;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::num::NonZeroUsize;
use std::sync::mpsc;
use std::time::Duration;

const HANDSHAKE: &[u8] = b"\x10\x00\x89\x06\x09localhost\x63\xdd\x01";

fn start(properties: &ServerProperties) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    Server::start(
        listener,
        properties,
        Scheduler::new(4, TickRate::new(1000.0).unwrap()),
        NonZeroUsize::MIN,
    )
    .unwrap()
}

fn connection(address: SocketAddr) -> TcpStream {
    let client = TcpStream::connect(address).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    client
}

fn read_int(stream: &mut TcpStream) -> usize {
    let mut number = 0;
    for shift in [0, 7, 14] {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        number |= usize::from(byte[0] & 127) << shift;
        if byte[0] < 128 {
            return number;
        }
    }
    panic!("unexpected length")
}

fn query(address: SocketAddr) -> serde_json::Value {
    let mut client = connection(address);
    client.write_all(&[HANDSHAKE, &[1, 0]].concat()).unwrap();
    let size = read_int(&mut client);
    assert_eq!(read_int(&mut client), 0);
    let mut json = vec![0; read_int(&mut client)];
    assert!(size > json.len());
    client.read_exact(&mut json).unwrap();
    serde_json::from_slice(&json).unwrap()
}

#[test]
fn live_status_reloads_without_rebinding_or_stalling_for_a_partial_handshake() {
    let properties =
        ServerProperties::from_bytes(b"motd=testing \\u2603\nmax-players=7\n").unwrap();
    let server = start(&properties);
    let address = server.address();
    let mut blocked = connection(address);
    blocked.write_all(&HANDSHAKE[..2]).unwrap();
    let first = query(address);
    assert_eq!(first["description"]["text"], "testing ☃");
    assert_eq!(first["players"]["max"], 7);
    assert_eq!(first["players"]["online"], 0);
    let updated = properties
        .with_overrides([("motd", "quote \" and\nnew line"), ("max-players", "12")])
        .unwrap();
    server.reload_status(&updated).unwrap();
    let second = query(address);
    assert_eq!(second["players"]["max"], 12);
    assert_eq!(second["description"]["text"], "quote \" and\nnew line");
    let invalid = updated
        .with_overrides([("motd", "x".repeat(32768))])
        .unwrap();
    assert!(server.reload_status(&invalid).is_err());
    assert_eq!(query(address), second);
    let (record, events) = mpsc::channel();
    server
        .handle()
        .schedule_global(1, None, move |_, _| record.send(()).unwrap())
        .unwrap();
    events.recv_timeout(Duration::from_secs(5)).unwrap();
    let (record, done) = mpsc::channel();
    std::thread::spawn(move || record.send(server.shutdown()).unwrap());
    let stats = done.recv_timeout(Duration::from_secs(2)).unwrap().unwrap();
    assert!(stats.global_ticks > 0);
    assert!(matches!(blocked.read(&mut [0]), Ok(0) | Err(_)));
    assert!(TcpStream::connect(address).is_err());
}

#[test]
fn status_disabled_by_properties_drops_queries_and_can_be_reenabled() {
    let properties = ServerProperties::from_bytes(b"enable-status=false").unwrap();
    let server = start(&properties);
    let mut client = connection(server.address());
    client.write_all(HANDSHAKE).unwrap();
    match client.read(&mut [0]) {
        Ok(0) => {}
        Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
        other => panic!("expected disabled status, got {other:?}"),
    }
    server
        .reload_status(
            &properties
                .with_overrides([("enable-status", "true")])
                .unwrap(),
        )
        .unwrap();
    assert_eq!(query(server.address())["version"]["protocol"], 777);
    server.shutdown().unwrap();
}

#[test]
fn status_worker_drains_the_backlog_and_shuts_down_while_idle() {
    let service = rustolia::status::StatusService::start(
        TcpListener::bind("127.0.0.1:0").unwrap(),
        rustolia::status::StatusResponse::default(),
        NonZeroUsize::MIN,
    )
    .unwrap();
    let mut first = connection(service.address());
    first.write_all(&HANDSHAKE[..2]).unwrap();
    // Queue all clients while the only worker is busy. No additional
    // connection should be necessary to wake a worker for the backlog.
    let clients: Vec<_> = (0..16)
        .map(|_| {
            let mut client = connection(service.address());
            client.write_all(&[HANDSHAKE, &[1, 0]].concat()).unwrap();
            client
        })
        .collect();
    drop(first);
    for mut client in clients {
        let size = read_int(&mut client);
        assert!(size > 0);
        let mut payload = vec![0; size];
        client.read_exact(&mut payload).unwrap();
        assert_eq!(payload[0], 0);
    }
    let (sent, received) = mpsc::channel();
    std::thread::spawn(move || sent.send(service.shutdown()).unwrap());
    received
        .recv_timeout(Duration::from_secs(2))
        .unwrap()
        .unwrap();
}
