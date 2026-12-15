//! RabbitGroupData, RabbitMoveControl and the per-rabbit jump cadence.
use super::Mob;
use crate::random::RandomSource;

#[derive(Clone, Debug, Default)]
pub(crate) struct Rabbit {
    pub variant: u8,
    pub carrot_ticks: i32,
    pub raid_delay: i32,
    pub try_ticks: i32,
    pub crop: Option<[i32; 3]>,
    pub jumps: u32,
    pub collided: bool,
    pub high_jump: bool,
    delay: u8,
    landed: bool,
}

impl Mob {
    pub(crate) fn rabbit_variant(biome: &str, random: &mut impl RandomSource) -> u8 {
        let value = random.next_bounded(100);
        match biome.strip_prefix("minecraft:").unwrap_or(biome) {
            "desert" => 4,
            "snowy_plains" | "ice_spikes" | "frozen_ocean" | "snowy_taiga" | "frozen_river"
            | "snowy_beach" | "frozen_peaks" | "jagged_peaks" | "snowy_slopes" | "grove" => {
                if value < 80 {
                    1
                } else {
                    3
                }
            }
            _ => {
                if value < 50 {
                    0
                } else if value < 90 {
                    5
                } else {
                    2
                }
            }
        }
    }

    pub(crate) fn finalize_rabbit(
        &mut self,
        biome: &str,
        group: Option<u8>,
        random: &mut impl RandomSource,
    ) -> u8 {
        // Every member rolls a variant, even when inheriting the first coat.
        let variant = Self::rabbit_variant(biome, random);
        self.rabbit.variant = group.unwrap_or(variant);
        if group.is_some() {
            random.next_float(); // group baby probability is 1
            self.age = -24_000;
        }
        random.triangle(0., 0.11485000000000001);
        self.gear.left = random.next_float() < 0.05;
        self.rabbit.variant
    }

    pub(super) fn rabbit_pace(&self) -> f64 {
        if self.brain.panic > 0 || self.brain.avoiding {
            2.2
        } else if self.brain.mate.is_some() {
            0.8
        } else if self.brain.tempted.is_some() {
            1.
        } else if self.brain.pursuing {
            1.4
        } else if self.rabbit.crop.is_some() {
            0.7
        } else {
            0.6
        }
    }

    pub(crate) fn rabbit_jump(
        &mut self,
        input: [f32; 2],
        obstacle: bool,
        in_fluid: bool,
    ) -> ([f32; 2], bool) {
        self.rabbit.delay = self.rabbit.delay.saturating_sub(1);
        if self.pose.grounded && !self.rabbit.landed {
            self.rabbit.delay = if self.rabbit_pace() >= 2.2 { 3 } else { 10 };
        }
        self.rabbit.landed = self.pose.grounded;
        if in_fluid || !self.pose.grounded {
            return (input, obstacle);
        }
        if self.rabbit.delay > 0 || (input == [0.; 2] && !obstacle) {
            return ([0.; 2], false);
        }
        self.rabbit.high_jump = obstacle
            || self.rabbit.collided
            || self
                .brain
                .path
                .last()
                .is_some_and(|p| f64::from(p[1]) > self.pose.pos[1] + 0.5);
        (input, true)
    }
}
