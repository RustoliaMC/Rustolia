use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum StringContents {
    Unicode(String),
    Unpaired(Vec<u16>),
}

/// A Java string, including isolated UTF-16 surrogates.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NbtString(StringContents);

impl NbtString {
    pub fn from_utf16(units: Vec<u16>) -> Self {
        match String::from_utf16(&units) {
            Ok(text) => text.into(),
            Err(_) => Self(StringContents::Unpaired(units)),
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match &self.0 {
            StringContents::Unicode(text) => Some(text),
            StringContents::Unpaired(_) => None,
        }
    }
    pub fn units(&self) -> impl Iterator<Item = u16> + '_ {
        let (text, raw) = match &self.0 {
            StringContents::Unicode(text) => (text.as_str(), &[][..]),
            StringContents::Unpaired(raw) => ("", raw.as_slice()),
        };
        text.encode_utf16().chain(raw.iter().copied())
    }
}

impl From<String> for NbtString {
    fn from(value: String) -> Self {
        Self(StringContents::Unicode(value))
    }
}

impl From<&str> for NbtString {
    fn from(value: &str) -> Self {
        value.to_owned().into()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Compound {
    text: BTreeMap<String, Tag>,
    raw: BTreeMap<Vec<u16>, Tag>,
}

impl Compound {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.text.len() + self.raw.len()
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.raw.is_empty()
    }
    pub fn get(&self, key: &str) -> Option<&Tag> {
        self.text.get(key)
    }
    pub fn get_key_value(&self, key: &str) -> Option<(&String, &Tag)> {
        self.text.get_key_value(key)
    }
    pub fn contains_key(&self, key: &str) -> bool {
        self.text.contains_key(key)
    }
    pub fn insert(&mut self, key: String, value: Tag) -> Option<Tag> {
        self.text.insert(key, value)
    }
    pub fn insert_nbt(&mut self, key: NbtString, value: Tag) -> Option<Tag> {
        match key.0 {
            StringContents::Unicode(key) => self.text.insert(key, value),
            StringContents::Unpaired(key) => self.raw.insert(key, value),
        }
    }
    pub fn remove(&mut self, key: &str) -> Option<Tag> {
        self.text.remove(key)
    }
    pub fn clear(&mut self) {
        self.text.clear();
        self.raw.clear();
    }
    pub fn keys(&self) -> impl ExactSizeIterator<Item = &String> {
        self.text.keys()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Tag)> {
        self.text.iter()
    }
    pub fn raw_entries(&self) -> impl Iterator<Item = (&[u16], &Tag)> {
        self.raw.iter().map(|(key, value)| (key.as_slice(), value))
    }
    pub fn get_nbt(&self, key: &NbtString) -> Option<&Tag> {
        match &key.0 {
            StringContents::Unicode(key) => self.get(key),
            StringContents::Unpaired(key) => self.raw.get(key),
        }
    }
    pub fn merge(&mut self, other: Self) {
        self.text.extend(other.text);
        self.raw.extend(other.raw);
    }
    pub fn copy_to(&self, target: &mut Self, replace: bool) {
        if replace {
            target.merge(self.clone());
        } else {
            for (key, value) in &self.text {
                target
                    .text
                    .entry(key.clone())
                    .or_insert_with(|| value.clone());
            }
            for (key, value) in &self.raw {
                target
                    .raw
                    .entry(key.clone())
                    .or_insert_with(|| value.clone());
            }
        }
    }
}

impl<const N: usize> From<[(String, Tag); N]> for Compound {
    fn from(entries: [(String, Tag); N]) -> Self {
        entries.into_iter().collect()
    }
}

impl FromIterator<(String, Tag)> for Compound {
    fn from_iter<I: IntoIterator<Item = (String, Tag)>>(entries: I) -> Self {
        Self {
            text: entries.into_iter().collect(),
            raw: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TagKind {
    Byte = 1,
    Short,
    Int,
    Long,
    Float,
    Double,
    ByteArray,
    String,
    List,
    Compound,
    IntArray,
    LongArray,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    ByteArray(Vec<u8>),
    String(NbtString),
    List(Vec<Tag>),
    Compound(Compound),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    pub fn kind(&self) -> TagKind {
        match self {
            Self::Byte(_) => TagKind::Byte,
            Self::Short(_) => TagKind::Short,
            Self::Int(_) => TagKind::Int,
            Self::Long(_) => TagKind::Long,
            Self::Float(_) => TagKind::Float,
            Self::Double(_) => TagKind::Double,
            Self::ByteArray(_) => TagKind::ByteArray,
            Self::String(_) => TagKind::String,
            Self::List(_) => TagKind::List,
            Self::Compound(_) => TagKind::Compound,
            Self::IntArray(_) => TagKind::IntArray,
            Self::LongArray(_) => TagKind::LongArray,
        }
    }

    pub fn list_kind(values: &[Self]) -> Option<TagKind> {
        let first = values.first()?.kind();
        Some(if values.iter().all(|v| v.kind() == first) {
            first
        } else {
            TagKind::Compound
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NbtError {
    Truncated,
    InvalidTag(u8),
    InvalidRoot(u8),
    Length,
    Depth,
    InvalidString,
}

const MAX_DEPTH: usize = 512;

fn write_string(out: &mut Vec<u8>, units: impl Iterator<Item = u16>) {
    let start = out.len();
    out.extend([0, 0]);
    for unit in units {
        match unit {
            1..=0x7f => out.push(unit as u8),
            0..=0x7ff => out.extend([0xc0 | (unit >> 6) as u8, 0x80 | (unit & 63) as u8]),
            _ => out.extend([
                0xe0 | (unit >> 12) as u8,
                0x80 | ((unit >> 6) & 63) as u8,
                0x80 | (unit & 63) as u8,
            ]),
        }
    }
    // NbtIo writes an empty string if Java's modified UTF limit is exceeded.
    match u16::try_from(out.len() - start - 2) {
        Ok(length) => out[start..start + 2].copy_from_slice(&length.to_be_bytes()),
        Err(_) => out.truncate(start + 2),
    }
}

fn write_len(out: &mut Vec<u8>, length: usize) -> Result<(), NbtError> {
    out.extend(
        i32::try_from(length)
            .map_err(|_| NbtError::Length)?
            .to_be_bytes(),
    );
    Ok(())
}

fn write_compound(out: &mut Vec<u8>, values: &Compound, depth: usize) -> Result<(), NbtError> {
    for (key, value) in values.iter() {
        out.push(value.kind() as u8);
        write_string(out, key.encode_utf16());
        write_value(out, value, depth + 1)?;
    }
    for (key, value) in values.raw_entries() {
        out.push(value.kind() as u8);
        write_string(out, key.iter().copied());
        write_value(out, value, depth + 1)?;
    }
    out.push(0);
    Ok(())
}

fn write_value(out: &mut Vec<u8>, tag: &Tag, depth: usize) -> Result<(), NbtError> {
    if depth > MAX_DEPTH {
        return Err(NbtError::Depth);
    }
    match tag {
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend(v.to_be_bytes()),
        Tag::Int(v) => out.extend(v.to_be_bytes()),
        Tag::Long(v) => out.extend(v.to_be_bytes()),
        Tag::Float(v) => out.extend(v.to_be_bytes()),
        Tag::Double(v) => out.extend(v.to_be_bytes()),
        Tag::ByteArray(v) => {
            write_len(out, v.len())?;
            out.extend(v);
        }
        Tag::IntArray(v) => {
            write_len(out, v.len())?;
            out.extend(v.iter().flat_map(|v| v.to_be_bytes()));
        }
        Tag::LongArray(v) => {
            write_len(out, v.len())?;
            out.extend(v.iter().flat_map(|v| v.to_be_bytes()));
        }
        Tag::String(v) => write_string(out, v.units()),
        Tag::Compound(v) => write_compound(out, v, depth)?,
        Tag::List(v) => {
            let kind = Tag::list_kind(v);
            out.push(kind.map_or(0, |kind| kind as u8));
            write_len(out, v.len())?;
            for value in v {
                let wrap = kind == Some(TagKind::Compound)
                    && !matches!(value, Tag::Compound(c) if c.len() != 1 || !c.contains_key(""));
                if wrap {
                    out.extend([value.kind() as u8, 0, 0]);
                }
                write_value(out, value, depth + 1 + usize::from(wrap))?;
                if wrap {
                    out.push(0);
                }
            }
        }
    }
    Ok(())
}

pub fn encode(root: &Compound) -> Result<Vec<u8>, NbtError> {
    let mut bytes = vec![TagKind::Compound as u8, 0, 0];
    write_compound(&mut bytes, root, 0)?;
    Ok(bytes)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], NbtError> {
        let (head, tail) = self.0.split_at_checked(count).ok_or(NbtError::Truncated)?;
        self.0 = tail;
        Ok(head)
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], NbtError> {
        self.take(N)?.try_into().map_err(|_| NbtError::Truncated)
    }

    fn length(&mut self, minimum_width: usize) -> Result<usize, NbtError> {
        let count =
            usize::try_from(i32::from_be_bytes(self.bytes()?)).map_err(|_| NbtError::Length)?;
        if count > self.0.len() / minimum_width {
            return Err(NbtError::Truncated);
        }
        Ok(count)
    }

    fn string(&mut self) -> Result<NbtString, NbtError> {
        let count = usize::from(u16::from_be_bytes(self.bytes()?));
        let mut units = Vec::with_capacity(count);
        let mut bytes = self.take(count)?.iter().copied();
        while let Some(first) = bytes.next() {
            let mut continuation = || match bytes.next() {
                Some(byte) if byte & 0xc0 == 0x80 => Ok(u16::from(byte & 63)),
                _ => Err(NbtError::InvalidString),
            };
            let unit = match first {
                0..=0x7f => u16::from(first),
                0xc0..=0xdf => u16::from(first & 31) << 6 | continuation()?,
                0xe0..=0xef => u16::from(first & 15) << 12 | continuation()? << 6 | continuation()?,
                _ => return Err(NbtError::InvalidString),
            };
            units.push(unit);
        }
        Ok(NbtString::from_utf16(units))
    }

    fn compound(&mut self, depth: usize) -> Result<Compound, NbtError> {
        let mut values = Compound::new();
        loop {
            let [id] = self.bytes()?;
            if id == 0 {
                return Ok(values);
            }
            let key = self.string()?;
            values.insert_nbt(key, self.value(id, depth + 1)?);
        }
    }

    fn list(&mut self, depth: usize) -> Result<Tag, NbtError> {
        let [kind] = self.bytes()?;
        if kind > TagKind::LongArray as u8 {
            return Err(NbtError::InvalidTag(kind));
        }
        let count = self.length(1)?;
        if kind == 0 && count != 0 {
            return Err(NbtError::InvalidTag(kind));
        }
        let mut values = Vec::new();
        for _ in 0..count {
            let mut tag = self.value(kind, depth + 1)?;
            if let Tag::Compound(entries) = &mut tag
                && entries.len() == 1
                && let Some(inner) = entries.remove("")
            {
                tag = inner;
            }
            values.push(tag);
        }
        Ok(Tag::List(values))
    }

    fn value(&mut self, id: u8, depth: usize) -> Result<Tag, NbtError> {
        if depth > MAX_DEPTH {
            return Err(NbtError::Depth);
        }
        Ok(match id {
            1 => Tag::Byte(i8::from_be_bytes(self.bytes()?)),
            2 => Tag::Short(i16::from_be_bytes(self.bytes()?)),
            3 => Tag::Int(i32::from_be_bytes(self.bytes()?)),
            4 => Tag::Long(i64::from_be_bytes(self.bytes()?)),
            5 => Tag::Float(u32::from_be_bytes(self.bytes()?)),
            6 => Tag::Double(u64::from_be_bytes(self.bytes()?)),
            7 => {
                let n = self.length(1)?;
                Tag::ByteArray(self.take(n)?.to_vec())
            }
            8 => Tag::String(self.string()?),
            9 => self.list(depth)?,
            10 => Tag::Compound(self.compound(depth)?),
            11 => {
                let n = self.length(4)?;
                Tag::IntArray(
                    (0..n)
                        .map(|_| self.bytes().map(i32::from_be_bytes))
                        .collect::<Result<_, _>>()?,
                )
            }
            12 => {
                let n = self.length(8)?;
                Tag::LongArray(
                    (0..n)
                        .map(|_| self.bytes().map(i64::from_be_bytes))
                        .collect::<Result<_, _>>()?,
                )
            }
            _ => return Err(NbtError::InvalidTag(id)),
        })
    }
}

pub fn decode(bytes: &[u8]) -> Result<Compound, NbtError> {
    let mut reader = Reader(bytes);
    let [id] = reader.bytes()?;
    if id != TagKind::Compound as u8 {
        return Err(NbtError::InvalidRoot(id));
    }
    let name_length = u16::from_be_bytes(reader.bytes()?);
    reader.take(usize::from(name_length))?;
    reader.compound(0)
}
