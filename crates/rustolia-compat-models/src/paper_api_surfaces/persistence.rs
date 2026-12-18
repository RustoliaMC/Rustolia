use super::Key;
use std::collections::BTreeMap;

pub type Compound = BTreeMap<String, Tag>;

#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List(Vec<Tag>),
    Compound(Compound),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageType {
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
    ByteArray,
    String,
    List(Box<StorageType>),
    Compound,
    IntArray,
    LongArray,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TypeMismatch,
    Depth,
    Length,
}

impl Tag {
    pub fn id(&self) -> u8 {
        match self {
            Self::Byte(_) => 1,
            Self::Short(_) => 2,
            Self::Int(_) => 3,
            Self::Long(_) => 4,
            Self::Float(_) => 5,
            Self::Double(_) => 6,
            Self::ByteArray(_) => 7,
            Self::String(_) => 8,
            Self::List(_) => 9,
            Self::Compound(_) => 10,
            Self::IntArray(_) => 11,
            Self::LongArray(_) => 12,
        }
    }

    pub fn storage_type(&self) -> Option<StorageType> {
        let mut tag = self;
        let mut layers = 0;
        let mut kind = loop {
            break match tag {
                Self::Byte(_) => StorageType::Byte,
                Self::Short(_) => StorageType::Short,
                Self::Int(_) => StorageType::Int,
                Self::Long(_) => StorageType::Long,
                Self::Float(_) => StorageType::Float,
                Self::Double(_) => StorageType::Double,
                Self::ByteArray(_) => StorageType::ByteArray,
                Self::String(_) => StorageType::String,
                Self::Compound(_) => StorageType::Compound,
                Self::IntArray(_) => StorageType::IntArray,
                Self::LongArray(_) => StorageType::LongArray,
                Self::List(list) => {
                    if raw_element_type(list) == 10 {
                        layers += 1;
                        break StorageType::Compound;
                    }
                    tag = list.first()?;
                    layers += 1;
                    continue;
                }
            };
        };
        for _ in 0..layers {
            kind = StorageType::List(Box::new(kind));
        }
        Some(kind)
    }
}

fn raw_element_type(list: &[Tag]) -> u8 {
    let Some(first) = list.first() else { return 0 };
    let id = first.id();
    if list.iter().all(|tag| tag.id() == id) {
        id
    } else {
        10
    }
}

pub trait PersistentDataType {
    type Value;
    fn decode(&self, tag: &Tag) -> Result<Self::Value, Error>;
    fn encode(&self, value: Self::Value) -> Tag;
    fn matches(&self, tag: &Tag) -> bool;
}

pub struct PersistentDataKey<T> {
    pub key: Key,
    pub data_type: T,
}

#[derive(Debug, Clone, Copy)]
pub struct PersistentDataContainerView<'a> {
    data: &'a Compound,
}

impl<'a> PersistentDataContainerView<'a> {
    pub fn new(data: &'a Compound) -> Self {
        Self { data }
    }
    pub fn as_compound(self) -> &'a Compound {
        self.data
    }
    pub fn tag(self, key: &Key) -> Option<&'a Tag> {
        self.data.get(&key.to_string())
    }
    pub fn has(self, key: &Key) -> bool {
        self.tag(key).is_some()
    }
    pub fn is_empty(self) -> bool {
        self.data.is_empty()
    }

    pub fn keys(self) -> impl Iterator<Item = Key> + 'a {
        self.data
            .keys()
            .filter_map(|key| key.contains(':').then(|| Key::parse(key).ok()).flatten())
    }

    pub fn primitive_storage_type(self, key: &Key) -> Option<StorageType> {
        self.tag(key)?.storage_type()
    }

    pub fn has_type<T: PersistentDataType>(self, key: &PersistentDataKey<T>) -> bool {
        self.tag(&key.key)
            .is_some_and(|tag| key.data_type.matches(tag))
    }

    pub fn get<T: PersistentDataType>(
        self,
        key: &PersistentDataKey<T>,
    ) -> Result<Option<T::Value>, Error> {
        self.tag(&key.key)
            .map(|tag| key.data_type.decode(tag))
            .transpose()
    }

    pub fn get_or_default<T: PersistentDataType>(
        self,
        key: &PersistentDataKey<T>,
        default: T::Value,
    ) -> Result<T::Value, Error> {
        Ok(self.get(key)?.unwrap_or(default))
    }

    pub fn copy_to(self, other: &mut Compound, replace: bool) {
        for (name, value) in self.data {
            if replace || !other.contains_key(name) {
                other.insert(name.clone(), value.clone());
            }
        }
    }

    pub fn serialize_to_bytes(self) -> Result<Vec<u8>, Error> {
        let mut bytes = vec![10, 0, 0];
        write_compound(&mut bytes, self.data, 0)?;
        Ok(bytes)
    }
}

fn write_mutf8(buffer: &mut Vec<u8>, text: &str) -> Result<(), Error> {
    let mut count = 0usize;
    for unit in text.encode_utf16() {
        count += match unit {
            1..=0x7f => 1,
            0..=0x7ff => 2,
            _ => 3,
        };
        if count > usize::from(u16::MAX) {
            // NbtIo writes an empty UTF string on overflow.
            buffer.extend(0_u16.to_be_bytes());
            return Ok(());
        }
    }
    buffer.extend((count as u16).to_be_bytes());
    for unit in text.encode_utf16() {
        match unit {
            1..=0x7f => buffer.push(unit as u8),
            0..=0x7ff => buffer.extend([0xc0 | (unit >> 6) as u8, 0x80 | (unit & 63) as u8]),
            _ => buffer.extend([
                0xe0 | (unit >> 12) as u8,
                0x80 | ((unit >> 6) & 63) as u8,
                0x80 | (unit & 63) as u8,
            ]),
        }
    }
    Ok(())
}

fn write_length(out: &mut Vec<u8>, len: usize) -> Result<(), Error> {
    out.extend(i32::try_from(len).map_err(|_| Error::Length)?.to_be_bytes());
    Ok(())
}

fn write_named(out: &mut Vec<u8>, name: &str, tag: &Tag, depth: usize) -> Result<(), Error> {
    out.push(tag.id());
    write_mutf8(out, name)?;
    write_tag(out, tag, depth)
}

fn write_compound(out: &mut Vec<u8>, tags: &Compound, depth: usize) -> Result<(), Error> {
    for (name, tag) in tags {
        write_named(out, name, tag, depth + 1)?;
    }
    out.push(0);
    Ok(())
}

fn write_tag(out: &mut Vec<u8>, tag: &Tag, depth: usize) -> Result<(), Error> {
    if depth > 512 {
        return Err(Error::Depth);
    }
    match tag {
        Tag::Byte(value) => out.extend(value.to_be_bytes()),
        Tag::Short(value) => out.extend(value.to_be_bytes()),
        Tag::Int(value) => out.extend(value.to_be_bytes()),
        Tag::Long(value) => out.extend(value.to_be_bytes()),
        Tag::Float(value) => {
            out.extend(if value.is_nan() { f32::NAN } else { *value }.to_be_bytes())
        }
        Tag::Double(value) => {
            out.extend(if value.is_nan() { f64::NAN } else { *value }.to_be_bytes())
        }
        Tag::String(value) => write_mutf8(out, value)?,
        Tag::Compound(value) => write_compound(out, value, depth)?,
        Tag::ByteArray(value) => {
            write_length(out, value.len())?;
            out.extend(value);
        }
        Tag::IntArray(value) => {
            write_length(out, value.len())?;
            out.extend(value.iter().flat_map(|v| v.to_be_bytes()));
        }
        Tag::LongArray(value) => {
            write_length(out, value.len())?;
            out.extend(value.iter().flat_map(|v| v.to_be_bytes()));
        }
        Tag::List(value) => {
            let id = raw_element_type(value);
            out.push(id);
            write_length(out, value.len())?;
            for child in value {
                if id == 10
                    && !matches!(child, Tag::Compound(tags) if !(tags.len() == 1 && tags.contains_key("")))
                {
                    write_named(out, "", child, depth + 2)?;
                    out.push(0);
                } else {
                    write_tag(out, child, depth + 1)?;
                }
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Primitive<T>(std::marker::PhantomData<fn() -> T>);

impl<T> Primitive<T> {
    pub const fn new() -> Self {
        Self(std::marker::PhantomData)
    }
}

macro_rules! primitive {
    ($value:ty, $tag:ident) => {
        impl PersistentDataType for Primitive<$value> {
            type Value = $value;

            fn matches(&self, tag: &Tag) -> bool {
                matches!(tag, Tag::$tag(_))
            }

            fn decode(&self, tag: &Tag) -> Result<Self::Value, Error> {
                match tag {
                    Tag::$tag(value) => Ok(value.clone()),
                    _ => Err(Error::TypeMismatch),
                }
            }

            fn encode(&self, value: Self::Value) -> Tag {
                Tag::$tag(value)
            }
        }
    };
}

primitive!(i8, Byte);
primitive!(i16, Short);
primitive!(i32, Int);
primitive!(i64, Long);
primitive!(f32, Float);
primitive!(f64, Double);
primitive!(Vec<u8>, ByteArray);
primitive!(String, String);
primitive!(Compound, Compound);
primitive!(Vec<i32>, IntArray);
primitive!(Vec<i64>, LongArray);

pub struct ListType<T>(pub T);

impl<T: PersistentDataType> PersistentDataType for ListType<T> {
    type Value = Vec<T::Value>;

    fn matches(&self, tag: &Tag) -> bool {
        matches!(tag, Tag::List(values) if values.iter().all(|value| self.0.matches(value)))
    }

    fn decode(&self, tag: &Tag) -> Result<Self::Value, Error> {
        match tag {
            Tag::List(values) => values.iter().map(|value| self.0.decode(value)).collect(),
            _ => Err(Error::TypeMismatch),
        }
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Tag::List(
            value
                .into_iter()
                .map(|value| self.0.encode(value))
                .collect(),
        )
    }
}

pub fn set_value<T: PersistentDataType>(
    target: &mut Compound,
    key: &PersistentDataKey<T>,
    value: T::Value,
) {
    target.insert(key.key.to_string(), key.data_type.encode(value));
}

impl<T> PersistentDataKey<T> {
    pub const fn of(key: Key, data_type: T) -> Self {
        Self { key, data_type }
    }
}
impl PersistentDataContainerView<'_> {
    pub fn size(self) -> usize {
        self.data.len()
    }
    pub fn adapter_context(self) -> PersistentDataAdapterContext {
        PersistentDataAdapterContext
    }
}
#[derive(Debug, Default, Clone, Copy)]
pub struct PersistentDataAdapterContext;
impl PersistentDataAdapterContext {
    pub fn new_persistent_data_container(self) -> Compound {
        Compound::new()
    }
}
pub trait PersistentDataViewHolder {
    fn persistent_data_container(&self) -> PersistentDataContainerView<'_>;
}
