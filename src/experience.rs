//! Java player XP and region-owned experience orbs. Vanilla progress is a
//! floating point fraction recalculated at each level boundary.
pub mod command;
mod fire;
mod movement;
mod orb;

pub(crate) use orb::OrbMetadata;
pub use orb::{Collector, Orb, OrbOrigin, OrbSettings, OrbTick, orb_value, split};

use crate::protocol::{invalid, put_varint};
use crate::random::RandomSource;
use std::io;

pub const SET_EXPERIENCE: u32 = 105;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Experience {
    pub level: i32,
    pub total: i32,
    pub progress: f32,
    pub score: i32,
    pub seed: i32,
}

impl crate::player_data::RespawnExperience {
    /// Apply the Bukkit death proposal once placement has succeeded.
    /// Retention copies the current level and total back into the saved
    /// fields, keeps the fractional progress and skips the point award.
    pub fn reset(&mut self, current: Experience) -> Experience {
        if self.keep_level {
            self.new_level = current.level;
            self.new_total_exp = current.total;
            self.keep_level = false;
            return current;
        }
        let mut next = Experience {
            level: self.new_level.max(0),
            total: self.new_total_exp.max(0),
            seed: current.seed,
            score: current.score,
            ..Default::default()
        };
        next.give(self.new_exp);
        next
    }
}

impl Experience {
    pub(crate) fn validate(&self) -> io::Result<()> {
        if self.level < 0 || self.total < 0 || !(0.0..=1.0).contains(&self.progress) {
            return Err(invalid("invalid player experience"));
        }
        Ok(())
    }

    /// Player.readAdditionalSaveData initializes a missing enchantment seed
    /// from the entity's random source on load.
    pub fn initialize_seed(&mut self, random: &mut impl RandomSource) {
        if self.seed == 0 {
            self.seed = random.next_int();
        }
    }

    pub fn needed(&self) -> i32 {
        match self.level {
            n if n >= 30 => 112i32.wrapping_add((n - 30).wrapping_mul(9)),
            n if n >= 15 => 37 + (n - 15) * 5,
            n => 7 + n.max(0) * 2,
        }
    }

    pub fn give_levels(&mut self, amount: i32) {
        self.level = self.level.saturating_add(amount);
        if self.level < 0 {
            self.level = 0;
            self.progress = 0.;
            self.total = 0;
        }
    }

    pub fn give(&mut self, points: i32) {
        self.award(points);
    }

    /// Orb awards share Player.giveExperiencePoints with the command.
    /// Stage before committing as overflow of Java's level cost can
    /// otherwise produce an invalid persisted fraction.
    pub(crate) fn award(&mut self, points: i32) -> Option<i32> {
        self.validate().ok()?;
        let mut next = *self;
        let first = next.apply_points(points).ok()?;
        next.validate().ok()?;
        *self = next;
        first
    }

    fn apply_points(&mut self, amount: i32) -> io::Result<Option<i32>> {
        let mut first = None;
        self.score = self.score.wrapping_add(amount);
        self.progress += amount as f32 / self.needed() as f32;
        self.total = self.total.wrapping_add(amount).max(0);
        // Keep each float operation at Java's f32 precision. A wrapped
        // zero cost can produce infinity, which must not enter the loops.
        while self.progress < 0. && self.progress.is_finite() {
            let remaining = self.progress * self.needed() as f32;
            let can_spend = self.level > 0;
            self.give_levels(-1);
            if can_spend {
                self.progress = 1. + remaining / self.needed() as f32;
            }
        }
        while self.progress >= 1. && self.progress.is_finite() {
            let remaining = (self.progress - 1.) * self.needed() as f32;
            self.give_levels(1);
            if first.is_none() && self.level % 5 == 0 {
                first = Some(self.level);
            }
            self.progress = remaining / self.needed() as f32;
        }
        if !self.progress.is_finite() {
            return Err(invalid("nonfinite experience command progress"));
        }
        Ok(first)
    }

    pub fn packet(&self) -> Vec<u8> {
        let mut body = self.progress.to_be_bytes().to_vec();
        put_varint(&mut body, self.level as u32 as usize);
        put_varint(&mut body, self.total as u32 as usize);
        body
    }
}
