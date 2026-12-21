//! Bee-specific save state and short-lived goals. A bee in a hive is
//! stored by the block entity rather than being a second active mob.
use super::{Brain, Kind, Mob};
use crate::random::RandomSource;

#[derive(Clone, Debug, Default)]
pub(crate) struct Bee {
    pub hive: Option<[i32; 3]>,
    pub flower: Option<[i32; 3]>,
    pub nectar: bool,
    pub stung: bool,
    pub ticks_without_nectar: i32,
    pub cannot_enter: i32,
    pub crops: i32,
    pub angry_at: Option<[u8; 16]>,
    pub anger_end: i64,

    pub rolling: bool,
    pub request_entry: bool,
    pub grow_crops: bool,
    pub flower_delay: u8,
    pub hive_delay: u8,
    pub submerged: u8,
    pub since_sting: u16,
    pub pollinating: u16,
    pub success: u16,
    pub last_buzz: u16,
    pub hover: Option<[f64; 3]>,
    pub travelling: u16,
    pub follow: Option<[f64; 3]>,
    pub wander: Option<[f64; 3]>,
    pub excluded: Vec<[i32; 3]>,
    pub attack_seen: u32,
}

impl Bee {
    pub(super) fn new(kind: Kind, brain: &mut Brain) -> Self {
        let mut bee = Self {
            anger_end: -1,
            ..Self::default()
        };
        if kind == Kind::Bee {
            let mut random = brain.rng();
            bee.flower_delay = random.next_int_inclusive(20, 60) as u8;
            brain.random = random.state().seed;
        }
        bee
    }

    pub(crate) fn flags(&self) -> u8 {
        (u8::from(self.rolling) << 1) | (u8::from(self.stung) << 2) | (u8::from(self.nectar) << 3)
    }
}

impl Mob {
    /// Bee.customServerAiStep, including its additional drowning source
    /// and randomized countdown after the single successful sting.
    pub(crate) fn tick_bee(&mut self, registry: &crate::registry::RegistrySnapshot, water: bool) {
        self.bee.submerged = if water {
            self.bee.submerged.saturating_add(1)
        } else {
            0
        };
        if self.bee.submerged > 20 {
            self.hurt_water(registry);
        }
        if self.bee.stung {
            self.bee.since_sting = self.bee.since_sting.saturating_add(1);
            if self.bee.since_sting.is_multiple_of(5) {
                let mut rng = self.brain.rng();
                let die = rng.next_bounded((1200 - i32::from(self.bee.since_sting)).max(1)) == 0;
                self.brain.random = rng.state().seed;
                if die {
                    self.hazard(registry, self.health, "minecraft:generic");
                }
            }
        }
        if !self.bee.nectar {
            self.bee.ticks_without_nectar = self.bee.ticks_without_nectar.wrapping_add(1);
        }
        if self.bee.cannot_enter > 0 {
            self.bee.cannot_enter -= 1;
        }
        self.bee.flower_delay = self.bee.flower_delay.saturating_sub(1);
        self.bee.hive_delay = self.bee.hive_delay.saturating_sub(1);
        self.bee.request_entry = false;
        self.bee.grow_crops = false;
    }

    pub(crate) fn calm_bee(&mut self) {
        self.bee.anger_end = -1;
        self.bee.angry_at = None;
        self.bee.rolling = false;
        self.brain.prey = None;
        self.brain.retaliating = false;
        self.brain.path.clear();
        self.brain.target = None;
    }

    pub(crate) fn anger_bee(&mut self, target: i32, uuid: [u8; 16], now: i64) {
        if self.kind != Kind::Bee || self.bee.stung || self.health <= 0. {
            return;
        }
        let mut random = self.brain.rng();
        self.bee.anger_end = now.saturating_add(i64::from(random.next_int_inclusive(400, 780)));
        self.brain.random = random.state().seed;
        self.bee.angry_at = Some(uuid);
        self.brain.prey = Some(target);
        self.brain.attack_delay = 0;
        self.bee.request_entry = false;
        self.bee.pollinating = 0;
        self.brain.path.clear();
        self.brain.target = None;
    }
}
