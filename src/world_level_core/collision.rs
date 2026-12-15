use super::{BlockPos, ChunkPos, Direction, Vec3, material::FluidState};

const EPSILON: f64 = 1.0e-7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub const UNIT: Self = Self::new([0.0; 3], [1.0; 3]);

    pub const fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    pub fn intersects(self, other: Self) -> bool {
        (0..3).all(|axis| self.min[axis] < other.max[axis] && self.max[axis] > other.min[axis])
    }

    pub fn moved(self, offset: Vec3) -> Self {
        Self::new(add(self.min, offset), add(self.max, offset))
    }

    pub fn inflate(self, size: Vec3) -> Self {
        Self::new(sub(self.min, size), add(self.max, size))
    }

    pub fn contains(self, point: Vec3) -> bool {
        (0..3).all(|axis| point[axis] >= self.min[axis] && point[axis] < self.max[axis])
    }

    pub fn is_empty(self) -> bool {
        !(0..3).all(|axis| self.min[axis] < self.max[axis])
    }
}

pub type VoxelShape = Vec<Aabb>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CollisionContext {
    pub entity: Option<u64>,
    pub is_player: bool,
    pub old_y: Option<f64>,
    pub collide_with_fluids: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClipBlock {
    Collider,
    Outline,
    Visual,
    FallDamageResetting,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClipFluid {
    None,
    SourceOnly,
    Any,
    Water,
}

impl ClipFluid {
    pub fn can_pick(self, fluid: FluidState) -> bool {
        match self {
            Self::None => false,
            Self::SourceOnly => fluid.is_source(),
            Self::Any => !fluid.is_empty(),
            Self::Water => fluid.fluid().is_water(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipContext {
    pub from: Vec3,
    pub to: Vec3,
    pub block: ClipBlock,
    pub fluid: ClipFluid,
    pub collision: CollisionContext,
}

impl ClipContext {
    pub fn block_shape<W: CollisionGetter + ?Sized>(
        &self,
        world: &W,
        state: &W::State,
        pos: BlockPos,
    ) -> VoxelShape {
        if self.block != ClipBlock::FallDamageResetting {
            return world.block_shape(state, pos, self.block, self.collision);
        }
        let id = world.block_key(state);
        if world.fall_damage_resetting(state)
            || (self.collision.is_player
                && (matches!(id, "minecraft:end_gateway" | "minecraft:end_portal")
                    || (id == "minecraft:nether_portal" && world.instant_nether_portal())))
        {
            vec![Aabb::UNIT]
        } else {
            vec![]
        }
    }

    pub fn fluid_shape(self, fluid: FluidState, above: FluidState) -> VoxelShape {
        if self.fluid.can_pick(fluid) {
            fluid.shape(above).into_iter().collect()
        } else {
            vec![]
        }
    }
}

pub struct ClipBlockStateContext<P> {
    pub from: Vec3,
    pub to: Vec3,
    pub is_target_block: P,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockHit {
    pub location: Vec3,
    pub direction: Direction,
    pub pos: BlockPos,
    pub inside: bool,
    pub miss: bool,
    pub world_border: bool,
}

impl BlockHit {
    fn end(from: Vec3, to: Vec3, miss: bool) -> Self {
        Self {
            location: to,
            pos: to.map(floor),
            direction: nearest(sub(from, to)),
            inside: false,
            miss,
            world_border: false,
        }
    }
}

pub trait CollisionGetter {
    type State: Clone;
    type Chunk: Copy;

    fn chunk_for_collisions(&self, pos: ChunkPos) -> Option<Self::Chunk>;
    fn block_state(&self, chunk: Self::Chunk, pos: BlockPos) -> Self::State;
    fn block_key<'a>(&self, state: &'a Self::State) -> &'a str;
    fn air_state(&self) -> Self::State;
    fn block_shape(
        &self,
        state: &Self::State,
        pos: BlockPos,
        mode: ClipBlock,
        context: CollisionContext,
    ) -> VoxelShape;

    fn loaded_state(&self, pos: BlockPos) -> Option<Self::State> {
        let chunk = self.chunk_for_collisions(ChunkPos::containing(pos))?;
        Some(self.block_state(chunk, pos))
    }

    fn state(&self, pos: BlockPos) -> Self::State {
        self.loaded_state(pos).unwrap_or_else(|| self.air_state())
    }

    fn is_air_state(&self, state: &Self::State) -> bool {
        matches!(
            self.block_key(state),
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        )
    }

    fn interaction_shape(&self, _state: &Self::State, _pos: BlockPos) -> VoxelShape {
        vec![]
    }
    fn fluid_state(&self, _state: &Self::State) -> FluidState {
        FluidState::EMPTY
    }
    fn has_large_collision_shape(&self, _state: &Self::State) -> bool {
        false
    }
    fn is_suffocating(&self, _state: &Self::State, _pos: BlockPos) -> bool {
        false
    }
    fn fall_damage_resetting(&self, _state: &Self::State) -> bool {
        false
    }
    fn instant_nether_portal(&self) -> bool {
        false
    }
    fn entity_collisions(&self, _entity: Option<u64>, _area: Aabb) -> Vec<VoxelShape> {
        vec![]
    }
    fn world_border(&self) -> Option<Aabb> {
        None
    }
    fn border_collision(&self, _entity: u64, _area: Aabb) -> VoxelShape {
        vec![]
    }

    fn block_collisions(&self, area: Aabb, context: CollisionContext) -> BlockCollisions<'_, Self> {
        BlockCollisions::new(self, area, context, false)
    }

    fn block_floor_height(&self, pos: BlockPos) -> f64 {
        let floor = |pos| {
            self.block_shape(
                &self.state(pos),
                pos,
                ClipBlock::Collider,
                CollisionContext::default(),
            )
            .into_iter()
            .map(|shape| shape.max[1])
            .reduce(f64::max)
        };
        floor(pos).unwrap_or_else(|| {
            floor(Direction::Down.offset(pos))
                .filter(|height| *height >= 1.0)
                .map_or(f64::NEG_INFINITY, |height| height - 1.0)
        })
    }

    fn no_block_collision(&self, area: Aabb, context: CollisionContext) -> bool {
        self.block_collisions(area, context).next().is_none()
    }

    fn no_entity_collision(&self, entity: Option<u64>, area: Aabb) -> bool {
        self.entity_collisions(entity, area).is_empty()
    }

    fn no_border_collision(&self, entity: Option<u64>, area: Aabb) -> bool {
        entity.is_none_or(|id| {
            !self
                .border_collision(id, area)
                .into_iter()
                .any(|shape| shape.intersects(area))
        })
    }

    fn no_collision(&self, area: Aabb, context: CollisionContext) -> bool {
        self.no_block_collision(area, context)
            && self.no_entity_collision(context.entity, area)
            && self.no_border_collision(context.entity, area)
    }

    fn collisions(
        &self,
        area: Aabb,
        context: CollisionContext,
    ) -> impl Iterator<Item = VoxelShape> {
        self.entity_collisions(context.entity, area)
            .into_iter()
            .chain(self.block_collisions(area, context).map(|(_, shape)| shape))
    }

    fn pre_move_collisions(
        &self,
        area: Aabb,
        mut context: CollisionContext,
        old_pos: Vec3,
    ) -> impl Iterator<Item = VoxelShape> {
        context.old_y = Some(old_pos[1]);
        self.collisions(area, context)
    }

    fn collides_with_suffocating_block(&self, area: Aabb, context: CollisionContext) -> bool {
        BlockCollisions::new(self, area, context, true)
            .next()
            .is_some()
    }

    fn find_supporting_block(
        &self,
        area: Aabb,
        context: CollisionContext,
        entity_position: Vec3,
    ) -> Option<BlockPos> {
        self.block_collisions(area, context)
            .map(|(pos, _)| pos)
            .min_by(|&a, &b| {
                let distance =
                    |pos: BlockPos| dist_squared(pos.map(|n| f64::from(n) + 0.5), entity_position);
                distance(a)
                    .total_cmp(&distance(b))
                    .then_with(|| [b[1], b[2], b[0]].cmp(&[a[1], a[2], a[0]]))
            })
    }

    fn find_free_position(
        &self,
        allowed: &[Aabb],
        preferred: Vec3,
        size: Vec3,
        context: CollisionContext,
    ) -> Option<Vec3> {
        let bounds = shape_bounds(allowed)?;
        let mut free: Vec<_> = allowed.iter().copied().filter(|b| !b.is_empty()).collect();
        let border = self.world_border();
        for (_, shape) in self.block_collisions(bounds.inflate(size), context) {
            if border.is_some_and(|border| {
                shape_bounds(&shape).is_none_or(|bounds| {
                    !border_contains(border, bounds.min)
                        || !border_contains(
                            border,
                            [
                                bounds.max[0] - f64::from(1.0e-5_f32),
                                bounds.max[1],
                                bounds.max[2] - f64::from(1.0e-5_f32),
                            ],
                        )
                })
            }) {
                continue;
            }
            for solid in shape {
                let blocked = solid.inflate(size.map(|x| x / 2.0));
                free = free
                    .into_iter()
                    .flat_map(|space| subtract_box(space, blocked))
                    .collect();
            }
        }
        free.into_iter()
            .map(|b| std::array::from_fn(|i| preferred[i].clamp(b.min[i], b.max[i])))
            .min_by(|&a, &b| dist_squared(a, preferred).total_cmp(&dist_squared(b, preferred)))
    }

    fn clip(&self, context: ClipContext) -> BlockHit {
        self.clip_filtered(context, |_, _| true)
    }

    fn clip_filtered(
        &self,
        context: ClipContext,
        filter: impl Fn(BlockPos, &Self::State) -> bool,
    ) -> BlockHit {
        let miss = BlockHit::end(context.from, context.to, true);
        traverse_blocks(context.from, context.to, |pos| {
            let Some(state) = self.loaded_state(pos) else {
                return Some(miss);
            };
            if self.is_air_state(&state) || !filter(pos, &state) {
                return None;
            }
            let mut block = clip_shape(
                &context.block_shape(self, &state, pos),
                context.from,
                context.to,
                pos,
            );
            let distance = |hit: BlockHit| dist_squared(context.from, hit.location);
            if let Some(hit) = block.as_mut()
                && let Some(override_hit) = clip_shape(
                    &self.interaction_shape(&state, pos),
                    context.from,
                    context.to,
                    pos,
                )
                && distance(override_hit) < distance(*hit)
            {
                hit.direction = override_hit.direction;
            }
            let fluid = self.fluid_state(&state);
            if !context.fluid.can_pick(fluid) {
                return block;
            }
            let above = self
                .loaded_state(Direction::Up.offset(pos))
                .as_ref()
                .map_or(FluidState::EMPTY, |s| self.fluid_state(s));
            let liquid = clip_shape(
                &context.fluid_shape(fluid, above),
                context.from,
                context.to,
                pos,
            );
            match (block, liquid) {
                (Some(b), Some(f)) if distance(f) < distance(b) => Some(f),
                _ => block.or(liquid),
            }
        })
        .unwrap_or(miss)
    }

    fn clip_including_border(&self, context: ClipContext) -> BlockHit {
        let hit = self.clip(context);
        if let Some(border) = self.world_border()
            && border_contains(border, context.from)
            && !border_contains(border, hit.location)
        {
            let mut location = hit.location;
            for axis in [0, 2] {
                let min = border.min[axis];
                let max = (border.max[axis] - f64::from(1.0e-5_f32)).max(min);
                location[axis] = location[axis].clamp(min, max);
            }
            return BlockHit {
                location,
                direction: nearest(sub(hit.location, context.from)),
                pos: location.map(floor),
                inside: false,
                miss: false,
                world_border: true,
            };
        }
        hit
    }

    fn is_block_in_line<P: Fn(&Self::State) -> bool>(
        &self,
        context: ClipBlockStateContext<P>,
    ) -> BlockHit {
        let hit = traverse_blocks(context.from, context.to, |pos| {
            (context.is_target_block)(&self.state(pos)).then_some(())
        })
        .is_some();
        BlockHit::end(context.from, context.to, !hit)
    }
}

fn border_contains(border: Aabb, point: Vec3) -> bool {
    [0, 2]
        .into_iter()
        .all(|axis| (border.min[axis]..border.max[axis]).contains(&point[axis]))
}

pub(super) fn shape_bounds(shape: &[Aabb]) -> Option<Aabb> {
    let mut bounds = *shape.first()?;
    for item in &shape[1..] {
        for i in 0..3 {
            bounds.min[i] = bounds.min[i].min(item.min[i]);
            bounds.max[i] = bounds.max[i].max(item.max[i]);
        }
    }
    Some(bounds)
}

fn subtract_box(mut from: Aabb, removed: Aabb) -> Vec<Aabb> {
    if !from.intersects(removed) {
        return vec![from];
    }
    let mut parts = Vec::with_capacity(6);
    for axis in 0..3 {
        if removed.min[axis] > from.min[axis] {
            let mut near = from;
            near.max[axis] = removed.min[axis];
            parts.push(near);
            from.min[axis] = removed.min[axis];
        }
        if removed.max[axis] < from.max[axis] {
            let mut far = from;
            far.min[axis] = removed.max[axis];
            parts.push(far);
            from.max[axis] = removed.max[axis];
        }
    }
    parts
}

pub struct BlockCollisions<'a, W: CollisionGetter + ?Sized> {
    world: &'a W,
    area: Aabb,
    context: CollisionContext,
    only_suffocating: bool,
    min: BlockPos,
    max: BlockPos,
    cursor: Option<BlockPos>,
    cached_chunk: Option<(ChunkPos, W::Chunk)>,
}

impl<'a, W: CollisionGetter + ?Sized> BlockCollisions<'a, W> {
    pub fn new(
        world: &'a W,
        area: Aabb,
        context: CollisionContext,
        only_suffocating: bool,
    ) -> Self {
        let min = area.min.map(|v| floor(v - EPSILON).saturating_sub(1));
        let max = area.max.map(|v| floor(v + EPSILON).saturating_add(1));
        let valid = area.min.into_iter().chain(area.max).all(f64::is_finite) && !area.is_empty();
        Self {
            world,
            area,
            context,
            only_suffocating,
            min,
            max,
            cursor: valid.then_some(min),
            cached_chunk: None,
        }
    }
}

impl<W: CollisionGetter + ?Sized> Iterator for BlockCollisions<'_, W> {
    type Item = (BlockPos, VoxelShape);

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(pos) = self.cursor {
            self.cursor = (0..3).find(|&i| pos[i] < self.max[i]).map(|axis| {
                let mut next = pos;
                next[..axis].copy_from_slice(&self.min[..axis]);
                next[axis] += 1;
                next
            });
            let boundary = (0..3)
                .filter(|&i| pos[i] == self.min[i] || pos[i] == self.max[i])
                .count();
            if boundary == 3 {
                continue;
            }
            let chunk_pos = ChunkPos::containing(pos);
            if !self.cached_chunk.is_some_and(|(key, _)| key == chunk_pos) {
                self.cached_chunk = self
                    .world
                    .chunk_for_collisions(chunk_pos)
                    .map(|chunk| (chunk_pos, chunk));
            }
            let Some((_, chunk)) = self.cached_chunk else {
                continue;
            };
            let state = self.world.block_state(chunk, pos);
            if (self.only_suffocating && !self.world.is_suffocating(&state, pos))
                || (boundary == 1 && !self.world.has_large_collision_shape(&state))
                || (boundary == 2 && self.world.block_key(&state) != "minecraft:moving_piston")
            {
                continue;
            }
            let mut shape = self
                .world
                .block_shape(&state, pos, ClipBlock::Collider, self.context);
            if self.context.collide_with_fluids {
                let fluid = self.world.fluid_state(&state);
                let above = self
                    .world
                    .loaded_state(Direction::Up.offset(pos))
                    .as_ref()
                    .map_or(FluidState::EMPTY, |s| self.world.fluid_state(s));
                shape.extend(fluid.shape(above));
            }
            let offset = pos.map(f64::from);
            for bounds in &mut shape {
                *bounds = bounds.moved(offset);
            }
            let epsilon = if shape.as_slice() == [Aabb::UNIT.moved(offset)] {
                0.0
            } else {
                EPSILON
            };
            if shape.iter().any(|bounds| {
                (0..3).all(|axis| {
                    bounds.max[axis].min(self.area.max[axis])
                        - bounds.min[axis].max(self.area.min[axis])
                        > epsilon
                })
            }) {
                return Some((pos, shape));
            }
        }
        None
    }
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn scale(a: Vec3, k: f64) -> Vec3 {
    a.map(|x| x * k)
}
fn dist_squared(a: Vec3, b: Vec3) -> f64 {
    sub(a, b).into_iter().map(|x| x * x).sum()
}
fn floor(n: f64) -> i32 {
    n.floor() as i32
}

fn nearest(v: Vec3) -> Direction {
    let [x, y, z] = v.map(|n| n as f32);
    let mut best = Direction::North;
    let mut score = f32::from_bits(1);
    for (d, s) in Direction::ALL.into_iter().zip([-y, y, -z, z, -x, x]) {
        if s > score {
            score = s;
            best = d;
        }
    }
    best
}

pub fn traverse_blocks<T>(
    from: Vec3,
    to: Vec3,
    mut visit: impl FnMut(BlockPos) -> Option<T>,
) -> Option<T> {
    if from == to || from.into_iter().chain(to).any(|v| !v.is_finite()) {
        return None;
    }
    let start = add(from, scale(sub(to, from), -EPSILON));
    let end = add(to, scale(sub(from, to), -EPSILON));
    let ray = sub(end, start);
    if ray.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let mut pos = start.map(floor);
    let step = ray.map(|v| (v > 0.0) as i32 - (v < 0.0) as i32);
    let delta = ray.map(|v| if v == 0.0 { f64::MAX } else { 1.0 / v.abs() });
    let mut next: Vec3 = std::array::from_fn(|i| {
        let fraction = start[i] - start[i].floor();
        delta[i]
            * if step[i] > 0 {
                1.0 - fraction
            } else {
                fraction
            }
    });
    loop {
        if let Some(found) = visit(pos) {
            return Some(found);
        }
        if !next.iter().any(|&t| t <= 1.0) {
            return None;
        }
        let [x, y, z] = next;
        let axis = if x < y && x < z {
            0
        } else if y <= x && y < z {
            1
        } else {
            2
        };
        pos[axis] = pos[axis].checked_add(step[axis])?;
        next[axis] += delta[axis];
    }
}

fn clip_shape(shape: &[Aabb], from: Vec3, to: Vec3, pos: BlockPos) -> Option<BlockHit> {
    let ray = sub(to, from);
    if dist_squared(from, to) < EPSILON {
        return None;
    }
    let offset = pos.map(f64::from);
    let mut probe = add(from, scale(ray, 0.001));
    if shape
        .iter()
        .any(|bounds| bounds.contains(sub(probe, offset)))
    {
        return Some(BlockHit {
            location: probe,
            direction: nearest(scale(ray, -1.0)),
            pos,
            inside: true,
            miss: false,
            world_border: false,
        });
    }
    let mut best = 1.0;
    let mut direction = None;
    for bounds in shape.iter().map(|b| b.moved(offset)) {
        for (axis, (negative, positive)) in [
            (Direction::West, Direction::East),
            (Direction::Down, Direction::Up),
            (Direction::North, Direction::South),
        ]
        .into_iter()
        .enumerate()
        {
            let (face, side) = if ray[axis] > EPSILON {
                (bounds.min[axis], negative)
            } else if ray[axis] < -EPSILON {
                (bounds.max[axis], positive)
            } else {
                continue;
            };
            let t = (face - from[axis]) / ray[axis];
            if t <= 0.0 || t >= best {
                continue;
            }
            probe = add(from, scale(ray, t));
            if (0..3)
                .filter(|&i| i != axis)
                .all(|i| probe[i] > bounds.min[i] - EPSILON && probe[i] < bounds.max[i] + EPSILON)
            {
                direction = Some(side);
                best = t;
            }
        }
    }
    Some(BlockHit {
        location: add(from, scale(ray, best)),
        direction: direction?,
        pos,
        inside: false,
        miss: false,
        world_border: false,
    })
}
