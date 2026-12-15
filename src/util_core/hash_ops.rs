//! Structural hashes use Guava's little-endian primitive sink encoding.

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Empty,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    /// Java strings can contain unpaired UTF-16 surrogates.
    Utf16(Vec<u16>),
    Boolean(bool),
    Bytes(Vec<u8>),
    Ints(Vec<i32>),
    Longs(Vec<i64>),
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
}

/// A borrowed encoding view. Existing NBT types can implement `HashValue`
/// and expose their buffers and children directly.
pub enum ValueRef<'a, T> {
    Empty,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(&'a str),
    Utf16(&'a [u16]),
    Boolean(bool),
    Bytes(&'a [u8]),
    Ints(&'a [i32]),
    Longs(&'a [i64]),
    List(&'a [T]),
    Map(&'a [(T, T)]),
    /// Raw NBT compound keys are UTF-16 strings and byte tags stay numeric.
    Compound(Box<dyn Iterator<Item = (&'a [u16], &'a T)> + 'a>),
}

pub trait HashValue: Sized {
    fn hash_view(&self) -> ValueRef<'_, Self>;
}

impl HashValue for Value {
    fn hash_view(&self) -> ValueRef<'_, Self> {
        match self {
            Self::Empty => ValueRef::Empty,
            Self::Byte(value) => ValueRef::Byte(*value),
            Self::Short(value) => ValueRef::Short(*value),
            Self::Int(value) => ValueRef::Int(*value),
            Self::Long(value) => ValueRef::Long(*value),
            Self::Float(value) => ValueRef::Float(*value),
            Self::Double(value) => ValueRef::Double(*value),
            Self::String(value) => ValueRef::String(value),
            Self::Utf16(value) => ValueRef::Utf16(value),
            Self::Boolean(value) => ValueRef::Boolean(*value),
            Self::Bytes(value) => ValueRef::Bytes(value),
            Self::Ints(value) => ValueRef::Ints(value),
            Self::Longs(value) => ValueRef::Longs(value),
            Self::List(value) => ValueRef::List(value),
            Self::Map(value) => ValueRef::Map(value),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct HashCode(pub u32);

impl HashCode {
    pub fn as_bytes(self) -> [u8; 4] {
        self.0.to_le_bytes()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HashError {
    DepthLimit,
    NonEmptyPrefix,
}

struct Crc32c(u32);

const TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut index = 0;
    while index < table.len() {
        let mut crc = index as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc >> 1) ^ ((0u32.wrapping_sub(crc & 1)) & 0x82f63b78);
            bit += 1;
        }
        table[index] = crc;
        index += 1;
    }
    table
};

impl Crc32c {
    fn new() -> Self {
        Self(!0)
    }
    fn put(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = TABLE[((self.0 as u8) ^ byte) as usize] ^ (self.0 >> 8);
        }
    }
    fn finish(self) -> HashCode {
        HashCode(!self.0)
    }
}

pub fn crc32c(bytes: &[u8]) -> HashCode {
    let mut crc = Crc32c::new();
    crc.put(bytes);
    crc.finish()
}

pub struct HashOps;

impl HashOps {
    pub const MAX_DEPTH: usize = 512;
    pub fn empty() -> HashCode {
        crc32c(&[1])
    }
    pub fn hash(value: &impl HashValue) -> Result<HashCode, HashError> {
        Self::at_depth(value, Self::MAX_DEPTH)
    }

    fn at_depth(value: &impl HashValue, remaining: usize) -> Result<HashCode, HashError> {
        let mut crc = Crc32c::new();
        macro_rules! tagged {
            ($tag:expr, $bytes:expr) => {{
                crc.put(&[$tag]);
                crc.put($bytes);
            }};
        }
        match value.hash_view() {
            ValueRef::Empty => crc.put(&[1]),
            ValueRef::Byte(v) => crc.put(&[6, v as u8]),
            ValueRef::Short(v) => tagged!(7, &v.to_le_bytes()),
            ValueRef::Int(v) => tagged!(8, &v.to_le_bytes()),
            ValueRef::Long(v) => tagged!(9, &v.to_le_bytes()),
            ValueRef::Float(v) => tagged!(10, &v.to_bits().to_le_bytes()),
            ValueRef::Double(v) => tagged!(11, &v.to_bits().to_le_bytes()),
            ValueRef::String(v) => return Ok(Self::string(v.encode_utf16())),
            ValueRef::Utf16(v) => return Ok(Self::string(v.iter().copied())),
            ValueRef::Boolean(v) => crc.put(&[13, u8::from(v)]),
            ValueRef::Bytes(v) => {
                tagged!(14, v);
                crc.put(&[15]);
            }
            ValueRef::Ints(v) => {
                crc.put(&[16]);
                for n in v {
                    crc.put(&n.to_le_bytes());
                }
                crc.put(&[17]);
            }
            ValueRef::Longs(v) => {
                crc.put(&[18]);
                for n in v {
                    crc.put(&n.to_le_bytes());
                }
                crc.put(&[19]);
            }
            ValueRef::List(v) => {
                let depth = remaining.checked_sub(1).ok_or(HashError::DepthLimit)?;
                crc.put(&[4]);
                for entry in v {
                    crc.put(&Self::at_depth(entry, depth)?.as_bytes());
                }
                crc.put(&[5]);
            }
            ValueRef::Map(v) => {
                let depth = remaining.checked_sub(1).ok_or(HashError::DepthLimit)?;
                let entries = v
                    .iter()
                    .map(|(key, value)| {
                        Ok((Self::at_depth(key, depth)?, Self::at_depth(value, depth)?))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(Self::map(entries));
            }
            ValueRef::Compound(v) => {
                let depth = remaining.checked_sub(1).ok_or(HashError::DepthLimit)?;
                let entries = v
                    .map(|(key, value)| {
                        Ok((
                            Self::string(key.iter().copied()),
                            Self::at_depth(value, depth)?,
                        ))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(Self::map(entries));
            }
        }
        Ok(crc.finish())
    }

    pub fn string(units: impl Iterator<Item = u16> + Clone) -> HashCode {
        let mut crc = Crc32c::new();
        crc.put(&[12]);
        crc.put(&(units.clone().count() as u32).to_le_bytes());
        for unit in units {
            crc.put(&unit.to_le_bytes());
        }
        crc.finish()
    }

    pub fn list(entries: impl IntoIterator<Item = HashCode>) -> HashCode {
        let mut crc = Crc32c::new();
        crc.put(&[4]);
        for entry in entries {
            crc.put(&entry.as_bytes());
        }
        crc.put(&[5]);
        crc.finish()
    }

    pub fn map(mut entries: Vec<(HashCode, HashCode)>) -> HashCode {
        entries.sort_unstable();
        let mut crc = Crc32c::new();
        crc.put(&[2]);
        for (key, value) in entries {
            crc.put(&key.as_bytes());
            crc.put(&value.as_bytes());
        }
        crc.put(&[3]);
        crc.finish()
    }

    pub fn merge_list(
        prefix: HashCode,
        entries: impl IntoIterator<Item = HashCode>,
    ) -> Result<HashCode, HashError> {
        (prefix == Self::empty())
            .then(|| Self::list(entries))
            .ok_or(HashError::NonEmptyPrefix)
    }

    pub fn merge_map(
        prefix: HashCode,
        entries: Vec<(HashCode, HashCode)>,
    ) -> Result<HashCode, HashError> {
        (prefix == Self::empty())
            .then(|| Self::map(entries))
            .ok_or(HashError::NonEmptyPrefix)
    }
}
