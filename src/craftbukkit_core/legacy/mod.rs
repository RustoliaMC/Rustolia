//! Bukkit's pre-flattening compatibility and JVM rewrite descriptors.

mod rewrite;
pub use rewrite::*;

use super::util::{BlockState, CraftNamespacedKey};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::str::FromStr;
use std::sync::LazyLock;

pub const DATA_VERSION: i32 = 5023;
const AIR: &str = "minecraft:air";

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum ApiVersion {
    #[default]
    None,
    Version(i32, i32, i32),
}

impl ApiVersion {
    pub const CURRENT: Self = Self::Version(26, 3, 0);
    pub const FLATTENING: Self = Self::Version(1, 13, 0);
    pub const FIELD_NAME_PARITY: Self = Self::Version(1, 20, 5);
}

impl fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("none"),
            Self::Version(major, minor, patch) => write!(f, "{major}.{minor}.{patch}"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginVersionError {
    Invalid,
    TooNew,
    RegionizedUnsupported,
    BelowMinimum,
    Downgrade,
}

impl FromStr for ApiVersion {
    type Err = PluginVersionError;
    fn from_str(input: &str) -> Result<Self, Self::Err> {
        if input.trim().is_empty() || input.eq_ignore_ascii_case("none") {
            return Ok(Self::None);
        }
        let parts: Vec<_> = input.trim_end_matches('.').split('.').collect();
        let parse = |value: &str| value.parse().map_err(|_| PluginVersionError::Invalid);
        match parts.as_slice() {
            [major, minor] => Ok(Self::Version(parse(major)?, parse(minor)?, 0)),
            [major, minor, patch] => Ok(Self::Version(parse(major)?, parse(minor)?, parse(patch)?)),
            _ => Err(PluginVersionError::Invalid),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct MaterialData {
    pub material: String,
    pub data: u8,
}

impl MaterialData {
    pub fn new(material: impl Into<String>, data: u8) -> Self {
        Self {
            material: material.into(),
            data,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LegacyError {
    UnknownMaterial,
    ModernMaterial,
    LegacyMaterial,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PluginSupport {
    pub api_version: ApiVersion,
    pub initialize_legacy_materials: bool,
    pub warn_missing_version: bool,
}

#[derive(Default)]
struct Registry {
    block: RegistryIds,
    item: RegistryIds,
    entity: RegistryIds,
    modern: HashMap<&'static str, (&'static str, usize)>,
    modern_order: Vec<&'static str>,
    block_items: HashMap<&'static str, &'static str>,
    default_states: HashMap<&'static str, &'static str>,
}

#[derive(Default)]
struct RegistryIds {
    by_name: HashMap<&'static str, u32>,
    by_id: Vec<&'static str>,
}

impl RegistryIds {
    fn add(&mut self, id: u32, name: &'static str) {
        if self.by_id.len() <= id as usize {
            self.by_id.resize(id as usize + 1, "");
        }
        self.by_name.insert(name, id);
        self.by_id[id as usize] = name;
    }

    fn id(&self, input: &str) -> Option<u32> {
        if input.contains(':') {
            self.by_name.get(input).copied()
        } else {
            self.by_name
                .get(format!("minecraft:{input}").as_str())
                .copied()
        }
    }

    fn name(&self, id: u32) -> Option<&'static str> {
        self.by_id
            .get(id as usize)
            .copied()
            .filter(|name| !name.is_empty())
    }
}

// Registry and legacy tables were exported from the pinned 26.3 server after bootstrap.
static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut registry = Registry::default();
    for row in include_str!("../data/registries.tsv").lines() {
        let fields: Vec<_> = row.split('\t').collect();
        match fields.as_slice() {
            ["block", id, name, item, default_state] => {
                registry
                    .block
                    .add(id.parse().expect("valid block ID"), name);
                registry.block_items.insert(name, item);
                registry.default_states.insert(name, default_state);
            }
            ["item", id, name] => registry.item.add(id.parse().expect("valid item ID"), name),
            ["entity", id, name] => registry
                .entity
                .add(id.parse().expect("valid entity ID"), name),
            ["modern", material, key] => {
                registry
                    .modern
                    .insert(material, (key, registry.modern_order.len()));
                registry.modern_order.push(material);
            }
            _ => unreachable!("invalid registry data"),
        }
    }
    registry
});

#[derive(Default)]
struct LegacyTables {
    ordinals: HashMap<&'static str, (u16, usize)>,
    by_id: BTreeMap<u16, &'static str>,
    order: Vec<&'static str>,
    states: HashMap<(&'static str, u8), &'static str>,
    items: HashMap<(&'static str, u8), &'static str>,
    reverse_states: HashMap<&'static str, (&'static str, u8)>,
    reverse_blocks: HashMap<&'static str, (&'static str, u8)>,
    reverse_items: HashMap<&'static str, (&'static str, u8)>,
}

static LEGACY: LazyLock<LegacyTables> = LazyLock::new(|| {
    let mut tables = LegacyTables::default();
    for row in include_str!("../data/legacy.tsv").lines() {
        let fields: Vec<_> = row.split('\t').collect();
        let data = |value: &str| value.parse::<u8>().expect("valid legacy data byte");
        match fields.as_slice() {
            ["legacy", name, id] => {
                let id = id.parse().expect("valid legacy material ID");
                tables.ordinals.insert(name, (id, tables.order.len()));
                tables.by_id.insert(id, name);
                tables.order.push(name);
            }
            ["materialToState", name, value, state] => {
                tables.states.insert((name, data(value)), state);
            }
            ["materialToItem", name, value, item] => {
                tables.items.insert((name, data(value)), item);
            }
            ["stateToMaterial", state, name, value] => {
                tables.reverse_states.insert(state, (name, data(value)));
            }
            ["blockToMaterial", block, name, value] => {
                tables.reverse_blocks.insert(block, (name, data(value)));
            }
            ["itemToMaterial", item, name, value] => {
                tables.reverse_items.insert(item, (name, data(value)));
            }
            _ => unreachable!("invalid legacy material data"),
        }
    }
    tables
});

fn parse_state(value: &str) -> BlockState {
    let (id, props) = value.split_once('[').unwrap_or((value, ""));
    let properties = props
        .trim_end_matches(']')
        .split(',')
        .filter_map(|prop| prop.split_once('='))
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    BlockState {
        id: id.into(),
        properties,
        block_entity: None,
    }
}

fn state_string(state: &BlockState) -> String {
    if state.properties.is_empty() {
        return state.id.clone();
    }
    let props = state
        .properties
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(",");
    format!("{}[{props}]", state.id)
}

fn legacy_name(name: &str) -> Option<&'static str> {
    if name.starts_with("LEGACY_") {
        LEGACY.ordinals.get_key_value(name).map(|(name, _)| *name)
    } else {
        LEGACY
            .ordinals
            .get_key_value(format!("LEGACY_{name}").as_str())
            .map(|(name, _)| *name)
    }
}

fn material_key(material: &str) -> Option<&'static str> {
    REGISTRY
        .modern
        .get(material)
        .map(|(key, _)| *key)
        .or_else(|| {
            REGISTRY
                .block
                .by_name
                .get_key_value(material)
                .or_else(|| REGISTRY.item.by_name.get_key_value(material))
                .map(|(key, _)| *key)
        })
}

pub struct CraftLegacy;

impl CraftLegacy {
    pub fn values() -> &'static [&'static str] {
        &LEGACY.order
    }
    pub fn modern_values() -> &'static [&'static str] {
        &REGISTRY.modern_order
    }
    pub fn value_of(name: &str) -> Option<&'static str> {
        legacy_name(name)
    }
    pub fn match_material(name: &str) -> Option<&'static str> {
        legacy_name(
            &name
                .strip_prefix("minecraft:")
                .unwrap_or(name)
                .to_uppercase()
                .chars()
                .map(|ch| if ch.is_whitespace() { '_' } else { ch })
                .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                .collect::<String>(),
        )
    }
    pub fn ordinal(name: &str) -> Result<usize, LegacyError> {
        if let Some((_, ordinal)) = LEGACY.ordinals.get(name) {
            Ok(*ordinal)
        } else if material_key(name).is_some() {
            Err(LegacyError::ModernMaterial)
        } else {
            Err(LegacyError::UnknownMaterial)
        }
    }
    pub fn modern_ordinal(name: &str) -> Result<usize, LegacyError> {
        if let Some((_, ordinal)) = REGISTRY.modern.get(name) {
            Ok(*ordinal)
        } else if LEGACY.ordinals.contains_key(name) {
            Err(LegacyError::LegacyMaterial)
        } else {
            Err(LegacyError::UnknownMaterial)
        }
    }
    pub fn name(name: &str) -> Result<&str, LegacyError> {
        if LEGACY.ordinals.contains_key(name) {
            Ok(name.trim_start_matches("LEGACY_"))
        } else {
            Err(LegacyError::ModernMaterial)
        }
    }
    pub fn block(data: &MaterialData) -> Result<BlockState, LegacyError> {
        let name = legacy_name(&data.material).ok_or(LegacyError::ModernMaterial)?;
        Ok(parse_state(
            LEGACY
                .states
                .get(&(name, data.data))
                .copied()
                .unwrap_or(AIR),
        ))
    }
    pub fn item(data: &MaterialData) -> Result<&'static str, LegacyError> {
        let name = legacy_name(&data.material).ok_or(LegacyError::ModernMaterial)?;
        Ok(LEGACY
            .items
            .get(&(name, data.data))
            .copied()
            .or_else(|| {
                LEGACY.states.get(&(name, data.data)).and_then(|state| {
                    REGISTRY
                        .block_items
                        .get(state.split('[').next().unwrap_or(state))
                        .copied()
                })
            })
            .unwrap_or(AIR))
    }
    pub fn from_legacy(
        data: &MaterialData,
        item_priority: bool,
    ) -> Result<&'static str, LegacyError> {
        if !data.material.starts_with("LEGACY_") {
            return material_key(&data.material).ok_or(LegacyError::UnknownMaterial);
        }
        let name = legacy_name(&data.material).ok_or(LegacyError::UnknownMaterial)?;
        let key = (name, data.data);
        let item = LEGACY.items.get(&key).copied();
        let block = LEGACY
            .states
            .get(&key)
            .map(|state| state.split('[').next().unwrap_or(state));
        Ok(if item_priority {
            item.or(block)
        } else {
            block.or(item)
        }
        .unwrap_or(AIR))
    }
    pub fn to_legacy_state(state: &BlockState) -> MaterialData {
        let (name, data) = LEGACY
            .reverse_states
            .get(state_string(state).as_str())
            .or_else(|| LEGACY.reverse_blocks.get(state.id.as_str()))
            .copied()
            .unwrap_or(("LEGACY_AIR", 0));
        MaterialData::new(name, data)
    }
    pub fn to_legacy(material: &str, item_priority: bool) -> Result<MaterialData, LegacyError> {
        if LEGACY.ordinals.contains_key(material) {
            return Ok(MaterialData::new(material, 0));
        }
        let id = material_key(material).ok_or(LegacyError::UnknownMaterial)?;
        let item = LEGACY.reverse_items.get(id);
        let block = REGISTRY
            .default_states
            .get(id)
            .and_then(|state| LEGACY.reverse_states.get(state))
            .or_else(|| LEGACY.reverse_blocks.get(id));
        let block_item = REGISTRY
            .block_items
            .get(id)
            .and_then(|item| LEGACY.reverse_items.get(item));
        let candidate = if item_priority {
            item.or(block).or(block_item)
        } else {
            block.or(block_item).or(item)
        };
        let (name, data) = candidate.copied().unwrap_or(("LEGACY_AIR", 0));
        Ok(MaterialData::new(name, data))
    }
}

pub struct CraftEvil;

impl CraftEvil {
    pub fn material(id: u16) -> Option<&'static str> {
        LEGACY.by_id.get(&id).copied()
    }
    pub fn id(material: &str) -> Result<u16, LegacyError> {
        let data = CraftLegacy::to_legacy(material, false)?;
        LEGACY
            .ordinals
            .get(data.material.as_str())
            .map(|(id, _)| *id)
            .ok_or(LegacyError::UnknownMaterial)
    }
    pub fn set_type_id_and_data(id: u16, data: u8) -> Result<BlockState, LegacyError> {
        let material = Self::material(id).ok_or(LegacyError::UnknownMaterial)?;
        CraftLegacy::block(&MaterialData::new(material, data))
    }
}

pub struct CraftMagicNumbers;

impl CraftMagicNumbers {
    pub const fn get_data_version() -> i32 {
        DATA_VERSION
    }
    pub fn block_id(key: &str) -> Option<u32> {
        REGISTRY.block.id(key)
    }
    pub fn item_id(key: &str) -> Option<u32> {
        REGISTRY.item.id(key)
    }
    pub fn entity_id(key: &str) -> Option<u32> {
        REGISTRY.entity.id(key)
    }
    pub fn block_key(id: u32) -> Option<&'static str> {
        REGISTRY.block.name(id)
    }
    pub fn item_key(id: u32) -> Option<&'static str> {
        REGISTRY.item.name(id)
    }
    pub fn entity_key(id: u32) -> Option<&'static str> {
        REGISTRY.entity.name(id)
    }
    pub fn key_for_material(material: &str) -> Option<&'static str> {
        material_key(material)
    }
    pub fn block_item(block: &str) -> Option<&'static str> {
        REGISTRY.block_items.get(block).copied().or_else(|| {
            REGISTRY
                .block_items
                .get(format!("minecraft:{block}").as_str())
                .copied()
        })
    }
    pub fn default_block_state(material: &str) -> Option<BlockState> {
        let key = if material.starts_with("LEGACY_") {
            CraftLegacy::from_legacy(&MaterialData::new(material, 0), false).ok()?
        } else {
            material_key(material)?
        };
        REGISTRY
            .default_states
            .get(key)
            .map(|state| parse_state(state))
    }
    pub fn item_for_material(material: &str) -> Option<&'static str> {
        let key = if material.starts_with("LEGACY_") {
            CraftLegacy::from_legacy(&MaterialData::new(material, 0), false).ok()?
        } else {
            material_key(material)?
        };
        REGISTRY
            .item
            .by_name
            .get_key_value(key)
            .map(|(key, _)| *key)
    }
    pub fn block_from_material_data(data: &MaterialData) -> Result<BlockState, LegacyError> {
        let legacy = CraftLegacy::to_legacy(&data.material, false)?.material;
        CraftLegacy::block(&MaterialData::new(legacy, data.data))
    }
    pub fn to_legacy_data(state: &BlockState) -> u8 {
        CraftLegacy::to_legacy_state(state).data
    }
    pub fn is_legacy(api_version: Option<&str>) -> bool {
        api_version.is_none()
    }

    pub fn check_supported(
        api_version: Option<&str>,
        minimum: ApiVersion,
        regionized: bool,
        folia_supported: bool,
        disable_old_api_support: bool,
    ) -> Result<PluginSupport, PluginVersionError> {
        let api_version = api_version.unwrap_or("none").parse()?;
        if api_version > ApiVersion::CURRENT {
            return Err(PluginVersionError::TooNew);
        }
        if regionized && !folia_supported {
            return Err(PluginVersionError::RegionizedUnsupported);
        }
        if api_version < minimum {
            return Err(PluginVersionError::BelowMinimum);
        }
        Ok(PluginSupport {
            api_version,
            initialize_legacy_materials: !disable_old_api_support
                && api_version < ApiVersion::FLATTENING,
            warn_missing_version: api_version == ApiVersion::None,
        })
    }

    pub fn material_at_version(
        name: &str,
        version: i32,
        mut fix_name: impl FnMut(bool, &CraftNamespacedKey, i32, i32) -> Option<CraftNamespacedKey>,
    ) -> Result<Option<&'static str>, PluginVersionError> {
        if version > DATA_VERSION {
            return Err(PluginVersionError::Downgrade);
        }
        if version == DATA_VERSION {
            return Ok(material_key(name));
        }
        let Ok(key) = name.to_ascii_lowercase().parse() else {
            return Ok(None);
        };
        let item = fix_name(true, &key, version, DATA_VERSION);
        let output = if item.as_ref().is_some_and(|item| item != &key) {
            item
        } else {
            fix_name(false, &key, version, DATA_VERSION).or(item)
        };
        let output = output.unwrap_or(key).to_string();
        Ok(material_key(&output))
    }
}

pub struct MaterialRerouting;

impl MaterialRerouting {
    pub fn output(
        material: &str,
        version: ApiVersion,
        item_priority: bool,
    ) -> Result<MaterialData, LegacyError> {
        if version < ApiVersion::FLATTENING {
            CraftLegacy::to_legacy(material, item_priority)
        } else {
            Ok(MaterialData::new(material, 0))
        }
    }

    pub fn input(data: &MaterialData, item_priority: bool) -> Result<&'static str, LegacyError> {
        CraftLegacy::from_legacy(data, item_priority)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_and_register_ids_match_bootstrap() {
        assert_eq!(CraftMagicNumbers::get_data_version(), 5023);
        assert_eq!(CraftMagicNumbers::block_id("stone"), Some(1));
        assert_eq!(CraftMagicNumbers::item_id("minecraft:air"), Some(0));
        assert_eq!(CraftMagicNumbers::block_key(2), Some("minecraft:granite"));
        assert!(CraftMagicNumbers::is_legacy(None));
        assert!(!CraftMagicNumbers::is_legacy(Some("none")));
        assert_eq!(
            CraftMagicNumbers::check_supported(Some("26.3"), ApiVersion::None, true, false, false),
            Err(PluginVersionError::RegionizedUnsupported)
        );
    }

    #[test]
    fn flattening_keeps_block_data_and_item_priority() {
        let wool = MaterialData::new("LEGACY_WOOL", 14);
        let state = CraftLegacy::block(&wool).unwrap();
        assert_eq!(state.id, "minecraft:red_wool");
        assert_eq!(CraftLegacy::to_legacy_state(&state), wool);
        assert_eq!(CraftLegacy::item(&wool), Ok("minecraft:red_wool"));
        assert_eq!(CraftEvil::material(35), Some("LEGACY_WOOL"));
        assert_eq!(
            CraftLegacy::item(&MaterialData::new("LEGACY_MONSTER_EGG", 0)),
            Ok("minecraft:pig_spawn_egg")
        );
        assert_eq!(
            CraftLegacy::block(&MaterialData::new("LEGACY_WOOL", 255)),
            Ok(BlockState::default())
        );
    }
}
