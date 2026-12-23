//! Damage mitigation and equipment wear for ordinary player equipment.
//! Pass the post-cooldown damage before changing health. Callers decide
//! whether the player is vulnerable and publish the changed slots.
mod read;
pub(crate) mod tags;
pub(crate) mod wear;

use crate::attributes::{Attributes, Key, Native};
use crate::effects::{ActiveEffects, Kind};
use crate::item_components_crafting::{
    component::ItemAttributeModifiers, equipment::EquipmentSlot,
};
use crate::menu::{self, Inventory};
use crate::player_data::Item;
use crate::protocol::{invalid, put_string, put_varint};
use crate::random::{RandomSource, XoroshiroRandomSource};
use crate::registry::RegistrySnapshot;
use std::{borrow::Cow, io};

pub const VANILLA_ARMOR: &str = "target/registry/armor.json";
pub const ENTITY_EVENT: u32 = 34;
pub const UPDATE_ATTRIBUTES: u32 = 134;

pub(crate) const MODIFIER_IDS: [&str; 4] = [
    "minecraft:armor.boots",
    "minecraft:armor.leggings",
    "minecraft:armor.chestplate",
    "minecraft:armor.helmet",
];

pub(crate) const EQUIPMENT_SLOTS: [EquipmentSlot; 8] = [
    EquipmentSlot::Mainhand,
    EquipmentSlot::Offhand,
    EquipmentSlot::Feet,
    EquipmentSlot::Legs,
    EquipmentSlot::Chest,
    EquipmentSlot::Head,
    EquipmentSlot::Body,
    EquipmentSlot::Saddle,
];

pub(crate) fn equipment_stacks<'a>(
    inventory: &'a Inventory,
    selected: usize,
    hidden: &'a [Option<Item>; 2],
) -> [Option<&'a Item>; 8] {
    [
        inventory[selected].as_ref(),
        inventory[40].as_ref(),
        inventory[36].as_ref(),
        inventory[37].as_ref(),
        inventory[38].as_ref(),
        inventory[39].as_ref(),
        hidden[0].as_ref(),
        hidden[1].as_ref(),
    ]
}

pub(crate) fn overrides_attributes(stack: &Item) -> bool {
    stack
        .components()
        .get("minecraft:attribute_modifiers")
        .is_some()
        || stack
            .components()
            .get("!minecraft:attribute_modifiers")
            .is_some()
}

pub(crate) fn direct_attributes(stack: &Item) -> ItemAttributeModifiers {
    let Some(patch) = stack.components().get("minecraft:attribute_modifiers") else {
        return ItemAttributeModifiers::default();
    };
    let durability = match stack.components().get(Item::MAX_DAMAGE) {
        Some(crate::nbt::Tag::Int(value)) => *value as u32,
        _ if stack.components().get("!minecraft:max_damage").is_some() => 0,
        _ => crate::item_behaviors_inventory::Items::by_name(&stack.id)
            .map_or(0, |item| u32::from(item.max_damage)),
    };
    if durability != 0 && stack.damage() >= durability && !stack.unbreakable() {
        return ItemAttributeModifiers::default();
    }
    serde_json::from_value(crate::paper_components_moonrise::adventure::tag_as_json(
        patch,
    ))
    .unwrap_or_default()
}

pub(crate) fn apply_direct_attributes(
    native: &mut Native,
    key: Key,
    modifiers: &ItemAttributeModifiers,
    slot: EquipmentSlot,
) {
    for modifier in modifiers
        .for_slot(slot)
        .filter(|entry| entry.attribute.as_str() == key.id())
    {
        native.add_equipment(
            Cow::Owned(modifier.id.as_str().to_owned()),
            modifier.amount,
            modifier.operation as u8,
        );
    }
}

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
    pub(crate) fn add_native_slot(self, native: &mut Native, key: Key, slot: usize) {
        let index = match key {
            Key::Armor => 0,
            Key::Toughness => 1,
            Key::Resistance => 2,
            _ => return,
        };
        if let Some(values) = self.modifiers[slot]
            && (index != 2 || values[index] != 0.)
        {
            native.add_equipment(Cow::Borrowed(MODIFIER_IDS[slot]), values[index], 0);
        }
    }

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

    fn protection(tags: tags::DamageTags<'_>, inventory: &Inventory) -> u8 {
        if tags.bypasses_protection() {
            return 0;
        }
        let mut protection = 0;
        for item in inventory[36..40].iter().flatten() {
            let level = |name| i32::from(item.enchantment(name));
            // Even Feather Falling is defined on EquipmentSlotGroup.ARMOR.
            protection += level("minecraft:protection");
            for (tag, name, weight) in [
                (
                    tags.has("minecraft:is_fire"),
                    "minecraft:fire_protection",
                    2,
                ),
                (
                    tags.has("minecraft:is_fall"),
                    "minecraft:feather_falling",
                    3,
                ),
                (
                    tags.has("minecraft:is_explosion"),
                    "minecraft:blast_protection",
                    2,
                ),
                (
                    tags.has("minecraft:is_projectile"),
                    "minecraft:projectile_protection",
                    2,
                ),
            ] {
                if tag {
                    protection += weight * level(name);
                }
            }
        }
        protection.min(20) as u8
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

/// Inputs for the Bukkit modifier functions. All are captured before wear
/// or absorption, so listeners can recalculate a hit after changing BASE.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mitigation {
    pub helmet: bool,
    pub block_fraction: f32,
    pub armor: i32,
    pub toughness: f32,
    pub breach: u8,
    pub resistance: i32,
    pub protection: u8,
    pub absorption: f32,
}

/// Health, cooldown and durability use different subsets of the event.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DamageOutcome {
    pub last: f32,
    pub damage: f32,
    pub blocking: f32,
    pub absorbed: f32,
    pub helmet_wear: f32,
    pub armor_wear: f32,
}

impl DamageOutcome {
    pub fn valid(self) -> bool {
        [
            self.last,
            self.damage,
            self.absorbed,
            self.helmet_wear,
            self.armor_wear,
        ]
        .into_iter()
        .all(|n| n.is_finite() && n >= 0.)
            && self.blocking.is_finite()
    }
}

impl Mitigation {
    pub(crate) fn new(
        tags: tags::DamageTags<'_>,
        stats: ArmorStats,
        items: &Inventory,
        effects: &ActiveEffects,
    ) -> Self {
        let bypass = tags.has("minecraft:bypasses_armor");
        Self {
            helmet: tags.has("minecraft:damages_helmet") && items[39].is_some(),
            armor: if bypass { 0 } else { stats.armor },
            toughness: stats.toughness,
            resistance: if tags.has("minecraft:bypasses_effects")
                || tags.has("minecraft:bypasses_resistance")
            {
                0
            } else {
                effects.level(Kind::Resistance)
            },
            protection: DamageType::protection(tags, items),
            absorption: effects.absorption(),
            ..Default::default()
        }
    }

    /// HARD_HAT, BLOCKING, ARMOR, RESISTANCE, MAGIC, ABSORPTION in event order.
    pub fn modifiers(self, cost: f32) -> [f32; 6] {
        self.modifiers_with_blocking(cost, |damage| -damage * self.block_fraction)
    }

    pub fn modifiers_with_blocking(self, cost: f32, blocking: impl FnOnce(f32) -> f32) -> [f32; 6] {
        let hat = if self.helmet { -cost * 0.25 } else { 0. };
        let blocking = blocking(cost + hat);
        let incoming = cost + hat + blocking;
        let stats = ArmorStats {
            armor: self.armor,
            toughness: self.toughness,
            ..Default::default()
        };
        let physical = stats.absorb(incoming);
        let armor = if self.breach == 0 {
            physical
        } else {
            crate::mobs::Mob::damage_after_breach(incoming, physical, self.breach)
        } - incoming;
        let remaining = incoming + armor;
        let resistance = if self.resistance > 0 {
            (remaining * (25 - self.resistance * 5) as f32 / 25.).max(0.) - remaining
        } else {
            0.
        };
        let remaining = remaining + resistance;
        let magic = remaining * (1. - f32::from(self.protection) / 25.) - remaining;
        let absorption = -(remaining + magic).max(0.).min(self.absorption);
        [hat, blocking, armor, resistance, magic, absorption]
    }

    pub fn resolve(self, amount: f32, reduction: f32) -> DamageOutcome {
        self.resolve_with_blocking(amount, reduction, |damage| -damage * self.block_fraction)
    }

    pub(crate) fn resolve_with_blocking(
        self,
        amount: f32,
        reduction: f32,
        blocking: impl FnOnce(f32) -> f32,
    ) -> DamageOutcome {
        let cost = amount - reduction;
        let modifiers = self.modifiers_with_blocking(cost, blocking);
        let [hat, blocking, _, _, _, absorption] = modifiers;
        let damage = modifiers
            .into_iter()
            .fold(f64::from(amount) - f64::from(reduction), |sum, value| {
                sum + f64::from(value)
            });
        DamageOutcome {
            last: amount + blocking + hat,
            damage: damage.max(0.) as f32,
            blocking,
            absorbed: -absorption,
            helmet_wear: cost + blocking,
            armor_wear: cost + blocking + hat,
        }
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

    pub(crate) fn armor_enchantable(&self, item: &Item, registry: &RegistrySnapshot) -> bool {
        registry
            .id("minecraft:item", &item.id)
            .and_then(|id| self.pieces.get(id as usize)?.as_ref())
            .is_some_and(|piece| piece.armor_enchantable)
    }

    fn equipped(
        &self,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
    ) -> io::Result<([Option<Piece>; 4], ArmorStats)> {
        let mut stats = ArmorStats::default();
        let mut pieces = [None; 4];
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
                || item.damage() > meta.max_damage
                || item.count > meta.max_stack_size
            {
                return Err(invalid("invalid or unsupported equipped item"));
            }
            let piece = self.pieces.get(id as usize).copied().flatten();
            let mut piece = if item.components().get(Item::EQUIPPABLE).is_some() {
                let gear = item
                    .equippable(registry)
                    .ok_or_else(|| invalid("invalid player equipment"))?;
                let matches_slot = gear.slot == EQUIPMENT_SLOTS[i + 2];
                // A relocated item keeps its own resistances, but its native
                // armor modifiers only apply to their original slot.
                Piece {
                    slot: i,
                    wear: gear.damage_on_hurt,
                    armor_enchantable: piece.is_some_and(|p| p.armor_enchantable),
                    durability: meta.max_damage,
                    resistant: piece.map_or(0, |p| p.resistant),
                    modifiers: piece
                        .filter(|p| matches_slot && p.slot == i)
                        .and_then(|p| p.modifiers),
                }
            } else if let Some(mut piece) = piece {
                if piece.slot != i {
                    piece.modifiers = None;
                }
                piece.wear &= meta.equipment_slot.is_some();
                piece
            } else {
                // EquipmentDispenseItemBehavior can place an edited stack
                // into the slot selected from the original item.
                continue;
            };
            piece.durability = meta.max_damage;
            piece.wear &= !item.unbreakable() && piece.durability > 0;
            if !overrides_attributes(item)
                && (piece.durability == 0 || item.unbreakable() || item.damage() < piece.durability)
            {
                stats.modifiers[i] = piece.modifiers;
            }
            pieces[i] = Some(piece);
        }
        let direct: [_; 4] =
            std::array::from_fn(|i| inventory[36 + i].as_ref().map(direct_attributes));
        let [armor, toughness, resistance] =
            [Key::Armor, Key::Toughness, Key::Resistance].map(|key| {
                let mut native = Native::new(0.);
                for (i, slot) in EQUIPMENT_SLOTS[2..6].iter().copied().enumerate() {
                    stats.add_native_slot(&mut native, key, i);
                    if let Some(modifiers) = &direct[i] {
                        apply_direct_attributes(&mut native, key, modifiers, slot);
                    }
                }
                Attributes::default().value(key, &native)
            });
        stats.armor = armor as i32;
        stats.toughness = toughness as f32;
        stats.knockback_resistance = resistance as f32;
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
        if !amount.is_finite() || amount < 0. {
            return Err(invalid("invalid armor damage"));
        }
        let source = self.damage_type(registry, cause)?;
        let stats = self.stats(inventory, registry)?;
        if amount == 0. || source.immune(inventory) {
            return Ok(ArmorHit::default());
        }
        let outcome = Mitigation::new(
            tags::DamageTags::new(registry, cause),
            stats,
            inventory,
            effects,
        )
        .resolve(amount, 0.);
        effects.absorb(outcome.absorbed);
        self.apply_wear(inventory, registry, cause, outcome, |inventory, wear| {
            wear.apply(inventory, random, |_, _, _| Ok(None))
        })
    }

    pub(crate) fn apply_wear(
        &self,
        inventory: &mut Inventory,
        registry: &RegistrySnapshot,
        cause: &str,
        outcome: DamageOutcome,
        mut apply: impl FnMut(&mut Inventory, wear::Wear) -> io::Result<bool>,
    ) -> io::Result<ArmorHit> {
        let (id, source) = self.source(registry, cause)?;
        let (pieces, _) = self.equipped(inventory, registry)?;
        let mut hit = ArmorHit {
            damage: outcome.damage,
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
        if source.helmet {
            wear(3, outcome.helmet_wear)?;
        }
        if !source.bypass {
            for i in 0..4 {
                wear(i, outcome.armor_wear)?;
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

#[test]
fn mitigation_orders_cooldown_helmet_shield_breach_effects_and_absorption() {
    let hit = Mitigation {
        helmet: true,
        block_fraction: 0.5,
        armor: 20,
        toughness: 8.,
        breach: 4,
        resistance: 1,
        protection: 10,
        absorption: 1.,
    };
    let [hat, block, armor, resistance, magic, absorbed] = hit.modifiers(16.);
    assert_eq!((hat, block), (-4., -6.));
    let physical = 6. * (1. - 18.5 / 25. * 0.4);
    assert!((armor - (physical - 6.)).abs() < 1e-5);
    assert!((resistance + physical * 0.2).abs() < 1e-5);
    assert!((magic + physical * 0.8 * 0.4).abs() < 1e-5);
    assert_eq!(absorbed, -1.);
    let result = hit.resolve(20., 4.);
    assert_eq!(
        (result.last, result.helmet_wear, result.armor_wear),
        (10., 10., 6.)
    );
    assert!((result.damage - (physical * 0.8 * 0.6 - 1.)).abs() < 1e-5);
}

#[test]
fn dispenser_replacement_in_original_armor_slot_keeps_slot_specific_attributes() -> io::Result<()> {
    let mut registry = crate::registry::component_test_registry();
    registry.test_items(&[("minecraft:diamond_boots", 1, 429)]);
    registry.test_table(
        "minecraft:sound_event",
        &[
            "minecraft:item.armor.equip_generic",
            "minecraft:item.shears.snip",
        ],
    );
    let table = Armor {
        pieces: vec![Some(Piece {
            slot: 0,
            wear: true,
            armor_enchantable: true,
            durability: 429,
            resistant: 0,
            modifiers: Some([3., 2., 0.]),
        })],
    };
    let mut boots = Item::new("diamond_boots", 1)?;
    boots.insert_patch_component(
        Item::EQUIPPABLE,
        crate::nbt::Tag::Compound(
            [("slot", crate::nbt::Tag::String("feet".into()))]
                .into_iter()
                .collect(),
        ),
    );
    let mut inventory = std::array::from_fn(|_| None);
    inventory[39] = Some(boots);
    let (pieces, stats) = table.equipped(&inventory, &registry)?;
    assert_eq!(stats.armor, 0);
    assert!(pieces[3].is_some_and(|piece| piece.wear));
    inventory[36] = inventory[39].take();
    assert_eq!(table.stats(&inventory, &registry)?.armor, 3);
    Ok(())
}
