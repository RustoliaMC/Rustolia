//! Path state, block path types and owner-local node evaluation.

use super::{invalid_data, relative};
use crate::{
    core_math::core::{read_bytes, read_var, write_var},
    phys::{Aabb, BlockPos, Direction, Vec3},
};
use Direction::{Down, East, North, South, Up, West};
use std::{
    collections::{BTreeSet, HashMap},
    io,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum PathType {
    #[default]
    Blocked,
    Open,
    Walkable,
    WalkableDoor,
    Trapdoor,
    PowderSnow,
    OnTopOfPowderSnow,
    Fence,
    Lava,
    Water,
    WaterBorder,
    Rail,
    UnpassableRail,
    FireInNeighbor,
    Fire,
    DamagingInNeighbor,
    Damaging,
    DoorOpen,
    DoorWoodClosed,
    DoorIronClosed,
    Breach,
    Leaves,
    StickyHoney,
    Cocoa,
    DamageCautious,
    OnTopOfTrapdoor,
    BigMobsCloseToDanger,
}

impl PathType {
    pub const ALL: [Self; 27] = [
        Self::Blocked,
        Self::Open,
        Self::Walkable,
        Self::WalkableDoor,
        Self::Trapdoor,
        Self::PowderSnow,
        Self::OnTopOfPowderSnow,
        Self::Fence,
        Self::Lava,
        Self::Water,
        Self::WaterBorder,
        Self::Rail,
        Self::UnpassableRail,
        Self::FireInNeighbor,
        Self::Fire,
        Self::DamagingInNeighbor,
        Self::Damaging,
        Self::DoorOpen,
        Self::DoorWoodClosed,
        Self::DoorIronClosed,
        Self::Breach,
        Self::Leaves,
        Self::StickyHoney,
        Self::Cocoa,
        Self::DamageCautious,
        Self::OnTopOfTrapdoor,
        Self::BigMobsCloseToDanger,
    ];
    pub fn id(self) -> u8 {
        self as u8
    }
    pub fn from_id(id: u32) -> Self {
        Self::ALL.get(id as usize).copied().unwrap_or_default()
    }
    pub fn malus(self) -> f32 {
        match self {
            Self::Blocked
            | Self::PowderSnow
            | Self::Fence
            | Self::Lava
            | Self::UnpassableRail
            | Self::Damaging
            | Self::DoorWoodClosed
            | Self::DoorIronClosed
            | Self::Leaves => -1.0,
            Self::Water
            | Self::WaterBorder
            | Self::FireInNeighbor
            | Self::DamagingInNeighbor
            | Self::StickyHoney => 8.0,
            Self::Fire => 16.0,
            Self::Breach | Self::BigMobsCloseToDanger => 4.0,
            _ => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathComputationType {
    Land,
    Water,
    Air,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PathNode {
    pub pos: BlockPos,
    pub walked_distance: f32,
    pub cost_malus: f32,
    pub closed: bool,
    pub path_type: PathType,
    pub score: f32,
}

impl PartialEq for PathNode {
    fn eq(&self, other: &Self) -> bool {
        self.pos == other.pos
    }
}

impl PathNode {
    pub fn new(pos: BlockPos) -> Self {
        Self {
            pos,
            ..Self::default()
        }
    }

    fn write(self, output: &mut Vec<u8>) {
        for coord in self.pos {
            output.extend(coord.to_be_bytes());
        }
        output.extend(self.walked_distance.to_be_bytes());
        output.extend(self.cost_malus.to_be_bytes());
        output.push(u8::from(self.closed));
        write_var(u64::from(self.path_type.id()), output);
        output.extend(self.score.to_be_bytes());
    }

    fn read(input: &mut impl io::Read) -> io::Result<Self> {
        Ok(Self {
            pos: [
                i32::from_be_bytes(read_bytes(input)?),
                i32::from_be_bytes(read_bytes(input)?),
                i32::from_be_bytes(read_bytes(input)?),
            ],
            walked_distance: f32::from_be_bytes(read_bytes(input)?),
            cost_malus: f32::from_be_bytes(read_bytes(input)?),
            closed: read_bytes::<1>(input)?[0] != 0,
            path_type: PathType::from_id(read_var(input, 5)? as u32),
            score: f32::from_be_bytes(read_bytes(input)?),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Target {
    pub node: PathNode,
    pub best_heuristic: f32,
    pub best_node: Option<PathNode>,
    pub reached: bool,
}

impl Target {
    pub fn new(pos: BlockPos) -> Self {
        Self {
            node: PathNode::new(pos),
            best_heuristic: f32::MAX,
            best_node: None,
            reached: false,
        }
    }

    pub fn update_best(&mut self, heuristic: f32, node: PathNode) {
        if heuristic < self.best_heuristic {
            self.best_heuristic = heuristic;
            self.best_node = Some(node);
        }
    }

    pub fn set_reached(&mut self) {
        self.reached = true;
    }
}

#[derive(Clone, Debug, Default)]
pub struct PathDebugData {
    pub open_set: Vec<PathNode>,
    pub closed_set: Vec<PathNode>,
    pub targets: Vec<Target>,
}

#[derive(Clone, Debug)]
pub struct Path {
    nodes: Arc<Mutex<Vec<PathNode>>>,
    pub debug_data: Option<Arc<PathDebugData>>,
    pub next_node_index: i32,
    pub target: BlockPos,
    pub distance_to_target: f32,
    pub reached: bool,
}

impl Path {
    pub fn new(nodes: Vec<PathNode>, target: BlockPos, reached: bool) -> Self {
        let distance_to_target = Self::distance(&nodes, target);
        Self {
            nodes: Arc::new(Mutex::new(nodes)),
            debug_data: None,
            next_node_index: 0,
            target,
            distance_to_target,
            reached,
        }
    }

    fn distance(nodes: &[PathNode], target: BlockPos) -> f32 {
        nodes.last().map_or(f32::MAX, |node| {
            (0..3)
                .map(|axis| target[axis].wrapping_sub(node.pos[axis]).wrapping_abs() as f32)
                .sum()
        })
    }

    pub fn advance(&mut self) {
        self.next_node_index = self.next_node_index.wrapping_add(1);
    }
    pub fn not_started(&self) -> bool {
        self.next_node_index <= 0
    }
    pub fn is_done(&self) -> bool {
        self.next_node_index >= self.node_count() as i32
    }
    pub fn node_count(&self) -> usize {
        self.nodes.lock().unwrap().len()
    }
    pub fn node(&self, index: usize) -> Option<PathNode> {
        self.nodes.lock().unwrap().get(index).copied()
    }
    pub fn end_node(&self) -> Option<PathNode> {
        self.nodes.lock().unwrap().last().copied()
    }
    pub fn next_node(&self) -> Option<PathNode> {
        self.node(self.next_node_index as usize)
    }
    pub fn previous_node(&self) -> Option<PathNode> {
        self.next_node_index
            .checked_sub(1)
            .and_then(|index| self.node(index as usize))
    }
    pub fn truncate_nodes(&mut self, index: usize) {
        self.nodes.lock().unwrap().truncate(index);
    }
    pub fn replace_node(&mut self, index: usize, node: PathNode) {
        let mut nodes = self.nodes.lock().unwrap();
        if let Some(slot) = nodes.get_mut(index) {
            *slot = node;
        } else {
            drop(nodes);
            panic!("path node index out of bounds");
        }
    }
    pub fn same_as(&self, other: &Self) -> bool {
        if Arc::ptr_eq(&self.nodes, &other.nodes) {
            return true;
        }
        let (first, second) = if Arc::as_ptr(&self.nodes) < Arc::as_ptr(&other.nodes) {
            (&self.nodes, &other.nodes)
        } else {
            (&other.nodes, &self.nodes)
        };
        let first = first.lock().unwrap();
        let second = second.lock().unwrap();
        *first == *second
    }

    pub fn entity_position_at(&self, index: usize, width: f32) -> Option<Vec3> {
        let node = self.node(index)?;
        let offset = f64::from((width + 1.0) as i32) * 0.5;
        Some(Vec3::from(node.pos) + Vec3::new(offset, 0.0, offset))
    }

    /// Canvas copies the cursor and shares the mutable node list.
    pub fn copy(&self) -> Self {
        let mut copy = self.clone();
        copy.distance_to_target = Self::distance(&self.nodes.lock().unwrap(), self.target);
        copy
    }

    pub fn write_debug(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let debug = self
            .debug_data
            .as_ref()
            .filter(|data| !data.targets.is_empty())
            .ok_or_else(|| invalid_data("missing path debug data"))?;
        output.push(u8::from(self.reached));
        output.extend(self.next_node_index.to_be_bytes());
        output.extend(super::pack_block_pos(self.target).to_be_bytes());
        let nodes = self.nodes.lock().unwrap();
        for nodes in [&*nodes, &debug.open_set, &debug.closed_set] {
            write_var(nodes.len() as u64, output);
            for node in nodes {
                node.write(output);
            }
        }
        write_var(debug.targets.len() as u64, output);
        for target in &debug.targets {
            target.node.write(output);
        }
        Ok(())
    }

    pub fn read_debug(input: &mut impl io::Read) -> io::Result<Self> {
        fn nodes(input: &mut impl io::Read) -> io::Result<Vec<PathNode>> {
            let count = read_var(input, 5)?;
            let count = u32::try_from(count)
                .ok()
                .filter(|&n| n <= i32::MAX as u32)
                .ok_or_else(|| invalid_data("invalid debug path collection size"))?;
            (0..count).map(|_| PathNode::read(input)).collect()
        }

        let reached = read_bytes::<1>(input)?[0] != 0;
        let index = i32::from_be_bytes(read_bytes(input)?);
        let target = super::unpack_block_pos(i64::from_be_bytes(read_bytes(input)?));
        let mut path = Self::new(nodes(input)?, target, reached);
        path.next_node_index = index;
        let open_set = nodes(input)?;
        let closed_set = nodes(input)?;
        let mut seen = std::collections::HashSet::new();
        let targets = nodes(input)?
            .into_iter()
            .filter(|node| seen.insert(node.pos))
            .map(|node| Target {
                node,
                ..Target::new(node.pos)
            })
            .collect();
        path.debug_data = Some(Arc::new(PathDebugData {
            open_set,
            closed_set,
            targets,
        }));
        Ok(path)
    }
}

impl PartialEq for Path {
    fn eq(&self, other: &Self) -> bool {
        self.next_node_index == other.next_node_index
            && self.reached == other.reached
            && self.target == other.target
            && self.same_as(other)
            && match (&self.debug_data, &other.debug_data) {
                (Some(left), Some(right)) => Arc::ptr_eq(left, right),
                (None, None) => true,
                _ => false,
            }
    }
}

/// Canvas uses a direct-mapped cache. A colliding position replaces the slot.
pub struct PathTypeCache {
    slots: Box<[Option<(i64, PathType)>; 4096]>,
}

impl Default for PathTypeCache {
    fn default() -> Self {
        Self {
            slots: Box::new([None; 4096]),
        }
    }
}

impl PathTypeCache {
    fn index(key: i64) -> usize {
        let mixed = (key as u64).wrapping_mul(0x9e3779b97f4a7c15);
        let mixed = mixed ^ (mixed >> 32);
        (mixed ^ (mixed >> 16)) as usize & 4095
    }

    pub fn get_or_compute(
        &mut self,
        pos: BlockPos,
        compute: impl FnOnce(BlockPos) -> PathType,
    ) -> PathType {
        let key = super::pack_block_pos(pos);
        let slot = &mut self.slots[Self::index(key)];
        if let Some((cached, kind)) = *slot
            && cached == key
        {
            return kind;
        }
        let kind = compute(pos);
        *slot = Some((key, kind));
        kind
    }

    pub fn invalidate(&mut self, pos: BlockPos) {
        let key = super::pack_block_pos(pos);
        let slot = &mut self.slots[Self::index(key)];
        if slot.is_some_and(|(cached, _)| cached == key) {
            *slot = None;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PathFluid {
    #[default]
    Empty,
    Water,
    Other,
}

pub trait PathfindingWorld {
    fn path_type_from_loaded_state(&self, pos: BlockPos) -> Option<PathType>;
    fn fluid(&self, pos: BlockPos) -> PathFluid;
    fn is_air(&self, pos: BlockPos) -> bool;
    fn is_water_block(&self, pos: BlockPos) -> bool;
    fn is_pathfindable(&self, pos: BlockPos, kind: PathComputationType) -> bool;
    fn min_y(&self) -> i32;
    fn sea_level(&self) -> i32;
}

pub struct PathfindingContext<'a, W> {
    pub world: &'a W,
    pub cache: Option<&'a mut PathTypeCache>,
    pub mob_position: BlockPos,
}

impl<W: PathfindingWorld> PathfindingContext<'_, W> {
    pub fn path_type_from_state(&mut self, pos: BlockPos) -> PathType {
        let read = |pos| {
            self.world
                .path_type_from_loaded_state(pos)
                .unwrap_or(PathType::Blocked)
        };
        match &mut self.cache {
            Some(cache) => cache.get_or_compute(pos, read),
            None => read(pos),
        }
    }

    fn neighbor_hazards(&mut self, pos: BlockPos, fallback: PathType) -> PathType {
        neighbor_hazards(pos, fallback, |cell| self.path_type_from_state(cell))
    }
}

pub(crate) fn neighbor_hazards(
    [x, y, z]: BlockPos,
    fallback: PathType,
    mut path_type: impl FnMut(BlockPos) -> PathType,
) -> PathType {
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                if dx == 0 && dz == 0 {
                    continue;
                }
                match path_type([x + dx, y + dy, z + dz]) {
                    PathType::Damaging => return PathType::DamagingInNeighbor,
                    PathType::Fire | PathType::Lava => return PathType::FireInNeighbor,
                    PathType::Water => return PathType::WaterBorder,
                    PathType::DamageCautious => return PathType::DamageCautious,
                    _ => {}
                }
            }
        }
    }
    fallback
}

#[derive(Clone)]
pub struct MobPathTypes {
    pub size: [i32; 3],
    pub malus: [f32; PathType::ALL.len()],
    pub can_open_doors: bool,
    pub can_pass_doors: bool,
}

impl Default for MobPathTypes {
    fn default() -> Self {
        Self {
            size: [1, 1, 1],
            malus: PathType::ALL.map(PathType::malus),
            can_open_doors: false,
            can_pass_doors: true,
        }
    }
}

impl MobPathTypes {
    pub fn get(&self, kind: PathType) -> f32 {
        self.malus[kind as usize]
    }
    pub fn set(&mut self, kind: PathType, cost: f32) {
        self.malus[kind as usize] = cost;
    }

    fn volume(&self, [x, y, z]: BlockPos) -> impl Iterator<Item = BlockPos> {
        let [width, height, depth] = self.size;
        (0..width).flat_map(move |dx| {
            (0..height).flat_map(move |dy| (0..depth).map(move |dz| [x + dx, y + dy, z + dz]))
        })
    }

    fn volume_type(
        &self,
        pos: BlockPos,
        origin: BlockPos,
        mut classify: impl FnMut(BlockPos) -> PathType,
    ) -> PathType {
        let mut kinds = BTreeSet::new();
        for cell in self.volume(pos) {
            let kind = match classify(cell) {
                PathType::DoorWoodClosed if self.can_open_doors && self.can_pass_doors => {
                    PathType::WalkableDoor
                }
                PathType::DoorOpen if !self.can_pass_doors => PathType::Blocked,
                PathType::Rail
                    if classify(origin) != PathType::Rail
                        && classify(relative(origin, Down)) != PathType::Rail =>
                {
                    PathType::UnpassableRail
                }
                kind => kind,
            };
            kinds.insert(kind);
        }
        if kinds.len() == 1 {
            return *kinds.first().unwrap();
        }
        if kinds.contains(&PathType::Fence) {
            return PathType::Fence;
        }
        if kinds.contains(&PathType::UnpassableRail) {
            return PathType::UnpassableRail;
        }
        let mut worst = PathType::Blocked;
        for kind in kinds {
            if self.get(kind) < 0.0 {
                return kind;
            }
            if self.get(kind) >= self.get(worst) {
                worst = kind;
            }
        }
        let origin_type = classify(pos);
        if self.size[0] > 1 {
            if self.get(origin_type) < self.get(worst)
                && self.get(PathType::BigMobsCloseToDanger) < self.get(worst)
            {
                return PathType::BigMobsCloseToDanger;
            }
        } else if origin_type == PathType::Open && self.get(worst) == 0.0 {
            return PathType::Open;
        }
        worst
    }
}

#[derive(Default)]
struct EvaluatorNodes {
    types: HashMap<BlockPos, PathType>,
    nodes: HashMap<BlockPos, PathNode>,
}

impl EvaluatorNodes {
    fn accept(
        &mut self,
        pos: BlockPos,
        path_type: PathType,
        cost: f32,
        extra: f32,
    ) -> Option<PathNode> {
        if cost < 0.0 || cost.is_nan() {
            return None;
        }
        let node = self.nodes.entry(pos).or_insert_with(|| PathNode::new(pos));
        node.path_type = path_type;
        node.cost_malus = node.cost_malus.max(cost) + extra;
        Some(*node)
    }

    fn set_closed(&mut self, pos: BlockPos, closed: bool) {
        self.nodes
            .entry(pos)
            .or_insert_with(|| PathNode::new(pos))
            .closed = closed;
    }
}

pub struct SwimNodeEvaluator {
    pub allow_breaching: bool,
    nodes: EvaluatorNodes,
}

impl SwimNodeEvaluator {
    pub fn new(allow_breaching: bool) -> Self {
        Self {
            allow_breaching,
            nodes: EvaluatorNodes::default(),
        }
    }
    pub fn prepare(&mut self) {
        self.nodes = EvaluatorNodes::default();
    }
    pub fn done(&mut self) {
        self.prepare();
    }
    pub fn set_closed(&mut self, pos: BlockPos, closed: bool) {
        self.nodes.set_closed(pos, closed);
    }

    pub fn start(bounds_min: Vec3) -> PathNode {
        PathNode::new(
            (bounds_min + Vec3::new(0.0, 0.5, 0.0))
                .to_array()
                .map(|v| v.floor() as i32),
        )
    }

    pub fn target(position: Vec3) -> Target {
        Target::new(position.to_array().map(|v| v.floor() as i32))
    }

    pub fn path_type(world: &impl PathfindingWorld, mob: &MobPathTypes, pos: BlockPos) -> PathType {
        let mut last = [0; 3];
        for cell in mob.volume(pos) {
            last = cell;
            let below = relative(cell, Down);
            let fluid = world.fluid(cell);
            if fluid == PathFluid::Empty
                && world.is_pathfindable(below, PathComputationType::Water)
                && world.is_air(cell)
            {
                return PathType::Breach;
            }
            if fluid != PathFluid::Water {
                return PathType::Blocked;
            }
        }
        if world.is_pathfindable(last, PathComputationType::Water) {
            PathType::Water
        } else {
            PathType::Blocked
        }
    }

    pub fn accepted_node(
        &mut self,
        world: &impl PathfindingWorld,
        mob: &MobPathTypes,
        pos: BlockPos,
    ) -> Option<PathNode> {
        let kind = *self
            .nodes
            .types
            .entry(pos)
            .or_insert_with(|| Self::path_type(world, mob, pos));
        if kind != PathType::Water && !(self.allow_breaching && kind == PathType::Breach) {
            return None;
        }
        let extra = if world.fluid(pos) == PathFluid::Empty {
            8.0
        } else {
            0.0
        };
        self.nodes.accept(pos, kind, mob.get(kind), extra)
    }

    pub fn neighbors(
        &mut self,
        world: &impl PathfindingWorld,
        mob: &MobPathTypes,
        pos: BlockPos,
    ) -> Vec<PathNode> {
        let mut result = Vec::new();
        let direct = Direction::ALL.map(|dir| self.accepted_node(world, mob, relative(pos, dir)));
        result.extend(direct.into_iter().flatten().filter(|node| !node.closed));
        for (first, second) in [(North, East), (East, South), (South, West), (West, North)] {
            if [first, second]
                .into_iter()
                .all(|dir| direct[dir as usize].is_some_and(|node| node.cost_malus >= 0.0))
                && let Some(node) = self
                    .accepted_node(world, mob, relative(relative(pos, first), second))
                    .filter(|node| !node.closed)
            {
                result.push(node);
            }
        }
        result
    }
}

#[derive(Default)]
pub struct FlyNodeEvaluator {
    nodes: EvaluatorNodes,
}

impl FlyNodeEvaluator {
    pub fn prepare(&mut self) {
        self.nodes = EvaluatorNodes::default();
    }
    pub fn done(&mut self) {
        self.prepare();
    }
    pub fn set_closed(&mut self, pos: BlockPos, closed: bool) {
        self.nodes.set_closed(pos, closed);
    }
    pub fn target(position: Vec3) -> Target {
        SwimNodeEvaluator::target(position)
    }

    pub fn start_candidates(
        bounds: Aabb,
        block_y: i32,
        random: &mut impl crate::random::RandomSource,
    ) -> impl Iterator<Item = BlockPos> + '_ {
        let size: [f64; 3] = std::array::from_fn(|axis| bounds.max[axis] - bounds.min[axis]);
        let mut corners = None;
        let mut samples = 0..0;
        let mut range = None;
        if size.into_iter().sum::<f64>() / 3.0 >= 1.0 {
            let [min_x, _, min_z] = bounds.min.map(|v| v.floor() as i32);
            let [max_x, _, max_z] = bounds.max.map(|v| v.floor() as i32);
            corners = Some(
                [
                    [min_x, block_y, min_z],
                    [min_x, block_y, max_z],
                    [max_x, block_y, min_z],
                    [max_x, block_y, max_z],
                ]
                .into_iter(),
            );
        } else {
            let padding = size.map(|v| (f64::from(1.1_f32) - v).max(0.0));
            let min: BlockPos =
                std::array::from_fn(|i| (bounds.min[i] - padding[i]).floor() as i32);
            let max: BlockPos =
                std::array::from_fn(|i| (bounds.max[i] + padding[i]).floor() as i32);
            range = Some((min, max));
            samples = 0..10;
        }
        corners.into_iter().flatten().chain(samples.map(move |_| {
            let (min, max) = range.unwrap();
            std::array::from_fn(|i| random.next_int_inclusive(min[i], max[i]))
        }))
    }

    /// Candidate generation runs only when the primary start has a negative malus.
    pub fn start<C: IntoIterator<Item = BlockPos>>(
        &mut self,
        context: &mut PathfindingContext<'_, impl PathfindingWorld>,
        mob: &MobPathTypes,
        position: Vec3,
        floating_in_water: bool,
        candidates: impl FnOnce() -> C,
    ) -> PathNode {
        let mut pos = position.to_array().map(|v| v.floor() as i32);
        if floating_in_water {
            while context.world.is_water_block(pos) {
                pos = relative(pos, Up);
            }
        } else {
            pos[1] = (position.y + 0.5).floor() as i32;
        }
        if mob.get(self.cached_type(context, mob, pos)) < 0.0
            && let Some(candidate) = candidates()
                .into_iter()
                .find(|&pos| mob.get(self.cached_type(context, mob, pos)) >= 0.0)
        {
            pos = candidate;
        }
        let kind = self.cached_type(context, mob, pos);
        let mut node = PathNode::new(pos);
        node.path_type = kind;
        node.cost_malus = mob.get(kind);
        self.nodes.nodes.insert(pos, node);
        node
    }

    pub fn path_type(
        context: &mut PathfindingContext<'_, impl PathfindingWorld>,
        pos: BlockPos,
    ) -> PathType {
        let mut kind = context.path_type_from_state(pos);
        if kind == PathType::Open && pos[1] > context.world.min_y() {
            let below = relative(pos, Down);
            kind = match context.path_type_from_state(below) {
                PathType::Fire | PathType::Lava => PathType::Fire,
                PathType::Damaging => PathType::Damaging,
                PathType::Cocoa => PathType::Cocoa,
                PathType::Fence if below == context.mob_position => PathType::Open,
                PathType::Fence => PathType::Fence,
                PathType::Walkable | PathType::Open | PathType::Water => PathType::Open,
                _ => PathType::Walkable,
            };
        }
        if matches!(kind, PathType::Walkable | PathType::Open) {
            context.neighbor_hazards(pos, kind)
        } else {
            kind
        }
    }

    fn cached_type(
        &mut self,
        context: &mut PathfindingContext<'_, impl PathfindingWorld>,
        mob: &MobPathTypes,
        pos: BlockPos,
    ) -> PathType {
        *self.nodes.types.entry(pos).or_insert_with(|| {
            mob.volume_type(pos, context.mob_position, |cell| {
                Self::path_type(context, cell)
            })
        })
    }

    pub fn accepted_node(
        &mut self,
        context: &mut PathfindingContext<'_, impl PathfindingWorld>,
        mob: &MobPathTypes,
        pos: BlockPos,
    ) -> Option<PathNode> {
        let kind = self.cached_type(context, mob, pos);
        self.nodes.accept(
            pos,
            kind,
            mob.get(kind),
            if kind == PathType::Walkable { 1.0 } else { 0.0 },
        )
    }

    pub fn neighbors(
        &mut self,
        context: &mut PathfindingContext<'_, impl PathfindingWorld>,
        mob: &MobPathTypes,
        pos: BlockPos,
    ) -> Vec<PathNode> {
        let mut accepted = HashMap::new();
        let mut result = Vec::new();
        let mut candidate = |directions: &[Direction]| {
            let offset = |mask: usize| {
                directions.iter().enumerate().fold(pos, |at, (bit, &dir)| {
                    if mask & (1 << bit) != 0 {
                        relative(at, dir)
                    } else {
                        at
                    }
                })
            };
            let full = (1 << directions.len()) - 1;
            let at = offset(full);
            let node = self.accepted_node(context, mob, at);
            if let Some(node) = node
                && !node.closed
                && (1..full).all(|mask| accepted.get(&offset(mask)) == Some(&true))
            {
                result.push(node);
            }
            accepted.insert(at, node.is_some_and(|node| node.cost_malus >= 0.0));
        };
        let horizontal = [South, West, East, North];
        let pairs = [(North, East), (South, East), (North, West), (South, West)];
        for dir in [South, West, East, North, Up, Down] {
            candidate(&[dir]);
        }
        for vertical in [Up, Down] {
            for dir in horizontal {
                candidate(&[vertical, dir]);
            }
        }
        for (first, second) in pairs {
            candidate(&[first, second]);
        }
        for vertical in [Up, Down] {
            for (first, second) in pairs {
                candidate(&[vertical, first, second]);
            }
        }
        result
    }
}

pub struct AmphibiousNodeEvaluator {
    pub prefers_shallow_swimming: bool,
    old_costs: Option<(f32, f32)>,
}

pub struct VerticalWalkRequest {
    pub position: BlockPos,
    pub jump_size: i32,
    pub floor_level: f64,
    pub direction: Direction,
    pub current_type: PathType,
}

impl AmphibiousNodeEvaluator {
    pub(crate) fn terrain_malus(kind: PathType) -> f32 {
        match kind {
            PathType::Water => 0.,
            PathType::Walkable => 6.,
            PathType::WaterBorder => 4.,
            _ => kind.malus(),
        }
    }

    pub(crate) fn water_type(
        pos: BlockPos,
        mut path_type: impl FnMut(BlockPos) -> PathType,
    ) -> PathType {
        if Direction::ALL
            .into_iter()
            .any(|dir| path_type(relative(pos, dir)) == PathType::Blocked)
        {
            PathType::WaterBorder
        } else {
            PathType::Water
        }
    }

    pub fn new(prefers_shallow_swimming: bool) -> Self {
        Self {
            prefers_shallow_swimming,
            old_costs: None,
        }
    }

    pub fn prepare(&mut self, mob: &mut MobPathTypes) {
        self.old_costs = Some((mob.get(PathType::Walkable), mob.get(PathType::WaterBorder)));
        for kind in [PathType::Water, PathType::Walkable, PathType::WaterBorder] {
            mob.set(kind, Self::terrain_malus(kind));
        }
    }

    pub fn done(&mut self, mob: &mut MobPathTypes) {
        if let Some((walkable, border)) = self.old_costs.take() {
            mob.set(PathType::Walkable, walkable);
            mob.set(PathType::WaterBorder, border);
        }
    }

    pub fn start(
        context: &mut PathfindingContext<'_, impl PathfindingWorld>,
        mob: &MobPathTypes,
        in_water: bool,
        bounds_min: Vec3,
        walk_start: impl FnOnce() -> PathNode,
    ) -> PathNode {
        if !in_water {
            return walk_start();
        }
        let mut node = SwimNodeEvaluator::start(bounds_min);
        node.path_type = mob.volume_type(node.pos, context.mob_position, |cell| {
            Self::path_type(context, cell)
        });
        node.cost_malus = mob.get(node.path_type);
        node
    }

    pub fn target(position: Vec3) -> Target {
        SwimNodeEvaluator::target(position + Vec3::new(0.0, 0.5, 0.0))
    }

    pub fn path_type(
        context: &mut PathfindingContext<'_, impl PathfindingWorld>,
        pos: BlockPos,
    ) -> PathType {
        let kind = context.path_type_from_state(pos);
        if kind == PathType::Water {
            return Self::water_type(pos, |cell| context.path_type_from_state(cell));
        }
        if kind != PathType::Open || pos[1] <= context.world.min_y() {
            return kind;
        }
        match context.path_type_from_state(relative(pos, Down)) {
            PathType::Open | PathType::Water | PathType::Lava | PathType::Walkable => {
                PathType::Open
            }
            kind @ (PathType::Fire
            | PathType::Damaging
            | PathType::StickyHoney
            | PathType::DamageCautious) => kind,
            PathType::PowderSnow => PathType::OnTopOfPowderSnow,
            PathType::Trapdoor => PathType::OnTopOfTrapdoor,
            _ => context.neighbor_hazards(pos, PathType::Walkable),
        }
    }

    /// Uses the walking evaluator's accepted-node and floor-height rules for vertical steps.
    #[expect(
        clippy::too_many_arguments,
        reason = "Expose accepted-node inputs and callback in the existing evaluator API"
    )]
    pub fn neighbors(
        &self,
        context: &mut PathfindingContext<'_, impl PathfindingWorld>,
        mob: &MobPathTypes,
        current: PathNode,
        max_step: f32,
        floor_level: f64,
        mut walking: Vec<PathNode>,
        mut accepted: impl FnMut(VerticalWalkRequest) -> Option<PathNode>,
    ) -> Vec<PathNode> {
        let mut classify = |pos| {
            mob.volume_type(pos, context.mob_position, |cell| {
                Self::path_type(context, cell)
            })
        };
        let above = classify(relative(current.pos, Up));
        let current_type = classify(current.pos);
        let jump = if mob.get(above) >= 0.0 && current_type != PathType::StickyHoney {
            max_step.max(1.0).floor() as i32
        } else {
            0
        };
        for (direction, jump_size) in [(Up, (jump - 1).max(0)), (Down, jump)] {
            let candidate = accepted(VerticalWalkRequest {
                position: relative(current.pos, direction),
                jump_size,
                floor_level,
                direction,
                current_type,
            });
            if let Some(node) = candidate
                && !node.closed
                && node.path_type == PathType::Water
                && (node.cost_malus >= 0.0 || current.cost_malus < 0.0)
                && (direction != Down || current_type != PathType::Trapdoor)
            {
                walking.push(node);
            }
        }
        if self.prefers_shallow_swimming {
            for node in &mut walking {
                if node.path_type == PathType::Water && node.pos[1] < context.world.sea_level() - 10
                {
                    node.cost_malus += 1.0;
                }
            }
        }
        walking
    }
}
