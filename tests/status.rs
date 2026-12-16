use rustolia::status::serve_connection;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::Duration;

// Packet 0, protocol 777, "localhost", port 25565, STATUS.
const HANDSHAKE: &[u8] = b"\x10\x00\x89\x06\x09localhost\x63\xdd\x01";

fn connect() -> (TcpStream, JoinHandle<io::Result<()>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let server = thread::spawn(move || serve_connection(listener.accept()?.0));
    (client, server)
}

fn read_length(input: &mut impl Read) -> usize {
    let mut value = 0;
    for shift in [0, 7, 14] {
        let mut byte = [0];
        input.read_exact(&mut byte).unwrap();
        value |= usize::from(byte[0] & 127) << shift;
        if byte[0] < 128 {
            return value;
        }
    }
    panic!("overlong response length")
}

fn read_json(stream: &mut TcpStream) -> String {
    let mut bytes = vec![0; read_length(stream)];
    stream.read_exact(&mut bytes).unwrap();
    let mut packet = bytes.as_slice();
    assert_eq!(read_length(&mut packet), 0);
    assert_eq!(read_length(&mut packet), packet.len());
    std::str::from_utf8(packet).unwrap().to_owned()
}

#[test]
fn status_then_ping_round_trips_a_signed_long_and_closes() {
    let (mut client, server) = connect();
    client.write_all(HANDSHAKE).unwrap();
    client.write_all(&[1, 0]).unwrap();
    let json = read_json(&mut client);
    assert!(json.contains(r#""version":{"name":"Rustolia 26.3","protocol":777}"#));
    assert!(json.contains(r#""players":{"max":0,"online":0}"#));
    assert!(json.contains("status only"));

    let mut ping = vec![9, 1];
    ping.extend_from_slice(&(-1234567890123456789_i64).to_be_bytes());
    client.write_all(&ping).unwrap();
    let mut response = Vec::new();
    client.read_to_end(&mut response).unwrap();
    assert_eq!(response, ping);
    server.join().unwrap().unwrap();
}

#[test]
fn probe_with_protocol_minus_one_can_ping_without_requesting_status() {
    let (mut client, server) = connect();
    let probe = b"\x13\x00\xff\xff\xff\xff\x0f\x09localhost\x63\xdd\x01";
    let ping = [9, 1, 0, 0, 0, 0, 1, 2, 3, 4];
    client
        .write_all(&[probe.as_slice(), &ping].concat())
        .unwrap();
    let mut response = Vec::new();
    client.read_to_end(&mut response).unwrap();
    assert_eq!(response, ping);
    server.join().unwrap().unwrap();
}

#[test]
fn status_ping_rejects_truncated_and_trailing_bodies() {
    for size in [0, 7, 9] {
        let (mut client, server) = connect();
        client.write_all(HANDSHAKE).unwrap();
        let mut packet = vec![size + 1, 1];
        packet.resize(usize::from(size) + 2, 0);
        client.write_all(&packet).unwrap();
        let error = server.join().unwrap().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "invalid ping request");
        assert_eq!(client.read(&mut [0]).unwrap(), 0);
    }
}

#[test]
fn extended_spigot_hostname_and_clean_close_after_status() {
    let (mut client, server) = connect();
    // 256 ASCII bytes, longer than vanilla's original hostname limit.
    let mut packet = vec![0x88, 2, 0, 0x89, 6, 0x80, 2];
    packet.extend([b'a'; 256]);
    packet.extend_from_slice(&[0x63, 0xdd, 1, 1, 0]);
    client.write_all(&packet).unwrap();
    assert!(read_json(&mut client).contains("Rustolia"));
    client.shutdown(Shutdown::Write).unwrap();
    server.join().unwrap().unwrap();
}

#[test]
fn login_and_transfer_receive_a_disconnect() {
    for intent in [2, 3] {
        let (mut client, server) = connect();
        let mut handshake = HANDSHAKE.to_vec();
        *handshake.last_mut().unwrap() = intent;
        client.write_all(&handshake).unwrap();
        let json = read_json(&mut client);
        assert!(json.starts_with(r#"{"text":"Rustolia"#));
        assert!(json.contains("status only"));
        assert_eq!(client.read(&mut [0]).unwrap(), 0);
        server.join().unwrap().unwrap();
    }
}

#[test]
fn rejects_invalid_frames_and_duplicate_requests() {
    for wire in [
        vec![0],
        vec![0x80, 0x80, 0x80],
        vec![0xff, 0xff, 0x7f],
        vec![5, 0x80, 0x80, 0x80, 0x80, 0x10],
        vec![7, 0, 0, 1, 0xff, 0, 0, 1],
        vec![7, 0, 0, 0, 0, 0, 1, 0],
        [HANDSHAKE, &[2, 0, 0]].concat(),
        [HANDSHAKE, &[1, 1]].concat(),
        [HANDSHAKE, &[1, 0, 1, 0]].concat(),
    ] {
        let (mut client, server) = connect();
        client.write_all(&wire).unwrap();
        client.shutdown(Shutdown::Write).unwrap();
        let error = server.join().unwrap().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{wire:?}");
    }
}

#[test]
fn host_limit_counts_utf16_units() {
    // 16,384 supplementary characters occupy 65,536 bytes and 32,768 UTF-16 units.
    let mut packet = vec![0x89, 0x80, 4, 0, 0x89, 6, 0x80, 0x80, 4];
    packet.extend_from_slice("🙂".repeat(16_384).as_bytes());
    packet.extend_from_slice(&[0x63, 0xdd, 1]);
    let (mut client, server) = connect();
    client.write_all(&packet).unwrap();
    client.shutdown(Shutdown::Write).unwrap();
    let error = server.join().unwrap().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}
