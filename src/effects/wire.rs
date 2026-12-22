use super::{ActiveEffects, Instance, Kind};
use crate::protocol::{invalid, put_string, put_varint};
use crate::registry::RegistrySnapshot;
use std::io;

pub const UPDATE_MOB_EFFECT: u32 = 135;
pub const REMOVE_MOB_EFFECT: u32 = 79;

/// DATA_PLAYER_ABSORPTION_ID followed by EntityDataSerializers.FLOAT.
pub fn absorption_field(hearts: f32) -> [u8; 6] {
    let [a, b, c, d] = hearts.to_be_bytes();
    [17, 3, a, b, c, d]
}

impl Kind {
    pub fn remove_packet(self, entity_id: i32, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        let effect = registry
            .id("minecraft:mob_effect", self.name())
            .ok_or_else(|| invalid("unknown mob effect"))?;
        let mut bytes = Vec::with_capacity(14);
        put_varint(&mut bytes, entity_id as u32 as usize);
        put_varint(&mut bytes, effect as usize);
        Ok(bytes)
    }
}

impl Instance {
    pub fn packet(
        &self,
        entity_id: i32,
        registry: &RegistrySnapshot,
        blend: bool,
    ) -> io::Result<Vec<u8>> {
        let mut bytes = self.kind.remove_packet(entity_id, registry)?;
        let details = self.current();
        put_varint(&mut bytes, details.amplifier as usize);
        put_varint(&mut bytes, details.duration as u32 as usize);
        bytes.push(
            u8::from(details.ambient)
                | u8::from(details.visible) << 1
                | u8::from(details.icon) << 2
                | u8::from(blend) << 3,
        );
        Ok(bytes)
    }
}

impl ActiveEffects {
    pub(crate) const SOUL_SPEED: &'static str = "minecraft:enchantment.soul_speed/feet";

    /// Send all current modifiers for the changed attribute. Removing Speed
    /// must preserve Slowness and the sprint modifier if either is active.
    pub fn attribute_packet(
        &self,
        changed: Kind,
        entity_id: i32,
        registry: &RegistrySnapshot,
        walk_speed: f32,
        sprint: bool,
    ) -> io::Result<Option<Vec<u8>>> {
        self.attribute_packet_with_modifiers(
            changed,
            entity_id,
            registry,
            LivingModifiers::of(self, walk_speed, sprint, 0.),
        )
    }

    pub(crate) fn attribute_packet_with_modifiers(
        &self,
        changed: Kind,
        entity_id: i32,
        registry: &RegistrySnapshot,
        living: LivingModifiers,
    ) -> io::Result<Option<Vec<u8>>> {
        let mut bytes = Vec::new();
        put_varint(&mut bytes, entity_id as u32 as usize);
        put_varint(&mut bytes, 1);
        Ok(self
            .write_attribute(&mut bytes, changed, registry, living)?
            .then_some(bytes))
    }

    pub(crate) fn write_attribute(
        &self,
        bytes: &mut Vec<u8>,
        changed: Kind,
        registry: &RegistrySnapshot,
        living: LivingModifiers,
    ) -> io::Result<bool> {
        if changed == Kind::HealthBoost {
            super::write_max_health(bytes, registry, 20., self.level(changed))?;
            return Ok(true);
        }
        match changed {
            Kind::Haste | Kind::MiningFatigue => {
                self.attack_speed().write(bytes, registry, None, false)?;
            }
            Kind::Luck | Kind::Unluck => self.luck_modifiers().write(bytes, registry)?,
            Kind::Speed | Kind::Slowness | Kind::JumpBoost | Kind::Absorption => {
                living.write(bytes, changed, registry)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// Effect attributes shared by living entities. Observers retain only
/// the levels and movement inputs, independent of the owner's timers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LivingModifiers {
    speed: u16,
    slowness: u16,
    jump: u16,
    absorption: u16,
    walk_bits: u32,
    sprint: bool,
    soul_bits: u64,
    frost_bits: u32,
    cold: bool,
    attacking: bool,
    zombie_baby: Option<u64>,
    piglin_attack: bool,
    drinking: bool,
}

impl LivingModifiers {
    pub(crate) fn of(effects: &ActiveEffects, walk: f32, sprint: bool, soul: f64) -> Self {
        Self {
            speed: effects.level(Kind::Speed) as u16,
            slowness: effects.level(Kind::Slowness) as u16,
            jump: effects.level(Kind::JumpBoost) as u16,
            absorption: effects.level(Kind::Absorption) as u16,
            walk_bits: walk.to_bits(),
            sprint,
            soul_bits: soul.to_bits(),
            frost_bits: 0,
            cold: false,
            attacking: false,
            zombie_baby: None,
            piglin_attack: false,
            drinking: false,
        }
    }

    pub(crate) fn frost(mut self, amount: f32) -> Self {
        self.frost_bits = amount.to_bits();
        self
    }

    pub(crate) fn drinking(mut self, active: bool) -> Self {
        self.drinking = active;
        self
    }

    pub(crate) fn zombie(mut self, baby: Option<f64>, piglin_attack: bool) -> Self {
        self.zombie_baby = baby.map(f64::to_bits);
        self.piglin_attack = piglin_attack && baby.is_none();
        self
    }

    pub(crate) fn attacking(mut self, enabled: bool) -> Self {
        self.attacking = enabled;
        self
    }

    pub(crate) fn for_mob(effects: &ActiveEffects, walk: f32, frost: f32, cold: bool) -> Self {
        Self {
            frost_bits: frost.to_bits(),
            cold,
            ..Self::of(effects, walk, false, 0.)
        }
    }

    pub(crate) fn changes(self, previous: Self) -> [Option<Kind>; 3] {
        let movement = self.speed != previous.speed
            || self.slowness != previous.slowness
            || self.cold != previous.cold
            || self.attacking != previous.attacking
            || self.zombie_baby != previous.zombie_baby
            || self.piglin_attack != previous.piglin_attack
            || self.drinking != previous.drinking
            || self.frost_bits != previous.frost_bits
            || ((self.speed != 0 || self.slowness != 0 || self.frost_bits != 0)
                && (self.walk_bits != previous.walk_bits
                    || self.sprint != previous.sprint
                    || self.soul_bits != previous.soul_bits));
        [
            movement.then_some(Kind::Speed),
            (self.jump != previous.jump).then_some(Kind::JumpBoost),
            (self.absorption != previous.absorption).then_some(Kind::Absorption),
        ]
    }

    pub(crate) fn write(
        self,
        bytes: &mut Vec<u8>,
        changed: Kind,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        self.write_living(bytes, changed, registry, None)
    }

    pub(crate) fn write_living(
        self,
        bytes: &mut Vec<u8>,
        changed: Kind,
        registry: &RegistrySnapshot,
        horse_speed: Option<f64>,
    ) -> io::Result<()> {
        let mut entries = Vec::new();
        let (attribute, base) = match changed {
            Kind::Speed | Kind::Slowness => {
                let soul_speed = f64::from_bits(self.soul_bits);
                if soul_speed != 0. {
                    entries.push((ActiveEffects::SOUL_SPEED, 1, soul_speed, 0));
                }
                if self.attacking {
                    entries.push(("minecraft:attacking", 1, f64::from(0.15f32), 0));
                }
                if self.drinking {
                    entries.push(("minecraft:drinking", 1, -0.25, 0));
                }
                if self.piglin_attack {
                    entries.push(("minecraft:attacking", 1, 0.05, 0));
                }
                if let Some(bits) = self.zombie_baby {
                    entries.push(("minecraft:baby", 1, f64::from_bits(bits), 1));
                }
                let frost = f32::from_bits(self.frost_bits);
                if frost != 0. {
                    entries.push(("minecraft:powder_snow", 1, f64::from(frost), 0));
                }
                if self.cold {
                    entries.push(("minecraft:suffocating", 1, f64::from(-0.34f32), 1));
                }
                entries.push(("minecraft:effect.speed", self.speed, f64::from(0.2f32), 2));
                entries.push((
                    "minecraft:effect.slowness",
                    self.slowness,
                    f64::from(-0.15f32),
                    2,
                ));
                entries.push((
                    "minecraft:sprinting",
                    u16::from(self.sprint),
                    f64::from(0.3f32),
                    2,
                ));
                (
                    "minecraft:movement_speed",
                    horse_speed.unwrap_or_else(|| f64::from(f32::from_bits(self.walk_bits))),
                )
            }
            Kind::JumpBoost => {
                entries.push(("minecraft:effect.jump_boost", self.jump, 1., 0));
                (
                    "minecraft:safe_fall_distance",
                    if horse_speed.is_some() { 6. } else { 3. },
                )
            }
            Kind::Absorption => {
                entries.push(("minecraft:effect.absorption", self.absorption, 4., 0));
                ("minecraft:max_absorption", 0.)
            }
            _ => return Err(invalid("unknown living effect attribute")),
        };
        let id = registry
            .id("minecraft:attribute", attribute)
            .ok_or_else(|| invalid("missing effect attribute"))?;
        put_varint(bytes, id as usize);
        bytes.extend(base.to_be_bytes());
        entries.retain(|e| e.1 != 0);
        put_varint(bytes, entries.len());
        for (name, level, scale, operation) in entries {
            put_string(bytes, name);
            bytes.extend((scale * f64::from(level)).to_be_bytes());
            bytes.push(operation);
        }
        Ok(())
    }
}
