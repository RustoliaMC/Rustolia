//! Damage mitigation and equipment wear for ordinary player equipment.
//! Pass the post-cooldown damage before changing health. Callers decide
//! whether the player is vulnerable and publish the changed slots.
mod read;
pub(crate) mod tags;
pub(crate) mod wear;

use crate::effects::{ActiveEffects, Kind};
use crate::menu::{self, Inventory};
use crate::protocol::{invalid, put_string, put_varint};
use crate::random::{RandomSource, XoroshiroRandomSource};
use crate::registry::RegistrySnapshot;
use std::io;

pub const VANILLA_ARMOR: &str = "target/registry/armor.json";
pub const ENTITY_EVENT: u32 = 34;
pub const UPDATE_ATTRIBUTES: u32 = 134;

pub(crate) const MODIFIER_IDS: [&str; 4] = [
    "minecraft:armor.boots",
    "minecraft:armor.leggings",
    "minecraft:armor.chestplate",
    "minecraft:armor.helmet",
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ArmorStats {
    pub armor: i32,
    pub toughness: f32,
    pub knockback_resistance: f32,
    // ArmorMaterial emits the toughness modifier even when its amount is
    // zero. A missing piece has no modifier for either attribute.
    pub(crate) modifiers: [Option<[f64; 3]>; 4],
}

impl ArmorStats {
    /// CombatRules.getDamageAfterAbsorb without enchantments.
    pub fn absorb(self, damage: f32) -> f32 {
        let armor = self.armor.clamp(0, 30) as f32;
        let effective =
            (armor - damage / (2. + self.toughness.clamp(0., 20.) / 4.)).clamp(armor * 0.2, 20.);
        damage * (1. - effective / 25.)
    }

    /// Only armor and toughness are client-syncable. Both use the vanilla
    /// zero base and one ADD_VALUE modifier per contributing equipment slot.
    pub fn packet(&self, entity_id: i32, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        let mut body = Vec::new();
        put_varint(&mut body, entity_id as u32 as usize);
        put_varint(&mut body, 2);
        self.write_attributes(&mut body, registry)?;
        Ok(body)
    }

    pub(crate) fn write_attributes(
        &self,
        body: &mut Vec<u8>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        self.write_with_base(body, registry, 0.)
    }

    pub(crate) fn write_with_base(
        &self,
        body: &mut Vec<u8>,
        registry: &RegistrySnapshot,
        armor: f64,
    ) -> io::Result<()> {
        for (index, name) in ["minecraft:armor", "minecraft:armor_toughness"]
            .into_iter()
            .enumerate()
        {
            let id = registry
                .id("minecraft:attribute", name)
                .ok_or_else(|| invalid("missing armor attribute"))?;
            put_varint(body, id as usize);
            body.extend([armor, 0.][index].to_be_bytes());
            put_varint(body, self.modifiers.iter().flatten().count());
            for (id, stats) in MODIFIER_IDS.into_iter().zip(self.modifiers) {
                if let Some(values) = stats {
                    put_string(body, id);
                    body.extend(values[index].to_be_bytes());
                    body.push(0);
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArmorHit {
    /// Final damage to subtract from health after mitigation and absorption.
    pub damage: f32,
    pub exhaustion: f32,
    /// PlayerData inventory indices, feet 36 through helmet 39.
    pub changed: Vec<usize>,
    pub broken: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DamageType {
    pub bypass: bool,
    pub helmet: bool,
    pub exhaustion: f32,
    pub bypass_magic: bool,
    pub burn_from_stepping: bool,
    pub fire: bool,
    pub fall: bool,
    pub explosion: bool,
    pub projectile: bool,
}

impl DamageType {
    fn immune(self, inventory: &Inventory) -> bool {
        self.burn_from_stepping
            && inventory[36]
                .as_ref()
                .is_some_and(|boots| boots.enchantment("minecraft:frost_walker") > 0)
    }

    pub(crate) fn after_magic(self, inventory: &Inventory, damage: f32) -> f32 {
        if self.bypass_magic || damage <= 0. {
            return damage;
        }
        let mut protection = 0;
        for item in inventory[36..40].iter().flatten() {
            let level = |name| i32::from(item.enchantment(name));
            // Even Feather Falling is defined on EquipmentSlotGroup.ARMOR.
            protection += level("minecraft:protection");
            for (tag, name, weight) in [
                (self.fire, "minecraft:fire_protection", 2),
                (self.fall, "minecraft:feather_falling", 3),
                (self.explosion, "minecraft:blast_protection", 2),
                (self.projectile, "minecraft:projectile_protection", 2),
            ] {
                if tag {
                    protection += weight * level(name);
                }
            }
        }
        damage * (1. - protection.min(20) as f32 / 25.)
    }
}

#[derive(Clone, Copy, Debug)]
struct Piece {
    slot: usize,
    wear: bool,
    armor_enchantable: bool,
    durability: u32,
    resistant: u64,
    modifiers: Option<[f64; 3]>,
}

#[derive(Debug)]
pub struct Armor {
    pieces: Vec<Option<Piece>>,
}

pub(crate) fn resist(tags: tags::DamageTags<'_>, damage: f32, level: i32) -> f32 {
    if level <= 0
        || tags.has("minecraft:bypasses_effects")
        || tags.has("minecraft:bypasses_resistance")
    {
        damage
    } else {
        (damage * (25 - level * 5) as f32 / 25.).max(0.)
    }
}

impl Armor {
    pub fn len(&self) -> usize {
        self.pieces.iter().flatten().count()
    }
    pub fn is_empty(&self) -> bool {
        self.pieces.iter().all(Option::is_none)
    }
    fn source(&self, registry: &RegistrySnapshot, cause: &str) -> io::Result<(usize, DamageType)> {
        let tags = tags::DamageTags::new(registry, cause);
        let id = tags.id.ok_or_else(|| invalid("unknown damage type"))? as usize;
        let exhaustion = registry
            .damage_definition(id as u32)
            .ok_or_else(|| invalid("missing damage type definition"))?
            .exhaustion;
        Ok((
            id,
            DamageType {
                exhaustion,
                bypass: tags.has("minecraft:bypasses_armor"),
                helmet: tags.has("minecraft:damages_helmet"),
                bypass_magic: tags.bypasses_protection(),
                burn_from_stepping: tags.has("minecraft:burn_from_stepping")
                    && !tags.has("minecraft:bypasses_invulnerability"),
                fire: tags.has("minecraft:is_fire"),
                fall: tags.has("minecraft:is_fall"),
                explosion: tags.has("minecraft:is_explosion"),
                projectile: tags.has("minecraft:is_projectile"),
            },
        ))
    }
    pub fn damage_type(&self, registry: &RegistrySnapshot, cause: &str) -> io::Result<DamageType> {
        self.source(registry, cause).map(|(_, ty)| ty)
    }

    fn equipped(
        &self,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
    ) -> io::Result<([Option<Piece>; 4], ArmorStats)> {
        let mut stats = ArmorStats::default();
        let mut pieces = [None; 4];
        let mut sums = [0f64; 3];
        for i in 0..4 {
            let Some(item) = &inventory[36 + i] else {
                continue;
            };
            let id = registry
                .id("minecraft:item", &item.id)
                .ok_or_else(|| invalid("unknown equipped item"))?;
            let meta = item
                .metadata(registry)
                .ok_or_else(|| invalid("missing equipment metadata"))?;
            if !menu::supported_with_registry(item, registry)
                || !meta.enabled
                || item.count != 1
                || !matches!(meta.equipment_slot, Some(2..=5))
                || item.damage() > meta.max_damage
            {
                return Err(invalid("invalid or unsupported equipped item"));
            }
            let mut piece = self
                .pieces
                .get(id as usize)
                .copied()
                .flatten()
                .ok_or_else(|| invalid("missing armor rule"))?;
            if piece.slot != i {
                return Err(invalid("wrong armor slot"));
            }
            piece.durability = meta.max_damage;
            piece.wear &= !item.unbreakable();
            if let Some(mods) = piece.modifiers
                && (piece.durability == 0 || item.unbreakable() || item.damage() < piece.durability)
            {
                for (sum, n) in sums.iter_mut().zip(mods) {
                    *sum += n;
                }
                stats.modifiers[i] = Some(mods);
            }
            pieces[i] = Some(piece);
        }
        stats.armor = sums[0].clamp(0., 30.).floor() as i32;
        stats.toughness = sums[1].clamp(0., 20.) as f32;
        stats.knockback_resistance = sums[2].clamp(-2., 1.) as f32;
        Ok((pieces, stats))
    }

    pub fn stats(
        &self,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
    ) -> io::Result<ArmorStats> {
        self.equipped(inventory, registry).map(|(_, stats)| stats)
    }

    /// Frost Walker immunity is checked before the player's damage cooldown.
    pub fn immune(
        &self,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
        cause: &str,
    ) -> io::Result<bool> {
        Ok(self.damage_type(registry, cause)?.immune(inventory))
    }

    pub fn hurt(
        &self,
        inventory: &mut Inventory,
        registry: &RegistrySnapshot,
        cause: &str,
        amount: f32,
    ) -> io::Result<ArmorHit> {
        let mut seed = [0; 8];
        if inventory[36..40]
            .iter()
            .flatten()
            .any(|item| item.enchantment("minecraft:unbreaking") > 0)
        {
            getrandom::fill(&mut seed).map_err(io::Error::other)?;
        }
        self.hurt_with_random(
            inventory,
            registry,
            cause,
            amount,
            &mut XoroshiroRandomSource::new(i64::from_ne_bytes(seed)),
        )
    }

    pub fn hurt_with_random(
        &self,
        inventory: &mut Inventory,
        registry: &RegistrySnapshot,
        cause: &str,
        amount: f32,
        random: &mut impl RandomSource,
    ) -> io::Result<ArmorHit> {
        self.hurt_with_effects(
            inventory,
            registry,
            cause,
            amount,
            &mut ActiveEffects::default(),
            random,
        )
    }

    /// Apply Resistance after physical armor, then enchantments, then
    /// absorption. The player's active effect state retains spent hearts.
    pub fn hurt_with_effects(
        &self,
        inventory: &mut Inventory,
        registry: &RegistrySnapshot,
        cause: &str,
        amount: f32,
        effects: &mut ActiveEffects,
        random: &mut impl RandomSource,
    ) -> io::Result<ArmorHit> {
        self.hurt_with_wear(
            inventory,
            registry,
            cause,
            amount,
            effects,
            &crate::attributes::Attributes::default(),
            |inventory, wear| wear.apply(inventory, random, |_, _, _| Ok(None)),
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep independent operation inputs explicit in the existing interface"
    )]
    pub(crate) fn hurt_with_wear(
        &self,
        inventory: &mut Inventory,
        registry: &RegistrySnapshot,
        cause: &str,
        amount: f32,
        effects: &mut ActiveEffects,
        attributes: &crate::attributes::Attributes,
        mut apply: impl FnMut(&mut Inventory, wear::Wear) -> io::Result<bool>,
    ) -> io::Result<ArmorHit> {
        if !amount.is_finite() || amount < 0. {
            return Err(invalid("invalid armor damage"));
        }
        let (id, source) = self.source(registry, cause)?;
        let (pieces, mut stats) = self.equipped(inventory, registry)?;
        attributes.apply_armor(&mut stats, 0.);
        if amount == 0. || source.immune(inventory) {
            return Ok(ArmorHit::default());
        }
        let helmet = source.helmet && pieces[3].is_some();
        let hard_hat = if helmet { -amount * 0.25 } else { 0. };
        let incoming = amount + hard_hat;
        // CraftBukkit computes each modifier at float precision, then adds
        // those modifiers to the original amount in the double-valued event.
        let reduction = if source.bypass {
            0.
        } else {
            stats.absorb(incoming) - incoming
        };
        let physical = incoming + reduction;
        let resistance = resist(
            tags::DamageTags::new(registry, cause),
            physical,
            effects.level(Kind::Resistance),
        ) - physical;
        let remaining = physical + resistance;
        let magic = source.after_magic(inventory, remaining) - remaining;
        let absorbed = effects.absorb(remaining + magic);
        let damage = (f64::from(amount)
            + f64::from(hard_hat)
            + f64::from(reduction)
            + f64::from(resistance)
            + f64::from(magic)
            - f64::from(absorbed)) as f32;
        let mut hit = ArmorHit {
            damage,
            exhaustion: source.exhaustion,
            ..Default::default()
        };
        let mut wear = |index: usize, amount: f32| -> io::Result<()> {
            let slot = index + 36;
            let Some(piece) = pieces[index] else {
                return Ok(());
            };
            if !piece.wear || (id < 64 && piece.resistant & (1u64 << id) != 0) || amount <= 0. {
                return Ok(());
            }
            let request = wear::Wear {
                slot,
                amount: (amount / 4.).max(1.) as i32 as u32,
                max_damage: piece.durability,
                armor: piece.armor_enchantable,
            };
            if !apply(inventory, request)? {
                return Ok(());
            }
            if inventory[slot].is_none() {
                hit.broken.push(slot);
            }
            if !hit.changed.contains(&slot) {
                hit.changed.push(slot);
            }
            Ok(())
        };
        // Falling objects can damage the helmet twice. The first pass uses
        // raw damage and can break it before the ordinary armor pass.
        if helmet {
            wear(3, amount)?;
        }
        if !source.bypass {
            for i in 0..4 {
                wear(i, incoming)?;
            }
        }
        Ok(hit)
    }
}

pub fn break_event(slot: usize) -> Option<u8> {
    match slot {
        36 => Some(52),
        37 => Some(51),
        38 => Some(50),
        39 => Some(49),
        _ => None,
    }
}
pub fn break_packet(entity_id: i32, slot: usize) -> io::Result<Vec<u8>> {
    let mut body = entity_id.to_be_bytes().to_vec();
    body.push(break_event(slot).ok_or_else(|| invalid("invalid armor break slot"))?);
    Ok(body)
}
