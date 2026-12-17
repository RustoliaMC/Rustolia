//! Bucketable aquatic animals. School membership and movement intentions
//! are transient, unlike the bucket flag, appearance and hunting cooldown.
use super::Kind;
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use crate::random::RandomSource;
use std::io;

#[derive(Clone, Debug)]
pub(crate) struct Fish {
    pub from_bucket: bool,
    pub salmon: u8,
    pub tropical: i32,
    pub puff: u8,
    pub axolotl: u8,
    pub hunting: i64,
    pub playing_dead: u8,
    pub play_dead_regen: bool,
    pub rain: bool,
    pub in_water: bool,
    pub rare: bool,
    pub leader: Option<i32>,
    pub school_delay: u8,
    pub inflate: u8,
    pub deflate: u8,
    pub speed: f32,
    pub activity: Activity,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Activity {
    #[default]
    Idle,
    Swim,
    Follow,
    Avoid,
    Panic,
}

impl Default for Fish {
    fn default() -> Self {
        Self {
            from_bucket: false,
            salmon: 1,
            tropical: 0,
            puff: 0,
            axolotl: 0,
            hunting: 0,
            playing_dead: 0,
            play_dead_regen: false,
            rain: false,
            in_water: false,
            rare: false,
            leader: None,
            school_delay: 0,
            inflate: 0,
            deflate: 0,
            speed: 0.,
            activity: Activity::Idle,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Turtle {
    pub home: [i32; 3],
    pub has_egg: bool,
    pub going_home: bool,
    pub home_ticks: i32,
    pub nest: Option<[i32; 3]>,
    pub digging: i32,
    pub travel: Option<[f64; 3]>,
}

#[derive(Clone, Debug)]
pub(crate) struct Dolphin {
    pub moistness: i32,
    pub got_fish: bool,
    pub can_pick_up: bool,
    pub chasing: bool,
    pub next_play: i32,
    pub treasure: Option<[i32; 3]>,
    pub swimmer: Option<i32>,
    pub treasure_sequence: u32,
    pub jumping: bool,
    pub attack_time: u8,
}

impl Default for Dolphin {
    fn default() -> Self {
        Self {
            moistness: 2400,
            got_fish: false,
            treasure: None,
            swimmer: None,
            can_pick_up: true,
            chasing: false,
            next_play: 0,
            treasure_sequence: 0,
            jumping: false,
            attack_time: 0,
        }
    }
}

impl Kind {
    pub fn ageable_water(self) -> bool {
        self.squid() || self == Self::Dolphin
    }

    pub fn squid(self) -> bool {
        matches!(self, Self::Squid | Self::GlowSquid)
    }

    pub fn aquatic(self) -> bool {
        self.fish() || self.ageable_water() || self == Self::Axolotl || self.nautilus()
    }

    pub fn air_supply(self) -> i16 {
        match self {
            Self::Axolotl => 6000,
            Self::Dolphin => 4800,
            _ => 300,
        }
    }

    pub fn fish(self) -> bool {
        self.schooling() || matches!(self, Self::Pufferfish | Self::Tadpole)
    }

    pub fn schooling(self) -> bool {
        matches!(self, Self::Cod | Self::Salmon | Self::TropicalFish)
    }
}

impl super::Strike {
    /// Pufferfish.playerTouch queues exactly 1 + puff as unscaled damage.
    /// Retain those contact bounds even if the fish deflates before delivery.
    pub(crate) fn puff_body(&self) -> crate::registry::CollisionBox {
        super::motion::body(self.dimensions, self.pose.pos)
    }
}

// Pattern ordinal in the pin (six small followed by six large), body and
// pattern dye ids. Keep registry order so one bounded draw picks a variant.
const COMMON: [(i32, i32, i32); 22] = [
    (7, 1, 7),
    (6, 7, 7),
    (6, 7, 11),
    (11, 0, 7),
    (1, 11, 7),
    (0, 1, 0),
    (5, 6, 3),
    (9, 10, 4),
    (11, 0, 14),
    (5, 0, 4),
    (8, 0, 7),
    (11, 0, 1),
    (3, 9, 6),
    (4, 5, 3),
    (10, 14, 0),
    (2, 7, 14),
    (9, 14, 0),
    (6, 0, 4),
    (0, 14, 0),
    (1, 7, 0),
    (3, 9, 4),
    (6, 4, 4),
];

impl Fish {
    pub(crate) fn axolotl_group(rng: &mut impl RandomSource) -> [u8; 2] {
        std::array::from_fn(|_| rng.next_bounded(4) as u8)
    }

    pub fn reset_school_delay(&mut self, rng: &mut impl RandomSource) {
        self.school_delay = ((201 + rng.next_bounded(200) % 20) / 2) as u8;
    }

    pub fn initialize(&mut self, kind: Kind, rng: &mut impl RandomSource) {
        match kind {
            Kind::Axolotl => {
                self.axolotl = Self::axolotl_group(rng)[rng.next_bounded(2) as usize];
            }
            Kind::Salmon => {
                self.salmon = match rng.next_bounded(95) {
                    0..30 => 0,
                    30..80 => 1,
                    _ => 2,
                };
            }
            Kind::TropicalFish => {
                self.rare = f64::from(rng.next_float()) >= 0.9;
                let (pattern, base, dye) = if self.rare {
                    (
                        rng.next_bounded(12),
                        rng.next_bounded(16),
                        rng.next_bounded(16),
                    )
                } else {
                    COMMON[rng.next_bounded(COMMON.len() as i32) as usize]
                };
                self.tropical = (pattern / 6) | ((pattern % 6) << 8) | (base << 16) | (dye << 24);
            }
            _ => {}
        }
    }

    pub fn scale(&self, kind: Kind) -> f32 {
        match kind {
            Kind::Salmon => match self.salmon {
                0 => 0.5,
                2 => 1.5,
                _ => 1.,
            },
            Kind::Pufferfish => match self.puff {
                0 => 0.5,
                1 => 0.7,
                _ => 1.,
            },
            _ => 1.,
        }
    }

    pub(super) fn keys(kind: Kind) -> &'static [&'static str] {
        match kind {
            Kind::Axolotl => &["FromBucket", "Variant", "Brain"],
            Kind::Salmon => &["FromBucket", "type"],
            Kind::TropicalFish => &["FromBucket", "Variant"],
            Kind::Pufferfish => &["FromBucket", "PuffState"],
            _ => &["FromBucket"],
        }
    }

    pub(super) fn load(&mut self, kind: Kind, fields: &Compound) -> io::Result<()> {
        self.from_bucket = match fields.get("FromBucket") {
            Some(Tag::Byte(1)) => true,
            Some(Tag::Byte(0)) | None => kind == Kind::Tadpole,
            _ => return Err(invalid("invalid fish bucket flag")),
        };
        match kind {
            Kind::Axolotl => {
                self.axolotl = match fields.get("Variant") {
                    Some(&Tag::Int(v @ 0..=4)) => v as u8,
                    None => 0,
                    _ => return Err(invalid("invalid axolotl variant")),
                };
                if let Some(brain) = fields.get("Brain") {
                    let Tag::Compound(data) = brain else {
                        return Err(invalid("invalid axolotl brain"));
                    };
                    let Some(Tag::Compound(memories)) = data.get("memories") else {
                        return Err(invalid("invalid axolotl memories"));
                    };
                    if let Some(Tag::Compound(memory)) =
                        memories.get("minecraft:has_hunting_cooldown")
                    {
                        let Some(&Tag::Long(ttl @ 1..)) = memory.get("ttl") else {
                            return Err(invalid("invalid axolotl hunting cooldown"));
                        };
                        self.hunting = ttl;
                    }
                    if let Some(Tag::Compound(memory)) = memories.get("minecraft:play_dead_ticks") {
                        let Some(&Tag::Int(ticks @ 1..=200)) = memory.get("value") else {
                            return Err(invalid("invalid axolotl play dead timer"));
                        };
                        self.playing_dead = ticks as u8;
                    }
                    if !super::saved::matches_brain(
                        brain,
                        &self.axolotl_brain(),
                        &[
                            "minecraft:has_hunting_cooldown",
                            "minecraft:play_dead_ticks",
                        ],
                    ) {
                        return Err(invalid("unsupported axolotl memories"));
                    }
                }
            }
            Kind::Salmon => {
                self.salmon = match fields.get("type") {
                    Some(Tag::String(size)) if *size == "small" => 0,
                    Some(Tag::String(size)) if *size == "large" => 2,
                    Some(Tag::String(size)) if *size == "medium" => 1,
                    None => 1,
                    _ => return Err(invalid("invalid salmon size")),
                };
            }
            Kind::TropicalFish => {
                self.tropical = match fields.get("Variant") {
                    Some(&Tag::Int(v))
                        if (v & 255) <= 1
                            && ((v >> 8) & 255) < 6
                            && v & 0xf0f0_0000u32 as i32 == 0 =>
                    {
                        v
                    }
                    None => 0,
                    _ => return Err(invalid("invalid tropical fish variant")),
                };
            }
            Kind::Pufferfish => {
                self.puff = match fields.get("PuffState") {
                    Some(&Tag::Int(v @ 0..=2)) => v as u8,
                    None => 0,
                    _ => return Err(invalid("invalid pufferfish puff state")),
                };
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn save(&self, kind: Kind, fields: &mut Compound) {
        fields.insert("FromBucket", Tag::Byte(self.from_bucket.into()));
        match kind {
            Kind::Axolotl => {
                fields.insert("Variant", Tag::Int(self.axolotl.into()));
                fields.insert("Brain", self.axolotl_brain());
            }
            Kind::Salmon => {
                let size = ["small", "medium", "large"][self.salmon as usize];
                fields.insert("type", Tag::String(size.into()));
            }
            Kind::TropicalFish => {
                fields.insert("Variant", Tag::Int(self.tropical));
            }
            Kind::Pufferfish => {
                fields.insert("PuffState", Tag::Int(self.puff.into()));
            }
            _ => {}
        }
    }

    fn axolotl_brain(&self) -> Tag {
        let mut memories = Compound::new();
        if self.hunting > 0 {
            memories.insert(
                "minecraft:has_hunting_cooldown",
                Tag::Compound(
                    [("value", Tag::Byte(1)), ("ttl", Tag::Long(self.hunting))]
                        .into_iter()
                        .collect(),
                ),
            );
        }
        if self.playing_dead > 0 {
            memories.insert(
                "minecraft:play_dead_ticks",
                Tag::Compound(
                    [("value", Tag::Int(self.playing_dead.into()))]
                        .into_iter()
                        .collect(),
                ),
            );
        }
        Tag::Compound(
            [("memories", Tag::Compound(memories))]
                .into_iter()
                .collect(),
        )
    }
}

impl super::Mob {
    /// SmoothSwimmingMoveControl with AxolotlMoveControl's yaw/pitch limits.
    /// setSpeed controls acceleration, but the two swim inputs use the
    /// unmodified goal speed. On land turning in place slows the walk.
    pub(crate) fn swim_axolotl(&mut self, goal: Option<[f64; 3]>, pace: f32) -> [f32; 2] {
        use super::behavior::turn_delta;
        self.brain.flight[1] = 0.;
        self.fish.speed = 0.;
        let Some(goal) = goal else { return [0.; 2] };
        let [x, y, z] = std::array::from_fn(|i| goal[i] - self.pose.pos[i]);
        if x * x + y * y + z * z < f64::from(2.5000003e-7f32) {
            return [0.; 2];
        }
        let facing = super::aim_degrees(z, x) - 90.;
        let yaw = self.pose.rotation[0];
        let yaw = yaw + turn_delta(yaw, facing, 10.);
        self.pose.rotation[0] = yaw;
        self.brain.body_yaw = yaw;
        self.brain.head_yaw = yaw;
        let speed = pace * self.movement_speed();
        let gentle = matches!(self.kind, Kind::Tadpole | Kind::Dolphin);
        if !self.fish.in_water {
            let turn = turn_delta(yaw, facing, 180.).abs();
            let factor = if self.kind.nautilus() {
                0.
            } else if gentle {
                0.1
            } else {
                0.5
            };
            self.fish.speed = speed * factor * (1. - ((turn - 10.) / 50.).clamp(0., 1.));
            return [0., self.fish.speed];
        }
        self.fish.speed = speed
            * if self.kind.nautilus() {
                0.011
            } else if gentle {
                0.02
            } else {
                0.1
            };
        let pitch = (-super::aim_degrees(y, (x * x + z * z).sqrt())).clamp(-85., 85.);
        self.pose.rotation[1] += turn_delta(self.pose.rotation[1], pitch, 5.);
        let (sin, cos) = crate::physics::sin_cos_degrees(self.pose.rotation[1]);
        self.brain.flight[1] = -sin * speed;
        [0., cos * speed]
    }

    /// AbstractFish.FishMoveControl. The water travel step applies drag and
    /// gravity after clipping the movement through solid blocks.
    pub(crate) fn swim_fish(
        &mut self,
        goal: Option<[f64; 3]>,
        pace: f32,
        submerged: bool,
    ) -> [f32; 2] {
        if submerged {
            self.pose.motion[1] += 0.005;
        }
        let Some(goal) = goal else {
            self.fish.speed = 0.;
            return [0.; 2];
        };
        let [dx, dy, dz] = std::array::from_fn(|i| goal[i] - self.pose.pos[i]);
        let target = pace * self.movement_speed();
        self.fish.speed += 0.125 * (target - self.fish.speed);
        if dy != 0. {
            self.pose.motion[1] +=
                f64::from(self.fish.speed) * dy / (dx * dx + dy * dy + dz * dz).sqrt() * 0.1;
        }
        if dx != 0. || dz != 0. {
            let yaw = self.pose.rotation[0];
            let angle =
                yaw + super::behavior::turn_delta(yaw, super::aim_degrees(dz, dx) - 90., 90.);
            self.pose.rotation[0] = angle;
            self.brain.body_yaw = angle;
            self.brain.head_yaw = angle;
        }
        [0., 1.]
    }
}
