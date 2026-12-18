use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<JsonValue>),
    Object(JsonObject),
}

pub type JsonObject = BTreeMap<String, JsonValue>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParseError {
    pub offset: usize,
}

pub struct JsonHelper;

impl JsonHelper {
    pub fn object<'a>(parent: &'a JsonObject, key: &str) -> Option<&'a JsonObject> {
        match parent.get(key)? {
            JsonValue::Object(value) => Some(value),
            _ => None,
        }
    }

    pub fn object_or_create<'a>(parent: &'a mut JsonObject, key: &str) -> &'a mut JsonObject {
        let entry = parent.entry(key.into()).or_insert(JsonValue::Null);
        if !matches!(entry, JsonValue::Object(_)) {
            *entry = JsonValue::Object(BTreeMap::new());
        }
        match entry {
            JsonValue::Object(value) => value,
            _ => unreachable!("the entry was converted to an object"),
        }
    }

    pub fn primitive<'a>(parent: &'a JsonObject, key: &str) -> Option<&'a JsonValue> {
        parent.get(key).filter(|value| {
            matches!(
                value,
                JsonValue::Bool(_) | JsonValue::String(_) | JsonValue::Number(_)
            )
        })
    }

    pub fn string(parent: &JsonObject, key: &str) -> Option<String> {
        match Self::primitive(parent, key)? {
            JsonValue::String(value) | JsonValue::Number(value) => Some(value.clone()),
            JsonValue::Bool(value) => Some(value.to_string()),
            _ => None,
        }
    }

    pub fn set_or_remove(parent: &mut JsonObject, key: &str, value: Option<JsonValue>) {
        if let Some(value) = value {
            parent.insert(key.into(), value);
        } else {
            parent.remove(key);
        }
    }

    pub fn parse(input: &str) -> Result<JsonValue, ParseError> {
        let mut cursor = Cursor::new(input);
        let value = cursor.json(0)?;
        cursor.finish()?;
        Ok(value)
    }

    pub fn serialize(value: &JsonValue) -> String {
        fn write_json(out: &mut String, value: &JsonValue) {
            match value {
                JsonValue::Null => out.push_str("null"),
                JsonValue::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
                JsonValue::Number(value) => out.push_str(value),
                JsonValue::String(value) => quoted(out, value),
                JsonValue::Array(values) => {
                    out.push('[');
                    for (i, value) in values.iter().enumerate() {
                        if i != 0 {
                            out.push(',');
                        }
                        write_json(out, value);
                    }
                    out.push(']');
                }
                JsonValue::Object(values) => {
                    out.push('{');
                    for (i, (key, value)) in values.iter().enumerate() {
                        if i != 0 {
                            out.push(',');
                        }
                        quoted(out, key);
                        out.push(':');
                        write_json(out, value);
                    }
                    out.push('}');
                }
            }
        }
        let mut out = String::new();
        write_json(&mut out, value);
        out
    }
}

fn quoted(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0000}'..='\u{001f}' => {
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            _ => out.push(ch),
        }
    }
    out.push('"');
}

struct Cursor<'a> {
    source: &'a str,
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn new(source: &'a str) -> Self {
        Self { source, offset: 0 }
    }
    fn err(&self) -> ParseError {
        ParseError {
            offset: self.offset,
        }
    }
    fn tail(&self) -> &'a str {
        &self.source[self.offset..]
    }
    fn peek(&self) -> Option<char> {
        self.tail().chars().next()
    }
    fn read(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.offset += ch.len_utf8();
        Some(ch)
    }
    fn ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.read();
        }
    }
    fn eat(&mut self, ch: char) -> bool {
        self.ws();
        if self.peek() == Some(ch) {
            self.read();
            true
        } else {
            false
        }
    }
    fn require(&mut self, ch: char) -> Result<(), ParseError> {
        if self.eat(ch) {
            Ok(())
        } else {
            Err(self.err())
        }
    }
    fn finish(&mut self) -> Result<(), ParseError> {
        self.ws();
        if self.tail().is_empty() {
            Ok(())
        } else {
            Err(self.err())
        }
    }
    fn string(&mut self, strict: bool) -> Result<String, ParseError> {
        let quote = self.read().ok_or(self.err())?;
        let mut value = String::new();
        while let Some(ch) = self.read() {
            match ch {
                ch if ch == quote => return Ok(value),
                '\\' => {
                    let escape = self.read().ok_or(self.err())?;
                    let character = match escape {
                        'u' => {
                            let high = self.hex4()?;
                            let codepoint = if (0xd800..=0xdbff).contains(&high) {
                                if self.read() != Some('\\') || self.read() != Some('u') {
                                    return Err(self.err());
                                }
                                let low = self.hex4()?;
                                if !(0xdc00..=0xdfff).contains(&low) {
                                    return Err(self.err());
                                }
                                0x10000 + ((high - 0xd800) << 10) + low - 0xdc00
                            } else {
                                high
                            };
                            char::from_u32(codepoint).ok_or(self.err())?
                        }
                        'b' => '\u{8}',
                        'f' => '\u{c}',
                        'r' => '\r',
                        'n' => '\n',
                        't' => '\t',
                        '\\' | '/' => escape,
                        ch if ch == quote => ch,
                        _ => return Err(self.err()),
                    };
                    value.push(character);
                }
                '\u{0}'..='\u{1f}' if strict => return Err(self.err()),
                _ => value.push(ch),
            }
        }
        Err(self.err())
    }
    fn hex4(&mut self) -> Result<u32, ParseError> {
        let mut value = 0;
        for _ in 0..4 {
            value = value * 16
                + self
                    .read()
                    .and_then(|ch| ch.to_digit(16))
                    .ok_or(self.err())?;
        }
        Ok(value)
    }
    fn token(&mut self, accepted: impl Fn(char) -> bool) -> &'a str {
        let start = self.offset;
        while self.peek().is_some_and(&accepted) {
            self.read();
        }
        &self.source[start..self.offset]
    }
    fn collection<T>(
        &mut self,
        end: char,
        trailing_comma: bool,
        mut entry: impl FnMut(&mut Self) -> Result<T, ParseError>,
    ) -> Result<Vec<T>, ParseError> {
        let mut values = Vec::new();
        if self.eat(end) {
            return Ok(values);
        }
        loop {
            values.push(entry(self)?);
            if self.eat(end) {
                return Ok(values);
            }
            self.require(',')?;
            if trailing_comma && self.eat(end) {
                return Ok(values);
            }
        }
    }
    fn json(&mut self, depth: usize) -> Result<JsonValue, ParseError> {
        if depth > 128 {
            return Err(self.err());
        }
        self.ws();
        match self.peek() {
            Some('"') => Ok(JsonValue::String(self.string(true)?)),
            Some('{') => {
                self.read();
                let entries = self.collection('}', false, |cursor| {
                    cursor.ws();
                    if cursor.peek() != Some('"') {
                        return Err(cursor.err());
                    }
                    let key = cursor.string(true)?;
                    cursor.require(':')?;
                    Ok((key, cursor.json(depth + 1)?))
                })?;
                Ok(JsonValue::Object(entries.into_iter().collect()))
            }
            Some('[') => {
                self.read();
                Ok(JsonValue::Array(
                    self.collection(']', false, |cursor| cursor.json(depth + 1))?,
                ))
            }
            _ => {
                let token = self.token(|ch| !ch.is_whitespace() && !",]}".contains(ch));
                match token {
                    "null" => Ok(JsonValue::Null),
                    "true" => Ok(JsonValue::Bool(true)),
                    "false" => Ok(JsonValue::Bool(false)),
                    token if valid_json_number(token) => Ok(JsonValue::Number(token.into())),
                    _ => Err(self.err()),
                }
            }
        }
    }
}

fn valid_json_number(token: &str) -> bool {
    let token = token.strip_prefix('-').unwrap_or(token);
    let (mantissa, exponent) = token
        .split_once(['e', 'E'])
        .map_or((token, None), |(head, tail)| (head, Some(tail)));
    let (integer, fraction) = mantissa
        .split_once('.')
        .map_or((mantissa, None), |(head, tail)| (head, Some(tail)));
    let digits = |value: &str| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
    digits(integer)
        && (integer == "0" || !integer.starts_with('0'))
        && fraction.is_none_or(digits)
        && exponent.is_none_or(|value| digits(value.strip_prefix(['-', '+']).unwrap_or(value)))
}

#[derive(Clone, Debug, PartialEq)]
pub enum NbtTag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    ByteArray(Vec<i8>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
    List(Vec<NbtTag>),
    Compound(BTreeMap<String, NbtTag>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum NbtConfig {
    String(String),
    List(Vec<NbtConfig>),
    Map(BTreeMap<String, NbtConfig>),
}

pub struct CraftNBTTagConfigSerializer;

impl CraftNBTTagConfigSerializer {
    pub fn serialize(tag: &NbtTag) -> String {
        let mut result = String::new();
        write_tag(&mut result, tag);
        result
    }
    pub fn deserialize(config: &NbtConfig) -> Result<NbtTag, ParseError> {
        if let NbtConfig::String(value) = config {
            let mut cursor = Cursor::new(value);
            let tag = cursor.tag(0)?;
            cursor.finish()?;
            if !matches!(tag, NbtTag::Compound(_)) {
                return Err(cursor.err());
            }
            Ok(tag)
        } else {
            legacy_tag(config, 0)
        }
    }
}

fn write_tag(out: &mut String, tag: &NbtTag) {
    macro_rules! array {
        ($values:expr, $prefix:literal, $suffix:literal) => {{
            out.push_str($prefix);
            for (index, value) in $values.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                let _ = write!(out, "{}{}", value, $suffix);
            }
            out.push(']');
            return;
        }};
    }
    let _ = match tag {
        NbtTag::Byte(value) => write!(out, "{value}b"),
        NbtTag::Short(value) => write!(out, "{value}s"),
        NbtTag::Int(value) => write!(out, "{value}"),
        NbtTag::Long(value) => write!(out, "{value}L"),
        NbtTag::Float(value) => write!(out, "{value}f"),
        NbtTag::Double(value) => write!(out, "{value}d"),
        NbtTag::ByteArray(values) => array!(values, "[B;", "B"),
        NbtTag::IntArray(values) => array!(values, "[I;", ""),
        NbtTag::LongArray(values) => array!(values, "[L;", "L"),
        NbtTag::String(value) => {
            quoted(out, value);
            Ok(())
        }
        NbtTag::List(values) => {
            out.push('[');
            for (index, value) in values.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                write_tag(out, value);
            }
            out.push(']');
            Ok(())
        }
        NbtTag::Compound(values) => {
            out.push('{');
            for (index, (key, value)) in values.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                if !key.is_empty() && key.chars().all(bare_tag_char) {
                    out.push_str(key);
                } else {
                    quoted(out, key);
                }
                out.push(':');
                write_tag(out, value);
            }
            out.push('}');
            Ok(())
        }
    };
}

fn bare_tag_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || "_-.+".contains(ch)
}

fn parse_atom(value: &str) -> NbtTag {
    if value.eq_ignore_ascii_case("true") {
        return NbtTag::Byte(1);
    }
    if value.eq_ignore_ascii_case("false") {
        return NbtTag::Byte(0);
    }
    if let Ok(int) = value.parse::<i32>() {
        return NbtTag::Int(int);
    }
    if let Some(last) = value.chars().last() {
        let number = &value[..value.len() - last.len_utf8()];
        macro_rules! tag {
            ($variant:ident) => {
                if let Ok(number) = number.parse() {
                    return NbtTag::$variant(number);
                }
            };
        }
        match last.to_ascii_lowercase() {
            'b' => {
                tag!(Byte);
            }
            's' => {
                tag!(Short);
            }
            'i' => {
                tag!(Int);
            }
            'l' => {
                tag!(Long);
            }
            'f' => {
                tag!(Float);
            }
            'd' => {
                tag!(Double);
            }
            _ => {}
        }
    }
    if (value.contains('.') || value.contains(['e', 'E']))
        && let Ok(value) = value.parse::<f64>()
    {
        return NbtTag::Double(value);
    }
    NbtTag::String(value.into())
}

impl Cursor<'_> {
    fn tag(&mut self, depth: usize) -> Result<NbtTag, ParseError> {
        if depth > 128 {
            return Err(self.err());
        }
        self.ws();
        match self.peek() {
            Some('\'' | '"') => Ok(NbtTag::String(self.string(false)?)),
            Some('{') => {
                self.read();
                let entries = self.collection('}', true, |cursor| {
                    cursor.ws();
                    let key = if matches!(cursor.peek(), Some('\'' | '"')) {
                        cursor.string(false)?
                    } else {
                        cursor.token(bare_tag_char).into()
                    };
                    if key.is_empty() {
                        return Err(cursor.err());
                    }
                    cursor.require(':')?;
                    Ok((key, cursor.tag(depth + 1)?))
                })?;
                Ok(NbtTag::Compound(entries.into_iter().collect()))
            }
            Some('[') => {
                self.read();
                self.ws();
                let bytes = self.tail().as_bytes();
                if let [kind @ (b'B' | b'I' | b'L'), b';', ..] = bytes {
                    let kind = *kind;
                    self.offset += 2;
                    let values = self.collection(']', true, |cursor| cursor.tag(depth + 1))?;
                    macro_rules! array {
                        ($variant:ident, $kind:ident) => {
                            values
                                .into_iter()
                                .map(|tag| {
                                    if let NbtTag::$kind(value) = tag {
                                        Ok(value)
                                    } else {
                                        Err(self.err())
                                    }
                                })
                                .collect::<Result<Vec<_>, _>>()
                                .map(NbtTag::$variant)
                        };
                    }
                    return match kind {
                        b'B' => array!(ByteArray, Byte),
                        b'I' => array!(IntArray, Int),
                        _ => array!(LongArray, Long),
                    };
                }
                Ok(NbtTag::List(
                    self.collection(']', true, |cursor| cursor.tag(depth + 1))?,
                ))
            }
            _ => {
                let token = self.token(bare_tag_char);
                if token.is_empty() {
                    return Err(self.err());
                }
                Ok(parse_atom(token))
            }
        }
    }
}

fn legacy_tag(config: &NbtConfig, depth: usize) -> Result<NbtTag, ParseError> {
    if depth > 128 {
        return Err(ParseError { offset: 0 });
    }
    match config {
        NbtConfig::Map(map) => map
            .iter()
            .map(|(key, value)| Ok((key.clone(), legacy_tag(value, depth + 1)?)))
            .collect::<Result<BTreeMap<_, _>, _>>()
            .map(NbtTag::Compound),
        NbtConfig::List(list) => list
            .iter()
            .map(|value| legacy_tag(value, depth + 1))
            .collect::<Result<Vec<_>, _>>()
            .map(NbtTag::List),
        NbtConfig::String(value) => {
            let mut cursor = Cursor::new(value);
            let tag = cursor.tag(0)?;
            match tag {
                NbtTag::Int(int) if !value.ends_with(['i', 'I']) => {
                    Ok(NbtTag::String(int.to_string()))
                }
                NbtTag::Double(double) if !value.ends_with(['d', 'D']) => {
                    Ok(NbtTag::String(double.to_string()))
                }
                NbtTag::String(_) => Ok(NbtTag::String(value.clone())),
                tag => Ok(tag),
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Versioning {
    pub bukkit_version: String,
    pub api_version: String,
}

impl Versioning {
    pub fn from_resource(resource: Option<&str>, minecraft_version: &str) -> Self {
        let object = resource
            .and_then(|value| JsonHelper::parse(value).ok())
            .and_then(|value| {
                if let JsonValue::Object(value) = value {
                    Some(value)
                } else {
                    None
                }
            });
        let field = |key| {
            object
                .as_ref()
                .and_then(|object| JsonHelper::string(object, key))
        };
        Self {
            bukkit_version: field("version").unwrap_or_else(|| "Unknown-Version".into()),
            api_version: field("currentApiVersion").unwrap_or_else(|| minecraft_version.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modern_snbt_compound_and_legacy_scalar_formats() {
        let raw = NbtConfig::String(
            r#"{name:"ordered",count:1,coords:[I;1,2,-3],alive:true,list:[1b,2L]}"#.into(),
        );
        let tag = CraftNBTTagConfigSerializer::deserialize(&raw).unwrap();
        let text = CraftNBTTagConfigSerializer::serialize(&tag);
        assert_eq!(
            CraftNBTTagConfigSerializer::deserialize(&NbtConfig::String(text)),
            Ok(tag)
        );
        assert!(
            CraftNBTTagConfigSerializer::deserialize(&NbtConfig::String("[I;1]".into())).is_err()
        );
        let legacy = NbtConfig::Map(BTreeMap::from([
            ("plain".into(), NbtConfig::String("1".into())),
            ("typed".into(), NbtConfig::String("1i".into())),
        ]));
        assert_eq!(
            CraftNBTTagConfigSerializer::deserialize(&legacy),
            Ok(NbtTag::Compound(BTreeMap::from([
                ("plain".into(), NbtTag::String("1".into())),
                ("typed".into(), NbtTag::Int(1))
            ])))
        );
    }

    #[test]
    fn json_objects_and_fallback_versioning() {
        assert_eq!(
            JsonHelper::parse(r#""\uD83E\uDD80""#),
            Ok(JsonValue::String("🦀".into()))
        );
        assert!(JsonHelper::parse("01").is_err());
        let version = Versioning::from_resource(
            Some(r#"{"version":"26.3.local-SNAPSHOT","currentApiVersion":"26.3"}"#),
            "",
        );
        assert_eq!(version.api_version, "26.3");
        assert_eq!(
            Versioning::from_resource(None, "26.3").bukkit_version,
            "Unknown-Version"
        );
    }
}
