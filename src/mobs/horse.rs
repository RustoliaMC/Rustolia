//! AbstractHorse shared state. Client variants pack coat and markings
//! separately; herd members share a coat but not markings or attributes.
use super::{Kind, Mob};
use crate::player_data::Item;
use crate::random::RandomSource;

#[derive(Clone, Debug)]
pub(crate) struct Horse {
    pub owner: Option<[u8; 16]>,
    pub tamed: bool,
    pub temper: i32,
    pub max_domestication: i32,
    pub speed: f64,
    pub jump: f64,
    pub max_health: f32,
    pub variant: i32,
    pub strength: u8,
    pub trap: bool,
    pub trap_time: i32,
    pub bred: bool,
    pub eating: bool,
    pub standing: bool,
    pub mouth: bool,
    pub mouth_ticks: u8,
    pub eat_ticks: u8,
    pub stand_ticks: u8,
    pub next_stand: i32,
    pub gallop: u8,
    pub move_dist: f32,
    pub next_step: f32,
    pub jump_pending: f32,
    pub stand_anim: [f32; 2],
    pub chested: bool,
    pub slots: Vec<Option<Item>>,
    pub armor: Option<Item>,
    pub armor_drop: bool,
}

impl Kind {
    pub(crate) fn camel(self) -> bool {
        matches!(self, Self::Camel | Self::CamelHusk)
    }

    /// AbstractHorse physiology also applies to llamas, but they do not
    /// accept the saddle, armor or inventory layout of controllable horses.
    pub(crate) fn horse_family(self) -> bool {
        self.equine() || self.llama()
    }

    pub(crate) fn llama(self) -> bool {
        matches!(self, Self::Llama | Self::TraderLlama)
    }

    pub(crate) fn equine(self) -> bool {
        self.undead_horse()
            || self.camel()
            || matches!(self, Self::Horse | Self::Donkey | Self::Mule)
    }

    pub(crate) fn undead_horse(self) -> bool {
        matches!(self, Self::SkeletonHorse | Self::ZombieHorse)
    }
}

impl Horse {
    pub(super) fn new(kind: Kind) -> Self {
        Self {
            owner: None,
            tamed: kind.camel(),
            temper: 0,
            max_domestication: if kind.llama() { 30 } else { 100 },
            speed: kind.speed(),
            jump: match kind {
                Kind::Horse | Kind::ZombieHorse | Kind::SkeletonHorse => 0.7,
                Kind::Camel | Kind::CamelHusk => f64::from(0.42f32),
                _ => 0.5,
            },
            max_health: if kind.undead_horse() {
                kind.max_health()
            } else if kind.camel() {
                32.
            } else {
                30.
            },
            variant: 0,
            strength: u8::from(kind.llama()),
            trap: false,
            trap_time: 0,
            bred: false,
            eating: false,
            standing: false,
            mouth: false,
            eat_ticks: 0,
            stand_ticks: 0,
            next_stand: -400,
            gallop: 0,
            move_dist: 0.,
            next_step: 1.,
            mouth_ticks: 0,
            jump_pending: 0.,
            stand_anim: [0.; 2],
            chested: false,
            slots: Vec::new(),
            armor: None,
            armor_drop: false,
        }
    }
    pub(crate) fn rear(&mut self) {
        self.eating = false;
        self.eat_ticks = 0;
        self.standing = true;
        self.stand_ticks = 20;
    }

    pub(crate) fn flags(&self) -> u8 {
        (u8::from(self.tamed) << 1)
            | (u8::from(self.bred) << 3)
            | (u8::from(self.eating) << 4)
            | (u8::from(self.standing) << 5)
            | (u8::from(self.mouth) << 6)
    }
    pub(crate) fn defense(&self) -> (i32, f32, f32) {
        match self.armor.as_ref().map(|item| item.id.as_str()) {
            Some("minecraft:leather_horse_armor") => (3, 0., 0.),
            Some("minecraft:copper_horse_armor" | "minecraft:copper_nautilus_armor") => (4, 0., 0.),
            Some("minecraft:iron_horse_armor" | "minecraft:iron_nautilus_armor") => (5, 0., 0.),
            Some("minecraft:golden_horse_armor" | "minecraft:golden_nautilus_armor") => (7, 0., 0.),
            Some("minecraft:diamond_horse_armor" | "minecraft:diamond_nautilus_armor") => {
                (11, 2., 0.)
            }
            Some("minecraft:netherite_horse_armor" | "minecraft:netherite_nautilus_armor") => {
                (19, 3., 0.1)
            }
            _ => (0, 0., 0.),
        }
    }
}

impl Mob {
    pub(crate) fn base_health(&self) -> f32 {
        if self.panda.as_ref().is_some_and(|p| p.variant() == 5) {
            10.
        } else if self.kind.horse_family() {
            self.horse.max_health
        } else if self.kind == Kind::Wolf && self.wolf.owner.is_some() {
            40.
        } else if let Some(cube) = self.sulfur_cube {
            Kind::SulfurCube.max_health() * f32::from(cube.size)
        } else {
            self.kind.max_health()
        }
    }
    pub(crate) fn roll_horse(&mut self, random: &mut impl RandomSource, herd: Option<u8>) -> u8 {
        if self.kind.camel() {
            // No randomized attributes or coat. The caller initializes
            // the pose from the current world time at finalization.
            return 0;
        }
        if self.kind.llama() {
            let max = if random.next_float() < 0.04 { 5 } else { 3 };
            self.horse.strength = 1 + random.next_bounded(max) as u8;
            self.horse.variant = herd.map_or_else(|| random.next_bounded(4), i32::from);
        }
        let normal = self.kind == Kind::Horse;
        let coat = if normal {
            herd.unwrap_or_else(|| random.next_bounded(7) as u8)
        } else if self.kind.llama() {
            self.horse.variant as u8
        } else {
            0
        };
        if normal {
            self.horse.variant = i32::from(coat) | (random.next_bounded(5) << 8);
        }
        if self.kind == Kind::ZombieHorse {
            self.horse.jump = 0.5
                + random.next_double() / 15.
                + random.next_double() / 15.
                + random.next_double() / 15.;
            self.horse.speed =
                (9. + random.next_double() + random.next_double() + random.next_double())
                    / f64::from(42.16f32);
        } else if self.kind == Kind::SkeletonHorse {
            self.horse.jump = f64::from(0.4f32)
                + random.next_double() * 0.2
                + random.next_double() * 0.2
                + random.next_double() * 0.2;
        } else {
            self.horse.max_health = (15 + random.next_bounded(8) + random.next_bounded(9)) as f32;
        }
        self.health = self.horse.max_health;
        if normal {
            self.horse.speed = (f64::from(0.45f32)
                + random.next_double() * 0.3
                + random.next_double() * 0.3
                + random.next_double() * 0.3)
                * 0.25;
            self.horse.jump = f64::from(0.4f32)
                + random.next_double() * 0.2
                + random.next_double() * 0.2
                + random.next_double() * 0.2;
        }
        // HorseGroupData(true) uses AgeableMob's 5%. AbstractHorse's
        // fallback for chested species uses AgeableMobGroupData(0.2).
        if herd.is_some()
            && random.next_float()
                <= if normal || self.kind.llama() {
                    0.05
                } else {
                    0.2
                }
        {
            self.age = -24000;
        }
        let _ = random.triangle(0., 0.11485000000000001);
        let _ = random.next_float();
        coat
    }
}
