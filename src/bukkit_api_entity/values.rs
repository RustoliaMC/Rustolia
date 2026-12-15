//! Value types from the entity package and its public signatures.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamespacedKey(Cow<'static, str>);

impl NamespacedKey {
    pub fn parse(key: &str) -> Option<Self> {
        let (namespace, path) = key.split_once(':').unwrap_or(("minecraft", key));
        let namespace = if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        };
        let common = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c);
        if path.is_empty()
            || !namespace.bytes().all(common)
            || !path.bytes().all(|c| common(c) || c == b'/')
            || namespace.len() + path.len() + 1 > i16::MAX as usize
        {
            return None;
        }
        Some(Self(Cow::Owned(format!("{namespace}:{path}"))))
    }

    const fn builtin(key: &'static str) -> Self {
        Self(Cow::Borrowed(key))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn path(&self) -> &str {
        self.0
            .split_once(':')
            .map_or(self.as_str(), |(_, path)| path)
    }
}

impl fmt::Display for NamespacedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidKey;

impl fmt::Display for InvalidKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid namespaced key")
    }
}

impl std::error::Error for InvalidKey {}

impl FromStr for NamespacedKey {
    type Err = InvalidKey;

    fn from_str(key: &str) -> Result<Self, Self::Err> {
        Self::parse(key).ok_or(InvalidKey)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Uuid(pub u128);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vector {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Location {
    pub world: Option<super::foreign::World>,
    pub position: Vector,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DisplayBrightness {
    block_light: u8,
    sky_light: u8,
}

impl DisplayBrightness {
    pub fn new(block_light: i32, sky_light: i32) -> Option<Self> {
        if (0..=15).contains(&block_light) && (0..=15).contains(&sky_light) {
            Some(Self {
                block_light: block_light as u8,
                sky_light: sky_light as u8,
            })
        } else {
            None
        }
    }

    pub const fn block_light(self) -> u8 {
        self.block_light
    }
    pub const fn sky_light(self) -> u8 {
        self.sky_light
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CopperGolemOxidizing {
    Waxed,
    Unset,
    AtTime(CopperGolemOxidationTime),
}

/// A nonnegative absolute game time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CopperGolemOxidationTime(i64);

impl CopperGolemOxidizing {
    pub const fn at_time(time: i64) -> Option<Self> {
        if time >= 0 {
            Some(Self::AtTime(CopperGolemOxidationTime(time)))
        } else {
            None
        }
    }
}

impl CopperGolemOxidationTime {
    pub const fn time(self) -> i64 {
        self.0
    }
}

/// Declares a closed Java enum with checked lookups and original declaration order.
macro_rules! java_enum {
    ($name:ident { $($variant:ident => $java:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $java),+ }
            }
            pub fn from_name(name: &str) -> Option<Self> {
                match name { $($java => Some(Self::$variant),)+ _ => None }
            }
            pub const fn ordinal(self) -> usize { self as usize }
            pub fn from_ordinal(ordinal: usize) -> Option<Self> { Self::ALL.get(ordinal).copied() }
        }
    };
}

/// Declares an open, registry-backed type and its built-in constants.
macro_rules! registry_type {
    ($name:ident { $($variant:ident => $key:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(NamespacedKey);

        impl $name {
            $(pub const $variant: Self = Self(NamespacedKey::builtin(concat!("minecraft:", $key)));)+
            pub const BUILT_INS: &'static [Self] = &[$(Self::$variant),+];
            pub const fn key(&self) -> &NamespacedKey { &self.0 }
            /// Wraps a key resolved by the host registry.
            pub const fn from_key(key: NamespacedKey) -> Self { Self(key) }
        }
    };
}

include!("value_catalog.rs");

pub type CopperGolemWeatherState = WeatheringCopperState;

impl PandaGene {
    pub const fn is_recessive(self) -> bool {
        matches!(self, Self::Brown | Self::Weak)
    }
}

impl OcelotType {
    pub fn from_id(id: i32) -> Option<Self> {
        usize::try_from(id).ok().and_then(Self::from_ordinal)
    }

    pub const fn legacy_id(self) -> i32 {
        self as i32
    }
}

impl BoatType {
    pub const fn material_key(self) -> &'static str {
        match self {
            Self::Oak => "minecraft:oak_planks",
            Self::Spruce => "minecraft:spruce_planks",
            Self::Birch => "minecraft:birch_planks",
            Self::Jungle => "minecraft:jungle_planks",
            Self::Acacia => "minecraft:acacia_planks",
            Self::Cherry => "minecraft:cherry_planks",
            Self::DarkOak => "minecraft:dark_oak_planks",
            Self::Mangrove => "minecraft:mangrove_planks",
            Self::Bamboo => "minecraft:bamboo_planks",
        }
    }
}

impl VillagerProfession {
    pub fn translation_key(&self) -> String {
        format!("entity.minecraft.villager.{}", self.key().path())
    }
}

macro_rules! registry_compatibility {
    ($type:ident, $java:literal) => {
        impl $type {
            /// Looks up the name using the host's current registry.
            pub fn value_of(
                backend: &mut dyn super::EntityBackend,
                name: &str,
            ) -> super::Result<Option<Self>> {
                let key = name.to_ascii_lowercase();
                if NamespacedKey::parse(&key).is_none() {
                    return Ok(None);
                }
                super::handle::invoke(
                    backend,
                    None,
                    super::Operation::new($java, "valueOf", &["String"]),
                    &[&key],
                )
            }

            /// Returns entries in the host's current registry order.
            pub fn values(backend: &mut dyn super::EntityBackend) -> super::Result<Vec<Self>> {
                super::handle::invoke(
                    backend,
                    None,
                    super::Operation::new($java, "values", &[]),
                    &[],
                )
            }
        }
    };
}

registry_compatibility!(CatType, "org.bukkit.entity.Cat.Type");
registry_compatibility!(FrogVariant, "org.bukkit.entity.Frog.Variant");
registry_compatibility!(VillagerType, "org.bukkit.entity.Villager.Type");
registry_compatibility!(VillagerProfession, "org.bukkit.entity.Villager.Profession");
