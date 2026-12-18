//! Frog variant bootstrap and tadpole core and idle behaviors.

use super::sniffer::WalkTarget;
use super::{BlockPos, RandomSource};

pub use super::registries::frog::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Core,
    Idle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Behavior {
    Panic(f32),
    LookAtTargetSink(u8, u8),
    MoveToTargetSink,
    CountDownTemptationCooldown,
    LookAtPlayerSometimes { distance: f32, interval: (u8, u8) },
    FollowTemptation(f32),
    IdleGate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerTarget {
    pub pos: BlockPos,
    pub distance_squared: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TadpoleInput {
    pub nearest_visible_player: Option<PlayerTarget>,
    pub tempting_player: Option<PlayerTarget>,
    pub panicking: bool,
    pub has_breed_target: bool,
    pub in_water: bool,
}

pub trait TadpoleWorld {
    /// Run the shared panic behavior (including its own memory checks).
    fn panic(&mut self, speed: f32, brain: &mut TadpoleAi);
    fn look_at_target_sink(&mut self, yaw: u8, pitch: u8, brain: &mut TadpoleAi);
    fn move_to_target_sink(&mut self, brain: &mut TadpoleAi);
    fn random_swim_target(&mut self) -> Option<BlockPos>;
}

#[derive(Clone, Debug, Default)]
pub struct TadpoleAi {
    pub look_target: Option<BlockPos>,
    pub walk_target: Option<WalkTarget>,
    pub temptation_cooldown: Option<u8>,
    look_ticks_remaining: u8,
    following_temptation: bool,
}

impl TadpoleAi {
    pub const PANIC_SPEED: f32 = 2.0;
    pub const IDLE_SPEED: f32 = 0.5;
    pub const TEMPTED_SPEED: f32 = 1.25;
    pub const CORE: [(u8, Behavior); 4] = [
        (0, Behavior::Panic(Self::PANIC_SPEED)),
        (1, Behavior::LookAtTargetSink(45, 90)),
        (2, Behavior::MoveToTargetSink),
        (3, Behavior::CountDownTemptationCooldown),
    ];
    pub const IDLE: [(u8, Behavior); 3] = [
        (
            0,
            Behavior::LookAtPlayerSometimes {
                distance: 6.0,
                interval: (30, 60),
            },
        ),
        (1, Behavior::FollowTemptation(Self::TEMPTED_SPEED)),
        (2, Behavior::IdleGate),
    ];

    pub const fn active_activity(&self) -> Activity {
        Activity::Idle
    }

    fn look_at_player_sometimes(
        &mut self,
        player: Option<PlayerTarget>,
        random: &mut impl RandomSource,
    ) {
        if self.look_target.is_some() {
            return;
        }
        let Some(player) = player.filter(|player| player.distance_squared <= 36.0) else {
            return;
        };
        if self.look_ticks_remaining == 0 {
            self.look_ticks_remaining = 29 + random.index(31).min(30) as u8;
        } else {
            self.look_ticks_remaining -= 1;
            if self.look_ticks_remaining == 0 {
                self.look_target = Some(player.pos);
            }
        }
    }

    fn idle_gate(&mut self, in_water: bool, world: &mut impl TadpoleWorld) {
        if self.walk_target.is_some() {
            return;
        }
        // Ordered TRY_ALL: swimming can fill walk memory before the look-target behavior runs.
        if in_water {
            self.walk_target = world.random_swim_target().map(|pos| WalkTarget {
                pos,
                speed: Self::IDLE_SPEED,
                close_enough: 0,
            });
        }
        if self.walk_target.is_none() {
            self.walk_target = self.look_target.map(|pos| WalkTarget {
                pos,
                speed: Self::IDLE_SPEED,
                close_enough: 3,
            });
        }
        // The final water predicate is a one-shot guard with no memory changes.
    }

    pub fn tick(
        &mut self,
        input: TadpoleInput,
        world: &mut impl TadpoleWorld,
        random: &mut impl RandomSource,
    ) {
        world.panic(Self::PANIC_SPEED, self);
        world.look_at_target_sink(45, 90, self);
        world.move_to_target_sink(self);

        // Idle one-shots start before the running temptation behavior ticks.
        self.look_at_player_sometimes(input.nearest_visible_player, random);
        let tempting = input
            .tempting_player
            .filter(|_| !input.panicking && !input.has_breed_target);
        let was_following = self.following_temptation;
        self.following_temptation |= tempting.is_some() && self.temptation_cooldown.is_none();
        self.idle_gate(input.in_water, world);
        self.temptation_cooldown = self
            .temptation_cooldown
            .and_then(|ticks| ticks.checked_sub(1));
        if self.following_temptation
            && let Some(player) = tempting
        {
            self.look_target = Some(player.pos);
            self.walk_target = (player.distance_squared >= 2.5 * 2.5).then_some(WalkTarget {
                pos: player.pos,
                speed: Self::TEMPTED_SPEED,
                close_enough: 2,
            });
        } else if was_following {
            self.following_temptation = false;
            self.temptation_cooldown = Some(100);
            self.look_target = None;
            self.walk_target = None;
        }
    }
}
