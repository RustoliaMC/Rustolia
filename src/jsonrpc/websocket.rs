//! RFC 6455 upgrade and bounded frame aggregation for the management endpoint.

use std::collections::BTreeMap;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use sha1::{Digest, Sha1};

use super::security::{Authentication, AuthenticationHandler, Unauthorized};

pub const MAX_MESSAGE_SIZE: usize = 65_536;
pub const MAX_HANDSHAKE_SIZE: usize = 65_536;
const GUID: &[u8] = b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

pub fn accept_key(key: &str) -> String {
    let mut input = Vec::with_capacity(key.len() + GUID.len());
    input.extend_from_slice(key.as_bytes());
    input.extend_from_slice(GUID);
    STANDARD.encode(Sha1::digest(input))
}

#[derive(Debug, Eq, PartialEq)]
pub enum UpgradeError {
    BadRequest,
    NotFound,
    UnsupportedVersion,
    Unauthorized(Unauthorized),
}

impl UpgradeError {
    pub fn response(&self) -> String {
        match self {
            Self::Unauthorized(error) => {
                let body = format!(r#"{{"error":"Unauthorized","message":"{}"}}"#, error.reason());
                format!("HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
            }
            Self::UnsupportedVersion => "HTTP/1.1 426 Upgrade Required\r\nSec-WebSocket-Version: 13\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            Self::BadRequest => "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            Self::NotFound => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        }
    }
}

pub fn upgrade_response(
    header: &[u8],
    auth: &AuthenticationHandler,
) -> Result<String, UpgradeError> {
    let header = std::str::from_utf8(header).map_err(|_| UpgradeError::BadRequest)?;
    let header = header
        .strip_suffix("\r\n\r\n")
        .ok_or(UpgradeError::BadRequest)?;
    let mut lines = header.split("\r\n");
    let mut request_line = lines.next().ok_or(UpgradeError::BadRequest)?.split(' ');
    let method = request_line.next().ok_or(UpgradeError::BadRequest)?;
    let path = request_line.next().ok_or(UpgradeError::BadRequest)?;
    let version = request_line.next().ok_or(UpgradeError::BadRequest)?;
    if method != "GET" || version != "HTTP/1.1" || request_line.next().is_some() {
        return Err(UpgradeError::BadRequest);
    }

    let mut headers = BTreeMap::<String, String>::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(UpgradeError::BadRequest)?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^`_|~".contains(&b))
            || value
                .bytes()
                .any(|byte| (byte < 0x20 && byte != b'\t') || byte == 0x7f)
        {
            return Err(UpgradeError::BadRequest);
        }
        let value = value.trim_matches([' ', '\t']);
        match headers.entry(name.to_ascii_lowercase()) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(value.into());
            }
            std::collections::btree_map::Entry::Occupied(mut entry)
                if matches!(entry.key().as_str(), "connection" | "upgrade") =>
            {
                entry.get_mut().push(',');
                entry.get_mut().push_str(value);
            }
            std::collections::btree_map::Entry::Occupied(_) => {
                return Err(UpgradeError::BadRequest);
            }
        }
    }
    let header = |name: &str| headers.get(name).map(String::as_str);
    let authenticated = auth
        .authenticate(
            header("authorization"),
            header("sec-websocket-protocol"),
            header("origin"),
        )
        .map_err(UpgradeError::Unauthorized)?;
    if path != "/" {
        return Err(UpgradeError::NotFound);
    }

    let contains_token = |name: &str, token: &str| {
        header(name).is_some_and(|value| {
            value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case(token))
        })
    };
    if !header("host").is_some_and(|host| !host.is_empty())
        || !contains_token("upgrade", "websocket")
        || !contains_token("connection", "upgrade")
        || header("transfer-encoding").is_some()
        || header("content-length").is_some_and(|length| length.parse::<u64>() != Ok(0))
    {
        return Err(UpgradeError::BadRequest);
    }
    if header("sec-websocket-version") != Some("13") {
        return Err(UpgradeError::UnsupportedVersion);
    }
    let key = header("sec-websocket-key").ok_or(UpgradeError::BadRequest)?;
    if key.len() != 24
        || !STANDARD
            .decode(key)
            .is_ok_and(|decoded| decoded.len() == 16 && STANDARD.encode(&decoded) == key)
    {
        return Err(UpgradeError::BadRequest);
    }
    let mut response = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n",
        accept_key(key)
    );
    if authenticated == Authentication::WebSocketSubprotocol {
        response.push_str("Sec-WebSocket-Protocol: minecraft-v1\r\n");
    }
    response.push_str("\r\n");
    Ok(response)
}

#[derive(Debug, Eq, PartialEq)]
pub enum WebSocketEvent {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close(Vec<u8>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WebSocketError {
    Protocol,
    InvalidUtf8,
    TooLarge,
}

impl WebSocketError {
    pub const fn close_code(self) -> u16 {
        match self {
            Self::Protocol => 1002,
            Self::InvalidUtf8 => 1007,
            Self::TooLarge => 1009,
        }
    }
}

struct Fragment {
    opcode: u8,
    payload: Vec<u8>,
}

pub struct WebSocketToJsonCodec {
    buffered: Vec<u8>,
    fragment: Option<Fragment>,
    expect_mask: bool,
    closed: bool,
}

impl Default for WebSocketToJsonCodec {
    fn default() -> Self {
        Self::new(true)
    }
}

impl WebSocketToJsonCodec {
    /// Server decoders require a mask. Client decoders require unmasked frames.
    pub fn new(expect_mask: bool) -> Self {
        Self {
            buffered: Vec::new(),
            fragment: None,
            expect_mask,
            closed: false,
        }
    }

    pub fn decode_json(text: &str) -> serde_json::Result<Value> {
        serde_json::from_str(text)
    }

    pub fn receive(&mut self, mut bytes: &[u8]) -> Result<Vec<WebSocketEvent>, WebSocketError> {
        let mut events = Vec::new();
        while !bytes.is_empty() && !self.closed {
            let capacity = MAX_MESSAGE_SIZE + 14 - self.buffered.len();
            if capacity == 0 {
                return Err(WebSocketError::TooLarge);
            }
            let count = bytes.len().min(capacity);
            self.buffered.extend_from_slice(&bytes[..count]);
            bytes = &bytes[count..];
            let mut consumed = 0;
            while let Some((length, opcode, fin, payload)) =
                read_frame(&self.buffered[consumed..], self.expect_mask)?
            {
                consumed += length;
                if let Some(event) = self.handle_frame(opcode, fin, payload)? {
                    events.push(event);
                }
                if self.closed {
                    self.buffered.clear();
                    return Ok(events);
                }
            }
            self.buffered.drain(..consumed);
        }
        Ok(events)
    }

    fn handle_frame(
        &mut self,
        opcode: u8,
        fin: bool,
        payload: Vec<u8>,
    ) -> Result<Option<WebSocketEvent>, WebSocketError> {
        match opcode {
            0 => {
                let fragment = self.fragment.as_mut().ok_or(WebSocketError::Protocol)?;
                if fragment.payload.len() + payload.len() > MAX_MESSAGE_SIZE {
                    return Err(WebSocketError::TooLarge);
                }
                fragment.payload.extend(payload);
                if !fin {
                    return Ok(None);
                }
                let fragment = self.fragment.take().ok_or(WebSocketError::Protocol)?;
                message(fragment.opcode, fragment.payload).map(Some)
            }
            1 | 2 if self.fragment.is_none() => {
                if fin {
                    message(opcode, payload).map(Some)
                } else {
                    self.fragment = Some(Fragment { opcode, payload });
                    Ok(None)
                }
            }
            8 => {
                if payload.len() == 1 {
                    return Err(WebSocketError::Protocol);
                }
                if payload.len() >= 2 {
                    let code = u16::from_be_bytes([payload[0], payload[1]]);
                    if !matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999) {
                        return Err(WebSocketError::Protocol);
                    }
                    std::str::from_utf8(&payload[2..]).map_err(|_| WebSocketError::InvalidUtf8)?;
                }
                self.closed = true;
                Ok(Some(WebSocketEvent::Close(payload)))
            }
            9 => Ok(Some(WebSocketEvent::Ping(payload))),
            10 => Ok(Some(WebSocketEvent::Pong(payload))),
            _ => Err(WebSocketError::Protocol),
        }
    }
}

fn message(opcode: u8, payload: Vec<u8>) -> Result<WebSocketEvent, WebSocketError> {
    if opcode == 1 {
        String::from_utf8(payload)
            .map(WebSocketEvent::Text)
            .map_err(|_| WebSocketError::InvalidUtf8)
    } else {
        Ok(WebSocketEvent::Binary(payload))
    }
}

type DecodedFrame = (usize, u8, bool, Vec<u8>);

fn read_frame(bytes: &[u8], expect_mask: bool) -> Result<Option<DecodedFrame>, WebSocketError> {
    let [first, second, rest @ ..] = bytes else {
        return Ok(None);
    };
    let opcode = first & 0xf;
    let fin = first & 0x80 != 0;
    let masked = second & 0x80 != 0;
    let control = opcode >= 8;
    let small_size = second & 0x7f;
    if first & 0x70 != 0
        || masked != expect_mask
        || !matches!(opcode, 0..=2 | 8..=10)
        || (control && (!fin || small_size > 125))
    {
        return Err(WebSocketError::Protocol);
    }
    let (extension, size) = match small_size {
        126 => {
            let [a, b, ..] = rest else { return Ok(None) };
            let size = u64::from(u16::from_be_bytes([*a, *b]));
            if size < 126 {
                return Err(WebSocketError::Protocol);
            }
            (2, size)
        }
        127 => {
            let Some(ext) = rest.first_chunk::<8>() else {
                return Ok(None);
            };
            let size = u64::from_be_bytes(*ext);
            if size <= u64::from(u16::MAX) || size >> 63 != 0 {
                return Err(WebSocketError::Protocol);
            }
            (8, size)
        }
        size => (0, u64::from(size)),
    };
    if size > MAX_MESSAGE_SIZE as u64 {
        return Err(WebSocketError::TooLarge);
    }
    let start = 2 + extension + if masked { 4 } else { 0 };
    let end = start + size as usize;
    let Some(payload) = bytes.get(start..end) else {
        return Ok(None);
    };
    let mut payload = payload.to_vec();
    if masked {
        let key = &bytes[start - 4..start];
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte ^= key[index % 4];
        }
    }
    Ok(Some((end, opcode, fin, payload)))
}

pub struct JsonToWebSocketEncoder;

impl JsonToWebSocketEncoder {
    pub fn encode(json: &Value) -> Vec<u8> {
        Self::frame(1, true, json.to_string().as_bytes(), None)
    }

    pub fn frame(opcode: u8, fin: bool, payload: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
        let mut output = Vec::with_capacity(14 + payload.len());
        output.push((if fin { 0x80 } else { 0 }) | opcode);
        let mask_bit = if mask.is_some() { 0x80 } else { 0 };
        match payload.len() {
            0..=125 => output.push(mask_bit | payload.len() as u8),
            126..=65_535 => {
                output.push(mask_bit | 126);
                output.extend_from_slice(&(payload.len() as u16).to_be_bytes());
            }
            length => {
                output.push(mask_bit | 127);
                output.extend_from_slice(&(length as u64).to_be_bytes());
            }
        }
        if let Some(key) = mask {
            output.extend_from_slice(&key);
            output.extend(
                payload
                    .iter()
                    .enumerate()
                    .map(|(index, byte)| byte ^ key[index % 4]),
            );
        } else {
            output.extend_from_slice(payload);
        }
        output
    }
}
