//! A passenger belongs to one connection. A retained mob snapshot, a
//! checkpoint and a recycled entity id must never keep the seat occupied.
use super::{Kind, Mob};
use crate::random::RandomSource;
use std::sync::Mutex;
mod command;

#[derive(Debug)]
pub(crate) struct Seat {
    pub entity: i32,
    pub player: i32,
    pub uuid: [u8; 16],
    pub steering: Mutex<Option<[f32; 2]>>,
    pub input: std::sync::atomic::AtomicU8,
    pub paddles: std::sync::atomic::AtomicU8,
    pub landing: Mutex<Option<Landing>>,
}

impl Seat {
    pub(crate) fn new(entity: i32, player: i32, uuid: [u8; 16]) -> Self {
        Self {
            entity,
            player,
            uuid,
            steering: Mutex::new(None),
            input: Default::default(),
            paddles: Default::default(),
            landing: Default::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Landing {
    pub distance: f64,
    pub modifier: f32,
    pub cause: &'static str,
}

impl Landing {
    pub(crate) fn damage(self, safe: f64) -> f32 {
        ((self.distance + 1e-6 - safe) * f64::from(self.modifier))
            .floor()
            .max(0.) as f32
    }
}

pub(crate) enum Mount {
    Attached(Kind, super::EntityPose),
    Veto,
}

impl Kind {
    pub fn seat_height(self) -> f64 {
        match self {
            Self::Pig => f64::from(0.86875f32),
            Self::Strider => self.dimensions()[1],
            Self::Horse => f64::from(1.44375f32),
            Self::SkeletonHorse | Self::ZombieHorse => f64::from(1.31875f32),
            Self::Camel | Self::CamelHusk => 2.,
            Self::Llama | Self::TraderLlama => 1.37,
            Self::Nautilus | Self::ZombieNautilus => f64::from(1.1375f32),
            Self::Donkey => f64::from(1.1125f32),
            Self::Mule => f64::from(1.2125f32),
            _ => self.attachment().0,
        }
    }

    pub fn controls(self, item: &str) -> bool {
        matches!(
            (self, item),
            (Self::Pig, "minecraft:carrot_on_a_stick")
                | (Self::Strider, "minecraft:warped_fungus_on_a_stick")
        )
    }
}

impl Mob {
    pub fn boost(&mut self) -> bool {
        if self.brain.boost_elapsed.is_some() {
            return false;
        }
        // ItemBasedSteering.boost uses this literal bound, independently
        // of its unused MAX_BOOST_TIME constant.
        let mut rng = self.brain.rng();
        self.brain.boost_total = 140 + rng.next_bounded(841) as u16;
        self.brain.random = rng.state().seed;
        self.brain.boost_elapsed = Some(0);
        true
    }

    pub fn passenger(&self) -> Option<i32> {
        if self.health <= 0. {
            return None;
        }
        self.front_rider().map(|seat| seat.player)
    }

    pub(crate) fn portal_player_seats(&self) -> impl Iterator<Item = (usize, std::sync::Arc<Seat>)> {
        [self.brain.rider.upgrade(), self.camel.rear.upgrade()]
            .into_iter()
            .enumerate()
            .filter_map(|(index, seat)| seat.map(|seat| (index, seat)))
    }

    pub(crate) fn ridden_input(&self) -> [f32; 2] {
        let Some(seat) = self.brain.rider.upgrade() else {
            return [0.; 2];
        };
        let input = seat.input.load(std::sync::atomic::Ordering::Relaxed);
        let [up, down, left, right] = [1, 2, 4, 8].map(|bit| f32::from(u8::from(input & bit != 0)));
        let [sideways, forward] = [left - right, up - down];
        if self.kind.nautilus() || self.kind == Kind::HappyGhast {
            let pitch = self.pose.rotation[1] * 2.;
            let (_, cos) = crate::physics::sin_cos_degrees(pitch);
            return [sideways, cos * if forward < 0. { -0.5 } else { forward }];
        }
        let scale = if sideways != 0. && forward != 0. {
            std::f32::consts::FRAC_1_SQRT_2
        } else {
            1.
        };
        [
            sideways * scale * 0.5,
            forward * scale * if forward <= 0. { 0.25 } else { 1. },
        ]
    }

    /// Riding without a steering item leaves ordinary animal goals in charge.
    /// Otherwise tickRidden uses a unit forward vector and half rider pitch.
    pub fn steer_rider(&mut self) -> bool {
        self.brain.controlled = false;
        let Some(seat) = self.brain.rider.upgrade() else {
            self.brain.rider = Default::default();
            return false;
        };
        let Some([yaw, pitch]) = *seat.steering.lock().unwrap() else {
            return false;
        };
        // Post-increment comparison in tickBoost. The data accessor keeps
        // the previous total after expiration and resets only on a new boost.
        if let Some(tick) = self.brain.boost_elapsed {
            self.brain.boost_elapsed = (tick <= self.brain.boost_total).then_some(tick + 1);
        }
        self.brain.controlled = true;
        if self.kind.camel() && self.camel.locked {
            self.brain.target = None;
            self.brain.path.clear();
            return true;
        }
        let yaw = if self.kind.nautilus() || self.kind == Kind::HappyGhast {
            let input = seat.input.load(std::sync::atomic::Ordering::Relaxed);
            let forward = match input & 3 {
                1 => 1.,
                2 => -0.5,
                _ => 0.,
            };
            let (sin, _) = crate::physics::sin_cos_degrees(pitch);
            self.brain.flight[1] = -sin * forward;
            let angle = self.pose.rotation[0];
            let speed = if self.kind == Kind::HappyGhast {
                if input & 16 != 0 {
                    self.brain.flight[1] += 0.5;
                }
                0.08
            } else {
                0.5
            };
            angle + ((yaw - angle + 180.).rem_euclid(360.) - 180.) * speed
        } else {
            yaw
        };
        self.pose.rotation = [yaw, pitch * 0.5];
        self.brain.head_yaw = yaw;
        self.brain.body_yaw = yaw;
        self.brain.target = None;
        self.brain.path.clear();
        true
    }

    pub(super) fn ridden_speed(&self) -> f64 {
        let multiplier = match self.kind {
            kind if kind.equine() => 1.,
            kind if kind.nautilus() => f64::from(if self.fish.in_water {
                0.0325f32
            } else {
                0.02f32
            }),
            Kind::HappyGhast => 1.,
            Kind::Pig => 0.225,
            Kind::Strider if self.brain.cold => f64::from(0.35f32),
            Kind::Strider => f64::from(0.55f32),
            _ => unreachable!("unsupported saddle"),
        };
        let Some(elapsed) = self.brain.boost_elapsed else {
            return multiplier;
        };
        let phase = f32::from(elapsed) / f32::from(self.brain.boost_total) * std::f32::consts::PI;
        multiplier * f64::from(1. + 1.15 * crate::physics::sin_cos_radians(phase).0)
    }
}
