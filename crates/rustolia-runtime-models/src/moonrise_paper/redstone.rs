use super::BlockPos;
use super::network::ThreadLocalRandomSource;
use std::collections::{HashMap, VecDeque};

const OFFSETS: [(i32, i32, i32); 24] = [
    (-1, 0, 0),
    (1, 0, 0),
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-2, 0, 0),
    (-1, -1, 0),
    (-1, 1, 0),
    (-1, 0, -1),
    (-1, 0, 1),
    (2, 0, 0),
    (1, -1, 0),
    (1, 1, 0),
    (1, 0, -1),
    (1, 0, 1),
    (0, -2, 0),
    (0, -1, -1),
    (0, -1, 1),
    (0, 2, 0),
    (0, 1, -1),
    (0, 1, 1),
    (0, 0, -2),
    (0, 0, 2),
];
const CONNECTING: [bool; 24] = [
    true, true, false, false, true, true, false, true, true, false, false, false, true, true,
    false, false, false, true, true, false, true, true, false, false,
];
const ORDER: [[usize; 24]; 4] = [
    [
        2, 3, 16, 19, 0, 4, 1, 5, 7, 8, 17, 20, 12, 13, 18, 21, 6, 9, 22, 14, 11, 10, 23, 15,
    ],
    [
        2, 3, 16, 19, 4, 1, 5, 0, 17, 20, 12, 13, 18, 21, 7, 8, 22, 14, 11, 15, 23, 9, 6, 10,
    ],
    [
        2, 3, 16, 19, 1, 5, 0, 4, 12, 13, 18, 21, 7, 8, 17, 20, 11, 15, 23, 10, 6, 14, 22, 9,
    ],
    [
        2, 3, 16, 19, 5, 0, 4, 1, 18, 21, 7, 8, 17, 20, 12, 13, 23, 10, 6, 9, 22, 15, 11, 14,
    ],
];
pub const SHAPE_ORDER: [(i32, i32, i32); 6] = [
    (-1, 0, 0),
    (1, 0, 0),
    (0, 0, -1),
    (0, 0, 1),
    (0, -1, 0),
    (0, 1, 0),
];

#[derive(Debug, Clone, Copy, Default)]
pub struct WireState {
    pub power: Option<u8>,
    pub conductor: bool,
}
#[derive(Debug, Clone, Copy)]
pub struct WireUpdate {
    pub pos: BlockPos,
    pub source: Option<BlockPos>,
}
pub trait WireWorld {
    fn state(&self, pos: BlockPos) -> WireState;
    /// Returns the strongest neighbor signal with wire emission disabled.
    fn block_signal(&mut self, pos: BlockPos) -> u8;
    fn can_survive(&self, pos: BlockPos) -> bool;
    fn remove_and_drop_wire(&mut self, pos: BlockPos);
    fn redstone_event(&mut self, _pos: BlockPos, _old: u8, new: u8) -> u8 {
        new
    }
    fn set_wire_power(&mut self, pos: BlockPos, power: u8) -> bool;
    fn indirect_shapes(&mut self, pos: BlockPos);
    fn neighbor_shape(&mut self, pos: BlockPos, neighbor: BlockPos);
    fn neighbor_changed(&mut self, pos: BlockPos, source: BlockPos);
    fn owns_neighborhood(&self, _pos: BlockPos, _radius: i32) -> bool {
        true
    }
    /// Returns wire root updates requested synchronously by host callbacks.
    fn take_reentrant_update(&mut self) -> Option<WireUpdate> {
        None
    }
    fn ambiguous_heading(&mut self) -> usize {
        ThreadLocalRandomSource.bounded(4).unwrap_or(0) as usize
    }
}

#[derive(Clone, Copy)]
struct Node {
    state: WireState,
    parent: BlockPos,
    neighbors: Option<[Option<BlockPos>; 24]>,
    visited: bool,
    bias: (i8, i8),
    last_layer: u64,
}

#[derive(Default)]
pub struct RedstoneWireTurbo {
    nodes: HashMap<BlockPos, Node>,
    queues: [VecDeque<BlockPos>; 3],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedstoneError {
    WorkLimit,
}

impl RedstoneWireTurbo {
    pub fn compute_all_neighbors(pos: BlockPos) -> [BlockPos; 24] {
        OFFSETS.map(|(x, y, z)| pos.offset(x, y, z))
    }

    fn identify(
        &mut self,
        world: &mut impl WireWorld,
        pos: BlockPos,
        parent: BlockPos,
        visited: bool,
    ) {
        let mut state = world.state(pos);
        if state.power.is_some() && !world.can_survive(pos) {
            world.remove_and_drop_wire(pos);
            state.power = None;
        }
        self.nodes.insert(
            pos,
            Node {
                state,
                parent,
                neighbors: None,
                visited,
                bias: (0, 0),
                last_layer: 0,
            },
        );
    }

    fn find_neighbors(
        &mut self,
        world: &mut impl WireWorld,
        pos: BlockPos,
    ) -> [Option<BlockPos>; 24] {
        if let Some(neighbors) = self.nodes.get(&pos).and_then(|node| node.neighbors) {
            return neighbors;
        }
        let raw = Self::compute_all_neighbors(pos);
        for other in raw {
            if !self.nodes.contains_key(&other) {
                self.identify(world, other, pos, false);
            }
        }
        let raw = std::array::from_fn::<_, 24, _>(|i| {
            let other = raw[i];
            (CONNECTING[i]
                || self
                    .nodes
                    .get(&other)
                    .is_some_and(|n| n.state.power.is_none()))
            .then_some(other)
        });
        let from = |indices: [usize; 3]| {
            indices.into_iter().any(|i| {
                raw[i]
                    .and_then(|p| self.nodes.get(&p))
                    .is_some_and(|n| n.visited)
            })
        };
        let x = i8::from(from([0, 7, 8])) - i8::from(from([1, 12, 13]));
        let z = i8::from(from([4, 17, 20])) - i8::from(from([5, 18, 21]));
        let previous = self.nodes.get(&pos).map_or((0, 0), |n| n.bias);
        let bias = if (x, z) == (0, 0) {
            previous
        } else if x != 0 && z != 0 {
            (
                if previous.1 == 0 { x } else { 0 },
                if previous.0 == 0 { z } else { 0 },
            )
        } else {
            (x, z)
        };
        // Canvas's half-open nextInt(0, 1) selects the north/south component on diagonals.
        let heading = match bias {
            (_, -1) => 0,
            (1, 0) => 1,
            (_, 1) => 2,
            (-1, 0) => 3,
            _ => world.ambiguous_heading() % 4,
        };
        for other in raw.into_iter().flatten() {
            if let Some(node) = self.nodes.get_mut(&other) {
                node.bias = bias;
            }
        }
        let oriented = ORDER[heading].map(|index| raw[index]);
        if let Some(node) = self.nodes.get_mut(&pos) {
            node.neighbors = Some(oriented);
        }
        oriented
    }

    fn propagate(
        &mut self,
        world: &mut impl WireWorld,
        pos: BlockPos,
        layer: u64,
    ) -> Result<(), RedstoneError> {
        let neighbors = self.find_neighbors(world, pos);
        for (delay, count) in [(1u64, 24), (2, 4)] {
            let target = layer.checked_add(delay).ok_or(RedstoneError::WorkLimit)?;
            let queue = &mut self.queues[delay as usize];
            for other in neighbors.iter().take(count).flatten() {
                if let Some(node) = self.nodes.get_mut(other).filter(|n| target > n.last_layer) {
                    node.last_layer = target;
                    node.parent = pos;
                    queue.push_back(*other);
                }
            }
        }
        Ok(())
    }

    fn target_power(
        signal: u8,
        center_up: WireState,
        sides: impl IntoIterator<Item = (WireState, WireState, WireState)>,
    ) -> u8 {
        let mut strongest = 0u8;
        for (side, down, up) in sides {
            strongest = strongest.max(side.power.unwrap_or(0));
            if !side.conductor {
                strongest = strongest.max(down.power.unwrap_or(0));
            } else if !center_up.conductor {
                strongest = strongest.max(up.power.unwrap_or(0));
            }
        }
        signal.max(strongest.saturating_sub(1)).min(15)
    }

    fn apply(world: &mut impl WireWorld, pos: BlockPos, old: u8, target: u8, root: bool) -> u8 {
        if old == target {
            return old;
        }
        let new = world.redstone_event(pos, old, target).min(15);
        if (root || (new != old && world.can_survive(pos))) && world.set_wire_power(pos, new) {
            world.indirect_shapes(pos);
            for (x, y, z) in SHAPE_ORDER {
                world.neighbor_shape(pos, pos.offset(x, y, z));
            }
        } else if !root && !world.can_survive(pos) {
            return old;
        }
        new
    }

    fn root(
        &mut self,
        world: &mut impl WireWorld,
        update: WireUpdate,
        layer: u64,
    ) -> Result<Option<u8>, RedstoneError> {
        let pos = update.pos;
        let Some(old) = world.state(pos).power else {
            return Ok(None);
        };
        let signal = world.block_signal(pos);
        let target = if signal >= 15 {
            15
        } else {
            let sides = [(-1, 0), (1, 0), (0, -1), (0, 1)].map(|(x, z)| {
                (
                    world.state(pos.offset(x, 0, z)),
                    world.state(pos.offset(x, -1, z)),
                    world.state(pos.offset(x, 1, z)),
                )
            });
            Self::target_power(signal, world.state(pos.offset(0, 1, 0)), sides)
        };
        let new = Self::apply(world, pos, old, target, true);
        if old == new {
            return Ok(Some(old));
        }
        if let Some(source) = update
            .source
            .filter(|source| !self.nodes.contains_key(source))
        {
            self.identify(world, source, source, true);
        }
        let node = self.nodes.entry(pos).or_insert(Node {
            state: world.state(pos),
            parent: update.source.unwrap_or(pos),
            visited: true,
            bias: (0, 0),
            last_layer: 0,
            neighbors: None,
        });
        node.state.power = Some(new);
        let neighbors = node.neighbors;
        if let Some(neighbors) = neighbors {
            for other in neighbors.into_iter().flatten() {
                let mut state = world.state(other);
                if state.power.is_some() && !world.can_survive(other) {
                    world.remove_and_drop_wire(other);
                    state.power = None;
                }
                if let Some(node) = self.nodes.get_mut(&other) {
                    node.state = state;
                }
            }
        }
        self.propagate(world, pos, layer)?;
        Ok(Some(new))
    }

    fn walk(
        &mut self,
        world: &mut impl WireWorld,
        update: WireUpdate,
        budget: usize,
    ) -> Result<Option<u8>, RedstoneError> {
        let root = self.root(world, update, 0)?;
        let mut remaining = budget;
        let mut layer = 0u64;
        loop {
            while let Some(update) = world.take_reentrant_update() {
                remaining = remaining.checked_sub(1).ok_or(RedstoneError::WorkLimit)?;
                self.root(world, update, layer)?;
            }
            if let Some(pos) = self.queues[0].pop_front() {
                remaining = remaining.checked_sub(1).ok_or(RedstoneError::WorkLimit)?;
                if !world.owns_neighborhood(pos, 24) {
                    continue;
                }
                let Some(node) = self.nodes.get(&pos).copied() else {
                    continue;
                };
                if let Some(old) = node.state.power {
                    if let Some(node) = self.nodes.get_mut(&pos) {
                        node.visited = true;
                    }
                    let signal = world.block_signal(pos);
                    let target = if signal >= 15 {
                        15
                    } else {
                        let neighbors = self.find_neighbors(world, pos);
                        let state = |i: usize| {
                            neighbors[i]
                                .and_then(|p| self.nodes.get(&p))
                                .map_or_else(WireState::default, |node| node.state)
                        };
                        let above = neighbors[1]
                            .and_then(|p| self.nodes.get(&p))
                            .map_or_else(|| world.state(pos.offset(0, 1, 0)), |node| node.state);
                        Self::target_power(
                            signal,
                            above,
                            (0..4).map(|i| (state(4 + i), state(8 + 2 * i), state(9 + 2 * i))),
                        )
                    };
                    let new = Self::apply(world, pos, old, target, false);
                    if new != old {
                        if let Some(node) = self.nodes.get_mut(&pos) {
                            node.state.power = Some(new);
                        }
                        self.propagate(world, pos, layer)?;
                    }
                } else {
                    world.neighbor_changed(pos, node.parent);
                }
            } else if !self.queues[1].is_empty() || !self.queues[2].is_empty() {
                self.queues.rotate_left(1);
                layer = layer.checked_add(1).ok_or(RedstoneError::WorkLimit)?;
            } else {
                break;
            }
        }
        Ok(root)
    }

    pub fn update_surrounding_redstone(
        &mut self,
        world: &mut impl WireWorld,
        update: WireUpdate,
        budget: usize,
    ) -> Result<Option<u8>, RedstoneError> {
        let result = self.walk(world, update, budget);
        self.nodes.clear();
        for queue in &mut self.queues {
            queue.clear();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct World {
        wire: HashMap<BlockPos, u8>,
        powered: bool,
        notified: Vec<BlockPos>,
    }
    impl WireWorld for World {
        fn state(&self, pos: BlockPos) -> WireState {
            WireState {
                power: self.wire.get(&pos).copied(),
                conductor: false,
            }
        }
        fn block_signal(&mut self, pos: BlockPos) -> u8 {
            if pos == BlockPos::default() && self.powered {
                15
            } else {
                0
            }
        }
        fn can_survive(&self, _: BlockPos) -> bool {
            true
        }
        fn remove_and_drop_wire(&mut self, pos: BlockPos) {
            self.wire.remove(&pos);
        }
        fn set_wire_power(&mut self, pos: BlockPos, power: u8) -> bool {
            self.wire.insert(pos, power);
            true
        }
        fn indirect_shapes(&mut self, _: BlockPos) {}
        fn neighbor_shape(&mut self, _: BlockPos, _: BlockPos) {}
        fn neighbor_changed(&mut self, pos: BlockPos, _: BlockPos) {
            self.notified.push(pos);
        }
        fn ambiguous_heading(&mut self) -> usize {
            0
        }
    }
    #[test]
    fn vertical_power_follows_conductors_and_respects_overhead_block() {
        let side = WireState {
            power: Some(2),
            conductor: false,
        };
        let down = WireState {
            power: Some(12),
            conductor: false,
        };
        let up = WireState {
            power: Some(9),
            conductor: false,
        };
        let clear = WireState::default();
        let conductor = WireState {
            power: None,
            conductor: true,
        };
        assert_eq!(
            RedstoneWireTurbo::target_power(0, clear, [(side, down, up)]),
            11
        );
        assert_eq!(
            RedstoneWireTurbo::target_power(0, clear, [(conductor, down, up)]),
            8
        );
        assert_eq!(
            RedstoneWireTurbo::target_power(5, conductor, [(conductor, down, up)]),
            5
        );
    }

    #[test]
    fn north_order_and_vertical_second_layer() {
        let mut turbo = RedstoneWireTurbo::default();
        let pos = BlockPos::default();
        let mut world = World {
            powered: true,
            ..World::default()
        };
        world.wire.insert(pos, 0);
        turbo
            .update_surrounding_redstone(&mut world, WireUpdate { pos, source: None }, 100)
            .unwrap();
        let neighbors = RedstoneWireTurbo::compute_all_neighbors(pos);
        assert_eq!(world.notified[..24], ORDER[0].map(|i| neighbors[i]));
        assert_eq!(
            world.notified[24..],
            [neighbors[2], neighbors[3], neighbors[16], neighbors[19]]
        );
    }
    #[test]
    fn line_fades_on_power_loss_and_budget_is_checked() {
        let mut turbo = RedstoneWireTurbo::default();
        let pos = BlockPos::default();
        let mut world = World {
            powered: true,
            ..World::default()
        };
        for x in 0..4 {
            world.wire.insert(pos.offset(x, 0, 0), 0);
        }
        let update = WireUpdate { pos, source: None };
        turbo
            .update_surrounding_redstone(&mut world, update, 1000)
            .unwrap();
        assert_eq!(
            (0..4)
                .map(|x| world.wire[&pos.offset(x, 0, 0)])
                .collect::<Vec<_>>(),
            [15, 14, 13, 12]
        );
        world.powered = false;
        turbo
            .update_surrounding_redstone(&mut world, update, 5000)
            .unwrap();
        assert!(world.wire.values().all(|p| *p == 0));
        world.powered = true;
        assert_eq!(
            turbo.update_surrounding_redstone(&mut world, update, 0),
            Err(RedstoneError::WorkLimit)
        );
    }
}
