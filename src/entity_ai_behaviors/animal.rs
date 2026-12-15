use super::*;
use utility::look_at_entity;

struct AnimalPanic<D, P> {
    speed: f32,
    damage_tag: D,
    fallback: P,
}
impl<D, P> BehaviorHooks for AnimalPanic<D, P>
where
    D: Fn(&Context<'_>) -> &'static str,
    P: Fn(&mut Context<'_>) -> Option<Vec3>,
{
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        c.memory
            .get(HURT_BY)
            .is_some_and(|damage| c.world.panic_damage(c.actor, damage, (self.damage_tag)(c)))
            || c.memory.has(PANICKING)
    }
    fn start(&mut self, c: &mut Context<'_>) {
        c.memory.set(PANICKING, true);
        c.memory.erase(WALK);
        c.emit(Command::StopNavigation);
    }
    fn can_continue(&mut self, _: &mut Context<'_>) -> bool {
        true
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        if !c.world.navigation_done(c.actor) {
            return;
        }
        let body = c.entity();
        let start = body.block();
        let mut target = None;
        if body.on_fire && !c.world.has_block_collision(c.actor, start, start) {
            target = manhattan_box(start, 5, 1, 5)
                .find(|&pos| {
                    let water = |p| c.world.fluid_in_tag(p, "water");
                    water(pos)
                        && (body.width.ceil() != 2.
                            || (water(pos.offset(0, 0, 1))
                                && water(pos.offset(1, 0, 0))
                                && water(pos.offset(1, 0, 1))))
                })
                .map(BlockPos::bottom_center);
        }
        if let Some(position) = target.or_else(|| (self.fallback)(c)) {
            c.memory.set(WALK, WalkTarget::new(position, self.speed, 0));
        }
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.memory.erase(PANICKING);
    }
}
pub fn animal_panic(speed: f32) -> impl BehaviorControl {
    animal_panic_with(
        speed,
        |_| "panic_causes",
        |c| {
            c.random_position(RandomPosition::Land {
                horizontal: 5,
                vertical: 4,
            })
        },
    )
}
pub fn flying_animal_panic(speed: f32, y_offset: i32) -> impl BehaviorControl {
    animal_panic_with(
        speed,
        |_| "panic_causes",
        move |c| {
            c.random_position(RandomPosition::AirAndWater {
                horizontal: 5,
                vertical: 4,
                y_offset,
                direction: c.entity().view,
            })
        },
    )
}
pub fn animal_panic_with(
    speed: f32,
    damage_tag: impl Fn(&Context<'_>) -> &'static str,
    fallback: impl Fn(&mut Context<'_>) -> Option<Vec3>,
) -> impl BehaviorControl {
    Behavior::new(
        "AnimalPanic",
        [PANICKING.registered(), HURT_BY.registered()],
        IntRange::new(100, 120).unwrap(),
        AnimalPanic {
            speed,
            damage_tag,
            fallback,
        },
    )
}

pub fn baby_follow_adult(range: IntRange, speed: f32) -> OneShot {
    baby_follow_adult_with(range, move |_| speed, ADULT, false)
}
pub fn baby_follow_adult_with(
    range: IntRange,
    speed: impl Fn(&Context<'_>) -> f32 + 'static,
    adult: MemoryKey<EntityId>,
    target_eye: bool,
) -> OneShot {
    BehaviorBuilder::checked(
        "BabyFollowAdult",
        [adult.present(), LOOK.registered(), WALK.absent()],
        move |c| {
            if !c.entity().baby {
                return false;
            }
            let Some(&id) = c.memory.get(adult) else {
                return false;
            };
            if !c.world.owns_entity(id) {
                c.memory.erase(adult);
                return true;
            }
            if !c.closer_than(id, f64::from(range.max()) + 1.)
                || c.closer_than(id, f64::from(range.min()))
            {
                return false;
            }
            match c
                .world
                .target_event(c.actor, Some(id), TargetReason::FollowLeader)
            {
                TargetDecision::Cancel => false,
                TargetDecision::Accept(None) => {
                    c.memory.erase(WALK);
                    true
                }
                TargetDecision::Accept(Some(id)) if !c.world.owns_entity(id) => {
                    c.memory.erase(adult);
                    true
                }
                TargetDecision::Accept(Some(id)) => {
                    let speed = speed(c);
                    c.memory.set(
                        LOOK,
                        EntityTracker::with_target_eye(id, true, target_eye).into(),
                    );
                    c.memory.set(
                        WALK,
                        WalkTarget::new(
                            EntityTracker::with_target_eye(id, target_eye, target_eye),
                            speed,
                            range.min().saturating_sub(1),
                        ),
                    );
                    true
                }
            }
        },
    )
}

#[derive(Default)]
struct Croak(i32);
impl BehaviorHooks for Croak {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        c.entity().pose == Pose::Standing
    }
    fn start(&mut self, c: &mut Context<'_>) {
        if !c.entity().in_liquid {
            c.emit(Command::Pose(Pose::Croaking));
            self.0 = 0;
        }
    }
    fn can_continue(&mut self, _: &mut Context<'_>) -> bool {
        self.0 < 60
    }
    fn tick(&mut self, _: &mut Context<'_>) {
        self.0 += 1;
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.emit(Command::Pose(Pose::Standing));
    }
}
pub fn croak() -> impl BehaviorControl {
    Behavior::new(
        "Croak",
        [WALK.absent()],
        IntRange::fixed(100),
        Croak::default(),
    )
}

struct Temptation<S, D> {
    speed: S,
    close: D,
    eye: bool,
}
impl<S: Fn(&Context<'_>) -> f32, D: Fn(&Context<'_>) -> f64> BehaviorHooks for Temptation<S, D> {
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        c.memory.has(TEMPTING) && !c.memory.has(BREED) && !c.memory.has(PANICKING)
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        if let Some(&player) = c.memory.get(TEMPTING) {
            look_at_entity(c.memory, player);
            if c.closer_than(player, (self.close)(c)) {
                c.memory.erase(WALK);
            } else {
                let speed = (self.speed)(c);
                c.memory.set(
                    WALK,
                    WalkTarget::new(
                        EntityTracker::with_target_eye(player, self.eye, self.eye),
                        speed,
                        2,
                    ),
                );
            }
        }
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.memory.set(TEMPTATION_COOLDOWN, 100);
        c.memory.erase(WALK);
        c.memory.erase(LOOK);
    }
}
pub fn follow_temptation(
    speed: impl Fn(&Context<'_>) -> f32,
    close: impl Fn(&Context<'_>) -> f64,
    eye: bool,
) -> impl BehaviorControl {
    Behavior::new(
        "FollowTemptation",
        [
            LOOK.registered(),
            WALK.registered(),
            TEMPTATION_COOLDOWN.absent(),
            TEMPTING.present(),
            BREED.absent(),
            PANICKING.absent(),
        ],
        DEFAULT_DURATION,
        Temptation { speed, close, eye },
    )
    .without_timeout()
}

struct Swim {
    chance: f32,
    fluid: &'static str,
}
impl BehaviorHooks for Swim {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        c.world
            .fluid_deeper_than_jump_threshold(c.actor, self.fluid)
            || c.entity().in_lava
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        self.check_start(c)
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        if c.random().float() < self.chance {
            c.emit(Command::Jump);
        }
    }
}
pub fn swim(chance: f32, fluid: &'static str) -> impl BehaviorControl {
    Behavior::new("Swim", [], DEFAULT_DURATION, Swim { chance, fluid })
}
