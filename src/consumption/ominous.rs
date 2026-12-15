//! OminousBottleAmplifier. The listener adds Bad Omen directly.
//! PlaySoundConsumeEffect follows it, with no probability draw or remainder.
use super::{Animation, Consumable, Effect, Kind, RegistrySnapshot, invalid};
use crate::protocol::{Packet, sound};
use std::io;

pub const OMINOUS_BOTTLE: &str = "minecraft:ominous_bottle";
pub const DISPOSE: &str = "minecraft:item.ominous_bottle.dispose";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OminousBottle {
    dispose: u32,
}

impl OminousBottle {
    pub(super) fn new(registry: &RegistrySnapshot, entry: &Consumable) -> io::Result<Self> {
        if entry.food
            || entry.ticks != 32
            || entry.animation != Animation::Drink
            || entry.has_particles
            || entry.sound != "minecraft:entity.generic.drink"
            || entry.remainder.is_some()
            || entry.operation.is_some()
            || registry
                .id("minecraft:mob_effect", Kind::BadOmen.name())
                .is_none()
        {
            return Err(invalid("unexpected ominous bottle components"));
        }
        Ok(Self {
            dispose: registry
                .id("minecraft:sound_event", DISPOSE)
                .ok_or_else(|| invalid("missing ominous bottle sound"))?,
        })
    }

    pub(super) fn effect(self, amplifier: u8) -> Effect {
        Effect {
            effect: Kind::BadOmen.name().to_owned(),
            duration: 120_000,
            amplifier,
            ambient: false,
            visible: false,
            icon: true,
            instant: false,
        }
    }

    /// Level.playSound(BlockPos) centers all three axes, including negatives.
    pub fn disposal(self, pos: [f64; 3], seed: i64) -> ([f64; 3], Packet) {
        let origin = pos.map(|v| v.floor() + 0.5);
        let packet = Packet {
            id: sound::SOUND,
            payload: sound::packet(self.dispose, sound::PLAYERS, origin, 1., 1., seed),
        };
        (origin, packet)
    }
}
