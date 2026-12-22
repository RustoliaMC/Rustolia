//! Protocol 777 common packets. Plugin channels are namespaced identifiers.
//! A missing cookie and a present zero-byte cookie have distinct encodings.
use super::{Packet, invalid, put_string, put_varint, read_string, varint};
use std::io;

mod click;
pub(crate) use click::ClickHandler;
pub use click::{ClickCallbacks, ClickKind};

pub(crate) const BRAND: &str = "minecraft:brand";
pub(crate) const MAX_COOKIE: usize = 5120;

#[derive(Debug)]
pub(crate) struct Payload {
    pub channel: String,
    pub data: Vec<u8>,
}

fn channel(input: &mut &[u8]) -> io::Result<String> {
    let value = read_string(input, 32767)?;
    crate::commands::stopwatch_id(value).ok_or_else(|| invalid("invalid custom payload channel"))
}

impl Payload {
    pub fn read(mut body: &[u8]) -> io::Result<Self> {
        let channel = channel(&mut body)?;
        if body.len() > 32767 {
            return Err(invalid("serverbound custom payload too large"));
        }
        Ok(Self {
            channel,
            data: body.to_vec(),
        })
    }
    pub fn brand(&self) -> io::Result<Option<String>> {
        if self.channel != BRAND {
            return Ok(None);
        }
        let mut bytes = self.data.as_slice();
        Ok(Some(read_string(&mut bytes, 256)?.to_owned()))
    }
}

pub(crate) fn cookie(mut body: &[u8]) -> io::Result<(String, Option<Vec<u8>>)> {
    let key = channel(&mut body)?;
    let (&present, rest) = body
        .split_first()
        .ok_or_else(|| invalid("missing cookie response flag"))?;
    body = rest;
    let value = if present != 0 {
        let len = varint(&mut body, 5)? as usize;
        if len > MAX_COOKIE || body.len() != len {
            return Err(invalid("invalid cookie length"));
        }
        Some(body.to_vec())
    } else {
        if !body.is_empty() {
            return Err(invalid("unexpected cookie data"));
        }
        None
    };
    Ok((key, value))
}

pub(crate) fn payload(name: &str, data: &[u8]) -> Option<Packet> {
    if data.len() > 1048576 {
        return None;
    }
    let mut payload = Vec::with_capacity(name.len() + data.len() + 5);
    put_string(&mut payload, &crate::commands::stopwatch_id(name)?);
    payload.extend_from_slice(data);
    Some(Packet { id: 24, payload })
}

pub(crate) fn cookie_packet(key: &str, value: Option<&[u8]>) -> Option<Packet> {
    let mut payload = Vec::new();
    put_string(&mut payload, key);
    let id = if let Some(value) = value {
        if value.len() > MAX_COOKIE {
            return None;
        }
        put_varint(&mut payload, value.len());
        payload.extend_from_slice(value);
        122
    } else {
        21
    };
    Some(Packet { id, payload })
}

pub(crate) fn pack_status(data: &[u8]) -> io::Result<([u8; 16], u8)> {
    let Some((id, mut rest)) = data.split_first_chunk::<16>() else {
        return Err(invalid("truncated resource pack UUID"));
    };
    let action = varint(&mut rest, 5)?;
    if action > 7 || !rest.is_empty() {
        return Err(invalid("invalid resource pack status"));
    }
    Ok((*id, action as u8))
}

pub(crate) fn pack_push(
    id: [u8; 16],
    url: &str,
    hash: &str,
    required: bool,
    prompt: Option<&[u8]>,
) -> Option<Packet> {
    if hash.encode_utf16().count() > 40 || url.encode_utf16().count() > 32767 {
        return None;
    }
    let mut payload = id.to_vec();
    put_string(&mut payload, url);
    put_string(&mut payload, hash);
    payload.push(u8::from(required));
    payload.push(u8::from(prompt.is_some()));
    if let Some(prompt) = prompt {
        payload.extend_from_slice(prompt);
    }
    Some(Packet { id: 82, payload })
}

pub(crate) fn pack_pop(id: Option<[u8; 16]>) -> Packet {
    let mut payload = vec![u8::from(id.is_some())];
    if let Some(id) = id {
        payload.extend_from_slice(&id)
    }
    Packet { id: 81, payload }
}

/// URI syntax used by DedicatedServer's bug-report-link. Preserve the
/// original spelling, including percent escapes and mixed-case schemes.
pub(crate) fn bug_link(raw: &str) -> Option<String> {
    let (scheme, rest) = raw.split_once(':')?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || rest.split('#').next()?.is_empty()
        || rest.matches('#').count() > 1
        || raw.encode_utf16().count() > 32767
        || raw
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "\"<>\\^\u{60}{|}".contains(c))
    {
        return None;
    }
    if let Some(auth) = rest.strip_prefix("//") {
        let authority = auth.split(['/', '?', '#']).next()?;
        if auth.is_empty() || authority.contains('[') != authority.contains(']') {
            return None;
        }
        if let Some((_, tail)) = authority.split_once('[') {
            let (address, _) = tail.split_once(']')?;
            address
                .split('%')
                .next()?
                .parse::<std::net::Ipv6Addr>()
                .ok()?;
        }
    }
    for (i, b) in raw.bytes().enumerate() {
        if b == b'%'
            && !raw
                .as_bytes()
                .get(i + 1..i + 3)?
                .iter()
                .all(u8::is_ascii_hexdigit)
        {
            return None;
        }
    }
    Some(raw.to_owned())
}

pub(crate) fn bug_report_packet(url: &str) -> Packet {
    // List length, Either.left (known link), BUG_REPORT ordinal.
    let mut payload = vec![1, 1, 0];
    put_string(&mut payload, url);
    Packet { id: 17, payload }
}
