//! Attribute modifiers with no activation conditions. Retain individual
//! levels for the client packet and compute server values using the same
//! float-to-double conversion as EnchantmentAttributeEffect.getModifier.
use crate::enchantment_system::{
    EnchantmentHelper, EnchantmentRegistry, EquipmentSlot, ItemEnchantments,
    effects::AttributeModifier,
};
use crate::menu::Inventory;
use crate::protocol::{invalid, put_string, put_varint};
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use std::io;

fn slots(selected: usize) -> [(EquipmentSlot, usize); 6] {
    [
        (EquipmentSlot::Mainhand, selected),
        (EquipmentSlot::Offhand, 40),
        (EquipmentSlot::Feet, 36),
        (EquipmentSlot::Legs, 37),
        (EquipmentSlot::Chest, 38),
        (EquipmentSlot::Head, 39),
    ]
}

pub(super) fn equipment(selected: usize) -> impl Iterator<Item = (EquipmentSlot, usize)> {
    slots(selected)
        .into_iter()
        .filter(move |&(slot, _)| slot != EquipmentSlot::Mainhand || selected < 9)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Passives {
    pub fire_protection: [u8; 4],
    pub blast_protection: [u8; 4],
    pub respiration: u8,
    pub aqua_affinity: u8,
    pub depth_strider: u8,
    pub swift_sneak: u8,
    pub efficiency: u8,
}

fn linear(step: f32, level: u8) -> f64 {
    f64::from(step + step * (f32::from(level) - 1.))
}

fn squared(level: u8) -> f64 {
    if level == 0 {
        0.
    } else {
        f64::from(level).powi(2) + 1.
    }
}

impl Passives {
    /// Cache only active levels. Durability, counts and stored books cannot
    /// change equipment attribute modifiers.
    pub(crate) fn equipped_levels(
        inventory: &Inventory,
        selected: usize,
    ) -> [Option<&crate::nbt::Tag>; 6] {
        slots(selected).map(|(slot, index)| {
            if slot == EquipmentSlot::Mainhand && index >= 9 {
                return None;
            }
            inventory[index].as_ref()?.components().get(super::ACTIVE)
        })
    }

    /// Visit the attribute modifiers for equipped stacks, including
    /// datapack attributes and modifiers on the offhand.
    pub fn for_each_modifier(
        inventory: &Inventory,
        selected: usize,
        registry: &EnchantmentRegistry,
        mut visitor: impl FnMut(AttributeModifier<'_>),
    ) -> io::Result<()> {
        for (slot, index) in equipment(selected) {
            if let Some(item) = &inventory[index] {
                let levels = ItemEnchantments::active(item.components())?;
                EnchantmentHelper::for_each_modifier(&levels, registry, Ok(slot), &mut visitor);
            }
        }
        Ok(())
    }

    /// PlayerData order. An invalid selected slot contributes no mainhand
    /// modifier. Stored enchantments and items in ordinary storage are inert.
    pub fn from_inventory(inventory: &Inventory, selected: usize) -> Self {
        let level = |index: usize, key: &str| {
            inventory[index]
                .as_ref()
                .map_or(0, |item| item.enchantment(key))
        };
        Self {
            fire_protection: std::array::from_fn(|i| level(i + 36, "minecraft:fire_protection")),
            blast_protection: std::array::from_fn(|i| level(i + 36, "minecraft:blast_protection")),
            respiration: level(39, "minecraft:respiration"),
            aqua_affinity: level(39, "minecraft:aqua_affinity"),
            depth_strider: level(36, "minecraft:depth_strider"),
            swift_sneak: level(37, "minecraft:swift_sneak"),
            efficiency: if selected < 9 {
                level(selected, "minecraft:efficiency")
            } else {
                0
            },
        }
    }

    pub fn burning_time(&self) -> f64 {
        self.fire_protection
            .iter()
            .fold(1.0, |n, &level| n + linear(-0.15, level))
            .max(0.)
    }

    pub fn ignite_ticks(&self, ticks: i32) -> i32 {
        (f64::from(ticks) * self.burning_time()).ceil() as i32
    }

    pub fn explosion_knockback_resistance(&self) -> f64 {
        self.blast_protection
            .iter()
            .fold(0.0, |n, &level| n + linear(0.15, level))
            .min(1.)
    }

    /// LivingEntity consumes no RNG if the oxygen bonus is zero.
    pub fn decrease_air_supply(&self, current: i32, random: &mut impl RandomSource) -> i32 {
        if self.respiration > 0 && random.next_double() >= 1. / (f64::from(self.respiration) + 1.) {
            current
        } else {
            current.wrapping_sub(1)
        }
    }

    pub fn water_movement_efficiency(&self) -> f64 {
        linear(0.33333334, self.depth_strider).min(1.)
    }

    pub fn sneaking_speed(&self) -> f64 {
        (0.3 + linear(0.15, self.swift_sneak)).min(1.)
    }

    pub fn submerged_mining_speed(&self) -> f64 {
        (0.2 * (1. + linear(4., self.aqua_affinity))).min(20.)
    }

    /// Player.getDestroySpeed with no potion effects and a default block
    /// break speed. Apply the airborne divisor after this call.
    pub fn mining_speed(&self, base: f32, submerged: bool) -> f32 {
        let mut speed = base;
        if speed > 1. {
            speed += squared(self.efficiency).min(1024.) as f32;
        }
        if submerged {
            speed *= self.submerged_mining_speed() as f32;
        }
        speed
    }

    /// ClientboundUpdateAttributesPacket body. Empty modifier sets reset
    /// prior effects, so removal and switching the selected tool work too.
    pub fn packet(&self, entity_id: i32, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        put_varint(&mut bytes, entity_id as u32 as usize);
        put_varint(&mut bytes, 7);
        self.write_attributes(&mut bytes, registry, true)?;
        Ok(bytes)
    }

    pub(crate) fn write_attributes(
        &self,
        bytes: &mut Vec<u8>,
        registry: &RegistrySnapshot,
        include_resets: bool,
    ) -> io::Result<u8> {
        const SLOTS: [&str; 5] = ["feet", "legs", "chest", "head", "mainhand"];
        let mut count = 0;
        let mut attribute = |name: &str,
                             base: f64,
                             effect: &str,
                             op: u8,
                             amounts: &[f64],
                             slot: usize|
         -> io::Result<()> {
            if !include_resets && amounts.iter().all(|&n| n == 0.) {
                return Ok(());
            }
            count += 1;
            let id = registry
                .id("minecraft:attribute", name)
                .ok_or_else(|| invalid("missing enchantment attribute"))?;
            put_varint(bytes, id as usize);
            bytes.extend(base.to_be_bytes());
            put_varint(bytes, amounts.iter().filter(|&&x| x != 0.).count());
            for (index, &amount) in amounts.iter().enumerate() {
                if amount == 0. {
                    continue;
                }
                put_string(
                    bytes,
                    &format!("minecraft:enchantment.{effect}/{}", SLOTS[slot + index]),
                );
                bytes.extend(amount.to_be_bytes());
                bytes.push(op);
            }
            Ok(())
        };
        attribute(
            "minecraft:burning_time",
            1.,
            "fire_protection",
            1,
            &self.fire_protection.map(|n| linear(-0.15, n)),
            0,
        )?;
        attribute(
            "minecraft:explosion_knockback_resistance",
            0.,
            "blast_protection",
            0,
            &self.blast_protection.map(|n| linear(0.15, n)),
            0,
        )?;
        attribute(
            "minecraft:oxygen_bonus",
            0.,
            "respiration",
            0,
            &[f64::from(self.respiration)],
            3,
        )?;
        attribute(
            "minecraft:submerged_mining_speed",
            0.2,
            "aqua_affinity",
            2,
            &[linear(4., self.aqua_affinity)],
            3,
        )?;
        attribute(
            "minecraft:water_movement_efficiency",
            0.,
            "depth_strider",
            0,
            &[linear(0.33333334, self.depth_strider)],
            0,
        )?;
        attribute(
            "minecraft:sneaking_speed",
            0.3,
            "swift_sneak",
            0,
            &[linear(0.15, self.swift_sneak)],
            1,
        )?;
        attribute(
            "minecraft:mining_efficiency",
            0.,
            "efficiency",
            0,
            &[squared(self.efficiency)],
            4,
        )?;
        Ok(count)
    }
}
