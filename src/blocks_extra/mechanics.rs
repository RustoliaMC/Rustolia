//! Scaffolding stability, water absorption, and block movement effects.

use std::collections::{HashSet, VecDeque};

use crate::phys::shapes::{Shapes, VoxelShape};
use crate::random::RandomSource;

use super::geometry::{column, cuboid, orient_north};
use super::water::WaterloggedBlock;
use super::{BlockPos, Direction, HORIZONTAL, level_event, offset, relative};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ScaffoldingSupport {
    #[default]
    Other,
    SturdyTop,
    Scaffolding(StabilityDistance),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct StabilityDistance(u8);

impl StabilityDistance {
    pub const MAX: Self = Self(7);
    pub const DIRECT: Self = Self(0);
    pub const fn new(distance: u8) -> Option<Self> {
        if distance <= Self::MAX.0 {
            Some(Self(distance))
        } else {
            None
        }
    }
    pub const fn get(self) -> u8 {
        self.0
    }
    fn one_farther(self) -> Self {
        Self((self.0 + 1).min(Self::MAX.0))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScaffoldingBlock {
    pub distance: StabilityDistance,
    pub bottom: bool,
    pub waterlogged: bool,
}

impl Default for ScaffoldingBlock {
    fn default() -> Self {
        Self {
            distance: StabilityDistance::MAX,
            bottom: false,
            waterlogged: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScaffoldingTick {
    Unchanged,
    Update(ScaffoldingBlock),
    Fall(ScaffoldingBlock),
    DestroyWithDrops,
}

pub trait ScaffoldingWorld {
    fn support_at(&self, pos: BlockPos) -> ScaffoldingSupport;
    fn allow_fade(&mut self, pos: BlockPos, waterlogged: bool) -> bool;
    fn schedule_block_tick(&mut self, pos: BlockPos, delay: u32);
    fn schedule_water_tick(&mut self, pos: BlockPos, delay: u32);
    fn set_and_update(&mut self, pos: BlockPos, state: ScaffoldingBlock);
    fn spawn_falling(&mut self, pos: BlockPos, state: ScaffoldingBlock);
    fn destroy_with_drops(&mut self, pos: BlockPos);
}

impl ScaffoldingBlock {
    pub const TICK_DELAY: u32 = 1;

    fn support(
        pos: BlockPos,
        mut at: impl FnMut(BlockPos) -> ScaffoldingSupport,
    ) -> (StabilityDistance, bool) {
        let below = relative(pos, Direction::Down)
            .map(&mut at)
            .unwrap_or_default();
        let mut distance = match below {
            ScaffoldingSupport::Scaffolding(distance) => distance,
            ScaffoldingSupport::SturdyTop => return (StabilityDistance::DIRECT, false),
            ScaffoldingSupport::Other => StabilityDistance::MAX,
        };
        for side in HORIZONTAL {
            if let Some(ScaffoldingSupport::Scaffolding(other)) = relative(pos, side).map(&mut at) {
                distance = distance.min(other.one_farther());
                if distance.get() == 1 {
                    break;
                }
            }
        }
        let bottom = distance.get() > 0 && !matches!(below, ScaffoldingSupport::Scaffolding(_));
        (distance, bottom)
    }

    pub fn get_distance(
        pos: BlockPos,
        at: impl FnMut(BlockPos) -> ScaffoldingSupport,
    ) -> StabilityDistance {
        Self::support(pos, at).0
    }

    pub fn placement(
        pos: BlockPos,
        waterlogged: bool,
        at: impl FnMut(BlockPos) -> ScaffoldingSupport,
    ) -> Self {
        let (distance, bottom) = Self::support(pos, at);
        Self {
            distance,
            bottom,
            waterlogged,
        }
    }

    pub fn can_survive(pos: BlockPos, at: impl FnMut(BlockPos) -> ScaffoldingSupport) -> bool {
        Self::get_distance(pos, at) < StabilityDistance::MAX
    }

    pub fn tick(
        self,
        pos: BlockPos,
        at: impl FnMut(BlockPos) -> ScaffoldingSupport,
        allow_fade: impl FnOnce() -> bool,
    ) -> ScaffoldingTick {
        let updated = Self::placement(pos, self.waterlogged, at);
        self.decide_tick(updated, allow_fade)
    }

    fn decide_tick(self, updated: Self, allow_fade: impl FnOnce() -> bool) -> ScaffoldingTick {
        if updated.distance == StabilityDistance::MAX && allow_fade() {
            if self.distance == StabilityDistance::MAX {
                ScaffoldingTick::Fall(updated)
            } else {
                ScaffoldingTick::DestroyWithDrops
            }
        } else if self != updated {
            ScaffoldingTick::Update(updated)
        } else {
            ScaffoldingTick::Unchanged
        }
    }

    pub const fn can_replace(holding_scaffolding: bool) -> bool {
        holding_scaffolding
    }

    pub fn on_place(pos: BlockPos, client_side: bool, world: &mut impl ScaffoldingWorld) {
        if !client_side {
            world.schedule_block_tick(pos, Self::TICK_DELAY);
        }
    }

    pub fn update_neighbor(
        self,
        pos: BlockPos,
        client_side: bool,
        world: &mut impl ScaffoldingWorld,
    ) {
        self.schedule_water_update(pos, |at, delay| world.schedule_water_tick(at, delay));
        Self::on_place(pos, client_side, world);
    }

    pub fn scheduled_tick(
        self,
        pos: BlockPos,
        world: &mut impl ScaffoldingWorld,
    ) -> ScaffoldingTick {
        let updated = Self::placement(pos, self.waterlogged, |at| world.support_at(at));
        let result = self.decide_tick(updated, || world.allow_fade(pos, updated.waterlogged));
        match result {
            ScaffoldingTick::Unchanged => {}
            ScaffoldingTick::Update(state) => world.set_and_update(pos, state),
            ScaffoldingTick::Fall(state) => world.spawn_falling(pos, state),
            ScaffoldingTick::DestroyWithDrops => world.destroy_with_drops(pos),
        }
        result
    }

    fn stable_shape() -> VoxelShape {
        let corner = cuboid([0.0; 3], [2.0, 16.0, 2.0]);
        HORIZONTAL
            .into_iter()
            .fold(column(16.0, 16.0, 14.0, 16.0), |shape, side| {
                Shapes::or(&shape, &orient_north(&corner, side))
            })
    }

    pub fn outline(self, holding_scaffolding: bool) -> VoxelShape {
        if holding_scaffolding {
            return Shapes::block();
        }
        let stable = Self::stable_shape();
        if !self.bottom {
            return stable;
        }
        let edge = cuboid([0.0; 3], [16.0, 2.0, 2.0]);
        HORIZONTAL.into_iter().fold(
            Shapes::or(&stable, &column(16.0, 16.0, 0.0, 2.0)),
            |shape, side| Shapes::or(&shape, &orient_north(&edge, side)),
        )
    }

    pub fn collision(
        self,
        placement: bool,
        above_block: bool,
        descending: bool,
        above_block_below: bool,
    ) -> VoxelShape {
        if placement {
            Shapes::empty()
        } else if above_block && !descending {
            Self::stable_shape()
        } else if self.distance != StabilityDistance::DIRECT && self.bottom && above_block_below {
            column(16.0, 16.0, 0.0, 2.0)
        } else {
            Shapes::empty()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpongeWater {
    Dry,
    LiquidBlock,
    AquaticPlant,
    OtherWater,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Absorption<S> {
    pub pos: BlockPos,
    pub replacement: S,
    pub flags: u32,
}

pub trait SpongeWorld {
    type State: Clone;
    fn block(&self, pos: BlockPos) -> Self::State;
    fn water_kind(&self, state: &Self::State) -> SpongeWater;
    fn air(&self) -> Self::State;
    /// Dry runs return the bucket pickup's snapshot without mutating the live world.
    fn bucket_pickup_preview(
        &self,
        pos: BlockPos,
        state: &Self::State,
        earlier_snapshots: &[Absorption<Self::State>],
    ) -> Option<Absorption<Self::State>>;
    fn bucket_pickup(&mut self, pos: BlockPos, state: &Self::State) -> bool;
    fn is_air(&self, state: &Self::State) -> bool;
    fn drop_resources(&mut self, pos: BlockPos, state: &Self::State);
    fn place_snapshot(&mut self, snapshot: Absorption<Self::State>);
    fn set_wet_sponge(&mut self, pos: BlockPos);
    fn play_absorb_sound(&mut self, pos: BlockPos);
}

pub struct SpongeBlock;

impl SpongeBlock {
    pub const MAX_DEPTH: u8 = 6;
    pub const MAX_COUNT: usize = 64;
    /// The origin uses one of the traversal's accepted nodes.
    pub const TRAVERSAL_LIMIT: usize = Self::MAX_COUNT + 1;

    pub fn on_place<W: SpongeWorld>(
        world: &mut W,
        pos: BlockPos,
        replacing_sponge: bool,
        event: impl FnOnce(&mut Vec<Absorption<W::State>>) -> bool,
    ) -> bool {
        !replacing_sponge && Self::try_absorb(world, pos, event)
    }

    pub fn plan<W: SpongeWorld>(world: &W, start: BlockPos) -> Vec<Absorption<W::State>> {
        let mut visited = HashSet::from([start]);
        let mut queue = VecDeque::from([(start, 0)]);
        let mut plan = Vec::new();
        while let Some((pos, depth)) = queue.pop_front() {
            if pos != start {
                let state = world.block(pos);
                let kind = world.water_kind(&state);
                if kind == SpongeWater::Dry {
                    continue;
                }
                let snapshot = world.bucket_pickup_preview(pos, &state, &plan).or_else(|| {
                    matches!(kind, SpongeWater::LiquidBlock | SpongeWater::AquaticPlant).then(
                        || Absorption {
                            pos,
                            replacement: world.air(),
                            flags: 3,
                        },
                    )
                });
                let Some(snapshot) = snapshot else {
                    continue;
                };
                plan.push(snapshot);
                if plan.len() == Self::MAX_COUNT {
                    break;
                }
            }
            if depth < Self::MAX_DEPTH {
                queue.extend(
                    Direction::ALL
                        .into_iter()
                        .filter_map(|side| relative(pos, side))
                        .filter(|at| visited.insert(*at))
                        .map(|at| (at, depth + 1)),
                );
            }
        }
        plan
    }

    pub fn try_absorb<W: SpongeWorld>(
        world: &mut W,
        pos: BlockPos,
        event: impl FnOnce(&mut Vec<Absorption<W::State>>) -> bool,
    ) -> bool {
        let mut plan = Self::plan(world, pos);
        if plan.is_empty() || !event(&mut plan) {
            return false;
        }
        for snapshot in plan {
            let state = world.block(snapshot.pos);
            if world.water_kind(&state) != SpongeWater::Dry
                && !world.bucket_pickup(snapshot.pos, &state)
                && world.water_kind(&state) == SpongeWater::AquaticPlant
                && world.is_air(&snapshot.replacement)
            {
                world.drop_resources(snapshot.pos, &state);
            }
            world.place_snapshot(snapshot);
        }
        world.set_wet_sponge(pos);
        world.play_absorb_sound(pos);
        true
    }
}

pub trait WetSpongeWorld {
    fn water_evaporates(&self, pos: BlockPos) -> bool;
    fn set_dry_sponge(&mut self, pos: BlockPos);
    fn level_event(&mut self, event: i32, pos: BlockPos, data: i32);
    fn play_drying_sound(&mut self, pos: BlockPos, volume: f32, pitch: f32);
}

pub struct WetSpongeBlock;
impl WetSpongeBlock {
    pub fn on_place(
        world: &mut impl WetSpongeWorld,
        pos: BlockPos,
        random: &mut impl RandomSource,
    ) -> bool {
        if !world.water_evaporates(pos) {
            return false;
        }
        world.set_dry_sponge(pos);
        world.level_event(level_event::PARTICLES_WATER_EVAPORATING, pos, 0);
        let pitch = (1.0 + random.next_float() * 0.2) * 0.7;
        world.play_drying_sound(pos, 1.0, pitch);
        true
    }

    pub fn drying(water_evaporates: bool, random: &mut impl RandomSource) -> Option<(i32, f32)> {
        water_evaporates.then(|| {
            (
                level_event::PARTICLES_WATER_EVAPORATING,
                (1.0 + random.next_float() * 0.2) * 0.7,
            )
        })
    }

    pub fn drip(
        pos: BlockPos,
        can_occlude: bool,
        mut sturdy: impl FnMut(BlockPos, Direction) -> bool,
        random: &mut impl RandomSource,
    ) -> Option<[f64; 3]> {
        let side = Direction::ALL[random.next_bounded(6) as usize];
        if side == Direction::Up {
            return None;
        }
        let adjacent = relative(pos, side)?;
        if can_occlude && sturdy(adjacent, side.opposite()) {
            return None;
        }
        let [mut x, mut y, mut z] = pos.map(f64::from);
        match side {
            Direction::Down => {
                y -= 0.05;
                x += random.next_double();
                z += random.next_double();
            }
            Direction::East | Direction::West => {
                y += random.next_double() * 0.8;
                z += random.next_double();
                x += if side == Direction::East { 1.1 } else { 0.05 };
            }
            Direction::North | Direction::South => {
                y += random.next_double() * 0.8;
                x += random.next_double();
                z += if side == Direction::South { 1.1 } else { 0.05 };
            }
            Direction::Up => return None,
        }
        Some([x, y, z])
    }
}

pub struct DragonEggBlock;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DragonEggTeleport {
    pub destination: BlockPos,
    pub event_id: i32,
    pub event_data: i32,
}

pub trait DragonEggWorld {
    fn is_air(&self, pos: BlockPos) -> bool;
    fn inside_world_border(&self, pos: BlockPos) -> bool;
    fn inside_build_height(&self, pos: BlockPos) -> bool;
}

pub trait DragonEggUpdates<S>: DragonEggWorld {
    fn allow_teleport(&mut self, from: BlockPos, candidate: BlockPos) -> Option<BlockPos>;
    fn teleport_particles(&mut self, from: BlockPos, event: i32, data: i32);
    fn set_egg(&mut self, pos: BlockPos, state: S);
    fn remove_original(&mut self, pos: BlockPos);
}

impl DragonEggBlock {
    pub const HORIZONTAL_RADIUS: i32 = 16;
    pub const VERTICAL_RADIUS: i32 = 8;
    pub const ATTEMPTS: usize = 1_000;
    pub const FALL_DELAY: u32 = 5;
    pub const DUST_COLOR: u32 = 0xff00_0000;
    pub fn shape() -> VoxelShape {
        column(14.0, 14.0, 0.0, 16.0)
    }

    pub fn activate<S>(
        pos: BlockPos,
        state: S,
        client_side: bool,
        world: &mut impl DragonEggUpdates<S>,
        random: &mut impl RandomSource,
    ) -> Option<DragonEggTeleport> {
        let candidate = Self::candidate(pos, client_side, world, random)?;
        let destination = world.allow_teleport(pos, candidate)?;
        let result = Self::teleport_result(pos, destination)?;
        world.teleport_particles(pos, result.event_id, result.event_data);
        world.set_egg(destination, state);
        world.remove_original(pos);
        Some(result)
    }

    /// The hook may cancel or redirect the first valid teleport candidate.
    pub fn teleport(
        pos: BlockPos,
        client_side: bool,
        world: &impl DragonEggWorld,
        random: &mut impl RandomSource,
        event: impl FnOnce(BlockPos, BlockPos) -> Option<BlockPos>,
    ) -> Option<DragonEggTeleport> {
        let candidate = Self::candidate(pos, client_side, world, random)?;
        Self::teleport_result(pos, event(pos, candidate)?)
    }

    fn candidate(
        pos: BlockPos,
        client_side: bool,
        world: &impl DragonEggWorld,
        random: &mut impl RandomSource,
    ) -> Option<BlockPos> {
        if client_side {
            return None;
        }
        for _ in 0..Self::ATTEMPTS {
            let delta = [
                Self::HORIZONTAL_RADIUS,
                Self::VERTICAL_RADIUS,
                Self::HORIZONTAL_RADIUS,
            ]
            .map(|bound| random.next_bounded(bound) - random.next_bounded(bound));
            let Some(candidate) = offset(pos, delta) else {
                continue;
            };
            if world.is_air(candidate)
                && relative(candidate, Direction::Down).is_some_and(|below| !world.is_air(below))
                && world.inside_world_border(candidate)
                && world.inside_build_height(candidate)
            {
                return Some(candidate);
            }
        }
        None
    }

    fn teleport_result(pos: BlockPos, destination: BlockPos) -> Option<DragonEggTeleport> {
        Some(DragonEggTeleport {
            destination,
            event_id: level_event::PARTICLES_DRAGON_EGG_TELEPORT,
            event_data: Self::pack_difference(pos, destination)?,
        })
    }

    pub fn pack_difference(pos: BlockPos, destination: BlockPos) -> Option<i32> {
        let [x, y, z] = std::array::from_fn(|i| i64::from(destination[i]) - i64::from(pos[i]));
        if ![x, y, z].into_iter().all(|d| (-127..=127).contains(&d)) {
            return None;
        }
        let [x, y, z] = [x, y, z].map(|n| n as i32);
        Some(((x + 16) & 255) << 16 | ((y + 8) & 255) << 8 | ((z + 16) & 255))
    }
}

pub struct SlimeBlock;
impl SlimeBlock {
    pub const FRICTION: f32 = 0.8;
    pub const BOUNCE_RESTITUTION: f32 = 1.0;
    pub fn fall_damage_multiplier(suppressing_bounce: bool) -> Option<f32> {
        (!suppressing_bounce).then_some(0.0)
    }

    pub fn fall_on(
        fall_distance: f64,
        suppressing_bounce: bool,
        fall_damage: impl FnOnce(f64, f32),
    ) {
        if let Some(multiplier) = Self::fall_damage_multiplier(suppressing_bounce) {
            fall_damage(fall_distance, multiplier);
        }
    }

    pub fn step([x, y, z]: [f64; 3], stepping_carefully: bool) -> [f64; 3] {
        if y.abs() < 0.1 && !stepping_carefully {
            let scale = 0.4 + y.abs() * 0.2;
            [x * scale, y, z * scale]
        } else {
            [x, y, z]
        }
    }

    /// Vertical restitution on a floor collision, with movement measured before clipping.
    pub fn bounce(
        delta_y: f64,
        clipped_y: f64,
        gravity: f64,
        air_drag: f64,
        entity_restitution: f64,
        living: bool,
        suppressed: bool,
    ) -> Option<f64> {
        if suppressed || -delta_y <= gravity || delta_y == 0.0 {
            return None;
        }
        let block_restitution = f64::from(if living {
            Self::BOUNCE_RESTITUTION
        } else {
            Self::BOUNCE_RESTITUTION * 0.8
        });
        let portion = clipped_y / delta_y;
        let effective_drag = 1.0 + portion * (air_drag - 1.0);
        Some(
            (portion * gravity - delta_y)
                * effective_drag
                * entity_restitution.max(block_restitution),
        )
    }
}

pub struct HoneyBlock;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoneySlide {
    pub velocity: [f64; 3],
    pub reset_fall_distance: bool,
    pub award_advancement: bool,
    pub play_sound: bool,
    pub broadcast_particles: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoneyEntity {
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub width: f32,
    pub on_ground: bool,
    pub server_player: bool,
    pub slide_effects: bool,
}

pub trait HoneyLanding {
    fn play_slide_sound(&mut self);
    fn broadcast_jump(&mut self);
    fn cause_fall_damage(&mut self, distance: f64, multiplier: f32) -> bool;
    fn play_fall_sound(&mut self, volume: f32, pitch: f32);
}

impl HoneyBlock {
    pub const FALL_DAMAGE_MULTIPLIER: f32 = 0.2;
    pub const SLIDE_PARTICLES: u8 = 5;
    pub const JUMP_PARTICLES: u8 = 10;
    pub const DRAG: f64 = 0.98_f32 as f64;
    pub fn shape() -> VoxelShape {
        column(14.0, 14.0, 0.0, 15.0)
    }

    pub fn fall_on(
        entity: &mut impl HoneyLanding,
        client_side: bool,
        distance: f64,
        sound_volume: f32,
        sound_pitch: f32,
    ) {
        entity.play_slide_sound();
        if !client_side {
            entity.broadcast_jump();
        }
        if entity.cause_fall_damage(distance, Self::FALL_DAMAGE_MULTIPLIER) {
            entity.play_fall_sound(sound_volume * 0.5, sound_pitch * 0.75);
        }
    }

    pub fn slide(
        pos: BlockPos,
        entity: HoneyEntity,
        redstone_game_time: i64,
        client_side: bool,
        allow_inside: bool,
        random: &mut impl RandomSource,
    ) -> Option<HoneySlide> {
        let [x, y, z] = pos.map(f64::from);
        let [ex, ey, ez] = entity.position;
        let [vx, vy, vz] = entity.velocity;
        let old_y = vy / Self::DRAG + 0.08;
        let overlap = 0.4375 + f64::from(entity.width / 2.0);
        if !allow_inside
            || entity.on_ground
            || ey > y + 0.9375 - 1.0e-7
            || old_y >= -0.08
            || !((x + 0.5 - ex).abs() + 1.0e-7 > overlap || (z + 0.5 - ez).abs() + 1.0e-7 > overlap)
        {
            return None;
        }
        let scale = if old_y < -0.13 { -0.05 / old_y } else { 1.0 };
        Some(HoneySlide {
            velocity: [vx * scale, (-0.05 - 0.08) * Self::DRAG, vz * scale],
            reset_fall_distance: true,
            award_advancement: entity.server_player && redstone_game_time % 20 == 0,
            play_sound: entity.slide_effects && random.next_bounded(5) == 0,
            broadcast_particles: entity.slide_effects
                && !client_side
                && random.next_bounded(5) == 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::LegacyRandomSource;
    use ScaffoldingSupport::*;
    use std::collections::HashMap;

    #[test]
    fn scaffolding_inherits_vertically_and_decays_horizontally() {
        let mut map = HashMap::from([([0, -1, 0], SturdyTop)]);
        let mut previous = ScaffoldingBlock::default();
        for x in 0..=7 {
            let pos = [x, 0, 0];
            let placed = ScaffoldingBlock::placement(pos, false, |p| {
                map.get(&p).copied().unwrap_or_default()
            });
            assert_eq!(placed.distance.get(), x as u8);
            assert_eq!(placed.bottom, x > 0);
            map.insert(pos, Scaffolding(placed.distance));
            let above = ScaffoldingBlock::placement([x, 1, 0], true, |p| {
                map.get(&p).copied().unwrap_or_default()
            });
            assert_eq!(above.distance, placed.distance);
            assert!(!above.bottom);
            if x == 7 {
                assert_eq!(
                    previous.tick(pos, |p| map.get(&p).copied().unwrap_or_default(), || true),
                    ScaffoldingTick::DestroyWithDrops
                );
                assert_eq!(
                    placed.tick(pos, |_| Other, || true),
                    ScaffoldingTick::Fall(placed)
                );
                assert_eq!(
                    placed.tick(pos, |_| Other, || false),
                    ScaffoldingTick::Unchanged
                );
            }
            previous = placed;
        }
    }

    #[derive(Default)]
    struct WaterWorld {
        cleared: HashSet<BlockPos>,
        wet: bool,
        line: bool,
    }

    impl SpongeWorld for WaterWorld {
        type State = bool;
        fn block(&self, pos: BlockPos) -> bool {
            !self.cleared.contains(&pos)
                && (!self.line || (pos[0] > 0 && pos[1] == 0 && pos[2] == 0))
        }
        fn water_kind(&self, wet: &bool) -> SpongeWater {
            if *wet {
                SpongeWater::LiquidBlock
            } else {
                SpongeWater::Dry
            }
        }
        fn air(&self) -> bool {
            false
        }
        fn bucket_pickup_preview(
            &self,
            _: BlockPos,
            _: &bool,
            _: &[Absorption<bool>],
        ) -> Option<Absorption<bool>> {
            None
        }
        fn bucket_pickup(&mut self, _: BlockPos, _: &bool) -> bool {
            false
        }
        fn is_air(&self, wet: &bool) -> bool {
            !*wet
        }
        fn drop_resources(&mut self, _: BlockPos, _: &bool) {}
        fn place_snapshot(&mut self, snapshot: Absorption<bool>) {
            self.cleared.insert(snapshot.pos);
        }
        fn set_wet_sponge(&mut self, _: BlockPos) {
            self.wet = true;
        }
        fn play_absorb_sound(&mut self, _: BlockPos) {}
    }

    #[test]
    fn sponge_bfs_cap_depth_and_cancel() {
        let mut ocean = WaterWorld::default();
        let plan = SpongeBlock::plan(&ocean, [0; 3]);
        assert_eq!(plan.len(), 64);
        assert_eq!(
            plan[..6].iter().map(|s| s.pos).collect::<Vec<_>>(),
            Direction::ALL.map(Direction::step)
        );
        assert!(!SpongeBlock::try_absorb(&mut ocean, [0; 3], |_| false));
        assert!(!ocean.wet && ocean.cleared.is_empty());
        assert!(SpongeBlock::try_absorb(&mut ocean, [0; 3], |_| true));
        assert_eq!(ocean.cleared.len(), 64);
        let line = WaterWorld {
            line: true,
            ..WaterWorld::default()
        };
        assert_eq!(
            SpongeBlock::plan(&line, [0; 3]).last().unwrap().pos,
            [6, 0, 0]
        );
    }

    #[test]
    fn honey_and_slime_movement() {
        let entity = HoneyEntity {
            position: [1.3, 0.5, 0.5],
            velocity: [2.0, -0.5, 1.0],
            width: 0.6,
            on_ground: false,
            server_player: true,
            slide_effects: false,
        };
        let mut random = LegacyRandomSource::new(1);
        let result = HoneyBlock::slide([0; 3], entity, 20, false, true, &mut random).unwrap();
        assert!(result.award_advancement && result.reset_fall_distance);
        assert_eq!(result.velocity[1], -0.13 * HoneyBlock::DRAG);
        assert!(result.velocity[0] < 1.0);
        assert_eq!(SlimeBlock::step([1.0, 0.0, -1.0], false), [0.4, 0.0, -0.4]);
        assert_eq!(
            SlimeBlock::bounce(-1.0, 0.0, 0.08, 0.98, 0.0, true, false),
            Some(1.0)
        );
        assert_eq!(
            DragonEggBlock::pack_difference([0; 3], [15, -7, -15]),
            Some(0x1f0101)
        );
        assert_eq!(
            DragonEggBlock::pack_difference([i32::MIN, 0, 0], [i32::MAX, 0, 0]),
            None
        );
    }
}
