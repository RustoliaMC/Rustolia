use super::*;
use openssl::asn1::Asn1Time;
use openssl::bn::BigNum;
use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::rsa::Rsa;
use openssl::ssl::{SslAcceptor, SslMethod};
use openssl::x509::extension::SubjectAlternativeName;
use openssl::x509::{X509, X509Name};
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;
use ureq::tls::Certificate;

const ID: &str = "00112233445546778899aabbccddeeff";

#[test]
fn discovery_accepts_only_production_session_hosts() {
    let make = |environment: &str, uri: &str| {
        json!({
            "environment": environment,
            "product": "minecraft",
            "discovery": {"session": {"endpoints": {"verify": {"uri":uri}}}}
        })
        .to_string()
    };
    let url = "https://sessionserver.mojang.com/session/minecraft/hasJoined";
    assert_eq!(endpoint(make("prod", url).as_bytes()).unwrap(), url);
    for value in [
        make("offline", url),
        make("staging", url),
        make("prod", "http://sessionserver.mojang.com/check"),
        make(
            "prod",
            "https://sessionserver.mojang.com.fake.invalid/check",
        ),
        make("prod", "https://test@sessionserver.mojang.com/check"),
        make("prod", "https://sessionserver.mojang.com:123/check"),
        make("prod", "https://sessionserver.mojang.com/check?ip=other"),
        make("prod", "https://sessionserver.mojang.com/check#part"),
        make("prod", "https://127.0.0.1/check"),
        "{}".into(),
    ] {
        assert!(endpoint(value.as_bytes()).is_err(), "{value}");
    }
}

#[test]
fn authlib_formats_preserve_properties_and_login_spelling() {
    let signed = json!({
        "id": ID,
        "name": "onlineprobe",
        "properties": [{"name":"textures","value":"opaque","signature":"fixture"}],
        "profileActions": [{"type":"FORCED_NAME_CHANGE"}]
    });
    let result = profile(signed.to_string().as_bytes(), "OnlineProbe").unwrap();
    assert_eq!(result.name, "OnlineProbe");
    assert_eq!(
        result.id,
        0x00112233445546778899aabbccddeeff_u128.to_be_bytes()
    );
    assert_eq!(result.properties[0].signature.as_deref(), Some("fixture"));
    let legacy = json!({
        "id":"00112233-4455-4677-8899-AABBCCDDEEFF",
        "properties":{"a":["first","second"]}
    });
    let user = profile(legacy.to_string().as_bytes(), "Test.User").unwrap();
    assert_eq!(user.id, result.id);
    assert_eq!(user.properties.len(), 2);
    assert_eq!(user.properties[1].value, "second");
    assert!(user.properties[1].signature.is_none());
    let minimal = json!({"id":ID});
    assert!(
        profile(minimal.to_string().as_bytes(), "Test")
            .unwrap()
            .properties
            .is_empty()
    );
}

#[test]
fn malformed_and_mismatched_identities_are_rejected() {
    for body in [
        json!({}),
        json!({"id":"0".repeat(32)}),
        json!({"id":"0" .repeat(31)}),
        json!({"id":"x".repeat(32)}),
        json!({"id":"00112233-4455-4677-8899aabbccddeeff-"}),
        json!({"id":ID, "name":"SomeoneElse"}),
        json!({"id":ID, "properties":true}),
        json!({"id":ID, "properties":[{"name":"a","value":"b","signature":false}]}),
        json!({"id":ID, "properties":[{"name":"a"}]}),
        json!({"id":ID, "properties":{"a": vec!["entry";17]}}),
        json!({"id":ID, "properties":{"a":["x".repeat(32768)]}}),
    ] {
        assert!(profile(body.to_string().as_bytes(), "OnlineProbe").is_err());
    }
    let duplicate = format!(r#"{{"id":"{ID}","id":"{ID}"}}"#);
    assert!(profile(duplicate.as_bytes(), "OnlineProbe").is_err());
}

#[test]
fn production_client_bounds_requests_and_responses() {
    let verifier = MinecraftSessionVerifier::new(false);
    let config = verifier.client.config();
    assert!(config.https_only());
    assert_eq!(config.max_redirects(), 0);
    assert!(config.proxy().is_none());
    assert!(!config.tls_config().disable_verification());
    assert!(config.timeouts().global.is_some());
    let make = |status: u16, data: &'static str| {
        Response::builder()
            .status(status)
            .body(Body::builder().data(data))
            .unwrap()
    };
    assert_eq!(read_body(make(200, "abc"), 3).unwrap(), b"abc");
    assert!(read_body(make(200, "abcd"), 3).is_err());
    for status in [201, 206, 302, 401, 403, 429, 503] {
        assert!(read_body(make(status, "abc"), 3).is_err());
    }
}

// A disposable self-signed certificate trusted only by this test instance.
// Both ends still complete a normal TLS handshake with hostname validation.
fn local_authority() -> (SslAcceptor, Agent) {
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509Name::builder().unwrap();
    name.append_entry_by_text("CN", "127.0.0.1").unwrap();
    let name = name.build();
    let mut cert = X509::builder().unwrap();
    cert.set_version(2).unwrap();
    cert.set_serial_number(&BigNum::from_u32(1).unwrap().to_asn1_integer().unwrap())
        .unwrap();
    cert.set_subject_name(&name).unwrap();
    cert.set_issuer_name(&name).unwrap();
    cert.set_pubkey(&key).unwrap();
    cert.set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    cert.set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    let sans = SubjectAlternativeName::new()
        .ip("127.0.0.1")
        .build(&cert.x509v3_context(None, None))
        .unwrap();
    cert.append_extension(sans).unwrap();
    cert.sign(&key, MessageDigest::sha256()).unwrap();
    let cert = cert.build();
    let mut acceptor = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls()).unwrap();
    acceptor.set_private_key(&key).unwrap();
    acceptor.set_certificate(&cert).unwrap();
    let root = Certificate::from_der(&cert.to_der().unwrap()).to_owned();
    (acceptor.build(), client(RootCerts::new_with_certs(&[root])))
}

#[test]
fn local_https_checks_hash_and_optional_address_for_each_login() {
    let (acceptor, client) = local_authority();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let endpoint: Uri = format!("https://{address}/verify").parse().unwrap();
    let mut verifier = MinecraftSessionVerifier {
        client,
        endpoint: OnceLock::from(endpoint),
        prevent_proxy_connections: false,
    };
    let peer: IpAddr = "2001:db8::1".parse().unwrap();
    for (name, hash) in [
        ("", "1"),
        ("bad&name", "1"),
        ("Test", "-0"),
        ("Test", "1&other"),
    ] {
        assert!(verifier.verify(name, hash, peer).is_err());
    }
    let server = thread::spawn(move || {
        let body = json!({"id":ID}).to_string();
        for (suffix, status, content) in [
            ("", "200 OK", body.as_str()),
            ("&ip=2001%3Adb8%3A%3A1", "204 No Content", ""),
            ("", "302 Found", body.as_str()),
        ] {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut tls = acceptor.accept(stream).unwrap();
            let mut lines = BufReader::new(&mut tls).lines();
            let line = lines.next().unwrap().unwrap();
            assert_eq!(
                line,
                format!("GET /verify?username=OnlineProbe&serverId=-abc{suffix} HTTP/1.1")
            );
            for line in lines {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            write!(tls,"HTTP/1.1 {status}\r\nLocation: https://{address}/other\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}",content.len()).unwrap();
        }
    });
    let result = verifier
        .verify("OnlineProbe", "-abc", peer)
        .unwrap()
        .unwrap();
    assert_eq!(result.name, "OnlineProbe");
    verifier.prevent_proxy_connections = true;
    assert_eq!(verifier.verify("OnlineProbe", "-abc", peer).unwrap(), None);
    verifier.prevent_proxy_connections = false;
    assert!(verifier.verify("OnlineProbe", "-abc", peer).is_err());
    server.join().unwrap();
}
