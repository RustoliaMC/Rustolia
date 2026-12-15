use std::{fmt, str::FromStr, sync::Arc};

use crate::{
    command_args::resources::identifier_char,
    phys::{BlockPos, Vec3},
};

use super::{
    FailedTestTracker, GameTestException, GameTestInstance, GameTestWorld, GlobalPos,
    StructureUtils, TestId, TestInstanceRegistry, TestStructure, helper::floor_pos,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestSelector(String);
impl FromStr for TestSelector {
    type Err = GameTestException;

    fn from_str(pattern: &str) -> Result<Self, Self::Err> {
        if pattern.is_empty()
            || !pattern
                .chars()
                .all(|ch| identifier_char(ch) || matches!(ch, '*' | '?'))
        {
            return Err(GameTestException::unknown(format!(
                "Invalid test selector {pattern:?}"
            )));
        }
        Ok(Self::from_pattern(pattern))
    }
}
impl fmt::Display for TestSelector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl TestSelector {
    pub(crate) fn from_pattern(pattern: &str) -> Self {
        Self(if pattern.contains(':') {
            pattern.into()
        } else {
            format!("minecraft:{pattern}")
        })
    }

    pub fn matches(&self, id: &TestId) -> bool {
        let pattern = self.0.as_bytes();
        let input = id.as_str().as_bytes();
        let (mut token, mut next) = (0, 0);
        let mut retry = None;
        while let Some(&ch) = input.get(next) {
            match pattern.get(token).copied() {
                Some(b'*') => {
                    token += 1;
                    retry = Some((token, next));
                }
                Some(expected) if expected == ch || expected == b'?' => {
                    token += 1;
                    next += 1;
                }
                _ => {
                    let Some((after_star, consumed)) = retry else {
                        return false;
                    };
                    (token, next) = (after_star, consumed + 1);
                    retry = Some((token, next));
                }
            }
        }
        pattern[token..].iter().all(|&ch| ch == b'*')
    }
}

#[derive(Clone, Debug)]
pub struct TestCommandSource {
    pub dimension: TestId,
    pub position: Vec3,
    pub permission_level: u8,
    pub camera: Option<TestCamera>,
}

#[derive(Clone, Debug)]
pub struct TestCamera {
    pub player_position: Vec3,
    pub eye: Vec3,
    pub look: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub picked_block: Option<BlockPos>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PositionSelection {
    Nearest,
    Around(i32),
    LookedAt,
}

pub type SelectedTest = (TestId, Arc<GameTestInstance>);

pub trait TestInstanceFinder {
    fn find_tests(&self) -> &[SelectedTest];
}
pub trait TestPosFinder {
    fn find_test_pos(&self, world: &dyn GameTestWorld) -> Vec<GlobalPos>;
}

pub struct TestFinder<'a> {
    pub source: &'a TestCommandSource,
    instances: Vec<SelectedTest>,
    positions: Option<PositionSelection>,
    copies: i32,
}

impl<'a> TestFinder<'a> {
    pub fn by_resource_selection(
        source: &'a TestCommandSource,
        selector: &TestSelector,
        tests: &TestInstanceRegistry,
    ) -> Self {
        let instances = tests
            .iter()
            .filter(|(id, _)| selector.matches(id))
            .map(|(id, test)| (id.clone(), test.clone()))
            .collect();
        Self {
            source,
            instances,
            positions: None,
            copies: 1,
        }
    }

    pub fn failed_tests(
        source: &'a TestCommandSource,
        only_required: bool,
        failed: &FailedTestTracker,
    ) -> Self {
        let instances = failed
            .last_failed_tests()
            .filter(|(_, test)| !only_required || test.data().required)
            .map(|(id, test)| (id.clone(), test.clone()))
            .collect();
        Self {
            source,
            instances,
            positions: None,
            copies: 1,
        }
    }

    pub fn by_position(source: &'a TestCommandSource, selection: PositionSelection) -> Self {
        Self {
            source,
            instances: Vec::new(),
            positions: Some(selection),
            copies: 1,
        }
    }
    pub fn radius(source: &'a TestCommandSource, radius: i32) -> Self {
        Self::by_position(source, PositionSelection::Around(radius))
    }
    pub fn nearest(source: &'a TestCommandSource) -> Self {
        Self::by_position(source, PositionSelection::Nearest)
    }
    pub fn all_nearby(source: &'a TestCommandSource) -> Self {
        Self::radius(source, 250)
    }
    pub fn looked_at(source: &'a TestCommandSource) -> Self {
        Self::by_position(source, PositionSelection::LookedAt)
    }

    pub fn create_multiple_copies(mut self, amount: i32) -> Self {
        self.instances = (0..amount)
            .flat_map(|_| self.instances.iter().cloned())
            .collect();
        self.copies = amount;
        self
    }
}

impl TestInstanceFinder for TestFinder<'_> {
    fn find_tests(&self) -> &[SelectedTest] {
        &self.instances
    }
}

impl TestPosFinder for TestFinder<'_> {
    fn find_test_pos(&self, world: &dyn GameTestWorld) -> Vec<GlobalPos> {
        let center = floor_pos(self.source.position);
        let dim = &self.source.dimension;
        let structures = match self.positions {
            None => Vec::new(),
            Some(PositionSelection::Nearest) => {
                StructureUtils::find_nearest_test(center, 15, dim, world)
                    .into_iter()
                    .collect()
            }
            Some(PositionSelection::Around(radius)) => {
                StructureUtils::find_test_blocks(center, radius, dim, world)
            }
            Some(PositionSelection::LookedAt) => self
                .source
                .camera
                .as_ref()
                .and_then(|camera| StructureUtils::looked_at_test(center, camera, dim, world))
                .into_iter()
                .collect(),
        };
        (0..self.copies)
            .flat_map(|_| structures.iter().map(|structure| structure.anchor.clone()))
            .collect()
    }
}

fn distance_squared(a: BlockPos, b: BlockPos) -> f64 {
    Vec3::from(a).distance_squared(Vec3::from(b))
}

impl StructureUtils {
    pub fn find_test_blocks(
        center: BlockPos,
        radius: i32,
        dimension: &TestId,
        world: &dyn GameTestWorld,
    ) -> Vec<TestStructure> {
        world
            .find_structures(dimension)
            .into_iter()
            .filter(|structure| {
                distance_squared(center, structure.anchor.pos) <= f64::from(radius).powi(2)
            })
            .collect()
    }
    pub fn find_test_containing_pos(
        pos: BlockPos,
        radius: i32,
        dimension: &TestId,
        world: &dyn GameTestWorld,
    ) -> Option<TestStructure> {
        Self::find_test_blocks(pos, radius, dimension, world)
            .into_iter()
            .find(|structure| structure.bounds().contains(pos.into()))
    }
    pub fn find_nearest_test(
        pos: BlockPos,
        radius: i32,
        dimension: &TestId,
        world: &dyn GameTestWorld,
    ) -> Option<TestStructure> {
        Self::find_test_blocks(pos, radius, dimension, world)
            .into_iter()
            .min_by_key(|structure| {
                pos.into_iter()
                    .zip(structure.anchor.pos)
                    .map(|(a, b)| i64::from(a).abs_diff(i64::from(b)))
                    .sum::<u64>()
            })
    }
    pub fn looked_at_test(
        pos: BlockPos,
        camera: &TestCamera,
        dimension: &TestId,
        world: &dyn GameTestWorld,
    ) -> Option<TestStructure> {
        let end = camera.eye + camera.look.scale(250.0);
        Self::find_test_blocks(pos, 250, dimension, world)
            .into_iter()
            .filter(|structure| structure.bounds().clip(camera.eye, end).is_some())
            .min_by(|a, b| {
                distance_squared(pos, a.anchor.pos).total_cmp(&distance_squared(pos, b.anchor.pos))
            })
    }
}
