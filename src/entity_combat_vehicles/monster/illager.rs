//! Illusioner spell goals and client mirror offsets.

use super::{Enemy, Vec3};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArmPose {
    Spellcasting,
    BowAndArrow,
    Crossed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Spell {
    Mirror,
    Blindness,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpellAction {
    Prepare(Spell),
    CastSound,
    Invisibility { ticks: u16 },
    Blindness { target_id: i32, ticks: u16 },
}

pub trait IllusionerRandom {
    fn next_int(&mut self, bound: i32) -> i32;
    fn next_double(&mut self) -> f64;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MirrorFrame {
    pub invisible: bool,
    pub tick_count: i32,
    pub hurt_time: i32,
    pub hurt_duration: i32,
    pub position: Vec3,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MirrorAction {
    CloudParticle(Vec3),
    MoveSound(Vec3),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IllusionerGoal {
    Float,
    Casting,
    AvoidCreaking {
        range: f32,
        walk_speed: f64,
        sprint_speed: f64,
    },
    UseSpell(Spell),
    BowAttack {
        speed: f64,
        interval: u16,
        range: f32,
    },
    RandomStroll {
        speed: f64,
    },
    LookAtPlayer {
        range: f32,
        probability: f32,
    },
    LookAtMob {
        range: f32,
    },
    RetaliateAndAlertRaiders,
    TargetPlayer {
        unseen_ticks: u16,
    },
    TargetVillager {
        unseen_ticks: u16,
    },
    TargetIronGolem {
        unseen_ticks: u16,
    },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Illusioner {
    mirror: MirrorOffsets,
    casting: Option<(Spell, u8)>,
    warmup: Option<(Spell, u8)>,
    next_mirror_tick: i32,
    next_blindness_tick: i32,
    last_blindness_target: i32,
    pub aggressive: bool,
}

impl Enemy for Illusioner {}

impl Illusioner {
    pub const MAX_HEALTH: f64 = 32.;
    pub const FOLLOW_RANGE: f64 = 18.;
    pub const MOVEMENT_SPEED: f64 = 0.5;
    pub const XP_REWARD: u8 = 5;
    pub const DEFAULT_WEAPON: &str = "minecraft:bow";
    pub const TARGET_UNSEEN_MEMORY_TICKS: u16 = 300;
    pub const BOW_GOAL: (f64, u16, f32) = (0.5, 20, 15.);
    pub const ILLUSION_SPREAD: u8 = 3;
    pub const GOALS: &[(u8, IllusionerGoal)] = &[
        (0, IllusionerGoal::Float),
        (1, IllusionerGoal::Casting),
        (
            3,
            IllusionerGoal::AvoidCreaking {
                range: 8.,
                walk_speed: 1.,
                sprint_speed: 1.2,
            },
        ),
        (4, IllusionerGoal::UseSpell(Spell::Mirror)),
        (5, IllusionerGoal::UseSpell(Spell::Blindness)),
        (
            6,
            IllusionerGoal::BowAttack {
                speed: Self::BOW_GOAL.0,
                interval: Self::BOW_GOAL.1,
                range: Self::BOW_GOAL.2,
            },
        ),
        (8, IllusionerGoal::RandomStroll { speed: 0.6 }),
        (
            9,
            IllusionerGoal::LookAtPlayer {
                range: 3.,
                probability: 1.,
            },
        ),
        (10, IllusionerGoal::LookAtMob { range: 8. }),
    ];
    pub const TARGET_GOALS: &[(u8, IllusionerGoal)] = &[
        (1, IllusionerGoal::RetaliateAndAlertRaiders),
        (
            2,
            IllusionerGoal::TargetPlayer {
                unseen_ticks: Self::TARGET_UNSEEN_MEMORY_TICKS,
            },
        ),
        (
            3,
            IllusionerGoal::TargetVillager {
                unseen_ticks: Self::TARGET_UNSEEN_MEMORY_TICKS,
            },
        ),
        (
            3,
            IllusionerGoal::TargetIronGolem {
                unseen_ticks: Self::TARGET_UNSEEN_MEMORY_TICKS,
            },
        ),
    ];

    pub fn arm_pose(&self) -> ArmPose {
        if self.casting.is_some() {
            ArmPose::Spellcasting
        } else if self.aggressive {
            ArmPose::BowAndArrow
        } else {
            ArmPose::Crossed
        }
    }

    /// Target is present when the attack target is alive.
    pub fn try_start_spell(
        &mut self,
        tick: i32,
        target: Option<i32>,
        invisible: bool,
        effective_difficulty: f32,
    ) -> Option<SpellAction> {
        let target = target?;
        if self.casting.is_some() {
            return None;
        }
        let spell = if !invisible && tick >= self.next_mirror_tick {
            self.next_mirror_tick = tick.wrapping_add(340);
            Spell::Mirror
        } else if tick >= self.next_blindness_tick
            && target != self.last_blindness_target
            && effective_difficulty > 2.
        {
            self.last_blindness_target = target;
            self.next_blindness_tick = tick.wrapping_add(180);
            Spell::Blindness
        } else {
            return None;
        };
        self.casting = Some((spell, 20));
        self.warmup = Some((spell, 10));
        Some(SpellAction::Prepare(spell))
    }

    /// Called on the casting goal's own tick cadence.
    pub fn tick_spell_goal(
        &mut self,
        target: Option<i32>,
        allow_cast: impl FnOnce(Spell) -> bool,
        mut emit: impl FnMut(SpellAction),
    ) {
        let Some((spell, remaining)) = self.warmup.take() else {
            return;
        };
        let Some(target_id) = target else { return };
        if remaining > 1 {
            self.warmup = Some((spell, remaining - 1));
            return;
        }
        if !allow_cast(spell) {
            return;
        }
        emit(match spell {
            Spell::Mirror => SpellAction::Invisibility { ticks: 1200 },
            Spell::Blindness => SpellAction::Blindness {
                target_id,
                ticks: 400,
            },
        });
        emit(SpellAction::CastSound);
    }

    pub fn tick_casting(&mut self) {
        self.casting = self
            .casting
            .and_then(|(spell, ticks)| (ticks > 1).then_some((spell, ticks - 1)));
    }

    pub fn client_mirror_tick(
        &mut self,
        frame: MirrorFrame,
        random: &mut impl IllusionerRandom,
        mut emit: impl FnMut(MirrorAction),
    ) {
        if !frame.invisible {
            return;
        }
        self.mirror.ticks = self.mirror.ticks.saturating_sub(1);
        if frame.hurt_time == 1 || frame.tick_count % 1200 == 0 {
            self.mirror.replace(std::array::from_fn(|_| {
                Vec3::new(
                    f64::from(random.next_int(13) - 6) * 0.5,
                    f64::from((random.next_int(6) - 4).max(0)),
                    f64::from(random.next_int(13) - 6) * 0.5,
                )
            }));
            let width = f64::from(frame.width);
            let height = f64::from(frame.height);
            for _ in 0..16 {
                let offset = Vec3::new(
                    width * ((2. * random.next_double() - 1.) * 0.5),
                    height * random.next_double(),
                    width * 0.5,
                );
                emit(MirrorAction::CloudParticle(frame.position + offset));
            }
            emit(MirrorAction::MoveSound(frame.position));
        } else if frame.hurt_time == frame.hurt_duration.wrapping_sub(1) {
            self.mirror.replace([Vec3::ZERO; 4]);
        }
    }

    pub fn illusion_offsets(&self, partial_tick: f32) -> [Vec3; 4] {
        if self.mirror.ticks == 0 {
            return self.mirror.current;
        }
        let scale = f64::from((f32::from(self.mirror.ticks) - partial_tick) / 3.).powf(0.25);
        std::array::from_fn(|index| {
            self.mirror.current[index] * (1. - scale) + self.mirror.previous[index] * scale
        })
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct MirrorOffsets {
    ticks: u8,
    current: [Vec3; 4],
    previous: [Vec3; 4],
}

impl MirrorOffsets {
    fn replace(&mut self, offsets: [Vec3; 4]) {
        self.ticks = 3;
        self.previous = self.current;
        self.current = offsets;
    }
}
