use std::collections::BTreeSet;
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Handle(u64);

impl Handle {
    pub const fn new(id: u64) -> Self {
        Self(id)
    }
    pub const fn id(self) -> u64 {
        self.0
    }
}

pub type Uuid = [u8; 16];
/// Namespaced registry key supplied by the server.
pub type Key = String;
pub type Vector = [f64; 3];
pub type BlockPosition = [i32; 3];

/// An Adventure component captured as plain text or serialized component JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Component {
    Text(String),
    Json(String),
}

impl From<&str> for Component {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    pub world: Handle,
    pub position: Vector,
    pub yaw: f32,
    pub pitch: f32,
}

impl Location {
    pub fn block_position(self) -> BlockPosition {
        self.position.map(|coordinate| coordinate.floor() as i32)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockSnapshot {
    pub world: Handle,
    pub position: BlockPosition,
    pub block_data: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkSnapshot {
    pub world: Handle,
    pub x: i32,
    pub z: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemStack {
    pub material: Key,
    pub count: u32,
    /// Encoded item component data supplied by the server adapter.
    pub components: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EquipmentSlot {
    Hand,
    OffHand,
    Feet,
    Legs,
    Chest,
    Head,
    Body,
    Saddle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignSide {
    Front,
    Back,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerProfile {
    pub id: Option<Uuid>,
    pub name: Option<String>,
    pub properties: BTreeSet<ProfileProperty>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidField {
    pub field: &'static str,
    pub requirement: &'static str,
}

impl fmt::Display for InvalidField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} must be {}", self.field, self.requirement)
    }
}

impl std::error::Error for InvalidField {}

/// Non-negative Java integer for quantities such as damage, ticks and counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Quantity(i32);

impl Quantity {
    pub const fn get(self) -> i32 {
        self.0
    }

    pub(crate) fn saturating_decrement(self) -> Self {
        Self((self.0 - 1).max(0))
    }
}

impl TryFrom<i32> for Quantity {
    type Error = InvalidField;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        if value < 0 {
            return Err(InvalidField {
                field: "quantity",
                requirement: "non-negative",
            });
        }
        Ok(Self(value))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallDistance(f64);

impl FallDistance {
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for FallDistance {
    type Error = InvalidField;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        if !value.is_finite() || value < 0.0 {
            return Err(InvalidField {
                field: "fall distance",
                requirement: "finite and non-negative",
            });
        }
        Ok(Self(value))
    }
}

/// Paper accepts both Internet and local-domain client connections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionAddress {
    Inet(std::net::SocketAddr),
    Unix(Option<std::path::PathBuf>),
}

impl ConnectionAddress {
    pub fn ip_address(&self) -> std::net::IpAddr {
        match self {
            Self::Inet(address) => address.ip(),
            Self::Unix(_) => std::net::Ipv4Addr::LOCALHOST.into(),
        }
    }
}
