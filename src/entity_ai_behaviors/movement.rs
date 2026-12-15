use super::*;
use utility::{look_at_entity, walk_and_look};

pub fn mount(speed: f32) -> OneShot {
    BehaviorBuilder::checked(
        "Mount",
        [LOOK.registered(), WALK.absent(), RIDE.present()],
        move |c| {
            if c.entity().vehicle.is_some() {
                return false;
            }
            let Some(&id) = c.memory.get(RIDE) else {
                return false;
            };
            if c.closer_than(id, 1.) {
                c.emit(Command::Mount(id));
            } else {
                look_at_entity(c.memory, id);
                c.memory.set(
                    WALK,
                    WalkTarget::new(EntityTracker::new(id, false), speed, 1),
                );
            }
            true
        },
    )
}
pub fn dismount_or_skip_mounting(
    max_distance: i32,
    dont_ride_if: impl Fn(&Context<'_>, EntityId) -> bool + 'static,
) -> OneShot {
    BehaviorBuilder::checked("DismountOrSkipMounting", [RIDE.registered()], move |c| {
        let body = c.entity();
        let Some(id) = body.vehicle.or_else(|| c.memory.get(RIDE).copied()) else {
            return false;
        };
        if c.world
            .entity(id)
            .is_some_and(|e| e.alive && e.dimension == body.dimension)
            && c.closer_than(id, f64::from(max_distance))
            && !dont_ride_if(c, id)
        {
            return false;
        }
        c.emit(Command::Dismount);
        c.memory.erase(RIDE);
        true
    })
}

struct LookSink;
impl BehaviorHooks for LookSink {
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        c.memory
            .get(LOOK)
            .is_some_and(|tracker| tracker.is_visible_by(c))
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        if let Some(pos) = c.memory.get(LOOK).and_then(|t| t.current_position(c.world)) {
            c.emit(Command::LookAt(pos));
        }
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.memory.erase(LOOK);
    }
}
pub fn look_at_target_sink(duration: IntRange) -> impl BehaviorControl {
    Behavior::new("LookAtTargetSink", [LOOK.present()], duration, LookSink)
}

#[derive(Default)]
struct MoveSink {
    cooldown: u64,
    path: Option<Path>,
    last: Option<BlockPos>,
    speed: f32,
}
impl MoveSink {
    fn reached(c: &Context<'_>, walk: WalkTarget) -> bool {
        walk.target
            .current_block_position(c.world)
            .is_some_and(|pos| pos.manhattan(c.block()) <= i64::from(walk.close_enough))
    }
    fn compute(&mut self, c: &mut Context<'_>, walk: WalkTarget) -> bool {
        let Some(pos) = walk.target.current_block_position(c.world) else {
            self.path = None;
            return false;
        };
        self.path = if c.world.owns_block(pos) {
            c.world.create_path(c.actor, pos, 0, None)
        } else {
            None
        };
        self.speed = walk.speed;
        if Self::reached(c, walk) {
            c.memory.erase(CANT_REACH);
            return false;
        }
        if self.path.is_some_and(|path| path.can_reach) {
            c.memory.erase(CANT_REACH);
        } else if !c.memory.has(CANT_REACH) {
            c.memory.set(CANT_REACH, c.world.game_time());
        }
        if self.path.is_none() {
            if let Some(step) = c.random_position(RandomPosition::Towards {
                horizontal: 10,
                vertical: 7,
                target: pos.bottom_center(),
            }) {
                self.path = c.world.create_path(c.actor, step.block(), 0, None);
            }
        }
        self.path.is_some()
    }
}
impl BehaviorHooks for MoveSink {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        if self.cooldown > 0 {
            self.cooldown -= 1;
            return false;
        }
        let Some(&walk) = c.memory.get(WALK) else {
            return false;
        };
        let reached = Self::reached(c, walk);
        if !reached && self.compute(c, walk) {
            self.last = walk.target.current_block_position(c.world);
            return true;
        }
        c.memory.erase(WALK);
        if reached {
            c.memory.erase(CANT_REACH);
        }
        false
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        self.path.is_some()
            && self.last.is_some()
            && !c.world.navigation_done(c.actor)
            && c.memory.get(WALK).is_some_and(|&walk| {
                !Self::reached(c, walk)
                    && !walk
                        .target
                        .entity()
                        .and_then(|id| c.world.entity(id))
                        .is_some_and(|e| e.spectator)
            })
    }
    fn start(&mut self, c: &mut Context<'_>) {
        c.memory.set_or_erase(PATH, self.path);
        c.emit(Command::NavigatePath(self.path, self.speed));
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        let path = c.world.navigation_path(c.actor);
        if self.path.map(|p| p.id) != path.map(|p| p.id) {
            self.path = path;
            c.memory.set_or_erase(PATH, path);
        }
        if let (Some(_), Some(last), Some(&walk)) = (path, self.last, c.memory.get(WALK)) {
            if walk
                .target
                .current_block_position(c.world)
                .is_some_and(|pos| pos.distance_squared(last) > 4.)
                && self.compute(c, walk)
            {
                self.last = walk.target.current_block_position(c.world);
                self.start(c);
            }
        }
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        if c.memory
            .get(WALK)
            .is_some_and(|&walk| !Self::reached(c, walk))
            && c.world.navigation_stuck(c.actor)
        {
            self.cooldown = c.world.level_random().below(40);
        }
        c.emit(Command::StopNavigation);
        c.memory.erase(WALK);
        c.memory.erase(PATH);
        self.path = None;
    }
}
pub fn move_to_target_sink(duration: IntRange) -> impl BehaviorControl {
    Behavior::new(
        "MoveToTargetSink",
        [CANT_REACH.registered(), PATH.absent(), WALK.present()],
        duration,
        MoveSink::default(),
    )
}

pub fn go_to_target_location(location: MemoryKey<BlockPos>, close: i32, speed: f32) -> OneShot {
    BehaviorBuilder::checked(
        "GoToTargetLocation",
        [
            location.present(),
            ATTACK.absent(),
            WALK.absent(),
            LOOK.registered(),
        ],
        move |c| {
            let Some(&target) = c.memory.get(location) else {
                return false;
            };
            if target.distance_squared(c.block()) >= f64::from(close).powi(2) {
                let rng = c.world.level_random();
                let nearby = target.offset(rng.below(3) as i32 - 1, 0, rng.below(3) as i32 - 1);
                walk_and_look(c, nearby, speed, close);
            }
            true
        },
    )
}
pub fn inside_brownian_walk(speed: f32) -> OneShot {
    BehaviorBuilder::checked("InsideBrownianWalk", [WALK.absent()], move |c| {
        let center = c.block();
        if c.world.can_see_sky(center) {
            return false;
        }
        let mut positions = Vec::with_capacity(27);
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    positions.push(center.offset(x, y, z));
                }
            }
        }
        for i in (0..positions.len()).rev() {
            positions.swap(i, c.random().below((i + 1) as u64) as usize);
        }
        if let Some(pos) = positions.into_iter().find(|&pos| {
            !c.world.can_see_sky(pos)
                && c.world.loaded_and_can_stand(c.actor, pos)
                && c.world.no_body_collision(c.actor)
        }) {
            c.memory.set(WALK, WalkTarget::new(pos, speed, 0));
        }
        true
    })
}

pub fn has_no_blocks_above(c: &Context<'_>, target: BlockPos) -> bool {
    c.world.can_see_sky(target)
        && f64::from(c.world.motion_blocking_height(target)) <= c.position().y
}
pub fn move_to_sky_seeing_spot(speed: f32) -> OneShot {
    BehaviorBuilder::checked("MoveToSkySeeingSpot", [WALK.absent()], move |c| {
        let center = c.block();
        if c.world.can_see_sky(center) {
            return false;
        }
        for _ in 0..10 {
            let rng = c.random();
            let pos = center.offset(
                rng.below(20) as i32 - 10,
                rng.below(6) as i32 - 3,
                rng.below(20) as i32 - 10,
            );
            if has_no_blocks_above(c, pos) {
                c.memory
                    .set(WALK, WalkTarget::new(pos.bottom_center(), speed, 0));
                break;
            }
        }
        true
    })
}
pub fn set_walk_target_from_look_target(
    speed: impl Fn(&Context<'_>) -> f32 + 'static,
    close: i32,
    allowed: impl Fn(&Context<'_>) -> bool + 'static,
) -> OneShot {
    BehaviorBuilder::checked(
        "SetWalkTargetFromLookTarget",
        [WALK.absent(), LOOK.present()],
        move |c| {
            if !allowed(c) {
                return false;
            }
            let Some(&target) = c.memory.get(LOOK) else {
                return false;
            };
            let speed = speed(c);
            c.memory.set(WALK, WalkTarget::new(target, speed, close));
            true
        },
    )
}
pub fn set_walk_target_from_attack_target_if_target_out_of_reach(
    speed: impl Fn(&Context<'_>) -> f32 + 'static,
) -> OneShot {
    BehaviorBuilder::checked(
        "SetWalkTargetFromAttackTargetIfTargetOutOfReach",
        [
            WALK.registered(),
            LOOK.registered(),
            ATTACK.present(),
            VISIBLE.registered(),
        ],
        move |c| {
            let Some(&id) = c.memory.get(ATTACK) else {
                return false;
            };
            if c.visible(id) && utility::is_within_attack_range(c, id, 1) {
                c.memory.erase(WALK);
            } else {
                look_at_entity(c.memory, id);
                let speed = speed(c);
                c.memory.set(
                    WALK,
                    WalkTarget::new(EntityTracker::new(id, false), speed, 0),
                );
            }
            true
        },
    )
}
pub fn set_walk_target_away_from<T: 'static>(
    memory: MemoryKey<T>,
    speed: f32,
    desired: i32,
    interrupt: bool,
    position: impl Fn(&dyn World, &T) -> Option<Vec3> + 'static,
) -> OneShot {
    BehaviorBuilder::checked(
        "SetWalkTargetAwayFrom",
        [WALK.registered(), memory.present()],
        move |c| {
            let walking = c.memory.get(WALK).copied();
            if walking.is_some() && !interrupt {
                return false;
            }
            let Some(avoid) = c
                .memory
                .get(memory)
                .and_then(|value| position(c.world, value))
            else {
                return false;
            };
            let body = c.position();
            if body.distance_squared(avoid) >= f64::from(desired).powi(2) {
                return false;
            }
            if walking
                .filter(|walk| walk.speed == speed)
                .and_then(|walk| walk.target.current_position(c.world))
                .is_some_and(|pos| (pos - body).dot(avoid - body) < 0.)
            {
                return false;
            }
            for _ in 0..10 {
                if let Some(pos) = c.random_position(RandomPosition::Away {
                    min: 0.,
                    max: 16.,
                    vertical: 7,
                    target: avoid,
                }) {
                    c.memory.set(WALK, WalkTarget::new(pos, speed, 0));
                    break;
                }
            }
            true
        },
    )
}
pub fn try_find_land_near_liquid(range: i32, speed: f32, fluid: &'static str) -> OneShot {
    let mut next = 0;
    BehaviorBuilder::checked(
        "TryFindLandNearLiquid",
        [ATTACK.absent(), WALK.absent(), LOOK.registered()],
        move |c| {
            let center = c.block();
            if c.world.fluid_in_tag(center, fluid) {
                return false;
            }
            if c.timestamp >= next {
                let found = manhattan_box(center, range, range, range).find(|&pos| {
                    (pos.x != center.x || pos.z != center.z)
                        && !c.world.has_block_collision(c.actor, pos, pos)
                        && c.world.has_block_collision(c.actor, pos.below(), pos)
                        && [(0, -1), (1, 0), (0, 1), (-1, 0)]
                            .into_iter()
                            .any(|(x, z)| {
                                let adjacent = pos.offset(x, 0, z);
                                c.world.block(adjacent).air
                                    && c.world.fluid_in_tag(adjacent.below(), fluid)
                            })
                });
                if let Some(pos) = found {
                    c.memory.set(LOOK, pos.into());
                    c.memory.set(WALK, WalkTarget::new(pos, speed, 0));
                }
            }
            next = c.timestamp.wrapping_add(40);
            true
        },
    )
}

struct RandomLook {
    interval: IntRange,
    max_yaw: f32,
    min_pitch: f32,
    pitch_range: f32,
}
impl BehaviorHooks for RandomLook {
    fn start(&mut self, c: &mut Context<'_>) {
        let body = c.entity();
        let random = c.random();
        let pitch = (random.float() * self.pitch_range + self.min_pitch).clamp(-90., 90.);
        let yaw = (body.yaw + 2. * random.float() * self.max_yaw - self.max_yaw) % 360.;
        let yaw = if yaw >= 180. {
            yaw - 360.
        } else if yaw < -180. {
            yaw + 360.
        } else {
            yaw
        };
        let direction = direction_from_rotation(pitch, yaw);
        let interval = self.interval.sample(random);
        c.memory.set(LOOK, (body.eye() + direction).into());
        c.memory.set(GAZE_COOLDOWN, interval);
    }
}
fn direction_from_rotation(pitch: f32, yaw: f32) -> Vec3 {
    const SCALE: f64 = 10430.378350470453;
    let sine = |angle: f32, phase: f64| {
        let index = ((f64::from(angle) * SCALE + phase) as i64) & 65535;
        (index as f64 / SCALE).sin() as f32
    };
    let yaw = -yaw;
    let pitch = -pitch;
    let degrees = std::f32::consts::PI / 180.;
    let yaw = yaw * degrees - std::f32::consts::PI;
    let pitch = pitch * degrees;
    let x_cos = -sine(pitch, 16384.);
    Vec3::new(
        f64::from(sine(yaw, 0.) * x_cos),
        f64::from(sine(pitch, 0.)),
        f64::from(sine(yaw, 16384.) * x_cos),
    )
}
pub fn random_look_around(
    interval: IntRange,
    max_yaw: f32,
    min_pitch: f32,
    max_pitch: f32,
) -> Option<impl BehaviorControl> {
    (min_pitch <= max_pitch).then(|| {
        Behavior::new(
            "RandomLookAround",
            [LOOK.absent(), GAZE_COOLDOWN.absent()],
            DEFAULT_DURATION,
            RandomLook {
                interval,
                max_yaw,
                min_pitch,
                pitch_range: max_pitch - min_pitch,
            },
        )
    })
}
#[derive(Clone, Copy, Debug)]
pub enum Stroll {
    Land {
        horizontal: i32,
        vertical: i32,
        from_water: bool,
    },
    Fly,
    Swim,
}
pub fn random_stroll(speed: f32, mode: Stroll) -> OneShot {
    BehaviorBuilder::checked("RandomStroll", [WALK.absent()], move |c| {
        let body = c.entity();
        let position = match mode {
            Stroll::Land {
                horizontal,
                vertical,
                from_water,
            } => {
                if !from_water && body.in_water {
                    return false;
                }
                c.random_position(RandomPosition::Land {
                    horizontal,
                    vertical,
                })
            }
            Stroll::Fly => c.random_position(RandomPosition::AirAndWater {
                horizontal: 10,
                vertical: 7,
                y_offset: -2,
                direction: body.view,
            }),
            Stroll::Swim => {
                if !body.in_water {
                    return false;
                }
                swim_stroll_position(c, body.position)
            }
        };
        c.memory
            .set_or_erase(WALK, position.map(|pos| WalkTarget::new(pos, speed, 0)));
        true
    })
}
fn swim_stroll_position(c: &mut Context<'_>, start: Vec3) -> Option<Vec3> {
    let mut fallback: Option<Vec3> = None;
    for (horizontal, vertical) in [(1, 1), (3, 3), (5, 5), (6, 5), (7, 7), (10, 7)] {
        let candidate = if let Some(previous) = fallback {
            let direction = (previous - start).normalized();
            Some(
                start
                    + Vec3::new(
                        direction.x * f64::from(horizontal),
                        direction.y * f64::from(vertical),
                        direction.z * f64::from(horizontal),
                    ),
            )
        } else {
            utility::random_swimmable_position(c, horizontal, vertical)
        };
        let Some(pos) = candidate else { break };
        if c.world.block(pos.block()).fluid.is_none()
            || c.world
                .outside_restriction(c.actor, horizontal, pos.block())
        {
            break;
        }
        fallback = Some(pos);
    }
    fallback
}

pub(crate) fn visible_find(
    c: &Context<'_>,
    mut filter: impl FnMut(EntityId, &Entity) -> bool,
) -> Option<EntityId> {
    c.memory
        .get(VISIBLE)?
        .iter()
        .copied()
        .find(|&id| c.world.entity(id).is_some_and(|entity| filter(id, &entity)))
}
pub fn set_entity_look_target(
    max_distance: f32,
    predicate: impl Fn(&Entity) -> bool + 'static,
) -> OneShot {
    let max = f64::from(max_distance * max_distance);
    BehaviorBuilder::checked(
        "SetEntityLookTarget",
        [LOOK.absent(), VISIBLE.present()],
        move |c| {
            let Some(id) = visible_find(c, |id, entity| {
                predicate(entity)
                    && c.distance_squared(id) <= max
                    && entity.vehicle != Some(c.actor)
            }) else {
                return false;
            };
            look_at_entity(c.memory, id);
            true
        },
    )
}
pub struct LookTicker {
    interval: IntRange,
    remaining: i32,
}
impl LookTicker {
    pub fn new(interval: IntRange) -> Option<Self> {
        (interval.min() > 1).then_some(Self {
            interval,
            remaining: 0,
        })
    }
    pub fn tick(&mut self, random: &mut dyn Random) -> bool {
        if self.remaining == 0 {
            self.remaining = self.interval.sample(random) - 1;
            false
        } else {
            self.remaining -= 1;
            self.remaining == 0
        }
    }
}
pub fn set_entity_look_target_sometimes(
    max_distance: f32,
    interval: IntRange,
    predicate: impl Fn(&Entity) -> bool + 'static,
) -> Option<OneShot> {
    let mut ticker = LookTicker::new(interval)?;
    let max = f64::from(max_distance * max_distance);
    Some(BehaviorBuilder::checked(
        "SetEntityLookTargetSometimes",
        [LOOK.absent(), VISIBLE.present()],
        move |c| {
            let Some(id) = visible_find(c, |id, entity| {
                predicate(entity) && c.distance_squared(id) <= max
            }) else {
                return false;
            };
            if !ticker.tick(c.world.level_random()) {
                return false;
            }
            look_at_entity(c.memory, id);
            true
        },
    ))
}
pub fn set_look_and_interact(kind: &'static str, range: i32) -> OneShot {
    let max = f64::from(range).powi(2);
    BehaviorBuilder::checked(
        "SetLookAndInteract",
        [LOOK.registered(), INTERACTION.absent(), VISIBLE.present()],
        move |c| {
            let Some(id) = visible_find(c, |id, entity| {
                entity.kind == kind && c.distance_squared(id) <= max
            }) else {
                return false;
            };
            c.memory.set(INTERACTION, id);
            look_at_entity(c.memory, id);
            true
        },
    )
}
pub fn interact_with(
    interaction: MemoryKey<EntityId>,
    range: i32,
    speed: f32,
    stop_distance: i32,
    self_filter: impl Fn(&Context<'_>) -> bool + 'static,
    target_filter: impl Fn(&Entity) -> bool + 'static,
) -> OneShot {
    let max = f64::from(range).powi(2);
    BehaviorBuilder::checked(
        "InteractWith",
        [
            interaction.registered(),
            LOOK.registered(),
            WALK.absent(),
            VISIBLE.present(),
        ],
        move |c| {
            if !self_filter(c) || visible_find(c, |_, entity| target_filter(entity)).is_none() {
                return false;
            }
            if let Some(id) = visible_find(c, |id, entity| {
                target_filter(entity) && c.distance_squared(id) <= max
            }) {
                c.memory.set(interaction, id);
                look_at_entity(c.memory, id);
                c.memory.set(
                    WALK,
                    WalkTarget::new(EntityTracker::new(id, false), speed, stop_distance),
                );
            }
            true
        },
    )
}

struct GiveItems<T, F, P> {
    target: T,
    speed: f32,
    thrower: F,
    cooldown: MemoryKey<i32>,
    cooldown_duration: i32,
    has_item: P,
}
impl<T, F, P> BehaviorHooks for GiveItems<T, F, P>
where
    T: Fn(&Context<'_>) -> Option<PositionTracker>,
    F: FnMut(&mut Context<'_>, Vec3),
    P: Fn(&Context<'_>) -> bool,
{
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        (self.has_item)(c) && (self.target)(c).is_some()
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        self.check_start(c)
    }
    fn start(&mut self, c: &mut Context<'_>) {
        if let Some(target) = (self.target)(c) {
            walk_and_look(c, target, self.speed, 3);
        }
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        if let Some(pos) = (self.target)(c).and_then(|target| target.current_position(c.world)) {
            if pos.distance_squared(c.entity().eye()) < 9. {
                (self.thrower)(c, pos);
                c.memory.set(self.cooldown, self.cooldown_duration);
            }
        }
    }
}
pub fn go_and_give_items_to_target(
    target: impl Fn(&Context<'_>) -> Option<PositionTracker>,
    speed: f32,
    duration: IntRange,
    thrower: impl FnMut(&mut Context<'_>, Vec3),
    cooldown: MemoryKey<i32>,
    cooldown_duration: i32,
    has_item: impl Fn(&Context<'_>) -> bool,
) -> impl BehaviorControl {
    Behavior::new(
        "GoAndGiveItemsToTarget",
        [LOOK.registered(), WALK.registered(), cooldown.registered()],
        duration,
        GiveItems {
            target,
            speed,
            thrower,
            cooldown,
            cooldown_duration,
            has_item,
        },
    )
}
