//! ArmadilloState is sent by numeric id but saved with its string codec.
//! DANGER_DETECTED_RECENTLY is a Brain memory whose lifetime survives saves.
use super::{Brain, Mob};
use crate::{
    nbt::{Compound, Tag},
    protocol::invalid,
    random::RandomSource,
};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Shell {
    Idle,
    Rolling,
    Scared,
    Unrolling,
}
const STATES: [Shell; 4] = [Shell::Idle, Shell::Rolling, Shell::Scared, Shell::Unrolling];
const NAMES: [&str; 4] = ["idle", "rolling", "scared", "unrolling"];
const DANGER: &str = "minecraft:danger_detected_recently";

#[derive(Clone, Debug)]
pub(crate) struct Armadillo {
    pub state: Shell,
    pub scute_time: i32,
    pub danger: u8,
    pub elapsed: u16,
    pub peek_delay: u16,
    pub peeks: u32,
    pub alerted: bool,
    pub pending: Option<Shell>,
    pub hurt_by: Option<(i32, i32)>,
}

impl Armadillo {
    pub(super) fn new(brain: &mut Brain) -> Self {
        let mut rng = brain.rng();
        let scute_time = 6000 + rng.next_bounded(6000);
        brain.random = rng.state().seed;
        Self {
            state: Shell::Idle,
            scute_time,
            danger: 0,
            elapsed: 0,
            peek_delay: 0,
            peeks: 0,
            alerted: false,
            pending: None,
            hurt_by: None,
        }
    }

    pub fn switch(&mut self, state: Shell) {
        if state != self.state {
            self.elapsed = 0;
            self.pending = Some(state);
            self.state = state;
        }
    }

    pub fn save(&self, tag: &mut Compound) {
        tag.insert("state", Tag::String(NAMES[self.state as usize].into()));
        tag.insert("scute_time", Tag::Int(self.scute_time));
        let mut memories = Compound::new();
        if self.danger > 0 {
            memories.insert(
                DANGER,
                Tag::Compound(
                    [
                        ("value", Tag::Byte(1)),
                        ("ttl", Tag::Long(self.danger.into())),
                    ]
                    .into_iter()
                    .collect(),
                ),
            );
        }
        tag.insert(
            "Brain",
            Tag::Compound(
                [("memories", Tag::Compound(memories))]
                    .into_iter()
                    .collect(),
            ),
        );
    }

    pub fn load(&mut self, tag: &Compound) -> io::Result<()> {
        if let Some(encoded) = tag.get("state") {
            let Tag::String(name) = encoded else {
                return Err(invalid("invalid armadillo state"));
            };
            let id = NAMES
                .iter()
                .position(|n| *name == *n)
                .ok_or_else(|| invalid("unknown armadillo state"))?;
            self.state = STATES[id];
        }
        if let Some(timer) = tag.get("scute_time") {
            let &Tag::Int(time) = timer else {
                return Err(invalid("invalid armadillo scute timer"));
            };
            self.scute_time = time;
        }
        let Some(brain) = tag.get("Brain") else {
            return Ok(());
        };
        let Tag::Compound(brain) = brain else {
            return Err(invalid("invalid armadillo brain"));
        };
        let Some(Tag::Compound(memories)) = brain.get("memories") else {
            return Err(invalid("invalid armadillo memories"));
        };
        if brain.len() != 1 || memories.len() > 1 {
            return Err(invalid("unsupported armadillo memory"));
        }
        if !memories.is_empty() {
            let Some(Tag::Compound(entry)) = memories.get(DANGER) else {
                return Err(invalid("unknown armadillo memory"));
            };
            let Some(&Tag::Long(ticks @ 0..=80)) = entry.get("ttl") else {
                return Err(invalid("invalid armadillo danger lifetime"));
            };
            if entry.len() != 2 || entry.get("value") != Some(&Tag::Byte(1)) {
                return Err(invalid("invalid armadillo danger flag"));
            }
            self.danger = ticks as u8;
        }
        Ok(())
    }
}

impl Mob {
    pub(crate) fn in_shell(&self) -> bool {
        self.armadillo
            .as_ref()
            .is_some_and(|a| a.state != Shell::Idle)
    }

    pub(crate) fn can_roll(&self) -> bool {
        self.brain.panic == 0
            && !self.has_leash()
            && self.brain.cart.is_none()
            && self.brain.mob_mount.is_none()
            && self.passenger().is_none()
    }

    pub(super) fn armadillo_hurt(&mut self, attacker: Option<i32>, cause: &str) {
        let free = self.can_roll() && !self.brain.eyes_in_water && !self.brain.in_lava;
        let Some(a) = &mut self.armadillo else { return };
        if let Some(id) = attacker {
            a.hurt_by = Some((id, self.ticks));
            a.danger = 80;
            if free && a.state == Shell::Idle {
                a.switch(Shell::Rolling);
                self.brain.path.clear();
                self.brain.target = None;
            }
        } else if matches!(
            cause,
            "minecraft:cactus"
                | "minecraft:freeze"
                | "minecraft:hot_floor"
                | "minecraft:sulfur_cube_hot"
                | "minecraft:in_fire"
                | "minecraft:lava"
                | "minecraft:lightning_bolt"
                | "minecraft:on_fire"
        ) {
            a.switch(Shell::Idle);
            self.brain.panic = 40;
            self.brain.path.clear();
            self.brain.target = None;
        }
    }
}
