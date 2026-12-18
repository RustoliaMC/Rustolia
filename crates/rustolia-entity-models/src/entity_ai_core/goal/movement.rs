use super::super::util::{
    AirAndWaterRandomPos, GoalUtils, HALF_PI, center, closest_village_section, default_pos, delta,
    hover, land_pos, land_weighted, section_center, towards,
};
use super::super::world::{
    Agent, BlockPos, Context, Effect, Entity, EntityId, Fluid, NavigationKind, Path, Vec3, World,
    block_pos, bottom_center, distance_sq, offset,
};
use super::{Flag, Flags, Goal, reduced_tick_delay};

const MOVE: Flags = Flags::of(Flag::Move);
const MOVE_LOOK: Flags = MOVE.with(Flag::Look);
const MOVE_JUMP: Flags = MOVE.with(Flag::Jump);

#[derive(Default)]
pub struct BreathAirGoal;
impl BreathAirGoal {
    fn find_air(cx: &mut Context<'_>) {
        let pos = cx.pos();
        let destination = [[0, 0], [0, -1], [1, 0], [0, 1], [-1, 0]]
            .into_iter()
            .flat_map(|[x, z]| (0..=8).map(move |y| offset(pos, [x, y, z])))
            .find(|&p| {
                let block = cx.world.block(p);
                (block.fluid == Fluid::Empty || block.bubble_column) && block.land_pathfindable
            })
            .unwrap_or_else(|| offset(pos, [0, 8, 0]));
        cx.navigate(offset(destination, [0, 1, 0]).map(f64::from), 1.0);
    }
}
impl Goal for BreathAirGoal {
    fn flags(&self) -> Flags {
        MOVE_LOOK
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.agent.air_supply < 140
    }
    fn is_interruptible(&self) -> bool {
        false
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::StopNavigation);
        Self::find_air(cx);
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        Self::find_air(cx);
        cx.effect(Effect::MoveRelative(0.02));
        cx.effect(Effect::MoveByVelocity);
    }
}

/// Applies the Move and Jump flags used by the Java abstract jump goal.
pub struct JumpGoal<G>(pub G);

impl<G: Goal> Goal for JumpGoal<G> {
    fn flags(&self) -> Flags {
        MOVE_JUMP
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.0.can_use(cx)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.0.can_continue_to_use(cx)
    }
    fn is_interruptible(&self) -> bool {
        self.0.is_interruptible()
    }
    fn requires_update_every_tick(&self) -> bool {
        self.0.requires_update_every_tick()
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.0.start(cx);
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.0.stop(cx);
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        self.0.tick(cx);
    }
}

pub struct ClimbOnTopOfPowderSnowGoal;
impl Goal for ClimbOnTopOfPowderSnowGoal {
    fn flags(&self) -> Flags {
        Flags::of(Flag::Jump)
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        (cx.agent.in_powder_snow || cx.agent.was_in_powder_snow)
            && cx.world.can_stand_on_powder_snow(cx.agent)
            && {
                let above = offset(cx.pos(), [0, 1, 0]);
                let block = cx.world.block(above);
                block.powder_snow || block.empty_collision || cx.world.is_air(above)
            }
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::Jump);
    }
}

pub struct RestrictSunGoal;
impl Goal for RestrictSunGoal {
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.world.is_bright_outside()
            && !cx.agent.has_helmet
            && GoalUtils::has_ground_path_navigation(cx.agent)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        if cx.agent.navigation == NavigationKind::Ground {
            cx.effect(Effect::AvoidSun(true));
        }
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        if cx.agent.navigation == NavigationKind::Ground {
            cx.effect(Effect::AvoidSun(false));
        }
    }
}

pub struct FleeSunGoal {
    speed: f64,
    wanted: Option<Vec3>,
}
impl FleeSunGoal {
    pub fn new(speed: f64) -> Self {
        Self {
            speed,
            wanted: None,
        }
    }
}
impl Goal for FleeSunGoal {
    fn flags(&self) -> Flags {
        MOVE
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        if cx.attack_target().is_some()
            || !cx.world.is_bright_outside()
            || !cx.agent.on_fire
            || !cx.world.can_see_sky(cx.pos())
            || cx.agent.has_helmet
        {
            return false;
        }
        self.wanted = (0..10).find_map(|_| {
            let pos = offset(
                cx.pos(),
                [
                    cx.random.bounded(20) as i32 - 10,
                    cx.random.bounded(6) as i32 - 3,
                    cx.random.bounded(20) as i32 - 10,
                ],
            );
            (!cx.world.can_see_sky(pos) && cx.world.walk_target_value(cx.agent, pos) < 0.0)
                .then(|| bottom_center(pos))
        });
        self.wanted.is_some()
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        !cx.agent.navigation_done
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        if let Some(pos) = self.wanted {
            cx.navigate(pos, self.speed);
        }
    }
}

pub struct TryFindLiquidGoal {
    fluid: Fluid,
}
impl TryFindLiquidGoal {
    pub fn new(fluid: Fluid) -> Self {
        Self { fluid }
    }
}
impl Goal for TryFindLiquidGoal {
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.agent.on_ground && cx.world.block(cx.pos()).fluid != self.fluid
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        let [x, y, z] = cx.pos();
        for z in z.saturating_sub(2)..=z.saturating_add(2) {
            for y in y.saturating_sub(2)..=y {
                for x in x.saturating_sub(2)..=x.saturating_add(2) {
                    if cx.world.block([x, y, z]).fluid == self.fluid {
                        cx.effect(Effect::MoveControl([x, y, z].map(f64::from), 1.0));
                        return;
                    }
                }
            }
        }
    }
}

type BlockPredicate = dyn Fn(&dyn World, BlockPos) -> bool;
pub struct MoveToBlockGoal {
    pub speed: f64,
    pub next_start_tick: i32,
    pub try_ticks: i32,
    pub vertical_search_start: i32,
    pub accepted_distance: f64,
    block: BlockPos,
    max_stay_ticks: i32,
    reached: bool,
    search_range: i32,
    vertical_range: i32,
    valid: Box<BlockPredicate>,
}

impl MoveToBlockGoal {
    pub fn new(
        speed: f64,
        search_range: i32,
        vertical_range: i32,
        valid: impl Fn(&dyn World, BlockPos) -> bool + 'static,
    ) -> Self {
        Self {
            speed,
            next_start_tick: 0,
            try_ticks: 0,
            vertical_search_start: 0,
            accepted_distance: 1.0,
            block: [0; 3],
            max_stay_ticks: 0,
            reached: false,
            search_range,
            vertical_range,
            valid: Box::new(valid),
        }
    }
    pub fn block_position(&self) -> BlockPos {
        self.block
    }
    pub fn reached_target(&self) -> bool {
        self.reached
    }
    fn can_start(
        &mut self,
        cx: &mut Context<'_>,
        delay: impl FnOnce(&mut Context<'_>) -> i32,
    ) -> bool {
        if self.next_start_tick > 0 {
            self.next_start_tick -= 1;
            return false;
        }
        self.next_start_tick = delay(cx);
        let origin = cx.pos();
        // Canvas visits vertical offsets 0, 1, -1, 2, -2 ... within each horizontal ring.
        for y in alternating(
            i64::from(self.vertical_search_start),
            i64::from(self.vertical_range),
        ) {
            for ring in 0..i64::from(self.search_range) {
                for x in alternating(0, ring) {
                    let start_z = if x.abs() < ring { ring } else { 0 };
                    for z in alternating(start_z, ring) {
                        let pos = offset(
                            origin,
                            [
                                x as i32,
                                (y - 1).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                                z as i32,
                            ],
                        );
                        if cx.world.has_chunk_at(pos)
                            && GoalUtils::within_home(cx.agent, pos)
                            && (self.valid)(cx.world, pos)
                        {
                            self.block = pos;
                            cx.agent.moving_target = Some(pos);
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
    fn move_to_target(&self, cx: &mut Context<'_>) {
        cx.navigate(bottom_center(offset(self.block, [0, 1, 0])), self.speed);
    }
}

fn alternating(start: i64, limit: i64) -> impl Iterator<Item = i64> {
    std::iter::successors(Some(start), |&v| Some(if v > 0 { -v } else { 1 - v }))
        .take_while(move |&v| v <= limit)
}

impl Goal for MoveToBlockGoal {
    fn flags(&self) -> Flags {
        MOVE_JUMP
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.can_start(cx, |cx| {
            reduced_tick_delay(200 + cx.random.bounded(200) as i32)
        })
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        (-self.max_stay_ticks..=1200).contains(&self.try_ticks)
            && (self.valid)(cx.world, self.block)
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.move_to_target(cx);
        self.try_ticks = 0;
        let bound = 1200 + cx.random.bounded(1200);
        self.max_stay_ticks = 1200 + cx.random.bounded(bound) as i32;
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.block = [0; 3];
        cx.agent.moving_target = None;
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        self.reached = distance_sq(cx.agent.body.pos, center(offset(self.block, [0, 1, 0])))
            < self.accepted_distance.powi(2);
        if self.reached {
            self.try_ticks = self.try_ticks.saturating_sub(1);
        } else {
            self.try_ticks = self.try_ticks.saturating_add(1);
            if self.try_ticks % 40 == 0 {
                self.move_to_target(cx);
            }
        }
    }
}

pub struct CatLieOnBlockGoal(MoveToBlockGoal);
impl CatLieOnBlockGoal {
    pub fn new(speed: f64, search_range: i32) -> Self {
        let mut base = MoveToBlockGoal::new(speed, search_range, 6, |world, pos| {
            world.is_air(offset(pos, [0, 1, 0])) && world.block(pos).cat_can_lie_on
        });
        base.vertical_search_start = -2;
        Self(base)
    }
}
impl Goal for CatLieOnBlockGoal {
    fn flags(&self) -> Flags {
        MOVE_JUMP
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.agent.body.tame
            && !cx.agent.ordered_to_sit
            && !cx.agent.lying
            && self.0.can_start(cx, |_| 40)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.0.can_continue_to_use(cx)
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.0.start(cx);
        cx.effect(Effect::Sit(false));
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.0.stop(cx);
        cx.effect(Effect::Lie(false));
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        self.0.tick(cx);
        cx.effect(Effect::Sit(false));
        if !self.0.reached || !cx.agent.lying {
            cx.effect(Effect::Lie(self.0.reached));
        }
    }
}

pub struct CatSitOnBlockGoal(MoveToBlockGoal);
impl CatSitOnBlockGoal {
    pub fn new(speed: f64) -> Self {
        Self(MoveToBlockGoal::new(speed, 8, 1, |world, pos| {
            if !world.is_air(offset(pos, [0, 1, 0])) {
                return false;
            }
            let block = world.block(pos);
            block.cat_can_sit_on
                && match block.id.as_str() {
                    "minecraft:chest" => block.chest_openers < 1,
                    "minecraft:furnace" => block.lit_furnace,
                    _ => !block.bed || !block.bed_head,
                }
        }))
    }
}
impl Goal for CatSitOnBlockGoal {
    fn flags(&self) -> Flags {
        MOVE_JUMP
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.agent.body.tame && !cx.agent.ordered_to_sit && self.0.can_use(cx)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.0.can_continue_to_use(cx)
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.0.start(cx);
        cx.effect(Effect::Sit(false));
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.0.stop(cx);
        cx.effect(Effect::Sit(false));
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        self.0.tick(cx);
        cx.effect(Effect::Sit(self.0.reached));
    }
}

pub struct MoveTowardsRestrictionGoal {
    speed: f64,
    wanted: Option<Vec3>,
}
impl MoveTowardsRestrictionGoal {
    pub fn new(speed: f64) -> Self {
        Self {
            speed,
            wanted: None,
        }
    }
}
impl Goal for MoveTowardsRestrictionGoal {
    fn flags(&self) -> Flags {
        MOVE
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        if GoalUtils::within_home(cx.agent, cx.pos()) {
            return false;
        }
        self.wanted = cx
            .agent
            .home
            .and_then(|(home, _)| towards(cx, 16, 7, bottom_center(home), false));
        self.wanted.is_some()
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        !cx.agent.navigation_done
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        if let Some(wanted) = self.wanted {
            cx.navigate(wanted, self.speed);
        }
    }
}

pub struct MoveTowardsTargetGoal {
    speed: f64,
    within: f64,
    target: Option<EntityId>,
    wanted: Option<Vec3>,
}
impl MoveTowardsTargetGoal {
    pub fn new(speed: f64, within: f32) -> Self {
        Self {
            speed,
            within: f64::from(within * within),
            target: None,
            wanted: None,
        }
    }
}
impl Goal for MoveTowardsTargetGoal {
    fn flags(&self) -> Flags {
        MOVE
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        let Some(target) = cx.attack_target() else {
            return false;
        };
        self.target = Some(target.id);
        if cx.agent.body.distance_sq(&target) > self.within {
            return false;
        }
        self.wanted = towards(cx, 16, 7, target.pos, false);
        self.wanted.is_some()
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        !cx.agent.navigation_done
            && cx.entity(self.target).is_some_and(|target| {
                target.alive && cx.agent.body.distance_sq(&target) < self.within
            })
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        if let Some(wanted) = self.wanted {
            cx.navigate(wanted, self.speed);
        }
    }
    fn stop(&mut self, _: &mut Context<'_>) {
        self.target = None;
    }
}

struct Stroll {
    speed: f64,
    interval: i32,
    check_idle: bool,
    forced: bool,
    wanted: Option<Vec3>,
}
impl Stroll {
    fn new(speed: f64, interval: i32, check_idle: bool) -> Self {
        Self {
            speed,
            interval,
            check_idle,
            forced: false,
            wanted: None,
        }
    }
    fn choose(
        &mut self,
        cx: &mut Context<'_>,
        position: impl FnOnce(&mut Context<'_>) -> Option<Vec3>,
    ) -> bool {
        if cx.agent.body.controlling_passenger.is_some() {
            return false;
        }
        if !self.forced
            && ((self.check_idle && cx.agent.no_action_time >= 100)
                || cx
                    .random
                    .bounded(reduced_tick_delay(self.interval).max(1) as u32)
                    != 0)
        {
            return false;
        }
        self.wanted = position(cx);
        if self.wanted.is_some() {
            self.forced = false;
        }
        self.wanted.is_some()
    }
}

macro_rules! stroll_goal {
    ($name:ident, $self:ident, $cx:ident, $body:block) => {
        impl $name {
            pub fn trigger(&mut self) { self.0.forced = true; }
            pub fn set_interval(&mut self, interval: i32) { self.0.interval = interval; }
        }
        impl Goal for $name {
            fn flags(&self) -> Flags { MOVE }
            fn can_use(&mut $self, $cx: &mut Context<'_>) -> bool $body
            fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
                !cx.agent.navigation_done && cx.agent.body.controlling_passenger.is_none()
            }
            fn start(&mut self, cx: &mut Context<'_>) {
                if let Some(pos) = self.0.wanted { cx.navigate(pos, self.0.speed); }
            }
            fn stop(&mut self, cx: &mut Context<'_>) { cx.effect(Effect::StopNavigation); }
        }
    };
}

pub struct RandomSwimmingGoal(Stroll);
impl RandomSwimmingGoal {
    pub fn new(speed: f64, interval: i32) -> Self {
        Self(Stroll::new(speed, interval, true))
    }
}
stroll_goal!(RandomSwimmingGoal, self, cx, {
    self.0.choose(cx, |cx| {
        for attempt in 0..=10 {
            let pos = default_pos(cx, 10, 7)?;
            if attempt == 10 || cx.world.block(block_pos(pos)).water_pathfindable {
                return Some(pos);
            }
        }
        None
    })
});

pub struct WaterAvoidingRandomStrollGoal(Stroll, f32);
impl WaterAvoidingRandomStrollGoal {
    pub fn new(speed: f64) -> Self {
        Self::with_probability(speed, 0.001)
    }
    pub fn with_probability(speed: f64, probability: f32) -> Self {
        Self(Stroll::new(speed, 120, true), probability)
    }
}
stroll_goal!(WaterAvoidingRandomStrollGoal, self, cx, {
    let probability = self.1;
    self.0.choose(cx, |cx| {
        if cx.agent.in_water {
            land_pos(cx, 15, 7).or_else(|| default_pos(cx, 10, 7))
        } else if cx.random.float() >= probability {
            land_pos(cx, 10, 7)
        } else {
            default_pos(cx, 10, 7)
        }
    })
});

pub struct WaterAvoidingRandomFlyingGoal(Stroll);
impl WaterAvoidingRandomFlyingGoal {
    pub fn new(speed: f64) -> Self {
        Self(Stroll::new(speed, 120, true))
    }
}
stroll_goal!(WaterAvoidingRandomFlyingGoal, self, cx, {
    self.0.choose(cx, |cx| {
        let [x, _, z] = cx.agent.view;
        hover(cx, [x, z]).or_else(|| AirAndWaterRandomPos::get_pos(cx, 8, 4, -2, [x, z], HALF_PI))
    })
});

pub struct MoveBackToVillageGoal(Stroll);
impl MoveBackToVillageGoal {
    pub fn new(speed: f64, check_idle: bool) -> Self {
        Self(Stroll::new(speed, 10, check_idle))
    }
}
stroll_goal!(MoveBackToVillageGoal, self, cx, {
    !cx.world.is_village(cx.pos())
        && self.0.choose(cx, |cx| {
            let section = cx.pos().map(|i| i >> 4);
            let closest = closest_village_section(cx.world, section);
            if closest == section {
                return None;
            }
            towards(cx, 10, 7, bottom_center(section_center(closest)), false)
        })
});

pub struct GolemRandomStrollInVillageGoal(Stroll);
impl GolemRandomStrollInVillageGoal {
    pub fn new(speed: f64) -> Self {
        Self(Stroll::new(speed, 240, false))
    }
}
stroll_goal!(GolemRandomStrollInVillageGoal, self, cx, {
    self.0.choose(cx, |cx| {
        if world_float(cx) < 0.3 {
            return land_pos(cx, 10, 7);
        }
        let target = if world_float(cx) < 0.7 {
            towards_villager(cx).or_else(|| towards_poi(cx))
        } else {
            towards_poi(cx).or_else(|| towards_villager(cx))
        };
        target.or_else(|| land_pos(cx, 10, 7))
    })
});

fn world_float(cx: &mut Context<'_>) -> f32 {
    cx.world
        .world_random_float()
        .unwrap_or_else(|| cx.random.float())
}
fn world_index(cx: &mut Context<'_>, len: usize) -> Option<usize> {
    let bound = u32::try_from(len).ok()?;
    if bound == 0 {
        return None;
    }
    Some(
        cx.world
            .world_random_int(bound)
            .unwrap_or_else(|| cx.random.bounded(bound)) as usize,
    )
}

fn towards_villager(cx: &mut Context<'_>) -> Option<Vec3> {
    let villagers: Vec<_> = cx
        .nearby([32.0; 3])
        .into_iter()
        .filter(|e| e.is("villager") && e.wants_golem)
        .collect();
    let pos = villagers.get(world_index(cx, villagers.len())?)?.pos;
    towards(cx, 10, 7, pos, true)
}

fn towards_poi(cx: &mut Context<'_>) -> Option<Vec3> {
    let origin = cx.pos().map(|i| i >> 4);
    let mut sections = Vec::new();
    for z in -2..=2 {
        for y in -2..=2 {
            for x in -2..=2 {
                let section = offset(origin, [x, y, z]);
                if cx.world.sections_to_village(section) == 0 {
                    sections.push(section);
                }
            }
        }
    }
    let section = *sections.get(world_index(cx, sections.len())?)?;
    let pois = cx.world.occupied_pois(section_center(section), 8);
    let poi = *pois.get(world_index(cx, pois.len())?)?;
    towards(cx, 10, 7, bottom_center(poi), true)
}

pub struct MoveThroughVillageGoal {
    speed: f64,
    only_at_night: bool,
    distance: i32,
    can_open: Box<dyn Fn(&Agent) -> bool>,
    visited: Vec<BlockPos>,
    path: Option<Path>,
    poi: BlockPos,
}
impl MoveThroughVillageGoal {
    pub fn new(
        speed: f64,
        only_at_night: bool,
        distance: i32,
        can_open: impl Fn(&Agent) -> bool + 'static,
    ) -> Self {
        Self {
            speed,
            only_at_night,
            distance,
            can_open: Box::new(can_open),
            visited: Vec::new(),
            path: None,
            poi: [0; 3],
        }
    }
    pub fn visited(&self) -> &[BlockPos] {
        &self.visited
    }
    fn create_path(&self, cx: &mut Context<'_>, to: BlockPos) -> Option<Path> {
        cx.agent.can_open_doors = (self.can_open)(cx.agent);
        let path = cx.world.create_path(cx.agent, &[to], 0);
        cx.agent.can_open_doors = true;
        path
    }
}
impl Goal for MoveThroughVillageGoal {
    fn flags(&self) -> Flags {
        MOVE
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        if !GoalUtils::has_ground_path_navigation(cx.agent) {
            return false;
        }
        if self.visited.len() > 15 {
            self.visited.remove(0);
        }
        if (self.only_at_night && cx.world.is_bright_outside())
            || !cx.world.is_close_to_village(cx.pos(), 6)
        {
            return false;
        }
        let origin = cx.pos().map(f64::from);
        let find = |world: &dyn World, pos| {
            world
                .occupied_village_pois(pos, 10)
                .into_iter()
                .find(|p| !self.visited.contains(p))
        };
        let Some(land) = land_weighted(cx, 15, 7, |world, _, p| {
            if !world.is_village(p) {
                return f64::NEG_INFINITY;
            }
            find(world, p).map_or(f64::NEG_INFINITY, |poi| {
                -distance_sq(origin, poi.map(f64::from))
            })
        }) else {
            return false;
        };
        let Some(poi) = find(cx.world, block_pos(land)) else {
            return false;
        };
        self.poi = poi;
        self.path = self.create_path(cx, poi).or_else(|| {
            let partial = towards(cx, 10, 7, bottom_center(poi), false)?;
            self.create_path(cx, block_pos(partial))
        });
        if let Some(node) = self.path.as_ref().and_then(|p| {
            p.nodes
                .iter()
                .copied()
                .find(|&node| cx.world.block(offset(node, [0, 1, 0])).wooden_door)
        }) {
            self.path = cx.world.create_path(cx.agent, &[node], 0);
        }
        self.path.is_some()
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        !cx.agent.navigation_done
            && distance_sq(center(self.poi), cx.agent.body.pos)
                >= (cx.agent.body.width + f64::from(self.distance)).powi(2)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::FollowPath(self.path.clone(), self.speed));
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        if cx.agent.navigation_done
            || distance_sq(center(self.poi), cx.agent.body.pos) < f64::from(self.distance).powi(2)
        {
            self.visited.push(self.poi);
        }
    }
}

pub struct StrollThroughVillageGoal {
    interval: i32,
    wanted: Option<BlockPos>,
}
impl StrollThroughVillageGoal {
    pub fn new(interval: i32) -> Self {
        Self {
            interval: reduced_tick_delay(interval),
            wanted: None,
        }
    }
}
impl Goal for StrollThroughVillageGoal {
    fn flags(&self) -> Flags {
        MOVE
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        if cx.agent.body.controlling_passenger.is_some()
            || cx.world.is_bright_outside()
            || cx.random.bounded(self.interval.max(1) as u32) != 0
            || !cx.world.is_close_to_village(cx.pos(), 6)
        {
            return false;
        }
        self.wanted = land_weighted(cx, 15, 7, |world, _, pos| {
            -f64::from(world.sections_to_village(pos.map(|i| i >> 4)))
        })
        .map(block_pos);
        self.wanted.is_some()
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.wanted.is_some()
            && !cx.agent.navigation_done
            && cx.agent.navigation_target == self.wanted
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        let Some(wanted) = self.wanted else {
            return;
        };
        let origin = cx.agent.body.pos;
        if !cx.agent.navigation_done || distance_sq(center(wanted), origin) < 100.0 {
            return;
        }
        let direction = delta(bottom_center(wanted), origin);
        let length = distance_sq(direction, [0.0; 3]).sqrt();
        let step = if length < 1.0e-5 {
            [0.0; 3]
        } else {
            direction.map(|v| v / length * 10.0)
        };
        let target = cx
            .world
            .motion_blocking_height(block_pos(std::array::from_fn(|i| origin[i] + step[i])));
        if !cx.navigate(target.map(f64::from), 1.0) {
            let pos = offset(
                cx.pos(),
                [
                    cx.random.bounded(16) as i32 - 8,
                    0,
                    cx.random.bounded(16) as i32 - 8,
                ],
            );
            let target = cx.world.motion_blocking_height(pos);
            cx.navigate(target.map(f64::from), 1.0);
        }
    }
}

struct FollowState {
    target: Option<EntityId>,
    speed: f64,
    stop_distance: f32,
    old_water_malus: f32,
    recalc: i32,
}
impl FollowState {
    fn new(speed: f64, stop_distance: f32) -> Self {
        Self {
            target: None,
            speed,
            stop_distance,
            old_water_malus: 0.0,
            recalc: 0,
        }
    }
    fn threshold(&self) -> f64 {
        f64::from(self.stop_distance * self.stop_distance)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.recalc = 0;
        self.old_water_malus = cx.agent.water_malus;
        cx.agent.water_malus = 0.0;
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.target = None;
        cx.effect(Effect::StopNavigation);
        cx.agent.water_malus = self.old_water_malus;
    }
    fn should_recalculate(&mut self) -> bool {
        self.recalc = self.recalc.saturating_sub(1);
        if self.recalc > 0 {
            return false;
        }
        self.recalc = reduced_tick_delay(10);
        true
    }
}
fn supported_follow_navigation(agent: &Agent) -> bool {
    matches!(
        agent.navigation,
        NavigationKind::Ground | NavigationKind::Flying
    )
}

pub struct FollowMobGoal(FollowState, f64);
impl FollowMobGoal {
    pub fn new(speed: f64, stop_distance: f32, area: f32) -> Self {
        Self(FollowState::new(speed, stop_distance), f64::from(area))
    }
}
impl Goal for FollowMobGoal {
    fn flags(&self) -> Flags {
        MOVE_LOOK
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        if !supported_follow_navigation(cx.agent) {
            return false;
        }
        self.0.target = cx
            .nearby([self.1; 3])
            .into_iter()
            .find(|e| e.mob && !e.invisible && !cx.world.same_mob_class(e, &cx.agent.body))
            .map(|e| e.id);
        self.0.target.is_some()
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        !cx.agent.navigation_done
            && cx
                .entity(self.0.target)
                .is_some_and(|e| cx.agent.body.distance_sq(&e) > self.0.threshold())
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.0.start(cx);
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.0.stop(cx);
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        let Some(target) = cx.entity(self.0.target) else {
            return;
        };
        if cx.agent.body.leashed {
            return;
        }
        cx.look(target.id, 10.0, cx.agent.max_head_pitch);
        if self.0.should_recalculate() {
            let distance = cx.agent.body.distance_sq(&target);
            if distance > self.0.threshold() {
                cx.follow(target.id, self.0.speed);
            } else {
                cx.effect(Effect::StopNavigation);
                let [x, y, z] = cx.agent.body.pos;
                if distance <= f64::from(self.0.stop_distance)
                    || cx.world.wanted_look(target.id) == Some([x, y, z])
                {
                    cx.navigate(
                        [x - (target.pos[0] - x), y, z - (target.pos[2] - z)],
                        self.0.speed,
                    );
                }
            }
        }
    }
}

pub struct FollowOwnerGoal(FollowState, f64);
impl FollowOwnerGoal {
    pub fn new(speed: f64, start_distance: f32, stop_distance: f32) -> Self {
        Self(
            FollowState::new(speed, stop_distance),
            f64::from(start_distance * start_distance),
        )
    }
}
impl Goal for FollowOwnerGoal {
    fn flags(&self) -> Flags {
        MOVE_LOOK
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        let Some(owner) = cx.entity(cx.agent.owner) else {
            return false;
        };
        if !supported_follow_navigation(cx.agent)
            || cx.world.unable_to_move_to_owner(cx.agent, &owner)
            || cx.agent.body.distance_sq(&owner) < self.1
        {
            return false;
        }
        self.0.target = Some(owner.id);
        true
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        !cx.agent.navigation_done
            && cx.entity(self.0.target).is_some_and(|owner| {
                !cx.world.unable_to_move_to_owner(cx.agent, &owner)
                    && (owner.dimension != cx.agent.body.dimension
                        || cx.agent.body.distance_sq(&owner) > self.0.threshold())
            })
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.0.start(cx);
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.0.stop(cx);
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        let Some(owner) = cx.entity(self.0.target) else {
            return;
        };
        let teleport = cx.world.should_try_teleport_to_owner(cx.agent, &owner);
        if !teleport && cx.agent.body.distance_sq(&owner) <= 256.0 {
            cx.look(owner.id, 10.0, cx.agent.max_head_pitch);
        }
        if self.0.should_recalculate() {
            if teleport {
                cx.effect(Effect::TeleportToOwner(owner.id));
            } else {
                cx.follow(owner.id, self.0.speed);
            }
        }
    }
}

pub struct FollowPlayerRiddenEntityGoal {
    mount_filter: Box<dyn Fn(&Entity) -> bool>,
    following: Option<EntityId>,
    recalc: i32,
    in_direction: bool,
}
impl FollowPlayerRiddenEntityGoal {
    pub fn new(mount_filter: impl Fn(&Entity) -> bool + 'static) -> Self {
        Self {
            mount_filter: Box::new(mount_filter),
            following: None,
            recalc: 0,
            in_direction: false,
        }
    }
    fn riders<'a>(&'a self, cx: &'a Context<'_>) -> impl Iterator<Item = Entity> + 'a {
        cx.nearby([5.0; 3])
            .into_iter()
            .filter(|entity| (self.mount_filter)(entity))
            .filter_map(|entity| cx.entity(entity.controlling_passenger))
            .filter(|entity| entity.player)
    }
}
impl Goal for FollowPlayerRiddenEntityGoal {
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.entity(self.following)
            .is_some_and(|e| e.moved_horizontally_recently)
            || self.riders(cx).any(|e| e.moved_horizontally_recently)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.entity(self.following)
            .is_some_and(|e| e.vehicle.is_some() && e.moved_horizontally_recently)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        let rider = self.riders(cx).next();
        if let Some(rider) = rider {
            self.following = Some(rider.id);
        }
        self.recalc = 0;
        self.in_direction = false;
    }
    fn stop(&mut self, _: &mut Context<'_>) {
        self.following = None;
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::MoveRelative(if self.in_direction {
            0.01
        } else {
            0.015
        }));
        cx.effect(Effect::MoveByVelocity);
        self.recalc = self.recalc.saturating_sub(1);
        if self.recalc > 0 {
            return;
        }
        self.recalc = self.adjusted_tick_delay(10);
        let Some(rider) = cx.entity(self.following) else {
            return;
        };
        let destination = if self.in_direction {
            offset(
                block_pos(rider.pos),
                rider.motion_direction.map(|axis| axis.saturating_mul(10)),
            )
        } else {
            offset(
                block_pos(rider.pos),
                rider.direction.map(i32::saturating_neg),
            )
        };
        cx.navigate(offset(destination, [0, -1, 0]).map(f64::from), 1.0);
        let distance = cx.agent.body.distance_sq(&rider).sqrt() as f32;
        if (!self.in_direction && distance < 4.0) || (self.in_direction && distance > 12.0) {
            self.recalc = 0;
            self.in_direction = !self.in_direction;
        }
    }
}
