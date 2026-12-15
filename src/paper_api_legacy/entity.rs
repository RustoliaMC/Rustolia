//! Entity navigation, ray targets, villager reputation and equipment metadata.

use std::collections::BTreeMap;

use super::{Location, names::NamespacedKey};

pub trait Pathfinder {
    type Entity;
    type World;

    fn entity(&self) -> &Self::Entity;
    fn stop_pathfinding(&mut self);
    fn current_path(&self) -> Option<&PathResult<Self::World>>;
    fn find_path_to_location(
        &self,
        target: &Location<Self::World>,
        reach_range: u32,
    ) -> Option<PathResult<Self::World>>;
    fn find_path_to_entity(
        &self,
        target: &Self::Entity,
        reach_range: u32,
    ) -> Option<PathResult<Self::World>>;
    fn move_to_path(&mut self, path: PathResult<Self::World>, speed: f64) -> bool;
    fn can_open_doors(&self) -> bool;
    fn set_can_open_doors(&mut self, value: bool);
    fn can_pass_doors(&self) -> bool;
    fn set_can_pass_doors(&mut self, value: bool);
    fn can_float(&self) -> bool;
    fn set_can_float(&mut self, value: bool);

    fn has_path(&self) -> bool {
        self.current_path().is_some()
    }
    fn move_to_location(&mut self, target: &Location<Self::World>, speed: Option<f64>) -> bool {
        self.find_path_to_location(target, 0)
            .is_some_and(|path| self.move_to_path(path, speed.unwrap_or(1.)))
    }
    fn move_to_entity(&mut self, target: &Self::Entity, speed: Option<f64>) -> bool {
        self.find_path_to_entity(target, 0)
            .is_some_and(|path| self.move_to_path(path, speed.unwrap_or(1.)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PathResult<W> {
    pub points: Vec<Location<W>>,
    pub next_point_index: usize,
    pub can_reach_final_point: bool,
}

impl<W> PathResult<W> {
    pub fn next_point(&self) -> Option<&Location<W>> {
        self.points.get(self.next_point_index)
    }
    pub fn final_point(&self) -> Option<&Location<W>> {
        self.points.last()
    }
}

pub trait RangedEntity {
    type Target;
    fn ranged_attack(&mut self, target: &Self::Target, charge: f32);
    fn set_charging_attack(&mut self, raised: bool);
    fn is_hand_raised(&self) -> bool;
    fn is_charging_attack(&self) -> bool {
        self.is_hand_raised()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FluidMode {
    Never,
    SourceOnly,
    Always,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockSoundGroup {
    pub break_sound: NamespacedKey,
    pub step_sound: NamespacedKey,
    pub place_sound: NamespacedKey,
    pub hit_sound: NamespacedKey,
    pub fall_sound: NamespacedKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetBlockInfo<B, F> {
    pub block: B,
    pub face: F,
}

impl<B, F> TargetBlockInfo<B, F> {
    pub fn relative_block(&self, relative: impl FnOnce(&B, &F) -> B) -> B {
        relative(&self.block, &self.face)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TargetEntityInfo<E> {
    pub entity: E,
    pub hit_vector: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReputationType {
    MajorNegative,
    MinorNegative,
    MinorPositive,
    MajorPositive,
    Trading,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reputation(BTreeMap<ReputationType, i32>);

impl Reputation {
    pub fn new(values: impl IntoIterator<Item = (ReputationType, i32)>) -> Self {
        Self(values.into_iter().collect())
    }
    pub fn get(&self, kind: ReputationType) -> i32 {
        self.0.get(&kind).copied().unwrap_or_default()
    }
    pub fn set(&mut self, kind: ReputationType, value: i32) {
        self.0.insert(kind, value);
    }
    pub fn has_reputation_set(&self, kind: ReputationType) -> bool {
        self.0.contains_key(&kind)
    }
    pub fn reputations_set(&self) -> impl ExactSizeIterator<Item = ReputationType> + '_ {
        self.0.keys().copied()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArmorStandMeta {
    pub invisible: bool,
    pub no_base_plate: bool,
    pub show_arms: bool,
    pub small: bool,
    pub marker: bool,
}
