//! Configured feature placement and per-level feature accounting.
//!
//! Tree feature codecs are registered by their feature-size, foliage, root, decorator and trunk IDs.

use super::{block_codec, default_block, state_providers::ProviderHolder};
use crate::{
    components::predicates::HolderSet,
    phys::{BlockPos, Direction},
    random::RandomSource,
    registry::BlockState,
    worldgen_placement::{Heightmap, PlacementWorld},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

pub mod featuresize {
    //! Feature-size codec identifiers.
    pub use super::super::registries::FeatureSizeType;
}

pub mod foliageplacers {
    //! Foliage placer codec identifiers.
    pub use super::super::registries::FoliagePlacerType;
}

pub mod rootplacers {
    //! Root placer codec identifiers and mangrove root placement configuration.
    pub use super::{super::registries::RootPlacerType, MangroveRootPlacement};
}

pub mod treedecorators {
    //! Tree decorator codec identifiers.
    pub use super::super::registries::TreeDecoratorType;
}

pub mod trunkplacers {
    //! Trunk placer codec identifiers.
    pub use super::super::registries::TrunkPlacerType;
}

pub trait FeatureWorld: PlacementWorld {
    fn current_state(&self, pos: BlockPos) -> BlockState;

    fn default_state(&self, id: &str) -> BlockState {
        default_block(id)
    }

    fn collision_shape_empty(&self, pos: BlockPos) -> bool;
    fn set_block(&mut self, pos: BlockPos, state: BlockState, update_flags: u32);

    /// Runs only when the chest has a randomizable container block entity.
    fn set_loot_table(&mut self, pos: BlockPos, table: &str, seed: impl FnOnce() -> i64);
}

pub const UPDATE_CLIENTS: u32 = 2;

pub trait ReplacementRule {
    fn test(&self, state: &BlockState, pos: BlockPos, random: &mut impl RandomSource) -> bool;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockReplacement<T> {
    pub target: T,
    #[serde(with = "block_codec")]
    pub state: BlockState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplaceBlockFeature<T> {
    pub targets: Vec<BlockReplacement<T>>,
}

impl<T: ReplacementRule> ReplaceBlockFeature<T> {
    pub fn place(
        &self,
        world: &mut impl FeatureWorld,
        random: &mut impl RandomSource,
        origin: BlockPos,
    ) -> bool {
        for replacement in &self.targets {
            if replacement
                .target
                .test(&world.current_state(origin), origin, random)
            {
                world.set_block(origin, replacement.state.clone(), UPDATE_CLIENTS);
                break;
            }
        }
        true
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoOpFeature {}

impl NoOpFeature {
    pub fn place(&self) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BonusChestFeature {}

impl BonusChestFeature {
    pub const LOOT_TABLE: &'static str = "minecraft:chests/spawn_bonus_chest";

    pub fn place(
        &self,
        world: &mut impl FeatureWorld,
        random: &mut impl RandomSource,
        origin: BlockPos,
    ) -> bool {
        fn shuffled_axis(block: i32, random: &mut impl RandomSource) -> [i32; 16] {
            let mut positions = std::array::from_fn(|index| (block & !15) | index as i32);
            for size in (2..=16).rev() {
                positions.swap(size - 1, random.next_bounded(size as i32) as usize);
            }
            positions
        }
        let xs = shuffled_axis(origin[0], random);
        let zs = shuffled_axis(origin[2], random);
        for x in xs {
            for z in zs {
                let y = world.heightmap(Heightmap::MotionBlockingNoLeaves, x, z);
                let chest = [x, y, z];
                if world.block_at(chest).air || world.collision_shape_empty(chest) {
                    world.set_block(
                        chest,
                        world.default_state("minecraft:chest"),
                        UPDATE_CLIENTS,
                    );
                    world.set_loot_table(chest, Self::LOOT_TABLE, || random.next_long());
                    let torch = world.default_state("minecraft:torch");
                    for direction in [
                        Direction::North,
                        Direction::East,
                        Direction::South,
                        Direction::West,
                    ] {
                        let [dx, _, dz] = direction.step();
                        let torch_pos = [x + dx, y, z + dz];
                        if world.would_survive(&torch, torch_pos) {
                            world.set_block(torch_pos, torch.clone(), UPDATE_CLIENTS);
                        }
                    }
                    return true;
                }
            }
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "MangroveFields")]
pub struct MangroveRootPlacement {
    #[serde(with = "holder_set_codec")]
    pub can_grow_through: HolderSet,
    #[serde(with = "holder_set_codec")]
    pub muddy_roots_in: HolderSet,
    pub muddy_roots_provider: ProviderHolder,
    pub max_root_width: i32,
    pub max_root_length: i32,
    pub random_skew_chance: f32,
}

#[derive(Deserialize)]
struct MangroveFields {
    #[serde(with = "holder_set_codec")]
    can_grow_through: HolderSet,
    #[serde(with = "holder_set_codec")]
    muddy_roots_in: HolderSet,
    muddy_roots_provider: ProviderHolder,
    max_root_width: i32,
    max_root_length: i32,
    random_skew_chance: f32,
}

impl TryFrom<MangroveFields> for MangroveRootPlacement {
    type Error = &'static str;

    fn try_from(f: MangroveFields) -> Result<Self, Self::Error> {
        if !(1..=12).contains(&f.max_root_width)
            || !(1..=64).contains(&f.max_root_length)
            || !(0.0..=1.0).contains(&f.random_skew_chance)
        {
            return Err("mangrove root placement outside codec bounds");
        }
        Ok(Self {
            can_grow_through: f.can_grow_through,
            muddy_roots_in: f.muddy_roots_in,
            muddy_roots_provider: f.muddy_roots_provider,
            max_root_width: f.max_root_width,
            max_root_length: f.max_root_length,
            random_skew_chance: f.random_skew_chance,
        })
    }
}

pub(super) mod holder_set_codec {
    use super::*;

    pub fn serialize<S: Serializer>(value: &HolderSet, s: S) -> Result<S::Ok, S::Error> {
        match value {
            HolderSet::Direct(ids) if ids.len() == 1 => ids[0].serialize(s),
            HolderSet::Direct(ids) => ids.serialize(s),
            HolderSet::Tag(tag) => format!("#{tag}").serialize(s),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<HolderSet, D::Error> {
        HolderSet::from_json(&serde_json::Value::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// One handle per live level. Clones share the same counters.
#[derive(Clone, Debug)]
pub struct FeatureLevel {
    pub dimension: String,
    identity: Arc<()>,
}

impl FeatureLevel {
    pub fn new(dimension: impl Into<String>) -> Self {
        Self {
            dimension: dimension.into(),
            identity: Arc::new(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FeatureData<F, P = F> {
    pub feature: F,
    pub top_feature: Option<P>,
}

#[derive(Debug, Clone)]
pub struct FeatureCounts<F, P = F> {
    pub chunks: i32,
    pub features: HashMap<FeatureData<F, P>, i32>,
}

impl<F, P> FeatureCounts<F, P> {
    pub fn per_chunk(&self, count: i32) -> f64 {
        f64::from(count) / f64::from(self.chunks)
    }
}

struct Tracked<F, P> {
    level: Weak<()>,
    dimension: String,
    last_access: Instant,
    counts: FeatureCounts<F, P>,
}

pub struct FeatureCountTracker<F, P = F> {
    levels: Mutex<HashMap<usize, Tracked<F, P>>>,
}

impl<F, P> Default for FeatureCountTracker<F, P> {
    fn default() -> Self {
        Self {
            levels: Mutex::default(),
        }
    }
}

impl<F, P> FeatureCountTracker<F, P>
where
    F: Eq + std::hash::Hash + Clone,
    P: Eq + std::hash::Hash + Clone,
{
    pub const EXPIRY: Duration = Duration::from_secs(5 * 60);

    fn prune(levels: &mut HashMap<usize, Tracked<F, P>>, now: Instant) {
        levels.retain(|_, tracked| {
            tracked.level.strong_count() != 0 && now - tracked.last_access < Self::EXPIRY
        });
    }

    fn update(&self, level: &FeatureLevel, f: impl FnOnce(&mut FeatureCounts<F, P>)) {
        let mut levels = self.levels.lock().unwrap();
        let now = Instant::now();
        Self::prune(&mut levels, now);
        let record = levels
            .entry(Arc::as_ptr(&level.identity) as usize)
            .or_insert_with(|| Tracked {
                level: Arc::downgrade(&level.identity),
                dimension: level.dimension.clone(),
                last_access: now,
                counts: FeatureCounts {
                    chunks: 0,
                    features: HashMap::new(),
                },
            });
        record.last_access = now;
        f(&mut record.counts);
    }

    pub fn chunk_decorated(&self, level: &FeatureLevel) {
        self.update(level, |counts| {
            counts.chunks = counts.chunks.wrapping_add(1)
        });
    }

    pub fn feature_placed(&self, level: &FeatureLevel, feature: F, top_feature: Option<P>) {
        self.update(level, |counts| {
            let count = counts
                .features
                .entry(FeatureData {
                    feature,
                    top_feature,
                })
                .or_default();
            *count = count.wrapping_add(1);
        });
    }

    pub fn clear_counts(&self) {
        self.levels.lock().unwrap().clear();
    }

    pub fn counts(&self) -> Vec<(String, FeatureCounts<F, P>)> {
        let mut levels = self.levels.lock().unwrap();
        Self::prune(&mut levels, Instant::now());
        levels
            .values()
            .map(|tracked| (tracked.dimension.clone(), tracked.counts.clone()))
            .collect()
    }
}
