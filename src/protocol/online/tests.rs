use super::*;
use openssl::encrypt::Encrypter;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

const SECRET: [u8; 16] = *b"test secret only";

fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let b = listener.accept().unwrap().0;
    for s in [&a, &b] {
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
    }
    (a, b)
}

fn profile() -> AuthenticatedProfile {
    AuthenticatedProfile {
        name: "TestUser".into(),
        id: [1; 16],
        properties: Vec::new(),
    }
}

#[derive(Default)]
struct Verifier {
    calls: AtomicUsize,
    result: Option<AuthenticatedProfile>,
    unavailable: bool,
}

impl SessionVerifier for Verifier {
    fn verify(
        &self,
        name: &str,
        hash: &str,
        peer: IpAddr,
    ) -> io::Result<Option<AuthenticatedProfile>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        assert_eq!(name, "TestUser");
        assert!(peer.is_loopback());
        assert!(!hash.is_empty());
        if self.unavailable {
            Err(io::Error::other("synthetic verifier failure"))
        } else {
            Ok(self.result.clone())
        }
    }
}

fn response(client: TcpStream, valid_proof: bool, key: &[u8]) -> TcpStream {
    let mut client = Connection::new(client);
    let mut data = Vec::new();
    put_string(&mut data, "TestUser");
    data.extend([0; 16]);
    client.send(0, &data).unwrap();
    let hello = client.receive().unwrap();
    assert_eq!(hello.id, 1);
    let mut data = hello.payload.as_slice();
    assert_eq!(read_string(&mut data, 20).unwrap(), "");
    let len = varint(&mut data, 5).unwrap() as usize;
    let keypair = PKey::public_key_from_der(&data[..len]).unwrap();
    assert_eq!(data[len], 4);
    let mut proof = data[len + 1..len + 5].to_vec();
    assert_eq!(&data[len + 5..], &[1]);
    if !valid_proof {
        proof[0] ^= 1;
    }
    let mut encrypt = Encrypter::new(&keypair).unwrap();
    encrypt.set_rsa_padding(Padding::PKCS1).unwrap();
    let mut reply = Vec::new();
    for field in [key, &proof] {
        let mut cipher = vec![0; keypair.size()];
        let size = encrypt.encrypt(field, &mut cipher).unwrap();
        put_varint(&mut reply, size);
        reply.extend(&cipher[..size]);
    }
    client.send(1, &reply).unwrap();
    client.into_inner()
}

#[test]
fn invalid_challenges_and_secret_lengths_do_not_reach_the_verifier() {
    let session = OnlineSession::new(-1).unwrap();
    let verifier = Verifier::default();
    for (valid_proof, key) in [(false, &SECRET[..]), (true, &SECRET[..15])] {
        let (server, client) = pair();
        thread::scope(|scope| {
            let worker = scope.spawn(|| session.accept(server, &verifier));
            let mut stream = response(client, valid_proof, key);
            assert_eq!(
                worker.join().unwrap().err().unwrap().kind(),
                io::ErrorKind::PermissionDenied
            );
            assert_eq!(stream.read(&mut [0]).unwrap(), 0);
        });
    }
    assert_eq!(verifier.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn denied_unavailable_and_mismatched_profiles_fail_before_compression() {
    let session = OnlineSession::new(256).unwrap();
    for verifier in [
        Verifier::default(),
        Verifier {
            unavailable: true,
            ..Verifier::default()
        },
        Verifier {
            result: Some(AuthenticatedProfile {
                name: "Other".into(),
                ..profile()
            }),
            ..Verifier::default()
        },
    ] {
        let (server, client) = pair();
        thread::scope(|scope| {
            let worker = scope.spawn(|| session.accept(server, &verifier));
            let stream = response(client, true, &SECRET);
            let mut peer = Connection::new(EncryptedStream::new(stream, &SECRET).unwrap());
            let packet = peer.receive().unwrap();
            assert_eq!(packet.id, 0);
            let reason = read_string(&mut packet.payload.as_slice(), 1024).unwrap();
            assert!(reason.contains(if verifier.unavailable {
                "authservers_down"
            } else {
                "unverified_username"
            }));
            assert_eq!(
                worker.join().unwrap().err().unwrap().kind(),
                io::ErrorKind::PermissionDenied
            );
        });
        assert_eq!(verifier.calls.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn a_login_acknowledgement_with_trailing_data_is_rejected() {
    let session = OnlineSession::new(-1).unwrap();
    let verifier = Verifier {
        result: Some(profile()),
        ..Verifier::default()
    };
    let (server, client) = pair();
    thread::scope(|scope| {
        let worker = scope.spawn(|| session.accept(server, &verifier));
        let stream = response(client, true, &SECRET);
        let mut peer = Connection::new(EncryptedStream::new(stream, &SECRET).unwrap());
        assert_eq!(peer.receive().unwrap().id, 2);
        peer.send(3, &[0]).unwrap();
        assert_eq!(
            worker.join().unwrap().err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
    });
}

#[test]
fn independent_ciphers_continue_across_different_fragment_sizes() {
    let (a, b) = pair();
    let mut a = EncryptedStream::new(a, &SECRET).unwrap();
    let mut b = EncryptedStream::new(b, &SECRET).unwrap();
    let bytes: Vec<u8> = (0..20001).map(|n| (n * 17) as u8).collect();
    thread::scope(|scope| {
        scope.spawn(|| {
            a.write_all(&bytes).unwrap();
            let mut reply = [0; 3];
            a.read_exact(&mut reply).unwrap();
            assert_eq!(&reply, b"ack");
        });
        for chunk in bytes.chunks(17) {
            let mut buf = [0; 17];
            b.read_exact(&mut buf[..chunk.len()]).unwrap();
            assert_eq!(&buf[..chunk.len()], chunk);
        }
        b.write_all(b"ack").unwrap();
    });
}

#[test]
fn signed_hash_format_and_profile_encoding_match_java_limits() {
    assert_eq!(signed_hex([0; 20]), "0");
    assert_eq!(signed_hex([0xff; 20]), "-1");
    let mut negative = [0; 20];
    negative[0] = 0x80;
    assert_eq!(
        signed_hex(negative),
        "-8000000000000000000000000000000000000000"
    );
    let mut user = profile();
    let property = ProfileProperty {
        name: "n".repeat(64),
        value: "v".repeat(32767),
        signature: Some("s".repeat(1024)),
    };
    user.properties = vec![property.clone(); 16];
    assert!(user.encode("testuser", &[0; 16]).is_some());
    user.properties.push(property);
    assert!(user.encode("testuser", &[0; 16]).is_none());
    user.properties.truncate(1);
    user.properties[0].value.push('!');
    assert!(user.encode("testuser", &[0; 16]).is_none());
}
