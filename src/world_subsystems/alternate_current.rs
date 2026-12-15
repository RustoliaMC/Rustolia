//! Alternate Current wire discovery, power propagation and notification ordering.

use super::{redstone::Orientation, relative};
use crate::phys::{BlockPos, Direction};
use Direction::{Down, East, North, South, Up, West};
use std::collections::{BTreeMap, HashMap, VecDeque};

const CARDINALS: [Direction; 4] = [West, North, East, South];
const ALL: [Direction; 6] = [West, North, East, South, Down, Up];
const SHAPE_ORDER: [Direction; 6] = [West, East, North, South, Down, Up];
const FLOW: [Option<usize>; 16] = [
    None,
    Some(0),
    Some(1),
    Some(1),
    Some(2),
    None,
    Some(2),
    Some(1),
    Some(3),
    Some(0),
    None,
    Some(0),
    Some(3),
    Some(3),
    Some(2),
    None,
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UpdateOrder {
    #[default]
    HorizontalFirstOutward,
    HorizontalFirstInward,
    VerticalFirstOutward,
    VerticalFirstInward,
}

impl UpdateOrder {
    pub const ALL: [Self; 4] = [
        Self::HorizontalFirstOutward,
        Self::HorizontalFirstInward,
        Self::VerticalFirstOutward,
        Self::VerticalFirstInward,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::HorizontalFirstOutward => "horizontal_first_outward",
            Self::HorizontalFirstInward => "horizontal_first_inward",
            Self::VerticalFirstOutward => "vertical_first_outward",
            Self::VerticalFirstInward => "vertical_first_inward",
        }
    }

    pub fn by_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|order| order.id().eq_ignore_ascii_case(id))
    }

    fn vertical_first(self) -> bool {
        matches!(self, Self::VerticalFirstOutward | Self::VerticalFirstInward)
    }

    fn cardinal_indices(forward: usize) -> [usize; 4] {
        [
            forward,
            (forward + 2) & 3,
            (forward + 1) & 3,
            (forward + 3) & 3,
        ]
    }

    pub fn cardinal_neighbors(self, forward: Direction) -> [Direction; 4] {
        Self::cardinal_indices(cardinal_index(forward)).map(|index| CARDINALS[index])
    }

    pub fn direct_neighbors(self, forward: Direction) -> [Direction; 6] {
        let [f, b, r, l] = self.cardinal_neighbors(forward);
        if self.vertical_first() {
            [Down, Up, f, b, r, l]
        } else {
            [f, b, r, l, Down, Up]
        }
    }

    pub fn neighbors(self, pos: BlockPos, forward: Direction) -> [BlockPos; 24] {
        let [f, b, r, l] = self.cardinal_neighbors(forward);
        let order = self.direct_neighbors(forward);
        let direct = order.map(|dir| relative(pos, dir));
        let far = order.map(|dir| relative(relative(pos, dir), dir));
        let diagonals = if self.vertical_first() {
            [
                (Down, f),
                (Up, b),
                (Down, b),
                (Up, f),
                (Down, r),
                (Up, l),
                (Down, l),
                (Up, r),
                (f, r),
                (b, l),
                (f, l),
                (b, r),
            ]
        } else {
            [
                (f, r),
                (b, l),
                (f, l),
                (b, r),
                (f, Down),
                (b, Up),
                (f, Up),
                (b, Down),
                (r, Down),
                (l, Up),
                (r, Up),
                (l, Down),
            ]
        }
        .map(|(first, second)| relative(relative(pos, first), second));
        let (first, last) = match self {
            Self::HorizontalFirstOutward | Self::VerticalFirstOutward => (direct, far),
            _ => (far, direct),
        };
        std::array::from_fn(|i| match i {
            0..6 => first[i],
            6..18 => diagonals[i - 6],
            _ => last[i - 18],
        })
    }
}

fn cardinal_index(dir: Direction) -> usize {
    CARDINALS
        .iter()
        .position(|&d| d == dir)
        .expect("horizontal direction")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Node {
    pub pos: BlockPos,
    pub wire_power: Option<u8>,
    pub conductor: bool,
    pub signal_source: bool,
    pub air: bool,
}

impl Node {
    pub fn air(pos: BlockPos) -> Self {
        Self {
            pos,
            wire_power: None,
            conductor: false,
            signal_source: false,
            air: true,
        }
    }

    fn receives_updates(self) -> bool {
        self.wire_power.is_none() && !self.air
    }
}

#[derive(Clone, Copy, Debug)]
pub enum WireChange {
    Updated {
        pos: BlockPos,
        orientation: Option<Orientation>,
    },
    Added(BlockPos),
    Removed {
        pos: BlockPos,
        previous_power: u8,
    },
}

/// The owner supplies current block properties, synchronous effects and any resulting wire changes.
pub trait WireLevel {
    fn node(&self, pos: BlockPos) -> Node;
    fn can_survive(&self, pos: BlockPos) -> bool;
    fn signals_disabled(&self) -> bool {
        false
    }
    fn weak_signal(&self, source: BlockPos, toward_source: Direction) -> u8;
    fn direct_signal(&self, source: BlockPos, toward_source: Direction) -> u8;
    fn redstone_event(&mut self, _: BlockPos, _: u8, proposed: u8) -> u8 {
        proposed
    }
    fn set_wire_state(&mut self, pos: BlockPos, power: u8, update_neighbor_shapes: bool) -> bool;
    fn break_wire(&mut self, pos: BlockPos);
    fn update_shape(
        &mut self,
        pos: BlockPos,
        facing: Direction,
        source: BlockPos,
        source_power: u8,
        removed: bool,
    );
    fn update_neighbor(&mut self, pos: BlockPos, source: BlockPos);
    fn take_wire_changes(&mut self) -> Vec<WireChange> {
        Vec::new()
    }
}

pub struct LevelHelper;

impl LevelHelper {
    pub fn set_wire_state(
        level: &mut impl WireLevel,
        pos: BlockPos,
        old: u8,
        proposed: u8,
        added: bool,
    ) -> (u8, bool) {
        let actual = level.redstone_event(pos, old, proposed);
        (actual, level.set_wire_state(pos, actual, added))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WireConnection {
    pub wire: BlockPos,
    pub direction: Direction,
    pub offer: bool,
    pub accept: bool,
}

#[derive(Clone, Debug, Default)]
pub struct WireConnectionManager {
    links: Vec<WireConnection>,
    flow_direction: Option<usize>,
}

impl WireConnectionManager {
    pub fn discover(level: &impl WireLevel, owner: BlockPos) -> Self {
        let below = level.node(relative(owner, Down)).conductor;
        let above = level.node(relative(owner, Up)).conductor;
        let mut links = Vec::new();
        let mut flow = 0;
        for (dir, direction) in CARDINALS.into_iter().enumerate() {
            let side = level.node(relative(owner, direction));
            let start = links.len();
            if side.wire_power.is_some() {
                links.push(WireConnection {
                    wire: side.pos,
                    direction,
                    offer: true,
                    accept: true,
                });
            } else {
                if !side.conductor {
                    let neighbor = level.node(relative(side.pos, Down));
                    if neighbor.wire_power.is_some() {
                        links.push(WireConnection {
                            wire: neighbor.pos,
                            direction,
                            offer: below,
                            accept: true,
                        });
                    }
                }
                if !above {
                    let neighbor = level.node(relative(side.pos, Up));
                    if neighbor.wire_power.is_some() {
                        links.push(WireConnection {
                            wire: neighbor.pos,
                            direction,
                            offer: true,
                            accept: side.conductor,
                        });
                    }
                }
            }
            if start != links.len() {
                flow |= 1 << dir;
            }
        }
        Self {
            links,
            flow_direction: FLOW[flow],
        }
    }

    pub fn connections(&self) -> &[WireConnection] {
        &self.links
    }

    fn ordered(
        &self,
        order: UpdateOrder,
        flow: usize,
    ) -> impl Iterator<Item = WireConnection> + '_ {
        order
            .cardinal_neighbors(CARDINALS[flow])
            .into_iter()
            .flat_map(|direction| {
                self.links
                    .iter()
                    .copied()
                    .filter(move |link| link.direction == direction)
            })
    }
}

#[derive(Clone, Debug)]
pub struct WireNode {
    pub pos: BlockPos,
    pub connections: WireConnectionManager,
    pub current_power: u8,
    pub virtual_power: i8,
    pub external_power: i8,
    flow_in: usize,
    flow_direction: usize,
    added: bool,
    removed: bool,
    should_break: bool,
    root: bool,
    discovered: bool,
    searched: bool,
}

impl WireNode {
    pub fn new(pos: BlockPos, power: u8) -> Self {
        Self {
            pos,
            current_power: power,
            virtual_power: power as i8,
            external_power: -1,
            connections: WireConnectionManager::default(),
            flow_in: 0,
            flow_direction: 0,
            added: false,
            removed: false,
            should_break: false,
            root: false,
            discovered: false,
            searched: false,
        }
    }

    pub fn offer_power(&mut self, power: i8, direction: Direction) -> bool {
        if self.removed || self.should_break || power < self.virtual_power {
            return false;
        }
        let bit = 1 << cardinal_index(direction);
        if power == self.virtual_power {
            self.flow_in |= bit;
            return false;
        }
        self.virtual_power = power;
        self.flow_in = bit;
        true
    }

    fn needs_update(&self) -> bool {
        self.removed || self.should_break || self.virtual_power != self.current_power as i8
    }
    fn priority(&self) -> u8 {
        self.virtual_power.clamp(0, 15) as u8
    }
    fn find_power_flow(&mut self) {
        if let Some(direction) = FLOW[self.flow_in].or(self.connections.flow_direction) {
            self.flow_direction = direction;
        }
    }
}

#[derive(Default)]
pub struct SimpleQueue(VecDeque<BlockPos>);

impl SimpleQueue {
    pub fn offer(&mut self, pos: BlockPos) {
        self.0.push_back(pos);
    }
    pub fn poll(&mut self) -> Option<BlockPos> {
        self.0.pop_front()
    }
    pub fn peek(&self) -> Option<BlockPos> {
        self.0.front().copied()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum QueueNode {
    Wire(BlockPos),
    Block(BlockPos),
}

pub struct PriorityQueue<T> {
    buckets: [BTreeMap<u64, T>; 16],
    entries: HashMap<T, (u8, u64)>,
    sequence: u64,
}

impl<T: Copy + Eq + std::hash::Hash> Default for PriorityQueue<T> {
    fn default() -> Self {
        Self {
            buckets: std::array::from_fn(|_| BTreeMap::new()),
            entries: HashMap::new(),
            sequence: 0,
        }
    }
}

impl<T: Copy + Eq + std::hash::Hash> PriorityQueue<T> {
    pub fn offer(&mut self, node: T, priority: u8) -> bool {
        let priority = priority.min(15);
        if let Some(&(previous, sequence)) = self.entries.get(&node) {
            if previous == priority {
                return false;
            }
            self.buckets[usize::from(previous)].remove(&sequence);
        }
        self.entries.insert(node, (priority, self.sequence));
        self.buckets[usize::from(priority)].insert(self.sequence, node);
        self.sequence += 1;
        true
    }

    pub fn poll(&mut self) -> Option<T> {
        let (_, node) = self
            .buckets
            .iter_mut()
            .rev()
            .find_map(BTreeMap::pop_first)?;
        self.entries.remove(&node);
        Some(node)
    }

    pub fn peek(&self) -> Option<T> {
        self.buckets
            .iter()
            .rev()
            .find_map(|bucket| bucket.first_key_value().map(|(_, &node)| node))
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

pub struct WireHandler {
    pub update_order: UpdateOrder,
}

impl WireHandler {
    pub fn new(update_order: UpdateOrder) -> Self {
        Self { update_order }
    }

    pub fn on_wire_updated(
        &mut self,
        level: &mut impl WireLevel,
        pos: BlockPos,
        orientation: Option<Orientation>,
    ) -> bool {
        if level.node(pos).wire_power.is_none() {
            return false;
        }
        self.update(level, WireChange::Updated { pos, orientation });
        true
    }

    pub fn on_wire_added(&mut self, level: &mut impl WireLevel, pos: BlockPos) {
        self.update(level, WireChange::Added(pos));
    }

    pub fn on_wire_removed(
        &mut self,
        level: &mut impl WireLevel,
        pos: BlockPos,
        previous_power: u8,
    ) {
        self.update(
            level,
            WireChange::Removed {
                pos,
                previous_power,
            },
        );
    }

    fn update(&self, level: &mut impl WireLevel, change: WireChange) {
        let mut network = Network::new(self.update_order);
        network.prepare(level, change);
        network.power(level);
    }
}

struct Network {
    wires: HashMap<BlockPos, WireNode>,
    search: SimpleQueue,
    updates: PriorityQueue<QueueNode>,
    neighboring_wire: HashMap<BlockPos, BlockPos>,
    order: UpdateOrder,
}

impl Network {
    fn new(order: UpdateOrder) -> Self {
        Self {
            order,
            wires: HashMap::new(),
            search: SimpleQueue::default(),
            updates: PriorityQueue::default(),
            neighboring_wire: HashMap::new(),
        }
    }

    fn prepare(&mut self, level: &impl WireLevel, change: WireChange) {
        // Rediscover existing nodes after effects from an earlier power change.
        for wire in self.wires.values_mut() {
            wire.discovered = false;
            wire.searched = false;
            wire.root = false;
        }
        let (pos, orientation, update) = match change {
            WireChange::Updated { pos, orientation } => (pos, orientation, true),
            WireChange::Added(pos) => {
                let Some(power) = level.node(pos).wire_power else {
                    return;
                };
                let mut wire = WireNode::new(pos, power);
                wire.added = true;
                self.wires.insert(pos, wire);
                (pos, None, false)
            }
            WireChange::Removed {
                pos,
                previous_power,
            } => {
                if self.wires.get(&pos).is_some_and(|wire| wire.should_break) {
                    return;
                }
                let mut wire = WireNode::new(pos, previous_power);
                wire.removed = true;
                self.wires.insert(pos, wire);
                (pos, None, false)
            }
        };
        let bias = orientation.map(|ori| {
            if ori.front().axis() == crate::phys::Axis::Y {
                ori.up()
            } else {
                ori.front()
            }
        });
        self.find_root(level, pos, bias);
        if update && self.wires.get(&pos).is_some_and(|wire| wire.searched) {
            let forward = CARDINALS[self.wires[&pos].flow_direction];
            if let Some(orientation) = orientation {
                self.find_roots_around(level, pos, orientation.front().opposite(), forward);
            } else {
                for dir in self.order.direct_neighbors(forward) {
                    self.find_roots_around(level, pos, dir, forward);
                }
            }
        }
        self.search_network(level);
        self.depower_network(level);
    }

    fn find_roots_around(
        &mut self,
        level: &impl WireLevel,
        pos: BlockPos,
        dir: Direction,
        forward: Direction,
    ) {
        let side = level.node(relative(pos, dir));
        if side.conductor || side.signal_source {
            for dir in self.order.cardinal_neighbors(forward) {
                self.find_root(level, relative(side.pos, dir), Some(dir));
            }
        }
    }

    fn discover(&mut self, level: &impl WireLevel, pos: BlockPos) -> bool {
        let node = level.node(pos);
        if !self.wires.get(&pos).is_some_and(|wire| wire.removed) && node.wire_power.is_none() {
            return false;
        }
        let wire = self
            .wires
            .entry(pos)
            .or_insert_with(|| WireNode::new(pos, node.wire_power.unwrap()));
        if !wire.discovered {
            if let Some(power) = node.wire_power.filter(|_| !wire.removed) {
                wire.current_power = power;
            }
            wire.should_break = !wire.removed && !level.can_survive(pos);
            wire.discovered = true;
            wire.external_power = -1;
            wire.virtual_power = wire.current_power as i8;
            wire.connections = WireConnectionManager::discover(level, pos);
        }
        true
    }

    fn find_root(&mut self, level: &impl WireLevel, pos: BlockPos, bias: Option<Direction>) {
        if self.wires.get(&pos).is_some_and(|wire| wire.discovered) || !self.discover(level, pos) {
            return;
        }
        self.find_external_power(level, pos);
        self.find_power(level, pos, false);
        let wire = self.wires.get_mut(&pos).unwrap();
        if wire.needs_update() {
            wire.flow_direction = wire
                .connections
                .flow_direction
                .or_else(|| bias.map(cardinal_index))
                .unwrap_or(0);
            wire.root = true;
            wire.searched = true;
            self.search.offer(pos);
        }
    }

    fn find_external_power(&mut self, level: &impl WireLevel, pos: BlockPos) {
        let wire = self.wires.get_mut(&pos).unwrap();
        if wire.removed || wire.should_break || wire.external_power >= 0 {
            return;
        }
        let mut power = 0;
        if !level.signals_disabled() {
            for direction in ALL {
                let neighbor = level.node(relative(pos, direction));
                if neighbor.wire_power.is_some() {
                    continue;
                }
                if neighbor.conductor {
                    for dir in ALL {
                        let direct = level.node(relative(neighbor.pos, dir));
                        if direct.signal_source && direct.wire_power.is_none() {
                            power = power.max(level.direct_signal(direct.pos, dir));
                        }
                    }
                }
                if neighbor.signal_source {
                    power = power.max(level.weak_signal(neighbor.pos, direction));
                }
                if power >= 15 {
                    break;
                }
            }
        }
        wire.external_power = power.min(15) as i8;
        wire.virtual_power = wire.virtual_power.max(wire.external_power);
    }

    fn find_power(&mut self, level: &impl WireLevel, pos: BlockPos, ignore_searched: bool) {
        let wire = self.wires.get_mut(&pos).unwrap();
        wire.virtual_power = wire.external_power;
        wire.flow_in = 0;
        if wire.removed || wire.should_break || wire.external_power >= 14 {
            return;
        }
        let connections = wire.connections.links.clone();
        for link in connections.into_iter().filter(|link| link.accept) {
            let neighbor = self
                .wires
                .get(&link.wire)
                .filter(|neighbor| neighbor.discovered);
            if ignore_searched && neighbor.is_some_and(|neighbor| neighbor.searched) {
                continue;
            }
            let power = neighbor.map_or_else(
                || level.node(link.wire).wire_power.unwrap_or(0) as i8,
                |wire| wire.virtual_power,
            );
            self.wires
                .get_mut(&pos)
                .unwrap()
                .offer_power((power - 1).max(0), link.direction.opposite());
        }
    }

    fn search_network(&mut self, level: &impl WireLevel) {
        let mut index = 0;
        while let Some(&pos) = self.search.0.get(index) {
            index += 1;
            let wire = &self.wires[&pos];
            let links: Vec<_> = wire
                .connections
                .ordered(self.order, wire.flow_direction)
                .filter(|link| link.offer)
                .collect();
            for link in links {
                let neighbor = link.wire;
                if self.wires.get(&neighbor).is_some_and(|wire| wire.searched)
                    || !self.discover(level, neighbor)
                {
                    continue;
                }
                self.find_power(level, neighbor, false);
                if self.wires[&neighbor].virtual_power < self.wires[&neighbor].current_power as i8 {
                    self.find_external_power(level, neighbor);
                }
                let wire = self.wires.get_mut(&neighbor).unwrap();
                if wire.needs_update() {
                    wire.searched = true;
                    wire.flow_direction = cardinal_index(link.direction);
                    self.search.offer(neighbor);
                }
            }
        }
    }

    fn depower_network(&mut self, level: &impl WireLevel) {
        while let Some(pos) = self.search.poll() {
            self.find_power(level, pos, true);
            let wire = self.wires.get_mut(&pos).unwrap();
            if wire.root || wire.removed || wire.should_break || wire.virtual_power > 0 {
                self.queue_wire(level, pos);
            } else {
                wire.virtual_power -= 1;
            }
        }
    }

    fn queue_wire(&mut self, level: &impl WireLevel, pos: BlockPos) {
        if self.wires[&pos].needs_update() {
            self.updates
                .offer(QueueNode::Wire(pos), self.wires[&pos].priority());
        } else {
            self.transmit_power(level, pos);
        }
    }

    fn transmit_power(&mut self, level: &impl WireLevel, pos: BlockPos) {
        let wire = self.wires.get_mut(&pos).unwrap();
        wire.find_power_flow();
        let level_out = (wire.virtual_power - 1).max(0);
        let links: Vec<_> = wire
            .connections
            .ordered(self.order, wire.flow_direction)
            .filter(|link| link.offer)
            .collect();
        for link in links {
            let other = link.wire;
            if let Some(wire) = self.wires.get_mut(&other) {
                if wire.offer_power(level_out, link.direction) {
                    self.queue_wire(level, other);
                }
            } else if let Some(power) = level.node(other).wire_power {
                self.wires.insert(other, WireNode::new(other, power));
                if self
                    .wires
                    .get_mut(&other)
                    .unwrap()
                    .offer_power(level_out, link.direction)
                {
                    self.queue_wire(level, other);
                }
            }
        }
    }

    fn power(&mut self, level: &mut impl WireLevel) {
        while let Some(item) = self.updates.poll() {
            match item {
                QueueNode::Wire(pos) => {
                    if self.wires[&pos].needs_update() {
                        self.update_wire(level, pos);
                    }
                }
                QueueNode::Block(pos) => {
                    if let Some(source) = self.neighboring_wire.remove(&pos) {
                        level.update_neighbor(pos, source);
                    }
                }
            }
            self.apply_wire_changes(level);
        }
    }

    fn apply_wire_changes(&mut self, level: &mut impl WireLevel) {
        for change in level.take_wire_changes() {
            self.prepare(level, change);
        }
    }

    fn update_wire(&mut self, level: &mut impl WireLevel, pos: BlockPos) {
        self.transmit_power(level, pos);
        let wire = self.wires.get_mut(&pos).unwrap();
        let changed = if wire.removed {
            true
        } else if level.node(pos).wire_power.is_none() {
            false
        } else if wire.should_break {
            level.break_wire(pos);
            true
        } else {
            let (actual, changed) = LevelHelper::set_wire_state(
                level,
                pos,
                wire.current_power,
                wire.priority(),
                wire.added,
            );
            wire.current_power = actual;
            changed
        };
        if !changed {
            return;
        }
        let forward = CARDINALS[wire.flow_direction];
        let priority = wire.priority();
        let power = wire.current_power;
        let removed = wire.removed || wire.should_break;
        for neighbor in self.order.neighbors(pos, forward) {
            if level.node(neighbor).receives_updates() {
                self.neighboring_wire.insert(neighbor, pos);
                self.updates.offer(QueueNode::Block(neighbor), priority);
            }
        }
        for dir in SHAPE_ORDER {
            let neighbor = relative(pos, dir);
            if level.node(neighbor).receives_updates() {
                level.update_shape(neighbor, dir.opposite(), pos, power, removed);
                self.apply_wire_changes(level);
            }
        }
    }
}
