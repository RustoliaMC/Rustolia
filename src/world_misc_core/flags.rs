//! Feature flags are identified by a bit and the identity of their owning universe.
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, LazyLock},
};

#[derive(Clone, Debug)]
pub struct FeatureFlagUniverse(Arc<String>);
impl FeatureFlagUniverse {
    pub fn new(name: impl Into<String>) -> Self {
        Self(Arc::new(name.into()))
    }
    pub fn name(&self) -> &str {
        &self.0
    }
}
impl PartialEq for FeatureFlagUniverse {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for FeatureFlagUniverse {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureFlag {
    universe: FeatureFlagUniverse,
    mask: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlagError {
    BitOutOfRange(usize),
    UniverseMismatch,
    Duplicate(String),
}
impl FeatureFlag {
    pub fn new(universe: FeatureFlagUniverse, bit: usize) -> Result<Self, FlagError> {
        if bit >= 64 {
            return Err(FlagError::BitOutOfRange(bit));
        }
        Ok(Self {
            universe,
            mask: 1 << bit,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeatureFlagSet {
    universe: Option<FeatureFlagUniverse>,
    mask: u64,
}
impl FeatureFlagSet {
    pub const MAX_CONTAINER_SIZE: usize = 64;
    pub const EMPTY: Self = Self {
        universe: None,
        mask: 0,
    };
    pub fn of(flag: &FeatureFlag) -> Self {
        Self {
            universe: Some(flag.universe.clone()),
            mask: flag.mask,
        }
    }
    pub fn from_flags<'a>(
        flags: impl IntoIterator<Item = &'a FeatureFlag>,
    ) -> Result<Self, FlagError> {
        flags
            .into_iter()
            .try_fold(Self::EMPTY, |set, flag| set.join(&Self::of(flag)))
    }
    pub fn mask(&self) -> u64 {
        self.mask
    }
    pub fn contains(&self, flag: &FeatureFlag) -> bool {
        self.universe.as_ref() == Some(&flag.universe) && self.mask & flag.mask != 0
    }
    pub fn is_empty(&self) -> bool {
        self.mask == 0
    }
    pub fn is_subset_of(&self, other: &Self) -> bool {
        self.is_empty() || self.universe == other.universe && self.mask & !other.mask == 0
    }
    pub fn intersects(&self, other: &Self) -> bool {
        self.universe == other.universe && self.mask & other.mask != 0
    }
    pub fn join(&self, other: &Self) -> Result<Self, FlagError> {
        if self.is_empty() {
            return Ok(other.clone());
        }
        if other.is_empty() {
            return Ok(self.clone());
        }
        if self.universe != other.universe {
            return Err(FlagError::UniverseMismatch);
        }
        Ok(Self {
            universe: self.universe.clone(),
            mask: self.mask | other.mask,
        })
    }
    pub fn subtract(&self, other: &Self) -> Result<Self, FlagError> {
        if self.is_empty() || other.is_empty() {
            return Ok(self.clone());
        }
        if self.universe != other.universe {
            return Err(FlagError::UniverseMismatch);
        }
        let mask = self.mask & !other.mask;
        Ok(if mask == 0 {
            Self::EMPTY
        } else {
            Self {
                universe: self.universe.clone(),
                mask,
            }
        })
    }
}

#[derive(Debug)]
pub struct FeatureFlagRegistry {
    universe: FeatureFlagUniverse,
    names: BTreeMap<String, FeatureFlag>,
    all: FeatureFlagSet,
}
#[derive(Debug)]
pub struct FeatureFlagRegistryBuilder {
    universe: FeatureFlagUniverse,
    names: BTreeMap<String, FeatureFlag>,
}
impl FeatureFlagRegistryBuilder {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            universe: FeatureFlagUniverse::new(name),
            names: BTreeMap::new(),
        }
    }
    pub fn create(&mut self, id: impl Into<String>) -> Result<FeatureFlag, FlagError> {
        let id = id.into();
        if self.names.contains_key(&id) {
            return Err(FlagError::Duplicate(id));
        }
        let flag = FeatureFlag::new(self.universe.clone(), self.names.len())?;
        self.names.insert(id, flag.clone());
        Ok(flag)
    }
    pub fn create_vanilla(&mut self, path: &str) -> Result<FeatureFlag, FlagError> {
        self.create(format!("minecraft:{path}"))
    }
    pub fn build(self) -> FeatureFlagRegistry {
        let all = FeatureFlagSet::from_flags(self.names.values())
            .expect("builder uses a single universe");
        FeatureFlagRegistry {
            universe: self.universe,
            names: self.names,
            all,
        }
    }
}
impl FeatureFlagRegistry {
    pub fn all_flags(&self) -> &FeatureFlagSet {
        &self.all
    }
    pub fn is_subset(&self, flags: &FeatureFlagSet) -> bool {
        flags.is_subset_of(&self.all)
    }
    pub fn get(&self, name: &str) -> Option<&FeatureFlag> {
        self.names.get(name)
    }
    pub fn subset<'a>(
        &self,
        flags: impl IntoIterator<Item = &'a FeatureFlag>,
    ) -> Result<FeatureFlagSet, FlagError> {
        flags
            .into_iter()
            .try_fold(FeatureFlagSet::EMPTY, |set, flag| {
                if flag.universe != self.universe {
                    return Err(FlagError::UniverseMismatch);
                }
                set.join(&FeatureFlagSet::of(flag))
            })
    }
    /// Returns the partial set and the unknown IDs, as the Canvas codec does on error.
    pub fn from_names<'a>(
        &self,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> (FeatureFlagSet, BTreeSet<&'a str>) {
        let mut unknown = BTreeSet::new();
        let flags = ids.into_iter().filter_map(|id| match self.get(id) {
            Some(flag) => Some(flag),
            None => {
                unknown.insert(id);
                None
            }
        });
        let set = self.subset(flags).expect("registry uses a single universe");
        (set, unknown)
    }
    pub fn to_names(&self, flags: &FeatureFlagSet) -> BTreeSet<&str> {
        self.names
            .iter()
            .filter(|(_, flag)| flags.contains(flag))
            .map(|(id, _)| id.as_str())
            .collect()
    }
    pub fn print_missing_flags(
        &self,
        allowed: &FeatureFlagSet,
        requested: &FeatureFlagSet,
    ) -> String {
        self.to_names(requested)
            .difference(&self.to_names(allowed))
            .copied()
            .collect::<Vec<_>>()
            .join(", ")
    }
}
pub const FILTERED_REGISTRIES: &[&str] = &[
    "item",
    "block",
    "entity_type",
    "game_rule",
    "menu",
    "potion",
    "mob_effect",
];
pub trait FeatureElement {
    fn required_features(&self) -> FeatureFlagSet;
    fn is_enabled(&self, enabled: &FeatureFlagSet) -> bool {
        self.required_features().is_subset_of(enabled)
    }
}
pub struct FeatureFlags;
impl FeatureFlags {
    pub fn is_experimental(flags: &FeatureFlagSet) -> bool {
        !flags.is_subset_of(&VANILLA_SET)
    }
}
pub static REGISTRY: LazyLock<FeatureFlagRegistry> = LazyLock::new(|| {
    let mut builder = FeatureFlagRegistryBuilder::new("main");
    for path in [
        "vanilla",
        "trade_rebalance",
        "redstone_experiments",
        "minecart_improvements",
    ] {
        builder
            .create_vanilla(path)
            .expect("distinct built-in names");
    }
    builder.build()
});
pub static VANILLA: LazyLock<FeatureFlag> =
    LazyLock::new(|| REGISTRY.names["minecraft:vanilla"].clone());
pub static TRADE_REBALANCE: LazyLock<FeatureFlag> =
    LazyLock::new(|| REGISTRY.names["minecraft:trade_rebalance"].clone());
pub static REDSTONE_EXPERIMENTS: LazyLock<FeatureFlag> =
    LazyLock::new(|| REGISTRY.names["minecraft:redstone_experiments"].clone());
pub static MINECART_IMPROVEMENTS: LazyLock<FeatureFlag> =
    LazyLock::new(|| REGISTRY.names["minecraft:minecart_improvements"].clone());
pub static VANILLA_SET: LazyLock<FeatureFlagSet> = LazyLock::new(|| FeatureFlagSet::of(&VANILLA));
pub use VANILLA_SET as DEFAULT_FLAGS;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canvas_masks_and_universe_identity() {
        assert_eq!(
            [
                VANILLA.mask,
                TRADE_REBALANCE.mask,
                REDSTONE_EXPERIMENTS.mask,
                MINECART_IMPROVEMENTS.mask
            ],
            [1, 2, 4, 8]
        );
        assert_eq!(REGISTRY.all_flags().mask(), 15);
        let universe = FeatureFlagUniverse::new("main");
        let high = FeatureFlag::new(universe.clone(), 63).unwrap();
        assert_eq!(FeatureFlagSet::of(&high).mask(), 1 << 63);
        assert_eq!(
            FeatureFlag::new(universe, 64),
            Err(FlagError::BitOutOfRange(64))
        );
        let foreign = FeatureFlagSet::of(&high);
        assert!(!foreign.intersects(&VANILLA_SET));
        assert!(!foreign.is_subset_of(&VANILLA_SET));
        assert_eq!(VANILLA_SET.join(&foreign), Err(FlagError::UniverseMismatch));
        assert_eq!(
            VANILLA_SET.subtract(&foreign),
            Err(FlagError::UniverseMismatch)
        );
        assert_eq!(
            VANILLA_SET.subtract(&VANILLA_SET),
            Ok(FeatureFlagSet::EMPTY)
        );
        assert_eq!(FeatureFlagSet::EMPTY.join(&foreign), Ok(foreign));
        let (partial, unknown) = REGISTRY.from_names(["minecraft:vanilla", "minecraft:missing"]);
        assert_eq!(partial, *DEFAULT_FLAGS);
        assert_eq!(unknown, BTreeSet::from(["minecraft:missing"]));
    }
}
