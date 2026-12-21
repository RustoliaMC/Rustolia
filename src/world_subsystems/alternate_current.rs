//! Alternate Current wire discovery, power propagation and notification ordering.

use super::{pack_block_pos, redstone::Orientation, relative};
use crate::phys::{BlockPos, Direction};
use Direction::{Down, East, North, South, Up, West};
use std::collections::{HashMap, VecDeque};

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
        let id = id.to_uppercase();
        Self::ALL
            .into_iter()
            .find(|order| order.id().eq_ignore_ascii_case(&id))
    }

    /// Rotate one step clockwise in Alternate Current's horizontal direction table.
    pub fn next_direction(direction: Direction) -> Direction {
        CARDINALS[(cardinal_index(direction) + 1) & 3]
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
        self.neighbor_steps(forward).map(|(first, second)| {
            let pos = relative(pos, first);
            second.map_or(pos, |direction| relative(pos, direction))
        })
    }

    pub fn for_each_neighbor(
        self,
        pos: BlockPos,
        forward: Direction,
        action: impl FnMut(BlockPos),
    ) {
        self.neighbors(pos, forward).into_iter().for_each(action);
    }

    fn neighbor_steps(self, forward: Direction) -> [(Direction, Option<Direction>); 24] {
        let [f, b, r, l] = self.cardinal_neighbors(forward);
        let order = self.direct_neighbors(forward);
        let direct = order.map(|dir| (dir, None));
        let far = order.map(|dir| (dir, Some(dir)));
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
        .map(|(first, second)| (first, Some(second)));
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
    let index = direction_index(dir);
    assert!(index < CARDINALS.len(), "horizontal direction");
    index
}

fn direction_index(dir: Direction) -> usize {
    match dir {
        West => 0,
        North => 1,
        East => 2,
        South => 3,
        Down => 4,
        Up => 5,
    }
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

    fn normalized(mut self, pos: BlockPos) -> Self {
        self.pos = pos;
        if self.wire_power.is_some() {
            self.air = false;
            self.conductor = false;
            self.signal_source = false;
        }
        self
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WireShapeUpdate {
    pub pos: BlockPos,
    pub facing: Direction,
    pub source: BlockPos,
    pub source_power: u8,
    pub removed: bool,
    pub flags: u32,
    pub recursion_limit: u32,
}

/// The owner supplies current block properties, synchronous effects and any resulting wire changes.
pub trait WireLevel {
    fn node(&self, pos: BlockPos) -> Node;
    fn can_survive(&self, pos: BlockPos) -> bool;
    fn signals_disabled(&self) -> bool {
        false
    }
    /// Preserve the last known input at an unavailable owner boundary.
    fn retained_power(&self, _pos: BlockPos) -> u8 {
        0
    }
    fn wire_update_order(&self) -> Option<UpdateOrder> {
        None
    }
    fn weak_signal(&self, source: BlockPos, toward_source: Direction) -> u8;
    fn direct_signal(&self, source: BlockPos, toward_source: Direction) -> u8;
    fn redstone_event(&mut self, _: BlockPos, _: u8, proposed: u8) -> u8 {
        proposed
    }
    fn wire_y_bounds(&self) -> std::ops::RangeInclusive<i32> {
        i32::MIN..=i32::MAX
    }
    fn wire_section_available(&self, _chunk: [i32; 2], _section_y: i32) -> bool {
        true
    }
    /// Write the wire directly, mark a changed chunk dirty and notify clients.
    /// When requested, update old indirect, new direct, then new indirect shapes.
    /// Return false for an unchanged state. Ordinary neighbor updates are queued by the handler.
    fn set_wire_state(&mut self, pos: BlockPos, power: u8, update_neighbor_shapes: bool) -> bool;
    fn set_wire_state_with_flags(
        &mut self,
        pos: BlockPos,
        power: u8,
        shape_flags: Option<u32>,
    ) -> bool {
        self.set_wire_state(pos, power, shape_flags.is_some())
    }
    /// Drop wire resources and replace the state with air.
    fn break_wire(&mut self, pos: BlockPos);
    fn break_wire_with_flags(&mut self, pos: BlockPos, _flags: u32) {
        self.break_wire(pos);
    }
    fn update_shape(
        &mut self,
        pos: BlockPos,
        facing: Direction,
        source: BlockPos,
        source_power: u8,
        removed: bool,
    );
    fn update_wire_shape(&mut self, update: WireShapeUpdate) {
        self.update_shape(
            update.pos,
            update.facing,
            update.source,
            update.source_power,
            update.removed,
        );
    }
    fn update_neighbor(&mut self, pos: BlockPos, source: BlockPos);
    fn take_wire_changes(&mut self) -> Vec<WireChange> {
        Vec::new()
    }
}

pub struct LevelHelper;

impl LevelHelper {
    pub const UPDATE_CLIENTS: u32 = 2;
    pub const SHAPE_UPDATE_LIMIT: u32 = 512;

    pub fn do_redstone_event(
        level: &mut impl WireLevel,
        pos: BlockPos,
        old: u8,
        proposed: u8,
    ) -> u8 {
        level.redstone_event(pos, old, proposed)
    }

    pub fn set_wire_state(
        level: &mut impl WireLevel,
        pos: BlockPos,
        old: u8,
        proposed: u8,
        added: bool,
    ) -> (u8, bool) {
        let actual = Self::do_redstone_event(level, pos, old, proposed);
        (actual, Self::write_wire_state(level, pos, actual, added))
    }

    fn write_wire_state(level: &mut impl WireLevel, pos: BlockPos, power: u8, added: bool) -> bool {
        assert!(power <= 15, "redstone event power must be in 0..=15");
        let [x, y, z] = pos;
        level.wire_y_bounds().contains(&y)
            && level.wire_section_available([x >> 4, z >> 4], y >> 4)
            && level.set_wire_state_with_flags(pos, power, added.then_some(Self::UPDATE_CLIENTS))
    }

    pub fn do_update_neighbors(level: &mut impl WireLevel, pos: BlockPos, source: BlockPos) {
        level.update_neighbor(pos, source);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WireConnection {
    pub wire: BlockPos,
    pub direction: Direction,
    pub offer: bool,
    pub accept: bool,
}

impl WireConnection {
    pub fn flow(self) -> usize {
        1 << cardinal_index(self.direction)
    }
}

#[derive(Clone, Debug, Default)]
pub struct WireConnectionManager {
    links: Vec<WireConnection>,
    groups: [std::ops::Range<usize>; 4],
    flow_total: usize,
    flow_direction: Option<usize>,
}

impl WireConnectionManager {
    pub fn discover(level: &impl WireLevel, owner: BlockPos) -> Self {
        let mut connections = Self::default();
        connections.set(
            owner,
            |pos, direction| {
                let neighbor = relative(pos, direction);
                (neighbor, level.node(neighbor).normalized(neighbor))
            },
            |_| {},
        );
        connections
    }

    fn set<T: Copy>(
        &mut self,
        owner: T,
        mut neighbor: impl FnMut(T, Direction) -> (T, Node),
        mut record_target: impl FnMut(T),
    ) {
        self.clear();
        let below = neighbor(owner, Down).1.conductor;
        let above = neighbor(owner, Up).1.conductor;
        for (dir, direction) in CARDINALS.into_iter().enumerate() {
            let (side_id, side) = neighbor(owner, direction);
            let start = self.links.len();
            let mut add = |id, wire, offer, accept| {
                let connection = WireConnection {
                    wire,
                    direction,
                    offer,
                    accept,
                };
                record_target(id);
                self.add(connection);
            };
            if side.wire_power.is_some() {
                add(side_id, side.pos, true, true);
            } else {
                if !side.conductor {
                    let (id, lower) = neighbor(side_id, Down);
                    if lower.wire_power.is_some() {
                        add(id, lower.pos, below, true);
                    }
                }
                if !above {
                    let (id, upper) = neighbor(side_id, Up);
                    if upper.wire_power.is_some() {
                        add(id, upper.pos, true, side.conductor);
                    }
                }
            }
            self.groups[dir] = start..self.links.len();
        }
        self.flow_direction = FLOW[self.flow_total];
    }

    fn add(&mut self, connection: WireConnection) {
        self.flow_total |= connection.flow();
        self.links.push(connection);
    }

    pub fn clear(&mut self) {
        self.links.clear();
        self.groups = Default::default();
        self.flow_total = 0;
        self.flow_direction = None;
    }

    pub fn total(&self) -> usize {
        self.links.len()
    }

    pub fn flow_total(&self) -> usize {
        self.flow_total
    }

    pub fn flow_direction(&self) -> Option<Direction> {
        self.flow_direction.map(|direction| CARDINALS[direction])
    }

    pub fn connections(&self) -> &[WireConnection] {
        &self.links
    }

    pub fn for_each(&self, action: impl FnMut(WireConnection)) {
        self.links.iter().copied().for_each(action);
    }

    pub fn for_each_ordered(
        &self,
        order: UpdateOrder,
        forward: Direction,
        mut action: impl FnMut(WireConnection),
    ) {
        for index in self.ordered_groups(order, forward).into_iter().flatten() {
            action(self.links[index]);
        }
    }

    fn ordered_groups(
        &self,
        order: UpdateOrder,
        forward: Direction,
    ) -> [std::ops::Range<usize>; 4] {
        order
            .cardinal_neighbors(forward)
            .map(|direction| self.groups[cardinal_index(direction)].clone())
    }
}

#[derive(Clone, Debug)]
pub struct WireNode {
    pub pos: BlockPos,
    pub connections: WireConnectionManager,
    pub current_power: u8,
    pub virtual_power: i8,
    pub external_power: i8,
    targets: Vec<NodeId>,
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
            external_power: 0,
            connections: WireConnectionManager::default(),
            targets: Vec::new(),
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

    fn prepare_for_power(&mut self, can_survive: bool) {
        self.discovered = true;
        self.searched = false;
        self.should_break |= !self.removed && !can_survive;
        self.virtual_power = self.current_power as i8;
        self.external_power = -1;
    }

    fn reset_discovery(&mut self) {
        self.root = false;
        self.discovered = false;
        self.searched = false;
    }

    fn set_power(&mut self, level: &mut impl WireLevel, power: u8) -> bool {
        self.current_power = power;
        LevelHelper::write_wire_state(level, self.pos, power, self.added)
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
    pub fn contains(&self, pos: &BlockPos) -> bool {
        self.0.contains(pos)
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

struct Bucket<T> {
    head: Option<T>,
    tail: Option<T>,
}

#[derive(Clone, Copy)]
struct QueueEntry<T> {
    priority: u8,
    prev: Option<T>,
    next: Option<T>,
}

pub struct PriorityQueue<T> {
    buckets: [Bucket<T>; 16],
    entries: HashMap<T, QueueEntry<T>>,
}

impl<T: Copy + Eq + std::hash::Hash> Default for PriorityQueue<T> {
    fn default() -> Self {
        Self {
            buckets: std::array::from_fn(|_| Bucket {
                head: None,
                tail: None,
            }),
            entries: HashMap::new(),
        }
    }
}

impl<T: Copy + Eq + std::hash::Hash> PriorityQueue<T> {
    pub fn offer(&mut self, node: T, priority: u8) -> bool {
        let priority = priority.min(15);
        if let Some(entry) = self.entries.get(&node) {
            if entry.priority == priority {
                return false;
            }
            self.remove(node);
        }
        let bucket = &mut self.buckets[usize::from(priority)];
        let prev = bucket.tail.replace(node);
        if let Some(prev) = prev {
            self.entries.get_mut(&prev).unwrap().next = Some(node);
        } else {
            bucket.head = Some(node);
        }
        self.entries.insert(
            node,
            QueueEntry {
                priority,
                prev,
                next: None,
            },
        );
        true
    }

    pub fn poll(&mut self) -> Option<T> {
        let node = self.peek()?;
        self.remove(node);
        Some(node)
    }

    fn remove(&mut self, node: T) {
        let entry = self.entries.remove(&node).unwrap();
        let bucket = &mut self.buckets[usize::from(entry.priority)];
        if let Some(prev) = entry.prev {
            self.entries.get_mut(&prev).unwrap().next = entry.next;
        } else {
            bucket.head = entry.next;
        }
        if let Some(next) = entry.next {
            self.entries.get_mut(&next).unwrap().prev = entry.prev;
        } else {
            bucket.tail = entry.prev;
        }
    }

    pub fn peek(&self) -> Option<T> {
        self.buckets.iter().rev().find_map(|bucket| bucket.head)
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn contains(&self, node: &T) -> bool {
        self.entries.contains_key(node)
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        for bucket in &mut self.buckets {
            bucket.head = None;
            bucket.tail = None;
        }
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
        self.update(level, WireChange::Updated { pos, orientation })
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

    fn update(&self, level: &mut impl WireLevel, change: WireChange) -> bool {
        let mut network = Network::new(self.update_order);
        if !network.prepare(level, change, false) {
            return false;
        }
        network.power(level);
        true
    }

    pub fn on_wire_received_update(
        &mut self,
        level: &mut impl WireLevel,
        pos: BlockPos,
        orientation: Option<Orientation>,
    ) -> bool {
        self.on_wire_updated(level, pos, orientation)
    }
}

type NodeId = usize;

/// Queue entries and connections keep their identity even when a position changes block type.
struct CachedNode {
    state: Node,
    neighbors: [Option<NodeId>; 6],
    invalid: bool,
    wire: Option<Box<WireNode>>,
    // Block notifications inherit the source wire's last queued priority.
    priority: u8,
    neighbor_wire: Option<NodeId>,
}

impl CachedNode {
    fn new(state: Node) -> Self {
        Self {
            state,
            neighbors: [None; 6],
            invalid: false,
            wire: state
                .wire_power
                .map(|power| Box::new(WireNode::new(state.pos, power))),
            priority: state.wire_power.unwrap_or(0),
            neighbor_wire: None,
        }
    }
}

struct Network {
    nodes: Vec<CachedNode>,
    positions: HashMap<i64, NodeId>,
    search: VecDeque<NodeId>,
    updates: PriorityQueue<NodeId>,
    default_order: UpdateOrder,
    order: UpdateOrder,
}

impl Network {
    fn new(order: UpdateOrder) -> Self {
        Self {
            nodes: Vec::new(),
            positions: HashMap::new(),
            search: VecDeque::new(),
            updates: PriorityQueue::default(),
            default_order: order,
            order,
        }
    }

    fn wire(&self, id: NodeId) -> &WireNode {
        self.nodes[id].wire.as_deref().unwrap()
    }

    fn wire_mut(&mut self, id: NodeId) -> &mut WireNode {
        self.nodes[id].wire.as_deref_mut().unwrap()
    }

    fn add_node(&mut self, state: Node) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(CachedNode::new(state));
        id
    }

    fn get_node(&mut self, level: &impl WireLevel, pos: BlockPos) -> NodeId {
        let key = pack_block_pos(pos);
        let id = if let Some(&id) = self.positions.get(&key) {
            self.revalidate(level, id)
        } else {
            self.add_node(level.node(pos).normalized(pos))
        };
        self.positions.insert(key, id);
        id
    }

    fn revalidate(&mut self, level: &impl WireLevel, id: NodeId) -> NodeId {
        let node = &mut self.nodes[id];
        if !node.invalid {
            return id;
        }

        let pos = node.state.pos;
        let state = level.node(pos).normalized(pos);
        if node.wire.is_some() != state.wire_power.is_some() {
            return self.add_node(state);
        }

        node.invalid = false;
        if let Some(wire) = &mut node.wire {
            wire.reset_discovery();
        } else {
            node.state = state;
        }
        id
    }

    fn neighbor(&mut self, level: &impl WireLevel, id: NodeId, direction: Direction) -> NodeId {
        let index = direction_index(direction);
        let node = &self.nodes[id];
        let cached = node.neighbors[index];
        if let Some(other) = cached.filter(|&other| !self.nodes[other].invalid) {
            return other;
        }

        let pos = relative(node.state.pos, direction);
        let other = self.get_node(level, pos);
        if cached != Some(other) {
            self.nodes[id].neighbors[index] = Some(other);
            self.nodes[other].neighbors[direction_index(direction.opposite())] = Some(id);
        }
        other
    }

    fn prepare(&mut self, level: &impl WireLevel, change: WireChange, updating: bool) -> bool {
        let id = match change {
            WireChange::Updated { pos, .. } | WireChange::Added(pos) => {
                let id = self.get_node(level, pos);
                let Some(wire) = &mut self.nodes[id].wire else {
                    return false;
                };
                if matches!(change, WireChange::Added(_)) {
                    wire.added = true;
                }
                id
            }
            WireChange::Removed {
                pos,
                previous_power,
            } => {
                let previous = self.positions.remove(&pack_block_pos(pos));
                let id = previous
                    .filter(|&id| self.nodes[id].wire.is_some())
                    .unwrap_or_else(|| {
                        self.add_node(
                            Node {
                                wire_power: Some(previous_power),
                                ..Node::air(pos)
                            }
                            .normalized(pos),
                        )
                    });
                self.nodes[id].invalid = true;
                let wire = self.wire_mut(id);
                wire.removed = true;
                if updating && wire.should_break {
                    return true;
                }
                id
            }
        };

        if updating {
            for &id in self.positions.values() {
                self.nodes[id].invalid = true;
            }
        }
        self.order = level.wire_update_order().unwrap_or(self.default_order);
        // The original wire still represents the change when its position has been replaced.
        self.revalidate(level, id);
        match change {
            WireChange::Updated { orientation, .. } => self.find_roots(level, id, orientation),
            _ => self.find_root(level, id, None),
        }
        self.search_network(level);
        self.depower_network();
        true
    }

    fn find_roots(&mut self, level: &impl WireLevel, id: NodeId, orientation: Option<Orientation>) {
        let bias = orientation.map(|orientation| {
            if orientation.front().axis() == crate::phys::Axis::Y {
                orientation.up()
            } else {
                orientation.front()
            }
        });
        self.find_root(level, id, bias);
        let wire = self.wire(id);
        if !wire.searched {
            return;
        }

        let forward = CARDINALS[wire.flow_direction];
        if let Some(orientation) = orientation {
            self.find_roots_around(level, id, orientation.front().opposite(), forward);
        } else {
            for direction in self.order.direct_neighbors(forward) {
                self.find_roots_around(level, id, direction, forward);
            }
        }
    }

    fn find_roots_around(
        &mut self,
        level: &impl WireLevel,
        id: NodeId,
        direction: Direction,
        forward: Direction,
    ) {
        let side = self.neighbor(level, id, direction);
        let state = self.nodes[side].state;
        if state.conductor || state.signal_source {
            for direction in self.order.cardinal_neighbors(forward) {
                let other = self.neighbor(level, side, direction);
                if self.nodes[other].wire.is_some() {
                    self.find_root(level, other, Some(direction));
                }
            }
        }
    }

    fn discover(&mut self, level: &impl WireLevel, id: NodeId) {
        let wire = self.wire_mut(id);
        if wire.discovered {
            return;
        }
        let can_survive = wire.removed || wire.should_break || level.can_survive(wire.pos);
        wire.prepare_for_power(can_survive);

        let mut connections = std::mem::take(&mut wire.connections);
        let mut targets = std::mem::take(&mut wire.targets);
        targets.clear();
        connections.set(
            id,
            |owner, direction| {
                let other = self.neighbor(level, owner, direction);
                (other, self.nodes[other].state)
            },
            |target| targets.push(target),
        );
        let wire = self.wire_mut(id);
        wire.connections = connections;
        wire.targets = targets;
    }

    fn find_root(&mut self, level: &impl WireLevel, id: NodeId, bias: Option<Direction>) {
        if self.wire(id).discovered {
            return;
        }
        self.discover(level, id);
        self.find_external_power(level, id);
        self.find_power(id, false);
        let wire = self.wire(id);
        if wire.needs_update() {
            let flow = wire
                .connections
                .flow_direction
                .or_else(|| bias.map(cardinal_index))
                .unwrap_or(0);
            self.queue_search(id, true, flow);
        }
    }

    fn find_external_power(&mut self, level: &impl WireLevel, id: NodeId) {
        let wire = self.wire(id);
        if wire.removed || wire.should_break || wire.external_power >= 0 {
            return;
        }
        let power = self.external_power(level, id) as i8;
        let wire = self.wire_mut(id);
        wire.external_power = power;
        wire.virtual_power = wire.virtual_power.max(power);
    }

    fn external_power(&mut self, level: &impl WireLevel, id: NodeId) -> u8 {
        if level.signals_disabled() {
            return 0;
        }
        let mut power = level.retained_power(self.nodes[id].state.pos);
        for direction in ALL {
            let other = self.neighbor(level, id, direction);
            let state = self.nodes[other].state;
            if state.conductor {
                power = power.max(self.direct_signal_to(level, other));
            }
            if state.signal_source {
                power = power.max(level.weak_signal(state.pos, direction));
            }
            if power >= 15 {
                return 15;
            }
        }
        power
    }

    fn direct_signal_to(&mut self, level: &impl WireLevel, conductor: NodeId) -> u8 {
        let mut power = 0;
        for direction in ALL {
            let other = self.neighbor(level, conductor, direction);
            let state = self.nodes[other].state;
            if state.signal_source {
                power = power.max(level.direct_signal(state.pos, direction));
                if power >= 15 {
                    return 15;
                }
            }
        }
        power
    }

    fn find_power(&mut self, id: NodeId, ignore_searched: bool) {
        let wire = self.wire_mut(id);
        wire.virtual_power = wire.external_power;
        wire.flow_in = 0;
        if wire.removed || wire.should_break || wire.external_power >= 14 {
            return;
        }
        for index in 0..wire.connections.total() {
            let (target, link) = self.connection(id, index);
            let other = self.wire(target);
            if link.accept && (!ignore_searched || !other.searched) {
                let incoming = (other.virtual_power - 1).max(0);
                self.wire_mut(id)
                    .offer_power(incoming, link.direction.opposite());
            }
        }
    }

    fn connection(&self, id: NodeId, index: usize) -> (NodeId, WireConnection) {
        let wire = self.wire(id);
        (wire.targets[index], wire.connections.links[index])
    }

    fn ordered_groups(&self, id: NodeId) -> [std::ops::Range<usize>; 4] {
        let wire = self.wire(id);
        wire.connections
            .ordered_groups(self.order, CARDINALS[wire.flow_direction])
    }

    fn queue_search(&mut self, id: NodeId, root: bool, flow: usize) {
        self.search.push_back(id);
        let wire = self.wire_mut(id);
        wire.root = root;
        wire.searched = true;
        wire.flow_direction = flow;
    }

    fn search_network(&mut self, level: &impl WireLevel) {
        let mut index = 0;
        while let Some(&id) = self.search.get(index) {
            index += 1;
            for index in self.ordered_groups(id).into_iter().flatten() {
                let (target, link) = self.connection(id, index);
                if !link.offer || self.wire(target).searched {
                    continue;
                }
                self.discover(level, target);
                self.find_power(target, false);
                let other = self.wire(target);
                if other.virtual_power < other.current_power as i8 {
                    self.find_external_power(level, target);
                }
                if self.wire(target).needs_update() {
                    self.queue_search(target, false, cardinal_index(link.direction));
                }
            }
        }
    }

    fn depower_network(&mut self) {
        while let Some(id) = self.search.pop_front() {
            self.find_power(id, true);
            let wire = self.wire_mut(id);
            if wire.root || wire.removed || wire.should_break || wire.virtual_power > 0 {
                self.queue_wire(id);
            } else {
                wire.virtual_power -= 1;
            }
        }
    }

    fn queue_update(&mut self, id: NodeId, priority: u8) {
        if self.updates.offer(id, priority) {
            self.nodes[id].priority = priority;
        }
    }

    fn queue_wire(&mut self, id: NodeId) {
        let wire = self.wire(id);
        if wire.needs_update() {
            self.queue_update(id, wire.priority());
        } else {
            self.transmit_power(id);
        }
    }

    fn transmit_power(&mut self, id: NodeId) {
        self.wire_mut(id).find_power_flow();
        for index in self.ordered_groups(id).into_iter().flatten() {
            let (target, link) = self.connection(id, index);
            let power = (self.wire(id).virtual_power - 1).max(0);
            if link.offer && self.wire_mut(target).offer_power(power, link.direction) {
                self.queue_wire(target);
            }
        }
    }

    fn power(&mut self, level: &mut impl WireLevel) {
        while let Some(id) = self.updates.poll() {
            if let Some(wire) = &self.nodes[id].wire {
                if wire.needs_update() {
                    self.update_wire(level, id);
                }
            } else if let Some(source) = self.nodes[id].neighbor_wire {
                LevelHelper::do_update_neighbors(
                    level,
                    self.nodes[id].state.pos,
                    self.nodes[source].state.pos,
                );
                self.apply_wire_changes(level);
            }
        }
    }

    fn apply_wire_changes(&mut self, level: &mut impl WireLevel) {
        for change in level.take_wire_changes() {
            self.prepare(level, change, true);
        }
    }

    fn queue_neighbors(&mut self, level: &impl WireLevel, source: NodeId) {
        let forward = CARDINALS[self.wire(source).flow_direction];
        let [f, b, r, l] = self.order.cardinal_neighbors(forward);
        let mut direct = [0; 6];
        for direction in [f, r, b, l, Down, Up] {
            direct[direction_index(direction)] = self.neighbor(level, source, direction);
        }
        for (first, second) in self.order.neighbor_steps(forward) {
            let first = direct[direction_index(first)];
            let target = second.map_or(first, |direction| self.neighbor(level, first, direction));
            if self.nodes[target].state.receives_updates() {
                self.nodes[target].neighbor_wire = Some(source);
                self.queue_update(target, self.nodes[source].priority);
            }
        }
    }

    fn update_wire(&mut self, level: &mut impl WireLevel, id: NodeId) {
        self.transmit_power(id);
        if !self.apply_power(level, id) {
            return;
        }

        self.queue_neighbors(level, id);
        let wire = self.wire(id);
        let (pos, power, removed) = (
            wire.pos,
            wire.current_power,
            wire.removed || wire.should_break,
        );
        for direction in SHAPE_ORDER {
            let other = self.neighbor(level, id, direction);
            let state = self.nodes[other].state;
            if state.receives_updates() {
                level.update_wire_shape(WireShapeUpdate {
                    pos: state.pos,
                    facing: direction.opposite(),
                    source: pos,
                    source_power: power,
                    removed,
                    flags: LevelHelper::UPDATE_CLIENTS,
                    recursion_limit: LevelHelper::SHAPE_UPDATE_LIMIT,
                });
                self.apply_wire_changes(level);
            }
        }
    }

    fn apply_power(&mut self, level: &mut impl WireLevel, id: NodeId) -> bool {
        let wire = self.wire(id);
        let pos = wire.pos;
        if wire.removed {
            return true;
        }
        if level.node(pos).wire_power.is_none() {
            return false;
        }
        if wire.should_break {
            level.break_wire_with_flags(pos, LevelHelper::UPDATE_CLIENTS);
            self.apply_wire_changes(level);
            return true;
        }

        let actual =
            LevelHelper::do_redstone_event(level, pos, wire.current_power, wire.priority());
        self.apply_wire_changes(level);
        let changed = self.wire_mut(id).set_power(level, actual);
        self.apply_wire_changes(level);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::HashSet};

    const ORIGIN: BlockPos = [0, 0, 0];
    type SignalRead = (bool, BlockPos, Direction);

    #[derive(Default)]
    struct Grid {
        wires: HashMap<BlockPos, u8>,
        solid: HashSet<BlockPos>,
        sources: HashMap<BlockPos, (u8, u8)>,
        unsupported: HashSet<BlockPos>,
        reads: RefCell<Vec<BlockPos>>,
        signals: RefCell<Vec<SignalRead>>,
        writes: Vec<(BlockPos, u8, Option<u32>)>,
        breaks: Vec<(BlockPos, u32)>,
        shapes: Vec<WireShapeUpdate>,
        notifications: Vec<(BlockPos, BlockPos)>,
        timeline: Vec<(&'static str, BlockPos)>,
        changes: Vec<WireChange>,
        shape_trigger: Option<(BlockPos, BlockPos)>,
        event_trigger: Option<BlockPos>,
        event_power: Option<u8>,
        missing_section: Option<([i32; 2], i32)>,
        disabled: bool,
        order: Option<UpdateOrder>,
    }

    impl WireLevel for Grid {
        fn node(&self, pos: BlockPos) -> Node {
            self.reads.borrow_mut().push(pos);
            let wire_power = self.wires.get(&pos).copied();
            let conductor = self.solid.contains(&pos);
            let signal_source = self.sources.contains_key(&pos);
            Node {
                pos,
                wire_power,
                conductor,
                signal_source,
                air: wire_power.is_none() && !conductor && !signal_source,
            }
        }

        fn can_survive(&self, pos: BlockPos) -> bool {
            !self.unsupported.contains(&pos)
        }

        fn signals_disabled(&self) -> bool {
            self.disabled
        }

        fn wire_update_order(&self) -> Option<UpdateOrder> {
            self.order
        }

        fn weak_signal(&self, pos: BlockPos, toward_source: Direction) -> u8 {
            self.signals.borrow_mut().push((false, pos, toward_source));
            self.sources[&pos].0
        }

        fn direct_signal(&self, pos: BlockPos, toward_source: Direction) -> u8 {
            self.signals.borrow_mut().push((true, pos, toward_source));
            self.sources[&pos].1
        }

        fn redstone_event(&mut self, pos: BlockPos, _: u8, proposed: u8) -> u8 {
            self.timeline.push(("event", pos));
            if let Some(remote) = self.event_trigger.take() {
                self.sources.insert(trigger_for(remote), (15, 0));
                self.changes.push(WireChange::Updated {
                    pos: remote,
                    orientation: None,
                });
            }
            self.event_power.unwrap_or(proposed)
        }

        fn wire_y_bounds(&self) -> std::ops::RangeInclusive<i32> {
            -64..=319
        }

        fn wire_section_available(&self, chunk: [i32; 2], section_y: i32) -> bool {
            self.missing_section != Some((chunk, section_y))
        }

        fn set_wire_state(&mut self, pos: BlockPos, power: u8, shapes: bool) -> bool {
            self.set_wire_state_with_flags(
                pos,
                power,
                shapes.then_some(LevelHelper::UPDATE_CLIENTS),
            )
        }

        fn set_wire_state_with_flags(
            &mut self,
            pos: BlockPos,
            power: u8,
            shape_flags: Option<u32>,
        ) -> bool {
            let Some(previous) = self.wires.get_mut(&pos) else {
                return false;
            };
            if *previous == power {
                return false;
            }
            *previous = power;
            self.writes.push((pos, power, shape_flags));
            self.timeline.push(("write", pos));
            true
        }

        fn break_wire(&mut self, pos: BlockPos) {
            self.break_wire_with_flags(pos, LevelHelper::UPDATE_CLIENTS);
        }

        fn break_wire_with_flags(&mut self, pos: BlockPos, flags: u32) {
            self.breaks.push((pos, flags));
            let previous_power = self.wires.remove(&pos).unwrap();
            self.changes.push(WireChange::Removed {
                pos,
                previous_power,
            });
        }

        fn update_shape(&mut self, _: BlockPos, _: Direction, _: BlockPos, _: u8, _: bool) {}

        fn update_wire_shape(&mut self, update: WireShapeUpdate) {
            self.shapes.push(update);
            self.timeline.push(("shape", update.pos));
            if let Some((_, remote)) = self.shape_trigger.filter(|&(pos, _)| pos == update.pos) {
                self.shape_trigger = None;
                self.sources.insert(trigger_for(remote), (15, 0));
                self.changes.push(WireChange::Updated {
                    pos: remote,
                    orientation: None,
                });
            }
        }

        fn update_neighbor(&mut self, pos: BlockPos, source: BlockPos) {
            self.notifications.push((pos, source));
            self.timeline.push(("neighbor", pos));
        }

        fn take_wire_changes(&mut self) -> Vec<WireChange> {
            std::mem::take(&mut self.changes)
        }
    }

    fn trigger_for(wire: BlockPos) -> BlockPos {
        relative(wire, West)
    }

    #[test]
    fn update_order_matches_all_java_neighbor_sequences() {
        let horizontal = [
            [-1, 0, 0],
            [1, 0, 0],
            [0, 0, -1],
            [0, 0, 1],
            [0, -1, 0],
            [0, 1, 0],
        ];
        let vertical = [
            [0, -1, 0],
            [0, 1, 0],
            [-1, 0, 0],
            [1, 0, 0],
            [0, 0, -1],
            [0, 0, 1],
        ];
        let horizontal_diagonals = [
            [-1, 0, -1],
            [1, 0, 1],
            [-1, 0, 1],
            [1, 0, -1],
            [-1, -1, 0],
            [1, 1, 0],
            [-1, 1, 0],
            [1, -1, 0],
            [0, -1, -1],
            [0, 1, 1],
            [0, 1, -1],
            [0, -1, 1],
        ];
        let vertical_diagonals = [
            [-1, -1, 0],
            [1, 1, 0],
            [1, -1, 0],
            [-1, 1, 0],
            [0, -1, -1],
            [0, 1, 1],
            [0, -1, 1],
            [0, 1, -1],
            [-1, 0, -1],
            [1, 0, 1],
            [-1, 0, 1],
            [1, 0, -1],
        ];
        for (index, order) in UpdateOrder::ALL.into_iter().enumerate() {
            let (direct, diagonals) = if index < 2 {
                (horizontal, horizontal_diagonals)
            } else {
                (vertical, vertical_diagonals)
            };
            let far = direct.map(|pos| pos.map(|coordinate| 2 * coordinate));
            let (first, last) = if index.is_multiple_of(2) {
                (direct, far)
            } else {
                (far, direct)
            };
            let mut expected = [first.as_slice(), diagonals.as_slice(), last.as_slice()].concat();
            let mut forward = West;
            for [f, b, r, l] in [
                [West, East, North, South],
                [North, South, East, West],
                [East, West, South, North],
                [South, North, West, East],
            ] {
                assert_eq!(order.cardinal_neighbors(forward), [f, b, r, l]);
                assert_eq!(
                    order.direct_neighbors(forward),
                    if index < 2 {
                        [f, b, r, l, Down, Up]
                    } else {
                        [Down, Up, f, b, r, l]
                    },
                );
                let mut observed = Vec::new();
                order.for_each_neighbor(ORIGIN, forward, |pos| observed.push(pos));
                assert_eq!(observed, expected);
                for [x, _, z] in &mut expected {
                    (*x, *z) = (-*z, *x);
                }
                forward = UpdateOrder::next_direction(forward);
            }
            assert_eq!(forward, West);
            assert_eq!(UpdateOrder::by_id(&order.id().to_uppercase()), Some(order));
        }
        assert_eq!(UpdateOrder::by_id("vertical-first-inward"), None);
    }

    #[test]
    fn node_caches_reciprocal_neighbors_and_revalidates_block_type() {
        let mut level = Grid::default();
        let west = [-1, 0, 0];
        level.sources.insert(west, (9, 3));
        level.solid.insert(west);
        let mut network = Network::new(UpdateOrder::default());
        let origin = network.get_node(&level, ORIGIN);
        let old = network.neighbor(&level, origin, West);
        assert_eq!(network.neighbor(&level, old, East), origin);
        assert_eq!(network.neighbor(&level, origin, West), old);
        assert_eq!(*level.reads.borrow(), [ORIGIN, west]);
        assert!(network.nodes[old].state.conductor);
        assert!(network.nodes[old].state.signal_source);

        level.wires.insert(west, 6);
        network.nodes[old].invalid = true;
        let new = network.neighbor(&level, origin, West);
        assert_ne!(old, new);
        assert_eq!(network.wire(new).virtual_power, 6);
        assert!(!network.nodes[new].state.conductor);
        assert!(!network.nodes[new].state.signal_source);
        assert_eq!(network.neighbor(&level, new, East), origin);
    }

    #[test]
    fn wire_node_tracks_equal_flow_reset_and_power_write() {
        let mut wire = WireNode::new(ORIGIN, 7);
        wire.prepare_for_power(true);
        assert_eq!(
            (wire.current_power, wire.virtual_power, wire.external_power),
            (7, 7, -1)
        );
        assert!(!wire.offer_power(6, East));
        assert!(!wire.offer_power(7, West));
        assert!(wire.offer_power(9, South));
        assert!(!wire.offer_power(9, East));
        assert_eq!(wire.flow_in, 0b1100);
        wire.find_power_flow();
        assert_eq!(CARDINALS[wire.flow_direction], South);

        let mut level = Grid {
            event_power: Some(8),
            ..Grid::default()
        };
        level.wires.insert(ORIGIN, 7);
        wire.added = true;
        let actual =
            LevelHelper::do_redstone_event(&mut level, ORIGIN, wire.current_power, wire.priority());
        assert!(wire.set_power(&mut level, actual));
        assert_eq!((wire.current_power, wire.virtual_power), (8, 9));
        assert_eq!(level.writes, [(ORIGIN, 8, Some(2))]);
        wire.root = true;
        wire.searched = true;
        wire.reset_discovery();
        assert!(!wire.root && !wire.discovered && !wire.searched);
        assert!(wire.added);
        wire.prepare_for_power(false);
        assert!(wire.should_break);
        assert!(!wire.offer_power(15, North));
        wire.removed = true;
        assert!(wire.needs_update());
        assert!(!wire.offer_power(15, East));
    }

    #[test]
    fn wire_connection_distinguishes_bidirectional_and_one_way_slopes() {
        let mut level = Grid::default();
        level
            .wires
            .extend([([-1, -1, 0], 0), ([-1, 1, 0], 0), ([0, 0, -1], 0)]);
        let links = WireConnectionManager::discover(&level, ORIGIN);
        assert_eq!(
            links.connections(),
            [
                WireConnection {
                    wire: [-1, -1, 0],
                    direction: West,
                    offer: false,
                    accept: true
                },
                WireConnection {
                    wire: [-1, 1, 0],
                    direction: West,
                    offer: true,
                    accept: false
                },
                WireConnection {
                    wire: [0, 0, -1],
                    direction: North,
                    offer: true,
                    accept: true
                },
            ],
        );
        level.solid.extend([[0, -1, 0], [-1, 0, 0]]);
        let links = WireConnectionManager::discover(&level, ORIGIN);
        assert_eq!(links.connections()[0].wire, [-1, 1, 0]);
        assert!(links.connections()[0].offer && links.connections()[0].accept);
        level.solid.insert([0, 1, 0]);
        assert_eq!(WireConnectionManager::discover(&level, ORIGIN).total(), 1);
    }

    #[test]
    fn wire_connection_manager_rebuilds_flow_mask_and_orders_direction_groups() {
        let mut level = Grid::default();
        let lower = [-1, -1, 0];
        let upper = [-1, 1, 0];
        let north = [0, 0, -1];
        let east = [1, 0, 0];
        level
            .wires
            .extend([(east, 0), (upper, 0), (lower, 0), (north, 0)]);
        let mut links = WireConnectionManager::discover(&level, ORIGIN);
        assert_eq!(links.total(), 4);
        assert_eq!(links.flow_total(), 0b0111);
        assert_eq!(links.flow_direction(), Some(North));
        let mut observed = Vec::new();
        links.for_each(|link| observed.push(link.wire));
        assert_eq!(observed, [lower, upper, north, east]);
        observed.clear();
        links.for_each_ordered(UpdateOrder::VerticalFirstInward, East, |link| {
            observed.push(link.wire)
        });
        assert_eq!(observed, [east, lower, upper, north]);
        links.set(
            ORIGIN,
            |pos, direction| {
                let pos = relative(pos, direction);
                (pos, Node::air(pos))
            },
            |_| {},
        );
        assert_eq!(links.total(), 0);
        assert_eq!(links.flow_total(), 0);
        assert_eq!(links.flow_direction(), None);
        links.for_each_ordered(UpdateOrder::default(), West, |_| panic!("stale connection"));
    }

    #[test]
    fn simple_queue_is_fifo_and_clear_allows_reuse() {
        let mut queue = SimpleQueue::default();
        let east = [1, 0, 0];
        let north = [0, 0, -1];
        queue.offer(ORIGIN);
        queue.offer(east);
        assert_eq!(queue.len(), 2);
        assert!(queue.contains(&east));
        assert_eq!(queue.peek(), Some(ORIGIN));
        assert_eq!(queue.poll(), Some(ORIGIN));
        queue.offer(north);
        assert_eq!(queue.poll(), Some(east));
        assert_eq!(queue.peek(), Some(north));
        queue.clear();
        assert!(queue.is_empty());
        assert_eq!(queue.poll(), None);
        queue.offer(ORIGIN);
        assert_eq!(queue.poll(), Some(ORIGIN));
    }

    #[test]
    fn priority_queue_orders_all_buckets_and_reinserts_at_new_tail() {
        let mut queue = PriorityQueue::default();
        for priority in 0..=15 {
            assert!(queue.offer(priority, priority));
            assert!(queue.offer(priority + 16, priority));
        }
        assert!(!queue.offer(31, 15));
        assert!(queue.offer(0, 15));
        assert!(queue.offer(1, 15));
        assert!(queue.offer(0, 0));
        assert!(queue.contains(&0));
        assert_eq!(queue.len(), 32);
        assert_eq!(queue.peek(), Some(15));

        let mut expected = vec![15, 31, 1];
        for priority in (2..15).rev() {
            expected.extend([priority, priority + 16]);
        }
        expected.extend([17, 16, 0]);
        for node in expected {
            assert_eq!(queue.poll(), Some(node));
            assert!(!queue.contains(&node));
        }
        assert!(queue.is_empty());
        assert!(queue.offer(4, 3));
        assert!(queue.offer(9, 3));
        queue.clear();
        assert_eq!(queue.peek(), None);
        assert!(queue.offer(4, 3));
        assert_eq!(queue.poll(), Some(4));
    }

    #[test]
    fn level_helper_applies_event_then_checks_section_and_notifies() {
        let pos = [-17, -64, 16];
        let mut level = Grid {
            event_power: Some(12),
            ..Grid::default()
        };
        level.wires.insert(pos, 5);
        level.missing_section = Some(([-2, 1], -4));
        assert_eq!(
            LevelHelper::set_wire_state(&mut level, pos, 5, 15, true),
            (12, false)
        );
        assert_eq!(level.timeline, [("event", pos)]);
        assert_eq!(level.wires[&pos], 5);
        level.missing_section = None;
        assert_eq!(
            LevelHelper::set_wire_state(&mut level, pos, 5, 15, true),
            (12, true)
        );
        assert_eq!(
            LevelHelper::set_wire_state(&mut level, pos, 12, 15, false),
            (12, false)
        );
        assert_eq!(level.writes, [(pos, 12, Some(2))]);
        assert!(level.notifications.is_empty());
        LevelHelper::do_update_neighbors(&mut level, ORIGIN, pos);
        assert_eq!(level.notifications, [(ORIGIN, pos)]);
        let outside = [-17, 320, 16];
        level.wires.insert(outside, 5);
        assert_eq!(
            LevelHelper::set_wire_state(&mut level, outside, 5, 15, false),
            (12, false)
        );
        assert_eq!(level.wires[&outside], 5);
    }

    #[test]
    fn wire_handler_discovers_oriented_roots_through_source() {
        let mut level = Grid::default();
        let west = [-2, 0, 0];
        let east = [2, 0, 0];
        level.wires.extend([(ORIGIN, 0), (west, 0), (east, 0)]);
        level
            .sources
            .extend([([-1, 0, 0], (15, 0)), ([1, 0, 0], (15, 0))]);
        let orientation =
            Orientation::of(Up, East, super::super::redstone::SideBias::Right).unwrap();
        let mut handler = WireHandler::new(UpdateOrder::default());
        assert!(handler.on_wire_received_update(&mut level, ORIGIN, Some(orientation)));
        assert_eq!(level.writes, [(ORIGIN, 15, None), (west, 15, None)]);
        assert_eq!(level.wires[&east], 0);
        assert!(!handler.on_wire_updated(&mut level, [4, 0, 0], None));
    }

    #[test]
    fn wire_handler_checks_strong_then_weak_power_and_honors_signal_toggle() {
        let mut level = Grid::default();
        let conductor = [-1, 0, 0];
        let source = [-2, 0, 0];
        level.wires.insert(ORIGIN, 0);
        level.solid.insert(conductor);
        level
            .sources
            .extend([(conductor, (7, 0)), (source, (0, 15))]);
        let mut handler = WireHandler::new(UpdateOrder::default());
        handler.on_wire_added(&mut level, ORIGIN);
        assert_eq!(
            *level.signals.borrow(),
            [(true, source, West), (false, conductor, West)]
        );
        assert_eq!(level.wires[&ORIGIN], 15);

        level.sources.remove(&source);
        handler.on_wire_updated(&mut level, ORIGIN, None);
        assert_eq!(level.wires[&ORIGIN], 7);
        level.disabled = true;
        level.signals.get_mut().clear();
        handler.on_wire_updated(&mut level, ORIGIN, None);
        assert_eq!(level.wires[&ORIGIN], 0);
        assert!(level.signals.borrow().is_empty());
    }

    #[test]
    fn wire_handler_depowers_loop_across_chunk_boundary_and_handles_removal() {
        let mut level = Grid::default();
        let ring = [[15, -1, -1], [16, -1, -1], [16, -1, 0], [15, -1, 0]];
        let source = trigger_for(ring[0]);
        level.wires.extend(ring.map(|pos| (pos, 0)));
        level.sources.insert(source, (15, 0));
        let mut handler = WireHandler::new(UpdateOrder::default());
        handler.on_wire_added(&mut level, ring[0]);
        assert_eq!(ring.map(|pos| level.wires[&pos]), [15, 14, 13, 14]);
        level.sources.remove(&source);
        handler.on_wire_updated(&mut level, ring[0], None);
        assert_eq!(ring.map(|pos| level.wires[&pos]), [0; 4]);
        level.sources.insert(source, (15, 0));
        handler.on_wire_updated(&mut level, ring[0], None);
        let removed_power = level.wires.remove(&ring[0]).unwrap();
        handler.on_wire_removed(&mut level, ring[0], removed_power);
        assert_eq!(removed_power, 15);
        assert_eq!(level.wires.len(), 3);
        assert!(level.wires.values().all(|&power| power == 0));
    }

    #[test]
    fn wire_handler_orders_block_notifications_by_flow_and_shapes_by_vanilla_order() {
        for order in UpdateOrder::ALL {
            let mut level = Grid {
                order: Some(order),
                ..Grid::default()
            };
            let west = [-1, 0, 0];
            level.wires.extend([(ORIGIN, 0), (west, 15)]);
            level.sources.insert(trigger_for(west), (15, 0));
            let expected = order.neighbors(ORIGIN, East);
            level
                .solid
                .extend(expected.into_iter().filter(|&pos| pos != west));
            let mut handler = WireHandler::new(UpdateOrder::default());
            handler.on_wire_added(&mut level, ORIGIN);
            assert_eq!(level.writes, [(ORIGIN, 14, Some(2))]);
            assert_eq!(
                level.notifications,
                expected
                    .into_iter()
                    .filter(|&pos| pos != west)
                    .map(|pos| (pos, ORIGIN))
                    .collect::<Vec<_>>(),
            );
            assert_eq!(
                level
                    .shapes
                    .iter()
                    .map(|update| (update.pos, update.facing))
                    .collect::<Vec<_>>(),
                [
                    ([1, 0, 0], West),
                    ([0, 0, -1], South),
                    ([0, 0, 1], North),
                    ([0, -1, 0], Up),
                    ([0, 1, 0], Down)
                ],
            );
            assert!(
                level
                    .shapes
                    .iter()
                    .all(|update| update.flags == 2 && update.recursion_limit == 512)
            );
        }
    }

    #[test]
    fn wire_handler_merges_shape_callback_and_drops_unsupported_wire_once() {
        let mut level = Grid::default();
        let remote = [32, 0, 0];
        let east = [1, 0, 0];
        level.wires.extend([(ORIGIN, 0), (remote, 0)]);
        level.sources.insert(trigger_for(ORIGIN), (15, 0));
        level.solid.insert(east);
        level.shape_trigger = Some((east, remote));

        let mut handler = WireHandler::new(UpdateOrder::default());
        handler.on_wire_added(&mut level, ORIGIN);
        assert_eq!(level.writes, [(ORIGIN, 15, Some(2)), (remote, 15, None)]);
        let east_update = level
            .timeline
            .iter()
            .position(|event| *event == ("neighbor", east))
            .unwrap();
        let remote_write = level
            .timeline
            .iter()
            .position(|event| *event == ("write", remote))
            .unwrap();
        assert!(east_update < remote_write);

        level.unsupported.insert(ORIGIN);
        handler.on_wire_updated(&mut level, ORIGIN, None);
        assert_eq!(level.breaks, [(ORIGIN, 2)]);
        assert!(!level.wires.contains_key(&ORIGIN));
        assert_eq!(
            level
                .shapes
                .iter()
                .filter(|shape| shape.source == ORIGIN && shape.removed)
                .count(),
            2
        );
    }

    #[test]
    fn wire_handler_merges_event_callback_before_queuing_neighbors() {
        let remote = [32, 0, 0];
        let east = [1, 0, 0];
        let mut level = Grid {
            event_trigger: Some(remote),
            ..Grid::default()
        };
        level.wires.extend([(ORIGIN, 0), (remote, 0)]);
        level.sources.insert(trigger_for(ORIGIN), (15, 0));
        level.solid.insert(east);

        let mut handler = WireHandler::new(UpdateOrder::default());
        handler.on_wire_added(&mut level, ORIGIN);
        assert_eq!(level.writes, [(ORIGIN, 15, Some(2)), (remote, 15, None)]);
        let east_update = level
            .timeline
            .iter()
            .position(|event| *event == ("neighbor", east))
            .unwrap();
        let remote_write = level
            .timeline
            .iter()
            .position(|event| *event == ("write", remote))
            .unwrap();
        assert!(remote_write < east_update);
    }
}
