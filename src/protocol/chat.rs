//! SignedMessageChain and the per-connection protocol 777 chat codec.
mod last_seen;
pub(crate) use last_seen::{Acknowledgment, LastSeen};

use super::{invalid, online::SessionVerifier, put_string, put_varint, read_string, varint};
use rsa::{
    PublicKey,
    pkcs1v15::{Signature as RsaSignature, VerifyingKey},
    pkcs8::{EncodePublicKey, SubjectPublicKeyInfoRef},
    signature::hazmat::PrehashVerifier,
    traits::PublicKeyParts,
};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

type Uuid = [u8; 16];
pub(crate) type Signature = Arc<[u8; 256]>;
pub(crate) const MISSING: &str = "chat.disabled.missingProfileKey";
pub(crate) const MISMATCH: &str = "chat.disabled.invalid_command_signature";
/// `SignedMessageChain.MAXIMUM_EXPIRY`: a signed payload whose timestamp is
/// more than five minutes away from the clock in either direction is rejected
/// for clock-skew / message-expiry rather than silently accepted.
pub(crate) const MESSAGE_VALIDITY_MILLIS: i64 = 5 * 60 * 1000;
/// `ProfilePublicKey.EXPIRY_GRACE_PERIOD`: a profile key that expired less than
/// eight hours ago is still accepted by `Decoder::initialize` (MC Java 26.3 /
/// Canvas parity with Mojang's 8-hour grace). Per-message expiry in `unpack`
/// still uses the exact `expires < now` check.
pub(crate) const EXPIRY_GRACE_MILLIS: i64 = 8 * 60 * 60 * 1000;

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn array<const N: usize>(data: &mut &[u8]) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    data.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn blob<'a>(data: &mut &'a [u8], limit: usize) -> io::Result<&'a [u8]> {
    let n = varint(data, 5)? as usize;
    if n > limit {
        return Err(invalid("chat session value too long"));
    }
    data.split_off(..n)
        .ok_or_else(|| invalid("truncated chat session value"))
}

#[derive(Debug)]
pub(crate) struct SessionKey {
    wire: Vec<u8>,
    expires: i64,
}

impl SessionKey {
    pub(crate) fn packet(&self, sender: Uuid) -> Vec<u8> {
        let mut update = vec![2, 1]; // INITIALIZE_CHAT only
        update.extend(sender);
        let active = self.expires >= now();
        update.push(active as u8);
        if active {
            update.extend_from_slice(&self.wire);
        }
        update
    }
}

struct Chain {
    session: Uuid,
    public: VerifyingKey<Sha256>,
    key: Arc<SessionKey>,
    next: Option<i32>,
    timestamp: i64,
}

#[derive(Default)]
pub(crate) struct Decoder {
    session_key: Option<Arc<SessionKey>>,
    chain: Option<Chain>,
    /// Clock override in epoch milliseconds; zero uses wall-clock `now()`.
    /// Non-zero only in tests so validation is deterministic.
    clock: i64,
}

pub(crate) enum KeyUpdate {
    Ignore,
    Disconnect(&'static str),
    Publish(Arc<SessionKey>),
}

impl Decoder {
    pub(crate) fn initialize(
        &mut self,
        sender: Uuid,
        wire: &[u8],
        authority: Option<&(dyn SessionVerifier + Send + Sync)>,
        install_decoder: bool,
    ) -> io::Result<KeyUpdate> {
        let mut data = wire;
        let session: Uuid = array(&mut data)?;
        let expires = i64::from_be_bytes(array(&mut data)?);
        let der = blob(&mut data, 512)?;
        let signature = blob(&mut data, 4096)?;
        if !data.is_empty() {
            return Err(invalid("trailing chat session data"));
        }
        let Some(authority) = authority else {
            return Ok(KeyUpdate::Ignore);
        };
        let spki = SubjectPublicKeyInfoRef::try_from(der)
            .map_err(|_| invalid("invalid chat public key"))?;
        let public = PublicKey::try_from(spki).map_err(|_| invalid("invalid chat RSA key"))?;
        if public.size() != 256
            || public
                .to_public_key_der()
                .map_err(io::Error::other)?
                .as_bytes()
                != der
        {
            return Ok(KeyUpdate::Disconnect(
                "multiplayer.disconnect.invalid_public_key_signature",
            ));
        }
        if let Some(key) = &self.session_key {
            // RemoteChatSession compares ProfilePublicKey.Data, excluding the
            // session UUID. A repeated certificate cannot reset a broken link.
            if key.wire[16..] == wire[16..] {
                return Ok(KeyUpdate::Ignore);
            }
            if expires < key.expires {
                return Ok(KeyUpdate::Disconnect(
                    "multiplayer.disconnect.expired_public_key",
                ));
            }
        }
        let mut payload = sender.to_vec();
        payload.extend(expires.to_be_bytes());
        payload.extend_from_slice(der);
        match authority.profile_key(&payload, signature) {
            Ok(Some(true)) => {}
            Ok(Some(false)) => {
                return Ok(KeyUpdate::Disconnect(
                    "multiplayer.disconnect.invalid_public_key_signature",
                ));
            }
            _ => return Ok(KeyUpdate::Ignore),
        }
        // `ProfilePublicKey.createValidated` parity: reject a key that is
        // already expired beyond Mojang's 8-hour grace period. Keys inside the
        // grace window initialize normally and fail later in `unpack`.
        if expires.saturating_add(EXPIRY_GRACE_MILLIS) < self.now_ms() {
            return Ok(KeyUpdate::Disconnect(
                "multiplayer.disconnect.expired_public_key",
            ));
        }
        let key = Arc::new(SessionKey {
            wire: wire.to_vec(),
            expires,
        });
        self.session_key = Some(key.clone());
        self.chain = install_decoder.then(|| Chain {
            session,
            public: VerifyingKey::new(public),
            key: key.clone(),
            next: Some(0),
            timestamp: 0,
        });
        Ok(KeyUpdate::Publish(key))
    }

    pub(crate) fn break_chain(&mut self) {
        if let Some(chain) = &mut self.chain {
            chain.next = None;
        }
    }

    /// Reference time used for key-expiry and message-validity checks. Uses the
    /// wall clock unless a test overrides it via [`Decoder::set_clock`].
    pub(crate) fn now_ms(&self) -> i64 {
        if self.clock != 0 {
            self.clock
        } else {
            now()
        }
    }

    /// Pin the reference clock (epoch milliseconds). Any non-zero value makes
    /// expiry and validity checks deterministic; `0` restores the wall clock.
    #[cfg(test)]
    pub(crate) fn set_clock(&mut self, millis: i64) {
        self.clock = millis;
    }

    pub(crate) fn unpack(
        &mut self,
        sender: Uuid,
        body: Body<'_>,
        require: bool,
        allow_reordering: bool,
    ) -> Result<Arc<Message>, &'static str> {
        let now = self.now_ms();
        let Some(chain) = &mut self.chain else {
            if require {
                return Err(MISSING);
            }
            return Ok(Arc::new(Message::unsigned(sender, body.text)));
        };
        let signature = body.signature.ok_or(MISSING)?;
        if chain.key.expires < now {
            return Err("chat.disabled.expiredProfileKey");
        }
        let index = chain.next.take().ok_or("chat.disabled.chain_broken")?;
        if !allow_reordering && body.timestamp < chain.timestamp {
            return Err("chat.disabled.out_of_order_chat");
        }
        // MessageValidator parity: a signed payload whose timestamp drifts
        // more than the five-minute window from the clock in either direction
        // is rejected. `abs_diff` keeps the subtraction overflow-safe for a
        // crafted timestamp (e.g. `i64::MIN`/`i64::MAX`). The link index is
        // consumed above so the chain stays broken for the remainder of the
        // connection.
        if body.timestamp.abs_diff(now) > MESSAGE_VALIDITY_MILLIS as u64 {
            return Err("chat.disabled.message_too_old");
        }
        chain.timestamp = body.timestamp;
        let mut digest = Sha256::new();
        digest.update(1i32.to_be_bytes());
        digest.update(sender);
        digest.update(chain.session);
        digest.update(index.to_be_bytes());
        digest.update(body.salt.to_be_bytes());
        digest.update(body.timestamp.div_euclid(1000).to_be_bytes());
        digest.update((body.text.len() as i32).to_be_bytes());
        digest.update(body.text.as_bytes());
        digest.update((body.seen.len() as i32).to_be_bytes());
        for seen in body.seen {
            digest.update(seen.as_ref());
        }
        let digest = digest.finalize();
        if !RsaSignature::try_from(&signature[..])
            .is_ok_and(|signature| chain.public.verify_prehash(&digest, &signature).is_ok())
        {
            return Err("chat.disabled.invalid_signature");
        }
        chain.next = index.checked_add(1);
        Ok(Arc::new(Message {
            sender,
            index,
            text: body.text.to_owned(),
            timestamp: body.timestamp,
            salt: body.salt,
            signature: Some(signature),
            seen: body.seen.to_vec(),
            key: Some(chain.key.clone()),
        }))
    }
}

pub(crate) struct Body<'a> {
    pub text: &'a str,
    pub timestamp: i64,
    pub salt: i64,
    pub signature: Option<Signature>,
    pub seen: &'a [Signature],
}

pub(crate) struct Envelope<'a> {
    pub text: &'a str,
    pub timestamp: i64,
    pub salt: i64,
    pub signatures: Vec<(&'a str, Signature)>,
    pub update: Acknowledgment,
}

impl<'a> Envelope<'a> {
    pub(crate) fn read(mut data: &'a [u8], command: bool) -> io::Result<Self> {
        let text = read_string(&mut data, 256)?;
        let timestamp = i64::from_be_bytes(array(&mut data)?);
        let salt = i64::from_be_bytes(array(&mut data)?);
        let mut signatures = Vec::new();
        if command {
            let count = varint(&mut data, 5)?;
            if count > 8 {
                return Err(invalid("too many command signatures"));
            }
            for _ in 0..count {
                let name = read_string(&mut data, 16)?;
                signatures.push((name, Arc::new(array(&mut data)?)));
            }
        } else if array::<1>(&mut data)?[0] != 0 {
            signatures.push(("", Arc::new(array(&mut data)?)));
        }
        Ok(Self {
            text,
            timestamp,
            salt,
            signatures,
            update: Acknowledgment::read(data)?,
        })
    }
}

#[derive(Debug)]
pub(crate) struct Message {
    pub sender: Uuid,
    pub key: Option<Arc<SessionKey>>,
    pub text: String,
    index: i32,
    timestamp: i64,
    salt: i64,
    signature: Option<Signature>,
    seen: Vec<Signature>,
}

impl Message {
    pub(crate) fn unsigned(sender: Uuid, text: &str) -> Self {
        Self {
            sender,
            key: None,
            text: text.to_owned(),
            index: 0,
            timestamp: now(),
            salt: 0,
            signature: None,
            seen: Vec::new(),
        }
    }
}

#[derive(Default, Debug)]
pub(crate) struct Bound {
    pub wire: Vec<u8>,
    pub translation: Option<&'static str>,
    pub prefix: Vec<crate::nbt::Tag>,
    pub whisper: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Delivery {
    pub message: Arc<Message>,
    /// Optional server or plugin replacement component.
    pub unsigned: Option<Arc<crate::nbt::Tag>>,
    /// ChatType.Bound including registry holder, sender and target.
    pub bound: Arc<Bound>,
}

impl Delivery {
    pub(crate) fn decorated(&self) -> crate::nbt::Tag {
        use crate::nbt::{Compound, Tag};
        let content = self
            .unsigned
            .as_deref()
            .cloned()
            .unwrap_or_else(|| Tag::String(self.message.text.clone().into()));
        let Some(key) = self.bound.translation else {
            return content;
        };
        let mut args = self.bound.prefix.clone();
        args.push(content);
        let mut result = Compound::new();
        result.insert("translate", Tag::String(key.into()));
        result.insert("with", Tag::List(args));
        if self.bound.whisper {
            result.insert("italic", Tag::Byte(1));
            result.insert("color", Tag::String("gray".into()));
        }
        Tag::Compound(result)
    }

    pub(crate) fn disguised_packet(&self) -> io::Result<Vec<u8>> {
        let content = self
            .unsigned
            .as_deref()
            .cloned()
            .unwrap_or_else(|| crate::nbt::Tag::String(self.message.text.clone().into()));
        let mut data = crate::nbt::write_network(&content).map_err(io::Error::other)?;
        data.extend_from_slice(&self.bound.wire);
        Ok(data)
    }

    pub(crate) fn packet(&self, state: &LastSeen) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        state.start(&mut out);
        let m = &self.message;
        out.extend(m.sender);
        put_varint(&mut out, m.index as usize);
        out.push(m.signature.is_some() as u8);
        if let Some(signature) = &m.signature {
            out.extend_from_slice(signature.as_ref());
        }
        put_string(&mut out, &m.text);
        out.extend(m.timestamp.to_be_bytes());
        out.extend(m.salt.to_be_bytes());
        state.pack(&mut out, &m.seen);
        out.push(self.unsigned.is_some() as u8);
        if let Some(content) = &self.unsigned {
            out.extend(crate::nbt::write_network(content).map_err(io::Error::other)?);
        }
        out.push(0); // PASS_THROUGH
        out.extend_from_slice(&self.bound.wire);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::online::AuthenticatedProfile;
    use rsa::pkcs1v15::SigningKey;
    use rsa::signature::SignatureEncoding;
    use rsa::signature::Signer;
    use rsa::signature::hazmat::PrehashSigner;
    use rsa::signature::Verifier;
    use rsa::PrivateKey;
    use sha1::Sha1;
    use std::net::IpAddr;

    /// Signs the profile-key payload with SHA-1 so the decoder's authority
    /// stub can accept it, mirroring the Mojang profile-key signature.
    struct Authority(VerifyingKey<Sha1>);

    impl SessionVerifier for Authority {
        fn profile_key(&self, payload: &[u8], signature: &[u8]) -> io::Result<Option<bool>> {
            Ok(Some(
                RsaSignature::try_from(signature)
                    .is_ok_and(|signature| self.0.verify(payload, &signature).is_ok()),
            ))
        }
        fn verify(
            &self,
            _: &str,
            _: &str,
            _: IpAddr,
        ) -> io::Result<Option<AuthenticatedProfile>> {
            Ok(None)
        }
    }

    const CLOCK: i64 = 1_700_000_000_000;
    const SENDER: Uuid = [0x11; 16];
    const SESSION: Uuid = [0x22; 16];

    /// Rebuilds the vanilla signed-message preimage exactly as `unpack` does so
    /// tests can forge or tamper with individual fields before signing.
    fn preimage(index: i32, salt: i64, timestamp: i64, text: &str, seen: &[Signature]) -> [u8; 32] {
        let mut digest = Sha256::new();
        digest.update(1i32.to_be_bytes());
        digest.update(SENDER);
        digest.update(SESSION);
        digest.update(index.to_be_bytes());
        digest.update(salt.to_be_bytes());
        digest.update(timestamp.div_euclid(1000).to_be_bytes());
        digest.update((text.len() as i32).to_be_bytes());
        digest.update(text.as_bytes());
        digest.update((seen.len() as i32).to_be_bytes());
        for signature in seen {
            digest.update(signature.as_ref());
        }
        digest.finalize().into()
    }

    fn sign(key: &PrivateKey, prehash: &[u8; 32]) -> Signature {
        let signing = SigningKey::<Sha256>::new(key.clone());
        let bytes = signing.sign_prehash(prehash).unwrap().to_vec();
        Arc::new(bytes.try_into().ok().unwrap())
    }

    struct Fixture {
        key: PrivateKey,
        wire: Vec<u8>,
        authority: Authority,
    }

    fn make_fixture(expires: i64) -> Fixture {
        let key = PrivateKey::new(&mut getrandom::SysRng, 2048).unwrap();
        let public = key.to_public_key();
        let der = public.to_public_key_der().unwrap().to_vec();
        let mut payload = SENDER.to_vec();
        payload.extend(expires.to_be_bytes());
        payload.extend(&der);
        let profile_sig = SigningKey::<Sha1>::new(key.clone()).sign(&payload).to_vec();
        let mut wire = SESSION.to_vec();
        wire.extend(expires.to_be_bytes());
        put_varint(&mut wire, der.len());
        wire.extend(&der);
        put_varint(&mut wire, profile_sig.len());
        wire.extend(&profile_sig);
        Fixture {
            key,
            wire,
            authority: Authority(VerifyingKey::new(public)),
        }
    }

    fn make_decoder(fixture: &Fixture) -> Decoder {
        let mut decoder = Decoder::default();
        decoder.set_clock(CLOCK);
        assert!(matches!(
            decoder
                .initialize(SENDER, &fixture.wire, Some(&fixture.authority), true)
                .unwrap(),
            KeyUpdate::Publish(_)
        ));
        decoder
    }

    fn body<'a>(
        text: &'a str,
        timestamp: i64,
        salt: i64,
        signature: Signature,
        seen: &'a [Signature],
    ) -> Body<'a> {
        Body {
            text,
            timestamp,
            salt,
            signature: Some(signature),
            seen,
        }
    }

    #[test]
    fn validated_remote_session_publishes_without_installing_signed_decoder() -> io::Result<()> {
        let fixture = make_fixture(CLOCK + 1000);
        let mut decoder = Decoder::default();
        decoder.set_clock(CLOCK);
        assert!(matches!(
            decoder.initialize(SENDER, &fixture.wire, None, false)?,
            KeyUpdate::Ignore
        ));
        assert!(matches!(
            decoder.initialize(SENDER, &fixture.wire, Some(&fixture.authority), false)?,
            KeyUpdate::Publish(_)
        ));
        assert!(decoder.chain.is_none());
        let mut repeated = fixture.wire.clone();
        repeated[0] ^= 1;
        assert!(matches!(
            decoder.initialize(SENDER, &repeated, Some(&fixture.authority), false)?,
            KeyUpdate::Ignore
        ));
        repeated[16..24].copy_from_slice(&CLOCK.to_be_bytes());
        assert!(matches!(
            decoder.initialize(SENDER, &repeated, Some(&fixture.authority), false)?,
            KeyUpdate::Disconnect("multiplayer.disconnect.expired_public_key")
        ));
        Ok(())
    }

    #[test]
    fn valid_signed_chain_decodes_and_advances_the_link() {
        let fixture = make_fixture(i64::MAX);
        let mut decoder = make_decoder(&fixture);
        for step in 0..3i32 {
            let timestamp = CLOCK + i64::from(step);
            let salt = i64::from(step) * 7 - 3;
            let signature = sign(&fixture.key, &preimage(step, salt, timestamp, "hi", &[]));
            let message = decoder
                .unpack(SENDER, body("hi", timestamp, salt, signature, &[]), true, false)
                .unwrap();
            assert_eq!(message.index, step);
            assert_eq!(message.text, "hi");
        }
    }

    #[test]
    fn expired_profile_key_is_rejected() {
        let fixture = make_fixture(CLOCK - 1);
        let mut decoder = make_decoder(&fixture);
        let signature = sign(&fixture.key, &preimage(0, 5, CLOCK, "hi", &[]));
        assert_eq!(
            decoder
                .unpack(SENDER, body("hi", CLOCK, 5, signature, &[]), true, false)
                .unwrap_err(),
            "chat.disabled.expiredProfileKey",
        );
    }

    #[test]
    fn regressive_timestamp_is_rejected_but_permitted_with_reordering() {
        let fixture = make_fixture(i64::MAX);
        let mut strict = make_decoder(&fixture);
        let later = sign(&fixture.key, &preimage(0, 1, CLOCK + 1000, "a", &[]));
        strict
            .unpack(SENDER, body("a", CLOCK + 1000, 1, later, &[]), true, false)
            .unwrap();
        let earlier = sign(&fixture.key, &preimage(1, 2, CLOCK + 500, "b", &[]));
        assert_eq!(
            strict
                .unpack(SENDER, body("b", CLOCK + 500, 2, earlier, &[]), true, false)
                .unwrap_err(),
            "chat.disabled.out_of_order_chat",
        );

        let fixture = make_fixture(i64::MAX);
        let mut relaxed = make_decoder(&fixture);
        let later = sign(&fixture.key, &preimage(0, 1, CLOCK + 1000, "a", &[]));
        relaxed
            .unpack(SENDER, body("a", CLOCK + 1000, 1, later, &[]), true, true)
            .unwrap();
        let earlier = sign(&fixture.key, &preimage(1, 2, CLOCK + 500, "b", &[]));
        assert!(
            relaxed
                .unpack(SENDER, body("b", CLOCK + 500, 2, earlier, &[]), true, true)
                .is_ok()
        );
    }

    #[test]
    fn timestamp_outside_the_five_minute_window_is_rejected() {
        for delta in [
            -(MESSAGE_VALIDITY_MILLIS + 1),
            MESSAGE_VALIDITY_MILLIS + 1,
            i64::from(i32::MIN),
            i64::MAX / 2,
        ] {
            let fixture = make_fixture(i64::MAX);
            let mut decoder = make_decoder(&fixture);
            let timestamp = CLOCK + delta;
            let signature = sign(&fixture.key, &preimage(0, 0, timestamp, "hi", &[]));
            assert_eq!(
                decoder
                    .unpack(SENDER, body("hi", timestamp, 0, signature, &[]), true, false)
                    .unwrap_err(),
                "chat.disabled.message_too_old",
                "delta {delta}"
            );
        }
        // The inclusive boundary still validates.
        for delta in [-MESSAGE_VALIDITY_MILLIS, MESSAGE_VALIDITY_MILLIS] {
            let fixture = make_fixture(i64::MAX);
            let mut decoder = make_decoder(&fixture);
            let timestamp = CLOCK + delta;
            let signature = sign(&fixture.key, &preimage(0, 0, timestamp, "hi", &[]));
            assert!(
                decoder
                    .unpack(SENDER, body("hi", timestamp, 0, signature, &[]), true, false)
                    .is_ok(),
                "delta {delta}"
            );
        }
    }

    #[test]
    fn tampered_signature_content_and_salt_are_rejected() {
        // Wrong signing key produces a well-formed but invalid signature.
        let fixture = make_fixture(i64::MAX);
        let mut decoder = make_decoder(&fixture);
        let wrong = PrivateKey::new(&mut getrandom::SysRng, 2048).unwrap();
        let forged = sign(&wrong, &preimage(0, 4, CLOCK, "hi", &[]));
        assert_eq!(
            decoder
                .unpack(SENDER, body("hi", CLOCK, 4, forged, &[]), true, false)
                .unwrap_err(),
            "chat.disabled.invalid_signature",
        );

        // Tampered content and salt each break the preimage the signature
        // covers; each uses a fresh decoder because a rejected signature
        // permanently breaks the chain for the remainder of the session.
        let fixture = make_fixture(i64::MAX);
        let mut decoder = make_decoder(&fixture);
        let signature = sign(&fixture.key, &preimage(0, 4, CLOCK, "hi", &[]));
        assert_eq!(
            decoder
                .unpack(SENDER, body("no", CLOCK, 4, signature, &[]), true, false)
                .unwrap_err(),
            "chat.disabled.invalid_signature",
        );
        let mut decoder = make_decoder(&fixture);
        let signature = sign(&fixture.key, &preimage(0, 4, CLOCK, "hi", &[]));
        assert_eq!(
            decoder
                .unpack(SENDER, body("hi", CLOCK, 5, signature, &[]), true, false)
                .unwrap_err(),
            "chat.disabled.invalid_signature",
        );
    }

    #[test]
    fn broken_chain_stays_broken_after_a_failed_link() {
        let fixture = make_fixture(i64::MAX);
        let mut decoder = make_decoder(&fixture);
        let forged = {
            let wrong = PrivateKey::new(&mut getrandom::SysRng, 2048).unwrap();
            sign(&wrong, &preimage(0, 0, CLOCK, "hi", &[]))
        };
        assert_eq!(
            decoder
                .unpack(SENDER, body("hi", CLOCK, 0, forged, &[]), true, false)
                .unwrap_err(),
            "chat.disabled.invalid_signature",
        );
        // The consumed link leaves the chain broken for every later message.
        let valid = sign(&fixture.key, &preimage(1, 0, CLOCK, "hi", &[]));
        assert_eq!(
            decoder
                .unpack(SENDER, body("hi", CLOCK, 0, valid, &[]), true, false)
                .unwrap_err(),
            "chat.disabled.chain_broken",
        );
    }

    #[test]
    fn missing_signature_and_missing_chain_behave_per_requirement() {
        let fixture = make_fixture(i64::MAX);
        let mut decoder = make_decoder(&fixture);
        let no_sig = || Body {
            text: "hi",
            timestamp: CLOCK,
            salt: 0,
            signature: None,
            seen: &[],
        };
        assert_eq!(decoder.unpack(SENDER, no_sig(), true, false).unwrap_err(), MISSING);

        let mut fresh = Decoder::default();
        fresh.set_clock(CLOCK);
        assert_eq!(fresh.unpack(SENDER, no_sig(), true, false).unwrap_err(), MISSING);
        let unsigned = fresh.unpack(SENDER, no_sig(), false, false).unwrap();
        assert!(unsigned.key.is_none() && unsigned.signature.is_none());
    }

    /// A crafted `body.timestamp` at the extremes must be rejected as too old
    /// without overflowing the difference against the clock. Reordering is
    /// permitted so the check under test is reached for `i64::MIN`.
    #[test]
    fn extreme_timestamps_are_rejected_without_overflow() {
        for timestamp in [i64::MIN, i64::MAX] {
            let fixture = make_fixture(i64::MAX);
            let mut decoder = make_decoder(&fixture);
            let signature = sign(&fixture.key, &preimage(0, 0, timestamp, "hi", &[]));
            assert_eq!(
                decoder
                    .unpack(SENDER, body("hi", timestamp, 0, signature, &[]), true, true)
                    .unwrap_err(),
                "chat.disabled.message_too_old",
                "timestamp {timestamp}"
            );
        }
    }

    /// `Decoder::initialize` mirrors `ProfilePublicKey.createValidated`: a key
    /// already expired beyond the 8-hour grace period disconnects immediately,
    /// while one inside the grace window initializes and only fails later in
    /// `unpack` with the exact per-message expiry check.
    #[test]
    fn initialize_rejects_keys_past_the_grace_period_but_not_within_it() {
        // Within the grace period: still initializes, then fails at `unpack`.
        let within = make_fixture(CLOCK - 1);
        let mut decoder = make_decoder(&within);
        let signature = sign(&within.key, &preimage(0, 5, CLOCK, "hi", &[]));
        assert_eq!(
            decoder
                .unpack(SENDER, body("hi", CLOCK, 5, signature, &[]), true, false)
                .unwrap_err(),
            "chat.disabled.expiredProfileKey",
        );

        // Past the grace period: rejected during `initialize`.
        let expired = make_fixture(CLOCK - EXPIRY_GRACE_MILLIS - 1);
        let mut decoder = Decoder::default();
        decoder.set_clock(CLOCK);
        assert!(matches!(
            decoder
                .initialize(SENDER, &expired.wire, Some(&expired.authority), true)
                .unwrap(),
            KeyUpdate::Disconnect("multiplayer.disconnect.expired_public_key")
        ));
    }
}
