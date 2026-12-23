//! Neighbor update scheduling, orientation and wire power evaluation.

use super::relative;
use crate::phys::{Axis, BlockPos, Direction};
use Direction::{Down, East, North, South, Up, West};
use std::collections::{HashMap, VecDeque};

pub struct Redstone;

impl Redstone {
    pub const BITS: u8 = 4;
    pub const MASK: u8 = 15;
    pub const SIGNAL_MIN: u8 = 0;
    pub const SIGNAL_MAX: u8 = 15;
    pub const SIGNAL_NONE: u8 = 0;
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SideBias {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Orientation {
    up: Direction,
    front: Direction,
    bias: SideBias,
}

impl Orientation {
    pub const COUNT: u8 = 48;

    pub fn of(up: Direction, front: Direction, bias: SideBias) -> Option<Self> {
        (up.axis() != front.axis()).then_some(Self { up, front, bias })
    }

    pub fn index(self) -> u8 {
        let high_axis = if self.up.axis() == Axis::Y {
            Axis::X
        } else {
            Axis::Y
        };
        8 * self.up as u8
            + 4 * u8::from(self.front.axis() == high_axis)
            + 2 * u8::from(!self.front.is_positive())
            + self.bias as u8
    }

    pub fn from_index(index: u8) -> Option<Self> {
        let up = *Direction::ALL.get(usize::from(index / 8))?;
        let axis = match (up.axis(), index & 4 != 0) {
            (Axis::Y, true) => Axis::X,
            (Axis::X | Axis::Z, true) => Axis::Y,
            (Axis::Z, false) => Axis::X,
            (_, false) => Axis::Z,
        };
        let front = Direction::from_axis(axis, index & 2 == 0);
        let bias = if index & 1 == 0 {
            SideBias::Left
        } else {
            SideBias::Right
        };
        Some(Self { up, front, bias })
    }

    pub fn random(random: &mut impl crate::random::RandomSource) -> Self {
        Self::from_index(random.next_bounded(i32::from(Self::COUNT)) as u8).unwrap()
    }

    pub fn write(self, output: &mut Vec<u8>) {
        crate::core_math::core::write_var(u64::from(self.index()), output);
    }

    pub fn read(input: &mut impl std::io::Read) -> std::io::Result<Self> {
        u8::try_from(crate::core_math::core::read_var(input, 5)?)
            .ok()
            .and_then(Self::from_index)
            .ok_or_else(|| super::invalid_data("unknown redstone orientation"))
    }

    pub fn up(self) -> Direction {
        self.up
    }
    pub fn front(self) -> Direction {
        self.front
    }
    pub fn side_bias(self) -> SideBias {
        self.bias
    }
    pub fn right(self) -> Direction {
        let [x, y, z] = self.front.step();
        let [a, b, c] = self.up.step();
        let right = [y * c - z * b, z * a - x * c, x * b - y * a];
        Direction::ALL
            .into_iter()
            .find(|dir| dir.step() == right)
            .unwrap()
    }
    pub fn left(self) -> Direction {
        self.right().opposite()
    }
    pub fn side(self) -> Direction {
        match self.bias {
            SideBias::Left => self.left(),
            SideBias::Right => self.right(),
        }
    }
    pub fn with_side_bias(self, bias: SideBias) -> Self {
        Self { bias, ..self }
    }
    pub fn with_mirror(self) -> Self {
        self.with_side_bias(match self.bias {
            SideBias::Left => SideBias::Right,
            SideBias::Right => SideBias::Left,
        })
    }
    pub fn with_front(self, front: Direction) -> Self {
        let up = if front == self.up {
            self.front.opposite()
        } else if front == self.up.opposite() {
            self.front
        } else {
            self.up
        };
        Self { front, up, ..self }
    }
    pub fn with_up(self, up: Direction) -> Self {
        let front = if up == self.front {
            self.up.opposite()
        } else if up == self.front.opposite() {
            self.up
        } else {
            self.front
        };
        Self { front, up, ..self }
    }
    pub fn with_front_preserve_up(self, front: Direction) -> Self {
        if front.axis() == self.up.axis() {
            self
        } else {
            self.with_front(front)
        }
    }
    pub fn with_front_adjust_side_bias(self, front: Direction) -> Self {
        let rotated = self.with_front(front);
        if self.front == rotated.side() {
            rotated.with_mirror()
        } else {
            rotated
        }
    }
    pub fn horizontal_directions(self) -> [Direction; 4] {
        [
            self.front.opposite(),
            self.front,
            self.side(),
            self.side().opposite(),
        ]
    }
    pub fn vertical_directions(self) -> [Direction; 2] {
        [self.up.opposite(), self.up]
    }
    pub fn directions(self) -> [Direction; 6] {
        let [back, front, side, opposite] = self.horizontal_directions();
        let [down, up] = self.vertical_directions();
        [back, front, side, opposite, down, up]
    }
}

pub struct ExperimentalRedstoneUtils;

impl ExperimentalRedstoneUtils {
    pub fn initial_orientation(
        enabled: bool,
        alternate_current: bool,
        front: Option<Direction>,
        up: Option<Direction>,
        random: impl FnOnce() -> Orientation,
    ) -> Option<Orientation> {
        if !enabled {
            return None;
        }
        let mut orientation = random().with_side_bias(SideBias::Left);
        if let Some(up) = up {
            orientation = orientation.with_up(up);
        }
        if let Some(front) = front.or(alternate_current.then_some(West)) {
            orientation = orientation.with_front(front);
        }
        Some(orientation)
    }

    pub fn with_front(orientation: Option<Orientation>, front: Direction) -> Option<Orientation> {
        orientation.map(|orientation| orientation.with_front(front))
    }
}

pub const UPDATE_SKIP_SHAPE_UPDATE_ON_WIRE: u32 = 128;

pub const NEIGHBOR_UPDATE_ORDER: [Direction; 6] = [West, East, Down, Up, North, South];

#[derive(Clone, Debug)]
pub enum NeighborUpdate<S, B> {
    Shape {
        pos: BlockPos,
        direction: Direction,
        neighbor_pos: BlockPos,
        neighbor_state: S,
        flags: u32,
        limit: i32,
    },
    Simple {
        pos: BlockPos,
        block: B,
        orientation: Option<Orientation>,
    },
    Full {
        pos: BlockPos,
        state: S,
        block: B,
        orientation: Option<Orientation>,
        moved_by_piston: bool,
    },
    Multiple {
        pos: BlockPos,
        block: B,
        skip: Option<Direction>,
        orientation: Option<Orientation>,
    },
}

impl<S, B> NeighborUpdate<S, B> {
    fn position(&self) -> BlockPos {
        match self {
            Self::Shape { pos, .. }
            | Self::Simple { pos, .. }
            | Self::Full { pos, .. }
            | Self::Multiple { pos, .. } => *pos,
        }
    }
}

pub trait NeighborUpdateWorld: Sized {
    type State;
    type Block: Clone;
    fn state(&self, pos: BlockPos) -> Self::State;
    /// Returns a state only when the current region can update the loaded position.
    fn loaded_state(&self, pos: BlockPos) -> Option<Self::State>;
    fn state_is_wire(&self, _: &Self::State) -> bool {
        false
    }
    fn ensure_owner(&self, _: BlockPos) {}
    fn skipped(&mut self, _: BlockPos) {}
    fn debug_update(&mut self, _: BlockPos) {}
    fn redstone_experiments(&self) -> bool {
        false
    }
    fn initial_orientation(&mut self, _: Option<Direction>) -> Option<Orientation> {
        None
    }

    fn run_update(
        &mut self,
        update: NeighborUpdate<Self::State, Self::Block>,
        source: BlockPos,
        schedule: &mut dyn NeighborUpdater<Self>,
    );
}

pub trait NeighborUpdater<W: NeighborUpdateWorld> {
    fn submit(&mut self, world: &mut W, update: NeighborUpdate<W::State, W::Block>);
}

pub struct InstantNeighborUpdater;

impl<W: NeighborUpdateWorld> NeighborUpdater<W> for InstantNeighborUpdater {
    fn submit(&mut self, world: &mut W, update: NeighborUpdate<W::State, W::Block>) {
        let pos = update.position();
        match update {
            NeighborUpdate::Multiple { block, skip, .. } => {
                for direction in NEIGHBOR_UPDATE_ORDER
                    .into_iter()
                    .filter(|dir| Some(*dir) != skip)
                {
                    self.submit(
                        world,
                        NeighborUpdate::Simple {
                            pos: relative(pos, direction),
                            block: block.clone(),
                            orientation: None,
                        },
                    );
                }
            }
            NeighborUpdate::Simple {
                block, orientation, ..
            } => {
                let state = world.state(pos);
                world.run_update(
                    NeighborUpdate::Full {
                        pos,
                        state,
                        block,
                        orientation,
                        moved_by_piston: false,
                    },
                    pos,
                    self,
                );
            }
            NeighborUpdate::Shape {
                direction,
                neighbor_pos,
                neighbor_state,
                flags,
                limit,
                ..
            } => {
                if flags & UPDATE_SKIP_SHAPE_UPDATE_ON_WIRE != 0
                    && world.state_is_wire(&world.state(pos))
                {
                    return;
                }
                world.run_update(
                    NeighborUpdate::Shape {
                        pos,
                        direction,
                        neighbor_pos,
                        neighbor_state,
                        flags,
                        limit: limit.wrapping_sub(1),
                    },
                    pos,
                    self,
                );
            }
            update => world.run_update(update, pos, self),
        }
    }
}

type Update<W> =
    NeighborUpdate<<W as NeighborUpdateWorld>::State, <W as NeighborUpdateWorld>::Block>;

pub struct CollectingNeighborUpdater<W: NeighborUpdateWorld> {
    pub max_chained_neighbor_updates: i32,
    stack: Vec<(Update<W>, usize)>,
    added: Vec<Update<W>>,
    count: usize,
}

impl<W: NeighborUpdateWorld> CollectingNeighborUpdater<W> {
    pub fn new(max_chained_neighbor_updates: i32) -> Self {
        Self {
            max_chained_neighbor_updates,
            stack: Vec::new(),
            added: Vec::new(),
            count: 0,
        }
    }

    fn run(&mut self, world: &mut W) {
        while !self.stack.is_empty() || !self.added.is_empty() {
            self.stack
                .extend(self.added.drain(..).rev().map(|update| (update, 0)));
            let (update, _) = self.stack.last().unwrap();
            let pos = update.position();
            if let NeighborUpdate::Multiple { skip, .. } = update {
                for dir in NEIGHBOR_UPDATE_ORDER
                    .into_iter()
                    .filter(|dir| Some(*dir) != *skip)
                {
                    world.debug_update(relative(pos, dir));
                }
            } else {
                world.debug_update(pos);
            }
            while self.added.is_empty() {
                let (update, index) = self.stack.pop().unwrap();
                if let NeighborUpdate::Multiple {
                    block,
                    skip,
                    mut orientation,
                    ..
                } = update
                {
                    let mut directions = NEIGHBOR_UPDATE_ORDER
                        .into_iter()
                        .filter(|dir| Some(*dir) != skip)
                        .skip(index);
                    let dir = directions.next().unwrap();
                    let target = relative(pos, dir);
                    let state = world.loaded_state(target);
                    if world.redstone_experiments() && state.is_some() && orientation.is_none() {
                        orientation = world.initial_orientation(skip.map(Direction::opposite));
                    }
                    let more = directions.next().is_some();
                    if more {
                        self.stack.push((
                            NeighborUpdate::Multiple {
                                pos,
                                block: block.clone(),
                                skip,
                                orientation,
                            },
                            index + 1,
                        ));
                    }
                    if let Some(state) = state {
                        let orientation = if world.redstone_experiments() {
                            orientation.map(|ori| ori.with_front(dir))
                        } else {
                            None
                        };
                        world.run_update(
                            NeighborUpdate::Full {
                                pos: target,
                                state,
                                block,
                                orientation,
                                moved_by_piston: false,
                            },
                            pos,
                            self,
                        );
                    }
                    if !more {
                        break;
                    }
                } else {
                    self.run_single(world, update, pos);
                    break;
                }
            }
        }
    }

    fn run_single(&mut self, world: &mut W, update: Update<W>, pos: BlockPos) {
        match update {
            NeighborUpdate::Simple {
                block, orientation, ..
            } => {
                if let Some(state) = world.loaded_state(pos) {
                    world.run_update(
                        NeighborUpdate::Full {
                            pos,
                            state,
                            block,
                            orientation,
                            moved_by_piston: false,
                        },
                        pos,
                        self,
                    );
                }
            }
            update @ NeighborUpdate::Shape { flags, .. } => {
                if let Some(state) = world.loaded_state(pos)
                    && (flags & UPDATE_SKIP_SHAPE_UPDATE_ON_WIRE == 0
                        || !world.state_is_wire(&state))
                {
                    world.run_update(update, pos, self);
                }
            }
            update => world.run_update(update, pos, self),
        }
    }
}

impl<W: NeighborUpdateWorld> NeighborUpdater<W> for CollectingNeighborUpdater<W> {
    fn submit(&mut self, world: &mut W, update: Update<W>) {
        let pos = update.position();
        world.ensure_owner(pos);
        let running = self.count > 0;
        let limit = usize::try_from(self.max_chained_neighbor_updates).unwrap_or(usize::MAX);
        if self.count < limit {
            self.added.push(update);
        } else if self.count == limit {
            world.skipped(pos);
        }
        self.count = self.count.saturating_add(1);
        if !running {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.run(world)));
            self.count = 0;
            self.stack.clear();
            self.added.clear();
            if let Err(error) = result {
                std::panic::resume_unwind(error);
            }
        }
    }
}

/// World reads must use owner-local block state. Direct signal excludes dust output.
pub trait WireWorld {
    fn wire_power(&self, pos: BlockPos) -> Option<u8>;
    fn conductor(&self, pos: BlockPos) -> bool;
    fn direct_signal(&self, pos: BlockPos) -> u8;
    fn wire_connected(&self, wire: BlockPos, direction: Direction) -> bool;
    fn set_wire_power(&mut self, pos: BlockPos, power: u8, update_shapes: bool);
    fn redstone_change(&mut self, _: BlockPos, _: u8, proposed: u8) -> u8 {
        proposed
    }
    fn notify_neighbor(&mut self, pos: BlockPos, orientation: Option<Orientation>);
    fn notify_neighbor_from(
        &mut self,
        pos: BlockPos,
        _source: BlockPos,
        orientation: Option<Orientation>,
    ) {
        self.notify_neighbor(pos, orientation);
    }
    fn notify_neighbors_at(&mut self, pos: BlockPos) {
        for direction in NEIGHBOR_UPDATE_ORDER {
            self.notify_neighbor_from(relative(pos, direction), pos, None);
        }
    }
    fn debug_orientation(&mut self, _: BlockPos, _: Orientation) {}
}

pub trait RedstoneWireEvaluator {
    fn update_power(
        &mut self,
        world: &mut impl WireWorld,
        pos: BlockPos,
        orientation: Orientation,
        update_initial_shapes: bool,
    );
}

fn incoming_signal(
    world: &impl WireWorld,
    pos: BlockPos,
    mut power: impl FnMut(BlockPos) -> u8,
) -> u8 {
    let mut signal = 0;
    for dir in [North, East, South, West] {
        let side = relative(pos, dir);
        signal = signal.max(power(side));
        if world.conductor(side) {
            if !world.conductor(relative(pos, Up)) {
                signal = signal.max(power(relative(side, Up)));
            }
        } else {
            signal = signal.max(power(relative(side, Down)));
        }
    }
    signal.saturating_sub(1)
}

pub struct DefaultRedstoneWireEvaluator;

impl DefaultRedstoneWireEvaluator {
    pub fn target_strength(world: &impl WireWorld, pos: BlockPos) -> u8 {
        let block = world.direct_signal(pos);
        if block == Redstone::SIGNAL_MAX {
            block
        } else {
            block.max(incoming_signal(world, pos, |at| {
                world.wire_power(at).unwrap_or(0)
            }))
        }
    }
}

impl RedstoneWireEvaluator for DefaultRedstoneWireEvaluator {
    fn update_power(&mut self, world: &mut impl WireWorld, pos: BlockPos, _: Orientation, _: bool) {
        let Some(old) = world.wire_power(pos) else {
            return;
        };
        let new = Self::target_strength(world, pos);
        if old == new {
            return;
        }
        let new = world.redstone_change(pos, old, new);
        if new != old {
            if world.wire_power(pos) == Some(old) {
                world.set_wire_power(pos, new, true);
            }
            let mut updates = [pos; 7];
            for (slot, direction) in updates[1..].iter_mut().zip(Direction::ALL) {
                *slot = relative(pos, direction);
            }
            // Seven keys fit in the initial 16-bucket Java HashSet. Within a bucket iteration
            // keeps insertion order.
            updates.sort_by_key(|&[x, y, z]| {
                let hash = z
                    .wrapping_mul(31)
                    .wrapping_add(y)
                    .wrapping_mul(31)
                    .wrapping_add(x) as u32;
                (hash ^ (hash >> 16)) & 15
            });
            for at in updates {
                world.notify_neighbors_at(at);
            }
        }
    }
}

#[derive(Default)]
pub struct ExperimentalRedstoneWireEvaluator {
    off: VecDeque<BlockPos>,
    on: VecDeque<BlockPos>,
    order: Vec<BlockPos>,
    updated: HashMap<BlockPos, (Orientation, u8)>,
}

impl ExperimentalRedstoneWireEvaluator {
    fn set_power(&mut self, pos: BlockPos, orientation: Orientation, power: u8) {
        match self.updated.entry(pos) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                self.order.push(pos);
                slot.insert((orientation, power));
            }
            std::collections::hash_map::Entry::Occupied(mut slot) => slot.get_mut().1 = power,
        }
    }

    fn power(&self, world: &impl WireWorld, pos: BlockPos) -> u8 {
        self.updated
            .get(&pos)
            .map_or_else(|| world.wire_power(pos).unwrap_or(0), |&(_, power)| power)
    }

    fn propagate(
        &mut self,
        world: &impl WireWorld,
        pos: BlockPos,
        power: u8,
        orientation: Orientation,
        turn_off: bool,
    ) {
        let mut enqueue = |at, dir| {
            if world.wire_power(at).is_none() {
                return;
            }
            let to = self.power(world, at);
            if to < power.saturating_sub(1) && !self.on.contains(&at) {
                self.on.push_back(at);
                self.set_power(at, orientation.with_front(dir), to);
            }
            if turn_off && to > power && !self.off.contains(&at) {
                self.off.push_back(at);
                self.set_power(at, orientation.with_front(dir), to);
            }
        };
        let horizontal = orientation.horizontal_directions();
        for dir in horizontal {
            enqueue(relative(pos, dir), dir);
        }
        for vertical in orientation.vertical_directions() {
            let offset = relative(pos, vertical);
            for dir in horizontal {
                if (vertical == Up && !world.conductor(offset))
                    || (vertical == Down && !world.conductor(relative(pos, dir)))
                {
                    enqueue(relative(offset, dir), dir);
                }
            }
        }
    }

    fn calculate(&mut self, world: &impl WireWorld, pos: BlockPos, orientation: Orientation) {
        if let Some(power) = world.wire_power(pos) {
            self.set_power(pos, orientation, power);
            self.off.push_back(pos);
        } else {
            self.propagate(world, pos, 0, orientation, true);
        }
        while let Some(pos) = self.off.pop_front() {
            let (orientation, old) = self.updated[&pos];
            let block = world.direct_signal(pos);
            let target = block.max(incoming_signal(world, pos, |at| self.power(world, at)));
            let power = if target < old {
                if block > 0 && !self.on.contains(&pos) {
                    self.on.push_back(pos);
                }
                0
            } else {
                target
            };
            self.set_power(pos, orientation, power);
            self.propagate(world, pos, power, orientation, old > target);
        }
        while let Some(pos) = self.on.pop_front() {
            let (orientation, old) = self.updated[&pos];
            let power = world
                .direct_signal(pos)
                .max(incoming_signal(world, pos, |at| self.power(world, at)));
            assert!(power >= old, "wire power decreased during the turn-on pass");
            self.set_power(pos, orientation, power);
            self.propagate(world, pos, power, orientation, false);
        }
    }
}

impl RedstoneWireEvaluator for ExperimentalRedstoneWireEvaluator {
    fn update_power(
        &mut self,
        world: &mut impl WireWorld,
        pos: BlockPos,
        orientation: Orientation,
        update_initial_shapes: bool,
    ) {
        self.off.clear();
        self.on.clear();
        self.order.clear();
        self.updated.clear();
        self.calculate(
            world,
            pos,
            orientation.with_up(Up).with_side_bias(SideBias::Left),
        );
        let mut changed = Vec::new();
        for (index, &at) in self.order.iter().enumerate() {
            let (orientation, target) = self.updated[&at];
            let Some(old) = world.wire_power(at) else {
                continue;
            };
            if old == target {
                continue;
            }
            let power = world.redstone_change(at, old, target);
            if old != power && world.wire_power(at).is_some() {
                world.set_wire_power(at, power, update_initial_shapes && index == 0);
                changed.push((at, orientation));
            }
        }
        for &(at, orientation) in &changed {
            for direction in orientation.directions() {
                if direction != Down && (direction == Up || !world.wire_connected(at, direction)) {
                    continue;
                }
                let neighbor = relative(at, direction);
                let facing = orientation.with_front_preserve_up(direction);
                world.notify_neighbor_from(neighbor, at, Some(facing));
                if world.conductor(neighbor) {
                    for dir in facing
                        .directions()
                        .into_iter()
                        .filter(|dir| *dir != direction.opposite())
                    {
                        world.notify_neighbor_from(
                            relative(neighbor, dir),
                            neighbor,
                            Some(facing.with_front_preserve_up(dir)),
                        );
                    }
                }
            }
        }
        for (at, orientation) in changed {
            world.debug_orientation(at, orientation);
        }
    }
}
