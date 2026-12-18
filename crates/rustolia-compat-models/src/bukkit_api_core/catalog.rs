use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

use super::{Color, Keyed, NamespacedKey};

#[derive(Clone, Debug)]
pub struct Registry<T> {
    entries: BTreeMap<NamespacedKey, T>,
    tags: BTreeMap<NamespacedKey, BTreeSet<NamespacedKey>>,
}

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            tags: BTreeMap::new(),
        }
    }
}

impl<T> Registry<T> {
    pub fn get(&self, key: &NamespacedKey) -> Option<&T> {
        self.entries.get(key)
    }
    pub fn keys(&self) -> impl Iterator<Item = &NamespacedKey> {
        self.entries.keys()
    }
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.entries.values()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn set_tag(
        &mut self,
        key: NamespacedKey,
        entries: impl IntoIterator<Item = NamespacedKey>,
    ) {
        self.tags.insert(key, entries.into_iter().collect());
    }

    pub fn has_tag(&self, key: &NamespacedKey) -> bool {
        self.tags.contains_key(key)
    }

    pub fn tag_values(&self, key: &NamespacedKey) -> Option<impl Iterator<Item = &T>> {
        Some(
            self.tags
                .get(key)?
                .iter()
                .filter_map(|member| self.get(member)),
        )
    }

    pub fn match_name(&self, name: &str) -> Option<&T> {
        let name = normalize_spaces(&name.to_lowercase());
        self.get(&NamespacedKey::from_string(&name, None)?)
    }
}

impl<T: Keyed> Registry<T> {
    pub fn insert(&mut self, entry: T) -> Option<T> {
        self.entries.insert(entry.key(), entry)
    }
}

#[derive(Clone, Debug)]
pub struct Tag<T> {
    pub key: NamespacedKey,
    values: BTreeSet<T>,
}

impl<T: Ord> Tag<T> {
    pub fn new(key: NamespacedKey, values: impl IntoIterator<Item = T>) -> Self {
        Self {
            key,
            values: values.into_iter().collect(),
        }
    }

    pub fn is_tagged(&self, value: &T) -> bool {
        self.values.contains(value)
    }
    pub fn values(&self) -> &BTreeSet<T> {
        &self.values
    }
}

impl<T> Keyed for Tag<T> {
    fn key(&self) -> NamespacedKey {
        self.key.clone()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GameRule<T> {
    value: &'static str,
    marker: PhantomData<fn() -> T>,
}

impl<T> GameRule<T> {
    pub const fn new(value: &'static str) -> Self {
        Self {
            value,
            marker: PhantomData,
        }
    }
    pub const fn name(self) -> &'static str {
        self.value
    }
    pub fn validated_key(self) -> Option<NamespacedKey> {
        NamespacedKey::minecraft(self.value).ok()
    }
}

pub struct GameRules;

macro_rules! game_rules {
    ($($name:ident: $kind:ty = $key:literal),* $(,)?) => {
        impl GameRules {
            $(pub const $name: GameRule<$kind> = GameRule::new($key);)*
        }
    };
}

macro_rules! keyed_catalog {
    ($name:ident { $($variant:ident => $key:literal),* $(,)? }) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum $name { $($variant),* }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => stringify!($variant)),* }
            }
            pub const fn key_value(self) -> &'static str {
                match self { $(Self::$variant => $key),* }
            }
            pub fn by_name(name: &str) -> Option<Self> {
                match name { $(stringify!($variant) => Some(Self::$variant),)* _ => None }
            }
        }

        impl Keyed for $name {
            fn key(&self) -> NamespacedKey {
                NamespacedKey::minecraft(self.key_value()).expect("catalog contains validated keys")
            }
        }
    };
}

macro_rules! named_enum {
    ($name:ident { $($variant:ident),* $(,)? }) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum $name { $($variant),* }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => stringify!($variant)),* }
            }
            pub fn by_name(name: &str) -> Option<Self> {
                match name { $(stringify!($variant) => Some(Self::$variant),)* _ => None }
            }
            pub const fn ordinal(self) -> usize { self as usize }
        }
    };
}

macro_rules! legacy_data {
    ($($name:ident),* $(,)?) => {
        $(impl $name {
            pub const fn data(self) -> u8 { self as u8 }
            pub fn by_data(data: u8) -> Option<Self> {
                Self::ALL.get(usize::from(data)).copied()
            }
        })*
    };
}

legacy_data!(
    CoalType,
    CropState,
    Difficulty,
    GrassSpecies,
    NetherWartsState,
    SandstoneType,
    TreeSpecies
);

impl GameMode {
    pub const fn value(self) -> i32 {
        match self {
            Self::SURVIVAL => 0,
            Self::CREATIVE => 1,
            Self::ADVENTURE => 2,
            Self::SPECTATOR => 3,
        }
    }
    pub fn by_value(value: i32) -> Option<Self> {
        Self::ALL.iter().copied().find(|mode| mode.value() == value)
    }
}

impl Material {
    pub fn is_legacy(self) -> bool {
        self.name().starts_with("LEGACY_")
    }

    pub fn match_material(name: &str, legacy: bool) -> Option<Self> {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        let name: String = normalize_spaces(&name.to_uppercase())
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        if legacy && !name.starts_with("LEGACY_") {
            return Self::by_name(&format!("LEGACY_{name}"));
        }
        Self::by_name(&name)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatisticType {
    Untyped,
    Item,
    Entity,
    Block,
}

impl Statistic {
    pub const fn kind(self) -> StatisticType {
        match self {
            Self::BREAK_ITEM | Self::CRAFT_ITEM | Self::DROP | Self::PICKUP | Self::USE_ITEM => {
                StatisticType::Item
            }
            Self::KILL_ENTITY | Self::ENTITY_KILLED_BY => StatisticType::Entity,
            Self::MINE_BLOCK => StatisticType::Block,
            _ => StatisticType::Untyped,
        }
    }

    pub const fn is_substatistic(self) -> bool {
        !matches!(self.kind(), StatisticType::Untyped)
    }
    pub const fn is_block(self) -> bool {
        matches!(self.kind(), StatisticType::Block)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DustOptions {
    pub color: Color,
    pub size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DustTransition {
    pub from: Color,
    pub to: Color,
    pub size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spell {
    pub color: Color,
    pub power: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trail {
    pub target: super::Location,
    pub color: Color,
    duration: i32,
}

impl Trail {
    pub fn new(target: super::Location, color: Color, duration: i32) -> Option<Self> {
        (duration > 0).then_some(Self {
            target,
            color,
            duration,
        })
    }
    pub const fn duration(&self) -> i32 {
        self.duration
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EffectType {
    Sound,
    Visual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TagKey {
    pub registry: &'static str,
    pub value: &'static str,
}

pub struct TagKeys;

macro_rules! tag_keys {
    ($($name:ident => ($registry:literal, $key:literal)),* $(,)?) => {
        impl TagKeys {
            $(pub const $name: TagKey = TagKey { registry: $registry, value: $key };)*
        }
    };
}

include!("catalog_data.rs");

impl MusicInstrument {
    pub const fn duration(self) -> f32 {
        7.0
    }
    pub const fn range(self) -> f32 {
        256.0
    }

    pub const fn sound(self) -> Sound {
        match self {
            Self::PONDER_GOAT_HORN => Sound::ITEM_GOAT_HORN_SOUND_0,
            Self::SING_GOAT_HORN => Sound::ITEM_GOAT_HORN_SOUND_1,
            Self::SEEK_GOAT_HORN => Sound::ITEM_GOAT_HORN_SOUND_2,
            Self::FEEL_GOAT_HORN => Sound::ITEM_GOAT_HORN_SOUND_3,
            Self::ADMIRE_GOAT_HORN => Sound::ITEM_GOAT_HORN_SOUND_4,
            Self::CALL_GOAT_HORN => Sound::ITEM_GOAT_HORN_SOUND_5,
            Self::YEARN_GOAT_HORN => Sound::ITEM_GOAT_HORN_SOUND_6,
            Self::DREAM_GOAT_HORN => Sound::ITEM_GOAT_HORN_SOUND_7,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ParticleRandomizationType {
    #[default]
    Default,
    Alternative,
    AlternativeWithSpeed,
}

impl DustOptions {
    pub fn new(color: Color, size: f32) -> Option<Self> {
        (0.01..=4.0).contains(&size).then_some(Self { color, size })
    }
}

impl DustTransition {
    pub fn new(from: Color, to: Color, size: f32) -> Option<Self> {
        DustOptions::new(from, size)?;
        Some(Self { from, to, size })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeyserBase {
    water_blocks: i32,
    pub burst_impulse: f32,
}

impl GeyserBase {
    pub fn new(water_blocks: i32, burst_impulse: f32) -> Option<Self> {
        (water_blocks > 0).then_some(Self {
            water_blocks,
            burst_impulse,
        })
    }

    pub const fn water_blocks(self) -> i32 {
        self.water_blocks
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Geyser(i32);

impl Geyser {
    pub fn new(water_blocks: i32) -> Option<Self> {
        (water_blocks > 0).then_some(Self(water_blocks))
    }
    pub const fn water_blocks(self) -> i32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StructureMapIcon {
    RedX,
    Mansion,
    Monument,
}

impl StructureType {
    pub const fn map_icon(self) -> StructureMapIcon {
        match self {
            Self::VILLAGE | Self::STRONGHOLD | Self::WOODLAND_MANSION => StructureMapIcon::Mansion,
            Self::OCEAN_RUIN | Self::OCEAN_MONUMENT => StructureMapIcon::Monument,
            _ => StructureMapIcon::RedX,
        }
    }
}

impl super::util::OldEnum for Fluid {
    fn name(&self) -> &str {
        (*self).name()
    }
    fn ordinal(&self) -> usize {
        *self as usize
    }
}

impl super::util::OldEnum for Sound {
    fn name(&self) -> &str {
        (*self).name()
    }
    fn ordinal(&self) -> usize {
        *self as usize
    }
}

fn normalize_spaces(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut in_space = false;
    for ch in text.chars() {
        let is_space = matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}');
        if !is_space {
            result.push(ch);
        } else if !in_space {
            result.push('_');
        }
        in_space = is_space;
    }
    result
}
