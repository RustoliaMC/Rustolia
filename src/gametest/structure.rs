use std::{collections::BTreeMap, io};

use crate::phys::{Aabb, BlockPos, Vec3};

use super::{GameTestWorld, Rotation, TestId, data::invalid};

pub(crate) fn offset(a: BlockPos, b: BlockPos) -> BlockPos {
    std::array::from_fn(|i| a[i].wrapping_add(b[i]))
}

pub(crate) fn subtract(a: BlockPos, b: BlockPos) -> BlockPos {
    std::array::from_fn(|i| a[i].wrapping_sub(b[i]))
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlobalPos {
    pub dimension: TestId,
    pub pos: BlockPos,
}

#[derive(Clone, Debug)]
pub struct TestStructure {
    pub anchor: GlobalPos,
    pub test: TestId,
    pub size: BlockPos,
    pub rotation: Rotation,
    pub extra_rotation: Rotation,
    pub padding: i32,
    pub sky_access: bool,
}

impl TestStructure {
    pub fn north_west(&self) -> BlockPos {
        let p = self.padding;
        offset(self.anchor.pos, [p, p + 1, p + 1])
    }

    pub fn origin(&self) -> BlockPos {
        let [x, _, z] = self.size;
        let offset_from_corner = match self.rotation {
            Rotation::None => [0, 0, 0],
            Rotation::Clockwise90 => [z.wrapping_sub(1), 0, 0],
            Rotation::Clockwise180 => [x.wrapping_sub(1), 0, z.wrapping_sub(1)],
            Rotation::Counterclockwise90 => [0, 0, x.wrapping_sub(1)],
        };
        offset(self.north_west(), offset_from_corner)
    }

    pub fn bounds(&self) -> Aabb {
        StructureUtils::structure_bounding_box(self.north_west(), self.size, self.rotation)
    }

    pub fn test_bounds(&self) -> Aabb {
        self.bounds().inflate(Vec3::splat(f64::from(self.padding)))
    }

    pub fn boundary(&self) -> impl Iterator<Item = BlockPos> {
        let bounds = self.bounds();
        let low = bounds.min.map(|n| n as i32 - 1);
        let high = bounds.max.map(|n| n as i32);
        let ceiling = !self.sky_access;
        StructureUtils::blocks_between(low, high).filter(move |[x, y, z]| {
            *x == low[0]
                || *x == high[0]
                || *y == low[1]
                || ceiling && *y == high[1]
                || *z == low[2]
                || *z == high[2]
        })
    }
}

pub struct StructureUtils;
impl StructureUtils {
    pub const DEFAULT_Y_SEARCH_RADIUS: i32 = 10;

    pub fn rotation_for_steps(steps: i32) -> io::Result<Rotation> {
        Rotation::ALL.get(steps as usize).copied().ok_or_else(|| {
            invalid(format!(
                "rotationSteps must be a value from 0-3. Got value {steps}"
            ))
        })
    }

    pub fn rotation_steps(rotation: Rotation) -> i32 {
        rotation as i32
    }

    pub fn transformed_far_corner(
        origin: BlockPos,
        size: BlockPos,
        rotation: Rotation,
    ) -> BlockPos {
        offset(origin, rotation.block(size.map(|n| n.wrapping_sub(1))))
    }

    pub fn structure_bounding_box(
        north_west: BlockPos,
        size: BlockPos,
        rotation: Rotation,
    ) -> Aabb {
        let far = Self::transformed_far_corner(north_west, size, rotation);
        let high = std::array::from_fn(|i| {
            north_west[i].wrapping_add(far[i].wrapping_sub(north_west[i]).wrapping_abs())
        });
        Aabb::from_inclusive_blocks(north_west, high)
    }

    pub fn blocks_between(a: BlockPos, b: BlockPos) -> impl Iterator<Item = BlockPos> {
        let [x, y, z] = std::array::from_fn(|i| a[i].min(b[i])..=a[i].max(b[i]));
        z.flat_map(move |z| {
            let x = x.clone();
            y.clone()
                .flat_map(move |y| x.clone().map(move |x| [x, y, z]))
        })
    }

    pub fn clear_space_for_structure(world: &mut dyn GameTestWorld, structure: &TestStructure) {
        world.clear_structure_space(&structure.anchor.dimension, structure.test_bounds());
    }

    pub fn create_new_empty_test(
        world: &mut dyn GameTestWorld,
        anchor: GlobalPos,
        test: TestId,
        size: BlockPos,
        rotation: Rotation,
    ) -> io::Result<TestStructure> {
        let structure = TestStructure {
            anchor,
            test,
            size,
            rotation,
            extra_rotation: rotation,
            padding: 0,
            sky_access: false,
        };
        Self::clear_space_for_structure(world, &structure);
        world.install_test_structure(&structure)?;
        Ok(structure)
    }
}

struct DimensionGridState {
    first: BlockPos,
    next: BlockPos,
    row: Aabb,
    count: i32,
    last_batch: Vec<TestStructure>,
}

impl DimensionGridState {
    fn new(first: BlockPos) -> Self {
        Self {
            first,
            next: first,
            row: Aabb::from_block(first),
            count: 0,
            last_batch: Vec::new(),
        }
    }
}

pub struct StructureGridSpawner {
    first_corner: Box<dyn Fn(&TestId) -> BlockPos>,
    tests_per_row: i32,
    clear_on_batch: bool,
    grids: BTreeMap<TestId, DimensionGridState>,
}

impl StructureGridSpawner {
    pub fn new(
        first_corner: impl Fn(&TestId) -> BlockPos + 'static,
        tests_per_row: i32,
        clear_on_batch: bool,
    ) -> Self {
        Self {
            first_corner: Box::new(first_corner),
            tests_per_row,
            clear_on_batch,
            grids: BTreeMap::new(),
        }
    }

    pub fn on_batch_start(&mut self, world: &mut dyn GameTestWorld) {
        if self.clear_on_batch {
            for state in self.grids.values_mut() {
                for structure in &state.last_batch {
                    StructureUtils::clear_space_for_structure(world, structure);
                }
                *state = DimensionGridState::new(state.first);
            }
        }
    }

    pub fn next_corner(&mut self, dimension: &TestId) -> BlockPos {
        self.grids
            .entry(dimension.clone())
            .or_insert_with(|| DimensionGridState::new((self.first_corner)(dimension)))
            .next
    }

    pub fn record_spawn(&mut self, structure: TestStructure) {
        self.next_corner(&structure.anchor.dimension);
        let state = self.grids.get_mut(&structure.anchor.dimension).unwrap();
        let bounds = structure.test_bounds();
        state.row = Aabb::new(
            std::array::from_fn(|i| state.row.min[i].min(bounds.min[i])),
            std::array::from_fn(|i| state.row.max[i].max(bounds.max[i])),
        );
        state.next[0] += (bounds.max[0] - bounds.min[0]) as i32 + 5;
        state.count += 1;
        if state.count >= self.tests_per_row {
            state.count = 0;
            state.next[0] = state.first[0];
            state.next[2] += (state.row.max[2] - state.row.min[2]) as i32 + 6;
            state.row = Aabb::from_block(state.next);
        }
        state.last_batch.push(structure);
    }
}
