//! Protocol 777 session-service and proxy-authenticated login after the handshake.
//! Algorithm choices for the encrypted route match the Java Crypt class.

mod authority;
mod stream;
#[cfg(test)]
mod tests;
pub use super::login::LoginCookies;
pub use authority::MinecraftSessionVerifier;
pub use stream::EncryptedStream;

use super::proxy::{ForwardedLogin, ProxyForwarding};
use super::{Connection, frame, invalid, put_string, put_varint, read_string, varint};
use getrandom::SysRng;
use rsa::{Pkcs1v15Encrypt, PrivateKey, PublicKey, pkcs8::EncodePublicKey, traits::PublicKeyParts};
use sha1::{Digest, Sha1};
use std::fmt::Write;
use std::io;
use std::net::{IpAddr, TcpStream};
use std::time::Duration;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthenticatedProfile {
    pub name: String,
    pub id: [u8; 16],
    pub properties: Vec<ProfileProperty>,
}

/// The trust boundary corresponding to MinecraftSessionService.hasJoinedServer.
/// Return a profile only after validating the name and signed server hash.
/// Both an unavailable service and a missing profile deny authentication.
pub trait SessionVerifier {
    /// Whether the services currently provide profile-certificate keys.
    fn can_validate_profile_keys(&self) -> bool {
        false
    }

    /// None means the authority has no profile-certificate keys available.
    /// Only a positive decision binds a chat public key to a login.
    fn profile_key(&self, _payload: &[u8], _signature: &[u8]) -> io::Result<Option<bool>> {
        Ok(None)
    }

    fn verify(
        &self,
        name: &str,
        server_hash: &str,
        peer: IpAddr,
    ) -> io::Result<Option<AuthenticatedProfile>>;
}

/// An accepted handshake replaces legacy proxy parsing. Session-service
/// authentication and modern forwarding still own their profile decisions.
#[derive(Debug, PartialEq, Eq)]
pub enum HandshakeDecision {
    Default,
    Reject(String),
    Handled(HandshakeOverride),
}

#[derive(Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct HandshakeOverride {
    pub hostname: Option<String>,
    pub address: Option<IpAddr>,
    pub uuid: Option<[u8; 16]>,
    pub properties: Option<Vec<ProfileProperty>>,
}

pub struct OnlineSession {
    key: Box<PrivateKey>,
    public_der: Vec<u8>,
    session_id: [u8; 16],
    threshold: i32,
}

pub(crate) struct ForwardedSession {
    session_id: [u8; 16],
    threshold: i32,
}

fn name_valid(name: &str) -> bool {
    (1..=16).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
}

impl AuthenticatedProfile {
    // Match ByteBufCodecs.GAME_PROFILE_PROPERTIES. Validate the entire
    // response before starting the compression transition.
    pub(crate) fn valid_for(&self, requested: &str) -> bool {
        name_valid(requested)
            && self.name.eq_ignore_ascii_case(requested)
            && self.id != [0; 16]
            && self.properties.len() <= 16
            && self.properties.iter().all(|property| {
                property.name.encode_utf16().take(65).count() <= 64
                    && property.value.encode_utf16().take(32768).count() <= 32767
                    && property
                        .signature
                        .as_ref()
                        .is_none_or(|s| s.encode_utf16().take(1025).count() <= 1024)
            })
    }

    pub(super) fn encode(&self, requested: &str, session: &[u8; 16]) -> Option<Vec<u8>> {
        if !self.valid_for(requested) {
            return None;
        }
        let mut out = self.id.to_vec();
        put_string(&mut out, &self.name);
        put_varint(&mut out, self.properties.len());
        for property in &self.properties {
            put_string(&mut out, &property.name);
            put_string(&mut out, &property.value);
            out.push(u8::from(property.signature.is_some()));
            if let Some(signature) = &property.signature {
                put_string(&mut out, signature);
            }
        }
        out.extend_from_slice(session);
        Some(out)
    }
}

fn session_id() -> io::Result<[u8; 16]> {
    let mut id = [0; 16];
    getrandom::fill(&mut id).map_err(io::Error::other)?;
    id[6] = id[6] & 0x0f | 0x40;
    id[8] = id[8] & 0x3f | 0x80;
    Ok(id)
}

fn read_hello(stream: &mut TcpStream) -> io::Result<String> {
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(Duration::from_secs(15)))?;
    stream.set_nodelay(true)?;
    let hello = frame(stream, 80)?;
    let mut data = hello.as_slice();
    let kind = varint(&mut data, 5)?;
    if kind == 4 {
        return super::login::unexpected(&mut Connection::new(stream));
    }
    if kind != 0 {
        return Err(invalid("expected login hello"));
    }
    let name = read_string(&mut data, 16)?;
    // The UUID in the client hello is not authoritative.
    if !name_valid(name) || data.len() != 16 {
        return Err(invalid("invalid login hello"));
    }
    Ok(name.to_owned())
}

/// Apply only listener-supplied identity fields, never the client hello UUID.
pub(crate) fn accept_handled(
    mut stream: TcpStream,
    replacement: HandshakeOverride,
    threshold: i32,
    session: &[u8; 16],
) -> io::Result<(Connection<TcpStream>, AuthenticatedProfile)> {
    let name = read_hello(&mut stream)?;
    let id = match replacement.uuid {
        Some(uuid) => uuid,
        None => super::Profile::offline(&name)?.id,
    };
    let mut properties = replacement.properties.unwrap_or_default();
    // ServerHandshakePacketListenerImpl.PROP_PATTERN
    properties.retain(|p| {
        p.name.len() <= 16
            && p.name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    });
    let profile = AuthenticatedProfile {
        name,
        id,
        properties,
    };
    let success = profile
        .encode(&profile.name, session)
        .ok_or_else(|| invalid("invalid handshake profile"))?;
    let mut connection = Connection::new(stream);
    super::login::finish(&mut connection, threshold, &success)?;
    Ok((connection, profile))
}

impl ForwardedSession {
    pub(crate) fn accept_handled(
        &self,
        stream: TcpStream,
        replacement: HandshakeOverride,
    ) -> io::Result<(Connection<TcpStream>, AuthenticatedProfile)> {
        accept_handled(stream, replacement, self.threshold, &self.session_id)
    }

    pub(crate) fn new(threshold: i32) -> io::Result<Self> {
        Ok(Self {
            session_id: session_id()?,
            threshold,
        })
    }

    pub(crate) fn accept(
        &self,
        mut stream: TcpStream,
        forwarding: &ProxyForwarding,
        hostname: &str,
    ) -> io::Result<(Connection<TcpStream>, ForwardedLogin)> {
        let name = read_hello(&mut stream)?;
        let mut connection = Connection::new(stream);
        let forwarded = forwarding
            .forward_login(&mut connection, hostname, &name)?
            .ok_or_else(|| invalid("expected proxy forwarding"))?;
        // The proxy supplies the authoritative name and UUID.
        let Some(success) = forwarded
            .profile
            .encode(&forwarded.profile.name, &self.session_id)
        else {
            let mut reason = Vec::new();
            put_string(&mut reason, r#"{"text":"Unable to verify player details"}"#);
            connection.send(0, &reason)?;
            return Err(invalid("invalid forwarded profile"));
        };
        super::login::finish(&mut connection, self.threshold, &success)?;
        Ok((connection, forwarded))
    }
}

impl OnlineSession {
    /// The key and server session UUID are shared across connections.
    /// Each handshake uses an independent four-byte challenge.
    pub fn new(threshold: i32) -> io::Result<Self> {
        let key = PrivateKey::new(&mut SysRng, 1024).map_err(io::Error::other)?;
        let public_der = PublicKey::from(&key)
            .to_public_key_der()
            .map_err(io::Error::other)?
            .to_vec();
        Ok(Self {
            key: Box::new(key),
            public_der,
            session_id: session_id()?,
            threshold,
        })
    }

    /// Consume an uncompressed stream positioned at Login Hello. On success
    /// the returned encrypted connection is ready for configuration packets.
    pub fn accept(
        &self,
        stream: TcpStream,
        verifier: &(impl SessionVerifier + ?Sized),
    ) -> io::Result<(Connection<EncryptedStream>, AuthenticatedProfile)> {
        let peer = stream.peer_addr()?.ip();
        self.accept_from(stream, verifier, peer)
    }

    pub(crate) fn accept_from(
        &self,
        mut stream: TcpStream,
        verifier: &(impl SessionVerifier + ?Sized),
        peer: IpAddr,
    ) -> io::Result<(Connection<EncryptedStream>, AuthenticatedProfile)> {
        let name = read_hello(&mut stream)?;
        let (mut connection, hash) = self.exchange(stream)?;
        let verification = verifier.verify(&name, &hash, peer);
        let unavailable = verification.is_err();
        let authenticated = verification.ok().flatten().and_then(|profile| {
            let body = profile.encode(&name, &self.session_id)?;
            Some((profile, body))
        });
        let Some((profile, success)) = authenticated else {
            let mut reason = Vec::new();
            let message = if unavailable {
                r#"{"translate":"multiplayer.disconnect.authservers_down"}"#
            } else {
                r#"{"translate":"multiplayer.disconnect.unverified_username"}"#
            };
            put_string(&mut reason, message);
            let _ = connection.send(0, &reason);
            return Err(io::ErrorKind::PermissionDenied.into());
        };
        super::login::finish(&mut connection, self.threshold, &success)?;
        Ok((connection, profile))
    }

    fn exchange(&self, stream: TcpStream) -> io::Result<(Connection<EncryptedStream>, String)> {
        let mut challenge = [0; 4];
        getrandom::fill(&mut challenge).map_err(io::Error::other)?;
        let mut hello = vec![0]; // empty server ID
        put_varint(&mut hello, self.public_der.len());
        hello.extend_from_slice(&self.public_der);
        hello.push(challenge.len() as u8);
        hello.extend_from_slice(&challenge);
        hello.push(1); // shouldAuthenticate
        let mut plain = Connection::new(stream);
        plain.send(1, &hello)?;
        let mut stream = plain.into_inner();
        let key_packet = frame(&mut stream, 300)?;
        let mut data = key_packet.as_slice();
        let kind = varint(&mut data, 5)?;
        if kind == 4 {
            return super::login::unexpected(&mut Connection::new(stream));
        }
        if kind != 1 {
            return Err(invalid("expected login key"));
        }
        let encrypted_secret = self.ciphertext(&mut data)?;
        let encrypted_challenge = self.ciphertext(&mut data)?;
        if !data.is_empty() {
            return Err(invalid("trailing login key data"));
        }

        // Process both fields before one generic failure. No plaintext or
        // cryptographic error details are returned to the peer.
        let secret = self
            .key
            .decrypt(Pkcs1v15Encrypt, encrypted_secret)
            .map(Zeroizing::new);
        let proof = self
            .key
            .decrypt(Pkcs1v15Encrypt, encrypted_challenge)
            .map(Zeroizing::new);
        let matches = proof.as_ref().is_ok_and(|proof| {
            bool::from(proof.get(..4).unwrap_or(&[0; 4]).ct_eq(&challenge)) && proof.len() == 4
        });
        let Ok(secret) = secret else {
            return Err(io::ErrorKind::PermissionDenied.into());
        };
        if !matches || secret.len() != 16 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut digest = Sha1::new();
        digest.update(&*secret);
        digest.update(&self.public_der);
        let hash = signed_hex(digest.finalize().into());
        let stream = EncryptedStream::new(stream, &secret)?;
        Ok((Connection::new(stream), hash))
    }

    fn ciphertext<'a>(&self, data: &mut &'a [u8]) -> io::Result<&'a [u8]> {
        let len = varint(data, 5)? as usize;
        if len != self.key.size() {
            return Err(invalid("invalid encrypted field length"));
        }
        let (value, rest) = data
            .split_at_checked(len)
            .ok_or_else(|| invalid("truncated encrypted field"))?;
        *data = rest;
        Ok(value)
    }
}

/// Java new BigInteger(sha1).toString(16) uses signed two's complement.
fn signed_hex(mut bytes: [u8; 20]) -> String {
    let mut result = String::with_capacity(41);
    if bytes[0] & 0x80 != 0 {
        result.push('-');
        let mut carry = true;
        for byte in bytes.iter_mut().rev() {
            (*byte, carry) = (!*byte).overflowing_add(u8::from(carry));
        }
    }
    let mut significant = bytes.into_iter().skip_while(|&byte| byte == 0);
    write!(result, "{:x}", significant.next().unwrap_or(0)).unwrap();
    for byte in significant {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

#[test]
fn encrypted_cookies_continue_the_login_cipher_through_ack() -> io::Result<()> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let socket = TcpStream::connect(listener.local_addr()?)?;
    let addr = socket.local_addr()?;
    let secret = [42; 16];
    let mut client = Connection::new(EncryptedStream::new(socket, &secret)?);
    let mut server = Connection::new(EncryptedStream::new(listener.accept()?.0, &secret)?);
    LoginCookies::begin_admission();
    super::login::finish(&mut server, -1, &[7])?;
    let cookies = LoginCookies::get(LoginCookies::for_peer(addr).unwrap()).unwrap();
    cookies.request("probe:key")?;
    let request = client.receive()?;
    assert_eq!(request.id, 5);
    let mut payload = request.payload;
    payload.extend([1, 2, 0, 42]);
    client.send(4, &payload)?;
    assert_eq!(
        cookies.next_response()?,
        ("probe:key".into(), Some(vec![0, 42]))
    );
    assert!(cookies.callback_complete());
    client.send(3, &[])?;
    server.resume_login()?;
    assert_eq!(client.receive()?.payload, [7]);
    Ok(())
}
