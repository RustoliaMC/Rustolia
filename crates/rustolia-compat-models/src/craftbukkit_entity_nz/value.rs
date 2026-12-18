use super::{EntityHandle, Error};

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NamespacedKey(String);

impl NamespacedKey {
    pub fn new(key: impl Into<String>) -> Result<Self, Error> {
        let key = key.into();
        let (namespace, path) = key.split_once(':').ok_or(Error::InvalidKey)?;
        let valid = |byte: u8| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
        };
        if namespace.is_empty()
            || path.is_empty()
            || !namespace.bytes().all(valid)
            || !path.bytes().all(|byte| valid(byte) || byte == b'/')
        {
            return Err(Error::InvalidKey);
        }
        Ok(Self(key))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub type Uuid = [u8; 16];
pub type BlockPos = [i32; 3];

#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub world: Option<NamespacedKey>,
    pub position: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
}

impl Location {
    pub fn at_block(world: NamespacedKey, pos: BlockPos) -> Self {
        Self {
            world: Some(world),
            position: pos.map(f64::from),
            yaw: 0.0,
            pitch: 0.0,
        }
    }

    pub fn block_position(&self) -> Result<BlockPos, Error> {
        if !self.position.into_iter().all(f64::is_finite) {
            return Err(Error::InvalidArgument("non-finite block coordinate"));
        }
        Ok(self.position.map(|value| value.floor() as i32))
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum DyeColor {
    White,
    Orange,
    Magenta,
    LightBlue,
    Yellow,
    Lime,
    Pink,
    Gray,
    LightGray,
    Cyan,
    Purple,
    Blue,
    Brown,
    Green,
    Red,
    Black,
}

impl DyeColor {
    pub const ALL: [Self; 16] = [
        Self::White,
        Self::Orange,
        Self::Magenta,
        Self::LightBlue,
        Self::Yellow,
        Self::Lime,
        Self::Pink,
        Self::Gray,
        Self::LightGray,
        Self::Cyan,
        Self::Purple,
        Self::Blue,
        Self::Brown,
        Self::Green,
        Self::Red,
        Self::Black,
    ];

    pub const fn wool_data(self) -> u8 {
        self as u8
    }
    pub fn from_wool_data(data: u8) -> Option<Self> {
        Self::ALL.get(usize::from(data)).copied()
    }
}

/// Owned boundary values. Adapter-specific objects are tagged with their declared
/// Bukkit type and carry an owned representation chosen by the adapter.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Unit,
    WardenAnger(super::WardenAnger),
    StewEffects(Vec<super::StewEffect>),
    Null,
    Bool(bool),
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Char(char),
    String(String),
    Key(NamespacedKey),
    Uuid(Uuid),
    Entity(EntityHandle),
    Location(Location),
    BlockPos(BlockPos),
    Vector([f64; 3]),
    Color(DyeColor),
    ArgbColor(u32),
    Enum(&'static str, String),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Object {
        class: String,
        fields: Vec<(String, Value)>,
    },
}

impl Value {
    pub(crate) fn int(&self) -> Result<i32, Error> {
        match self {
            Self::Int(value) => Ok(*value),
            _ => Err(Error::InvalidResult("int")),
        }
    }
    pub(crate) fn bool(&self) -> Result<bool, Error> {
        match self {
            Self::Bool(value) => Ok(*value),
            _ => Err(Error::InvalidResult("boolean")),
        }
    }
    pub(crate) fn number(&self) -> Option<f64> {
        match *self {
            Self::Byte(value) => Some(f64::from(value)),
            Self::Short(value) => Some(f64::from(value)),
            Self::Int(value) => Some(f64::from(value)),
            Self::Long(value) => Some(value as f64),
            Self::Float(value) => Some(f64::from(value)),
            Self::Double(value) => Some(value),
            _ => None,
        }
    }
}

pub(crate) fn short_type(ty: &str) -> &str {
    ty.rsplit('.').next().unwrap_or(ty)
}
