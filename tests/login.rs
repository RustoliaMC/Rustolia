use rustolia::protocol::{Connection, LoginSession, Profile};
use std::net::{TcpListener, TcpStream};
use std::thread;

fn pair() -> (TcpStream, TcpStream) {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(socket.local_addr().unwrap()).unwrap();
    (client, socket.accept().unwrap().0)
}

#[test]
fn offline_login_changes_compression_at_the_correct_boundary() {
    let expected = [
        0x56, 0x27, 0xdd, 0x98, 0xe6, 0xbe, 0x3c, 0x21, 0xb8, 0xa8, 0xe9, 0x23, 0x44, 0x18, 0x36,
        0x41,
    ];
    assert_eq!(Profile::offline("Steve").unwrap().id, expected);
    for threshold in [-1, 0, 16, 256] {
        let session = LoginSession::new(threshold).unwrap();
        let mut previous = None;
        for _ in 0..2 {
            let (client, server) = pair();
            thread::scope(|scope| {
                let join = scope.spawn(|| session.accept_local(&mut Connection::new(server)));
                let mut client = Connection::new(client);
                let mut hello = b"\x05Steve".to_vec();
                hello.extend([1; 16]);
                client.send(0, &hello).unwrap();
                if threshold >= 0 {
                    let packet = client.receive().unwrap();
                    assert_eq!(packet.id, 3);
                    assert_eq!(
                        packet.payload,
                        if threshold == 256 {
                            vec![128, 2]
                        } else {
                            vec![threshold as u8]
                        }
                    );
                    client.set_compression(threshold);
                }
                let packet = client.receive().unwrap();
                assert_eq!(packet.id, 2);
                assert_eq!(&packet.payload[..16], &expected);
                assert_eq!(&packet.payload[16..23], b"\x05Steve\0");
                let id = &packet.payload[23..];
                assert_eq!(id.len(), 16);
                assert_eq!(id[6] >> 4, 4);
                assert_eq!(id[8] >> 6, 2);
                assert_eq!(previous.get_or_insert_with(|| id.to_vec()), id);
                client.send(3, &[]).unwrap();
                assert_eq!(join.join().unwrap().unwrap().id, expected);
            });
        }
    }
}

#[test]
fn invalid_profile_or_missing_login_ack_cannot_advance() {
    for name in ["", "12345678901234567", "user\n", "two words", "名"] {
        assert!(Profile::offline(name).is_err());
    }
    for name in ["Steve", "oops!"] {
        let (client, server) = pair();
        let mut client = Connection::new(client);
        let mut hello = vec![5];
        hello.extend(name.as_bytes());
        hello.extend([0; 16]);
        client.send(0, &hello).unwrap();
        client.send(3, &[1]).unwrap();
        let session = LoginSession::new(-1).unwrap();
        assert!(session.accept_local(&mut Connection::new(server)).is_err());
        assert_eq!(
            client.receive().unwrap().id,
            if name == "Steve" { 2 } else { 0 }
        );
    }
}
