use super::profile::{ProfileProperty, SkinModel, TextureDecoder, Textures};
use std::collections::BTreeMap;

/// Local decoder for profile texture properties. Signature verification
/// delegates to the server's active session-service keys.
pub struct PropertyTextureDecoder<F>(pub F);

impl<F: Fn(&ProfileProperty) -> bool> TextureDecoder for PropertyTextureDecoder<F> {
    fn decode(&self, property: &ProfileProperty) -> Option<Textures> {
        let decoded = decode_base64(&property.value)?;
        let input = String::from_utf8_lossy(&decoded);
        let mut reader = JsonReader(input.trim());
        let root = reader.value(0)?;
        if !reader.0.is_empty() {
            return None;
        }
        let root = root.object()?;
        let texture = |name| root.get("textures")?.object()?.get(name)?.object();
        let url = |name| {
            let value = texture(name)?.get("url")?.text()?;
            let (scheme, _) = value.split_once(':')?;
            if scheme.is_empty()
                || !scheme.as_bytes()[0].is_ascii_alphabetic()
                || !scheme
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'.' | b'-'))
                || value.chars().any(|c| c.is_control() || c.is_whitespace())
            {
                return None;
            }
            Some(value.to_owned())
        };
        let slim = texture("SKIN")
            .and_then(|skin| skin.get("metadata")?.object()?.get("model")?.text())
            .is_some_and(|model| model.eq_ignore_ascii_case("slim"));
        let timestamp = root
            .get("timestamp")
            .and_then(|json| match json {
                Json::Text(value) => value.parse().ok(),
                Json::Number(value) => value
                    .parse()
                    .ok()
                    .or_else(|| value.parse::<f64>().ok().map(|n| n as i64)),
                _ => None,
            })
            .unwrap_or(0);
        Some(Textures {
            skin: url("SKIN"),
            model: if slim {
                SkinModel::Slim
            } else {
                SkinModel::Classic
            },
            cape: url("CAPE"),
            timestamp,
        })
    }

    fn verify_signature(&self, property: &ProfileProperty) -> bool {
        (self.0)(property)
    }
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let unpadded = text.trim_end_matches('=');
    let suffix = text.len() - unpadded.len();
    let tail = unpadded.len() % 4;
    if tail == 1 || (suffix != 0 && (tail < 2 || suffix != 4 - tail)) {
        return None;
    }
    let mut bytes = Vec::with_capacity(unpadded.len() / 4 * 3 + tail.saturating_sub(1));
    for chunk in unpadded.as_bytes().chunks(4) {
        let mut word = 0u32;
        for &value in chunk {
            let sextet = match value {
                b'A'..=b'Z' => value - b'A',
                b'a'..=b'z' => value - b'a' + 26,
                b'0'..=b'9' => value - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            word = word << 6 | u32::from(sextet);
        }
        let encoded = (word << ((4 - chunk.len()) * 6)).to_be_bytes();
        bytes.extend_from_slice(&encoded[1..chunk.len()]);
    }
    Some(bytes)
}

enum Json<'a> {
    Object(BTreeMap<String, Json<'a>>),
    Text(String),
    Number(&'a str),
    Other,
}

impl Json<'_> {
    fn object(&self) -> Option<&BTreeMap<String, Self>> {
        match self {
            Self::Object(object) => Some(object),
            _ => None,
        }
    }
    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}

struct JsonReader<'a>(&'a str);

impl<'a> JsonReader<'a> {
    fn pop(&mut self) -> Option<char> {
        let ch = self.0.chars().next()?;
        self.0 = &self.0[ch.len_utf8()..];
        Some(ch)
    }

    fn take(&mut self, prefix: &str) -> Option<()> {
        self.0 = self.0.strip_prefix(prefix)?;
        Some(())
    }

    fn whitespace(&mut self) {
        self.0 = self.0.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    fn value(&mut self, depth: u8) -> Option<Json<'a>> {
        if depth == 64 {
            return None;
        }
        self.whitespace();
        let result = match self.0.as_bytes().first()? {
            b'{' => Json::Object(self.object(depth)?),
            b'"' => Json::Text(self.string()?),
            b'[' => {
                self.array(depth)?;
                Json::Other
            }
            b't' => {
                self.take("true")?;
                Json::Other
            }
            b'f' => {
                self.take("false")?;
                Json::Other
            }
            b'n' => {
                self.take("null")?;
                Json::Other
            }
            b'-' | b'0'..=b'9' => Json::Number(self.number()?),
            _ => return None,
        };
        self.whitespace();
        Some(result)
    }

    fn object(&mut self, depth: u8) -> Option<BTreeMap<String, Json<'a>>> {
        self.take("{")?;
        self.whitespace();
        let mut object = BTreeMap::new();
        if self.take("}").is_some() {
            return Some(object);
        }
        loop {
            let key = self.string()?;
            self.whitespace();
            self.take(":")?;
            object.insert(key, self.value(depth + 1)?);
            if self.take("}").is_some() {
                break;
            }
            self.take(",")?;
            self.whitespace();
        }
        Some(object)
    }

    fn array(&mut self, depth: u8) -> Option<()> {
        self.take("[")?;
        self.whitespace();
        if self.take("]").is_some() {
            return Some(());
        }
        loop {
            self.value(depth + 1)?;
            if self.take("]").is_some() {
                return Some(());
            }
            self.take(",")?;
        }
    }

    fn digits(&mut self) -> bool {
        let len = self.0.bytes().take_while(u8::is_ascii_digit).count();
        self.0 = &self.0[len..];
        len != 0
    }

    fn number(&mut self) -> Option<&'a str> {
        let start = self.0;
        self.take("-");
        if self.take("0").is_none() && !self.digits() {
            return None;
        }
        if self.take(".").is_some() && !self.digits() {
            return None;
        }
        if self.take("e").is_some() || self.take("E").is_some() {
            if self.take("+").is_none() {
                self.take("-");
            }
            if !self.digits() {
                return None;
            }
        }
        start.get(..start.len() - self.0.len())
    }

    fn hex_unit(&mut self) -> Option<u16> {
        let digits = self.0.get(..4)?;
        if !digits.bytes().all(|value| value.is_ascii_hexdigit()) {
            return None;
        }
        self.0 = &self.0[4..];
        u16::from_str_radix(digits, 16).ok()
    }

    fn string(&mut self) -> Option<String> {
        self.take("\"")?;
        let mut text = String::new();
        loop {
            let ch = match self.pop()? {
                '"' => break,
                '\\' => match self.pop()? {
                    ch @ ('"' | '\\' | '/') => ch,
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'r' => '\r',
                    'n' => '\n',
                    't' => '\t',
                    'u' => {
                        let unit = self.hex_unit()?;
                        if (0xd800..=0xdbff).contains(&unit) {
                            self.take("\\u")?;
                            let low = self.hex_unit()?;
                            if !(0xdc00..=0xdfff).contains(&low) {
                                return None;
                            }
                            let code = ((u32::from(unit) - 0xd800) << 10) + u32::from(low) - 0xdc00
                                + 0x10000;
                            char::from_u32(code)?
                        } else {
                            char::from_u32(u32::from(unit))?
                        }
                    }
                    _ => return None,
                },
                ch if ch < '\u{20}' => return None,
                ch => ch,
            };
            text.push(ch);
        }
        Some(text)
    }
}
