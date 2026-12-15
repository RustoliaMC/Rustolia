//! Client acknowledgement and session state. The server packet path owns its
//! incoming signed-message chain and outgoing signature compression cache.

use super::{Component, ResolutionSource};
use crate::protocol::put_varint;
use openssl::{
    hash::MessageDigest,
    pkey::{PKey, Private, Public},
    rand::rand_bytes,
    sign::{Signer, Verifier},
};
use std::{
    future::{Future, ready},
    io,
    pin::Pin,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

pub type MessageSignature = Arc<[u8; 256]>;
pub type ChatUuid = [u8; 16];

pub const LAST_SEEN_WINDOW: usize = 20;

#[derive(Clone, Debug)]
struct TrackedEntry {
    signature: MessageSignature,
    pending: bool,
}

#[derive(Debug)]
pub struct LastSeenMessagesTracker {
    window: Vec<Option<TrackedEntry>>,
    tail: usize,
    offset: i32,
    last_tracked: Option<MessageSignature>,
}

impl Default for LastSeenMessagesTracker {
    fn default() -> Self {
        Self::new(LAST_SEEN_WINDOW)
    }
}

impl LastSeenMessagesTracker {
    pub fn new(count: usize) -> Self {
        assert!(count > 0, "acknowledgement capacity must be positive");
        Self {
            window: vec![None; count],
            tail: 0,
            offset: 0,
            last_tracked: None,
        }
    }

    pub fn add_pending(&mut self, signature: MessageSignature, was_shown: bool) -> bool {
        if self.last_tracked.as_ref() == Some(&signature) {
            return false;
        }
        self.last_tracked = Some(signature.clone());
        self.window[self.tail] = was_shown.then_some(TrackedEntry {
            signature,
            pending: true,
        });
        self.tail = (self.tail + 1) % self.window.len();
        self.offset = self.offset.wrapping_add(1);
        true
    }

    pub fn ignore_pending(&mut self, signature: &MessageSignature) {
        if let Some(slot) = self.window.iter_mut().find(|slot| {
            slot.as_ref()
                .is_some_and(|entry| entry.pending && &entry.signature == signature)
        }) {
            *slot = None;
        }
    }

    pub fn offset(&self) -> i32 {
        self.offset
    }

    pub fn get_and_clear_offset(&mut self) -> i32 {
        std::mem::take(&mut self.offset)
    }

    pub fn generate_and_apply_update(&mut self) -> LastSeenUpdate {
        let offset = self.get_and_clear_offset();
        let size = self.window.len();
        let mut signatures = Vec::new();
        let mut acknowledged = vec![false; size];
        for (bit, ack) in acknowledged.iter_mut().enumerate() {
            if let Some(entry) = &mut self.window[(self.tail + bit) % size] {
                entry.pending = false;
                *ack = true;
                signatures.push(entry.signature.clone());
            }
        }
        LastSeenUpdate {
            offset,
            acknowledged,
            checksum: checksum(&signatures),
            signatures,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastSeenUpdate {
    pub offset: i32,
    pub acknowledged: Vec<bool>,
    pub checksum: u8,
    pub signatures: Vec<MessageSignature>,
}

impl LastSeenUpdate {
    pub fn write_network(&self, out: &mut Vec<u8>) -> io::Result<()> {
        if self
            .acknowledged
            .iter()
            .skip(LAST_SEEN_WINDOW)
            .any(|bit| *bit)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "acknowledgement exceeds the wire window",
            ));
        }
        put_varint(out, self.offset as u32 as usize);
        let mut bits = [0; 3];
        for (i, bit) in self.acknowledged.iter().take(LAST_SEEN_WINDOW).enumerate() {
            if *bit {
                bits[i / 8] |= 1 << (i % 8);
            }
        }
        out.extend(bits);
        out.push(self.checksum);
        Ok(())
    }

    pub fn verify_checksum(&self, signatures: &[MessageSignature]) -> bool {
        self.checksum == 0 || self.checksum == checksum(signatures)
    }
}

fn checksum(signatures: &[MessageSignature]) -> u8 {
    signatures
        .iter()
        .fold(1u8, |checksum, signature| {
            let hash = signature.iter().fold(1u8, |value, byte| {
                value.wrapping_mul(31).wrapping_add(*byte)
            });
            checksum.wrapping_mul(31).wrapping_add(hash)
        })
        .max(1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageLink {
    pub index: i32,
    pub sender: ChatUuid,
    pub session_id: ChatUuid,
}

impl MessageLink {
    pub fn is_descendant_of(self, previous: Self) -> bool {
        self.index > previous.index
            && self.sender == previous.sender
            && self.session_id == previous.session_id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedBody {
    pub content: String,
    pub timestamp_millis: i64,
    pub salt: i64,
    pub last_seen: Vec<MessageSignature>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedChatMessage {
    pub link: MessageLink,
    pub body: SignedBody,
    pub signature: Option<MessageSignature>,
    pub unsigned_content: Option<Component>,
    pub filter_mask: MessageFilterMask,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MessageFilterMask {
    #[default]
    PassThrough,
    FullyFiltered,
    Partial(Vec<u64>),
}

impl SignedChatMessage {
    fn remove_signature(mut self, now_millis: i64) -> Self {
        self.link.index = 0;
        self.link.session_id = [0; 16];
        self.body.timestamp_millis = now_millis;
        self.body.salt = 0;
        self.body.last_seen.clear();
        self.signature = None;
        self
    }
}

fn signature_payload(link: MessageLink, body: &SignedBody) -> io::Result<Vec<u8>> {
    let length = i32::try_from(body.content.len()).map_err(io::Error::other)?;
    let count = i32::try_from(body.last_seen.len()).map_err(io::Error::other)?;
    let mut out = Vec::new();
    out.extend(1i32.to_be_bytes());
    out.extend(link.sender);
    out.extend(link.session_id);
    out.extend(link.index.to_be_bytes());
    out.extend(body.salt.to_be_bytes());
    out.extend(body.timestamp_millis.div_euclid(1000).to_be_bytes());
    out.extend(length.to_be_bytes());
    out.extend(body.content.as_bytes());
    out.extend(count.to_be_bytes());
    for signature in &body.last_seen {
        out.extend_from_slice(signature.as_ref());
    }
    Ok(out)
}

pub struct KeyBasedValidator {
    public_key: PKey<Public>,
    expired: Box<dyn Fn() -> bool + Send + Sync>,
    last: Option<SignedChatMessage>,
    valid: bool,
}

impl KeyBasedValidator {
    pub fn new(
        public_key: PKey<Public>,
        expired: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            public_key,
            expired: Box::new(expired),
            last: None,
            valid: true,
        }
    }

    pub fn is_chain_valid(&self) -> bool {
        self.valid
    }

    fn verify(&self, message: &SignedChatMessage) -> io::Result<bool> {
        let Some(signature) = &message.signature else {
            return Ok(false);
        };
        let mut verifier = Verifier::new(MessageDigest::sha256(), &self.public_key)?;
        Ok(verifier.verify_oneshot(
            signature.as_ref(),
            &signature_payload(message.link, &message.body)?,
        )?)
    }

    pub fn update_and_validate(&mut self, message: SignedChatMessage) -> Option<SignedChatMessage> {
        self.valid = self.valid
            && !(self.expired)()
            && self.verify(&message).unwrap_or(false)
            && self
                .last
                .as_ref()
                .is_none_or(|last| &message == last || message.link.is_descendant_of(last.link));
        if !self.valid {
            return None;
        }
        self.last = Some(message.clone());
        Some(message)
    }
}

pub enum SignedMessageValidator {
    AcceptUnsigned,
    RejectAll,
    KeyBased(Box<KeyBasedValidator>),
}

impl SignedMessageValidator {
    pub fn update_and_validate(&mut self, message: SignedChatMessage) -> Option<SignedChatMessage> {
        let millis = SystemTime::now().duration_since(UNIX_EPOCH).map_or_else(
            |error| -(error.duration().as_millis() as i64),
            |elapsed| elapsed.as_millis() as i64,
        );
        self.update_and_validate_at(message, millis)
    }

    pub fn update_and_validate_at(
        &mut self,
        message: SignedChatMessage,
        now_millis: i64,
    ) -> Option<SignedChatMessage> {
        match self {
            Self::AcceptUnsigned => Some(message.remove_signature(now_millis)),
            Self::RejectAll => None,
            Self::KeyBased(validator) => validator.update_and_validate(message),
        }
    }
}

pub struct LocalChatSession {
    pub session_id: ChatUuid,
    private_key: PKey<Private>,
    pub public_key: ProfilePublicKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfilePublicKey {
    pub expires_at_millis: i64,
    pub key_der: Vec<u8>,
    pub authority_signature: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSessionData {
    pub session_id: ChatUuid,
    pub public_key: ProfilePublicKey,
}

impl LocalChatSession {
    pub fn create(private_key: PKey<Private>, public_key: ProfilePublicKey) -> io::Result<Self> {
        let mut session_id = [0; 16];
        rand_bytes(&mut session_id)?;
        session_id[6] = (session_id[6] & 0x0f) | 0x40;
        session_id[8] = (session_id[8] & 0x3f) | 0x80;
        Ok(Self::with_id(session_id, private_key, public_key))
    }

    pub fn with_id(
        session_id: ChatUuid,
        private_key: PKey<Private>,
        public_key: ProfilePublicKey,
    ) -> Self {
        Self {
            session_id,
            private_key,
            public_key,
        }
    }

    pub fn create_message_encoder(&self, sender: ChatUuid) -> MessageEncoder {
        MessageEncoder {
            next: Some(MessageLink {
                index: 0,
                sender,
                session_id: self.session_id,
            }),
            key: self.private_key.clone(),
        }
    }

    pub fn as_remote(&self) -> RemoteSessionData {
        RemoteSessionData {
            session_id: self.session_id,
            public_key: self.public_key.clone(),
        }
    }
}

pub struct MessageEncoder {
    next: Option<MessageLink>,
    key: PKey<Private>,
}

impl MessageEncoder {
    pub fn pack(
        &mut self,
        body: &SignedBody,
    ) -> io::Result<Option<(MessageLink, MessageSignature)>> {
        let Some(link) = self.next else {
            return Ok(None);
        };
        self.next = link
            .index
            .checked_add(1)
            .map(|index| MessageLink { index, ..link });
        let mut signer = Signer::new(MessageDigest::sha256(), &self.key)?;
        let bytes = signer.sign_oneshot_to_vec(&signature_payload(link, body)?)?;
        let bytes: [u8; 256] = bytes.try_into().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a 2048-bit signing key",
            )
        })?;
        Ok(Some((link, Arc::new(bytes))))
    }
}

pub type Decoration<'a> = Pin<Box<dyn Future<Output = Component> + 'a>>;

pub trait ChatDecorator {
    fn decorate<'a>(&'a self, sender: Option<ChatUuid>, plain: Component) -> Decoration<'a>;

    fn decorate_from_source<'a>(
        &'a self,
        _sender: Option<ChatUuid>,
        _source: Option<&'a dyn ResolutionSource>,
        _plain: Component,
    ) -> Decoration<'a> {
        panic!("chat decorators must implement command-source decoration explicitly")
    }
}

pub struct PlainChatDecorator;

impl ChatDecorator for PlainChatDecorator {
    fn decorate<'a>(&'a self, _sender: Option<ChatUuid>, plain: Component) -> Decoration<'a> {
        Box::pin(ready(plain))
    }
}

pub const PLAIN: PlainChatDecorator = PlainChatDecorator;
