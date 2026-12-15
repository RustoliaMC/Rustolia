//! Portal and respawn transitions with ordered post-teleport actions.

use crate::phys::{BlockPos, Vec3};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PassengerTeleportationMode {
    #[default]
    Relative,
    PositionRider,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TeleportCause {
    #[default]
    Unknown,
    Command,
    Plugin,
    NetherPortal,
    EndPortal,
    EndGateway,
    Spectate,
    EnderPearl,
    Dismount,
    ExitBed,
    ConsumableEffect,
}

impl TeleportCause {
    pub const CHORUS_FRUIT: Self = Self::ConsumableEffect;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Relatives(u16);

impl Relatives {
    pub const X: Self = Self(1);
    pub const Y: Self = Self(2);
    pub const Z: Self = Self(4);
    pub const Y_ROT: Self = Self(8);
    pub const X_ROT: Self = Self(16);
    pub const DELTA_X: Self = Self(32);
    pub const DELTA_Y: Self = Self(64);
    pub const DELTA_Z: Self = Self(128);
    pub const ROTATE_DELTA: Self = Self(256);
    pub const ALL: Self = Self(511);

    pub const fn from_bits(bits: u16) -> Self {
        Self(bits & Self::ALL.0)
    }
    pub const fn bits(self) -> u16 {
        self.0
    }
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

pub trait TeleportedEntity {
    fn position(&self) -> Vec3;
    fn is_player(&self) -> bool;
    fn play_portal_sound(&mut self);
    fn place_portal_ticket(&mut self, pos: BlockPos);
}

type PostAction = Arc<dyn Fn(&mut dyn TeleportedEntity) + Send + Sync>;

#[derive(Clone, Default)]
pub struct PostTeleportTransition(Option<PostAction>);

impl PostTeleportTransition {
    pub const DO_NOTHING: Self = Self(None);

    pub fn new(action: impl Fn(&mut dyn TeleportedEntity) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(action)))
    }

    pub fn play_portal_sound() -> Self {
        Self::new(|entity| {
            if entity.is_player() {
                entity.play_portal_sound();
            }
        })
    }

    pub fn place_portal_ticket() -> Self {
        Self::new(|entity| {
            entity.place_portal_ticket(entity.position().to_array().map(|v| v.floor() as i32))
        })
    }

    pub fn run(&self, entity: &mut dyn TeleportedEntity) {
        if let Some(action) = &self.0 {
            action(entity);
        }
    }

    pub fn then(self, next: Self) -> Self {
        Self::new(move |entity| {
            self.run(entity);
            next.run(entity);
        })
    }
}

#[derive(Clone)]
pub struct TeleportTransition<L> {
    pub new_level: L,
    pub position: Vec3,
    pub delta_movement: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub missing_respawn_block: bool,
    pub as_passenger: bool,
    pub relatives: Relatives,
    pub post: PostTeleportTransition,
    pub cause: TeleportCause,
    pub passenger_mode: PassengerTeleportationMode,
}

impl<L> TeleportTransition<L> {
    pub fn new(
        new_level: L,
        position: Vec3,
        delta_movement: Vec3,
        yaw: f32,
        pitch: f32,
        post: PostTeleportTransition,
    ) -> Self {
        Self {
            new_level,
            position,
            delta_movement,
            yaw,
            pitch,
            post,
            missing_respawn_block: false,
            as_passenger: false,
            relatives: Relatives::default(),
            cause: TeleportCause::Unknown,
            passenger_mode: PassengerTeleportationMode::Relative,
        }
    }

    pub fn shared_spawn(
        new_level: L,
        spawn: BlockPos,
        yaw: f32,
        pitch: f32,
        missing_respawn_block: bool,
        adjust: impl FnOnce(&L, BlockPos) -> BlockPos,
        post: PostTeleportTransition,
    ) -> Self {
        let position = Vec3::at_bottom_center_of(adjust(&new_level, spawn));
        Self {
            missing_respawn_block,
            ..Self::new(new_level, position, Vec3::ZERO, yaw, pitch, post)
        }
    }

    pub fn with_changed_location(self, new_level: L, position: Vec3, yaw: f32, pitch: f32) -> Self {
        Self {
            new_level,
            position,
            yaw,
            pitch,
            ..self
        }
    }

    pub fn with_velocity(self, delta_movement: Vec3) -> Self {
        Self {
            delta_movement,
            ..self
        }
    }
    pub fn with_position(self, position: Vec3) -> Self {
        Self { position, ..self }
    }
    pub fn with_rotation(self, yaw: f32, pitch: f32) -> Self {
        Self { yaw, pitch, ..self }
    }
    pub fn with_relatives(self, relatives: Relatives) -> Self {
        Self { relatives, ..self }
    }
    pub fn with_cause(self, cause: TeleportCause) -> Self {
        Self { cause, ..self }
    }
    pub fn transition_as_passenger(self) -> Self {
        Self {
            as_passenger: true,
            ..self
        }
    }
}
