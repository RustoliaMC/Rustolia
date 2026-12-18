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

fn now() -> i64 {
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
    chain: Option<Chain>,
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
        if let Some(chain) = &self.chain {
            // RemoteChatSession compares ProfilePublicKey.Data, excluding the
            // session UUID. A repeated certificate cannot reset a broken link.
            if chain.key.wire[16..] == wire[16..] {
                return Ok(KeyUpdate::Ignore);
            }
            if expires < chain.key.expires {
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
        let key = Arc::new(SessionKey {
            wire: wire.to_vec(),
            expires,
        });
        self.chain = Some(Chain {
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

    pub(crate) fn unpack(
        &mut self,
        sender: Uuid,
        body: Body<'_>,
        require: bool,
        allow_reordering: bool,
    ) -> Result<Arc<Message>, &'static str> {
        let Some(chain) = &mut self.chain else {
            if require {
                return Err(MISSING);
            }
            return Ok(Arc::new(Message::unsigned(sender, body.text)));
        };
        let signature = body.signature.ok_or(MISSING)?;
        if chain.key.expires < now() {
            return Err("chat.disabled.expiredProfileKey");
        }
        let index = chain.next.take().ok_or("chat.disabled.chain_broken")?;
        if !allow_reordering && body.timestamp < chain.timestamp {
            return Err("chat.disabled.out_of_order_chat");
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
