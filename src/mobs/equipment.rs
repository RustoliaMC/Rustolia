//! Default humanoid equipment from Mob and Zombie.populateDefaultEquipmentSlots.
//! Slot order here follows EquipmentSlot.VALUES, not the population order.
use super::{Kind, Mob};
use crate::armor::ArmorStats;
use crate::enchantment_system::{
    Enchantable, EnchantmentRegistry,
    providers::{EnchantmentProvider, VanillaEnchantmentProviders},
};
use crate::entity_combat_vehicles::monster::skeleton::{AbstractSkeleton, HalloweenHead};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use std::io;

mod trial;

const SLOTS: [&str; 4] = ["feet", "legs", "chest", "head"];

// Species-specific gear still supplies slots that the plugin has never set.
// An explicit empty slot overrides that gear just like a nonempty stack.
pub(crate) type PluginEquipment = [Option<Option<Item>>; 6];
pub(super) const DROP_SLOTS: [&str; 8] = [
    "mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle",
];

#[derive(Clone, Debug, Default)]
pub(crate) struct DropChances([Option<Tag>; 8]);

impl DropChances {
    pub(super) fn probability(chance: &Tag) -> Option<f32> {
        let value = match *chance {
            Tag::Byte(n) => n.into(),
            Tag::Short(n) => n.into(),
            Tag::Int(n) => n as f32,
            Tag::Long(n) => n as f32,
            Tag::Float(bits) => f32::from_bits(bits),
            Tag::Double(bits) => f64::from_bits(bits) as f32,
            _ => return None,
        };
        (value.is_finite() && value >= 0.).then_some(value)
    }

    pub(super) fn load(tag: &Compound) -> io::Result<Option<Box<Self>>> {
        let Some(chances) = tag.get("drop_chances") else {
            return Ok(None);
        };
        let Tag::Compound(chances) = chances else {
            return Err(invalid("invalid equipment drop chances"));
        };
        let mut values = Self::default();
        for (name, chance) in chances.iter() {
            let Some(slot) = DROP_SLOTS.iter().position(|key| *name == *key) else {
                return Err(invalid("unknown equipment drop slot"));
            };
            if Self::probability(chance).is_none() {
                return Err(invalid("invalid equipment drop chance"));
            }
            values.0[slot] = Some(chance.clone());
        }
        Ok(Some(Box::new(values)))
    }

    pub(super) fn save(&self, tag: &mut Compound) {
        let mut slots = match tag.remove("drop_chances") {
            Some(Tag::Compound(slots)) => slots,
            _ => Compound::new(),
        };
        for (name, value) in DROP_SLOTS.into_iter().zip(&self.0) {
            if let Some(chance) = value {
                slots.insert(name, chance.clone());
            }
        }
        tag.insert("drop_chances", Tag::Compound(slots));
    }
}

const PIECES: [(&str, u16); 4] = [
    ("boots", 13),
    ("leggings", 15),
    ("chestplate", 16),
    ("helmet", 11),
];
// Mob.getEquipmentForSlot type order, ArmorMaterials base durability and defense.
const MATERIALS: [(&str, u16, [u8; 4]); 6] = [
    ("leather", 5, [1, 2, 3, 1]),
    ("copper", 11, [1, 3, 4, 2]),
    ("golden", 7, [1, 3, 5, 2]),
    ("chainmail", 15, [1, 4, 5, 2]),
    ("iron", 15, [2, 5, 6, 2]),
    ("diamond", 33, [3, 6, 8, 3]),
];
const WEAPONS: [(&str, f64); 5] = [
    ("minecraft:iron_sword", 5.),
    ("minecraft:iron_spear", 2.),
    ("minecraft:iron_shovel", 3.5),
    ("minecraft:trident", 8.),
    ("minecraft:fishing_rod", 0.),
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Gear {
    pieces: [Option<u8>; 4],
    helmet_wear: u16,
    preserved: u8,
    weapon: Option<u8>,
    trial: Option<trial::TrialGear>,
    pub left: bool,
    pub shell: bool,
    /// Slots with full component stacks in the equipment array.
    exact: u8,
    seasonal: bool,
    /// Zombie.canBreakDoors, rolled during zombie spawn finalization.
    pub break_doors: bool,
}

impl Kind {
    pub(crate) fn zombie(self) -> bool {
        matches!(
            self,
            Self::Zombie
                | Self::ZombieVillager
                | Self::Drowned
                | Self::Husk
                | Self::ZombifiedPiglin
        )
    }

    pub(crate) fn finalize_equipment(self) -> bool {
        self.rolls_gear()
            || matches!(
                self,
                Kind::WitherSkeleton | Kind::ZombifiedPiglin | Kind::Pillager
            )
    }

    pub(crate) fn rolls_gear(self) -> bool {
        matches!(
            self,
            Self::Zombie
                | Self::ZombieVillager
                | Self::Drowned
                | Self::Husk
                | Self::Skeleton
                | Self::Stray
                | Self::Bogged
                | Self::Parched
        )
    }
}

impl Mob {
    pub(crate) fn plugin_equipment_slot(&self, slot: usize) -> Option<&Option<Item>> {
        self.plugin_equipment.as_ref()?.get(slot)?.as_ref()
    }

    pub(crate) fn equipped_item(&self, slot: usize) -> Option<Item> {
        if let Some(item) = self.plugin_equipment_slot(slot) {
            return item.clone();
        }
        match slot {
            0 => self.hand_item(0).cloned().or_else(|| self.main_hand()),
            1 => self.hand_item(1).cloned().or_else(|| self.offhand()),
            5 if self.captain() => Some(Item::ominous_banner()),
            2..=5 => self.gear.piece(slot - 2),
            _ => None,
        }
    }

    // A plugin can replace (or explicitly clear) any generated slot.
    // Use the same item for damage, native attributes and loot predicates.
    pub(crate) fn armor_tiers(&self) -> [Option<u8>; 4] {
        if self.plugin_equipment.is_none() {
            return self.gear.tiers();
        }
        std::array::from_fn(|slot| {
            let Some(equipment) = self.plugin_equipment_slot(slot + 2) else {
                return self.gear.pieces[slot];
            };
            let item = equipment.as_ref()?;
            let (material, piece) = item.id.strip_prefix("minecraft:")?.rsplit_once('_')?;
            if piece != PIECES[slot].0 {
                return None;
            }
            match material {
                "netherite" => Some(6),
                "turtle" if slot == 3 => Some(7),
                _ => MATERIALS
                    .iter()
                    .position(|m| m.0 == material)
                    .map(|tier| tier as u8),
            }
        })
    }

    pub(crate) fn armor_stats(&self) -> ArmorStats {
        let mut result = ArmorStats::default();
        for (slot, tier) in self.armor_tiers().into_iter().enumerate() {
            let Some(tier) = tier else { continue };
            let (defense, toughness, resistance) = match tier {
                7 => (2, 0., 0.),                     // turtle shell
                6 => (MATERIALS[5].2[slot], 3., 0.1), // netherite
                _ => (
                    MATERIALS[tier as usize].2[slot],
                    if tier == 5 { 2. } else { 0. },
                    0.,
                ),
            };
            result.armor += i32::from(defense);
            result.toughness += toughness;
            result.knockback_resistance += resistance;
            result.modifiers[slot] = Some([
                f64::from(defense),
                f64::from(toughness),
                f64::from(resistance),
            ]);
        }
        result
    }

    pub(crate) fn arm_horseman(&mut self) {
        if self.kind == Kind::Skeleton {
            self.gear.pieces[3].get_or_insert(4);
        }
        self.damage_cooldown = 60;
    }

    pub(crate) fn jockey_spear(&mut self) {
        self.gear.weapon = Some(1);
        self.brain.jockey = None;
    }

    pub(crate) fn spawn_traits(&mut self, random: &mut impl RandomSource) {
        use crate::attributes::{Key, Modifier};
        if let Some(native) = self.native_attribute(Key::Follow) {
            self.attributes.add(
                Key::Follow,
                native.base,
                Modifier {
                    id: "minecraft:random_spawn_bonus".into(),
                    amount: random.triangle(0., 0.11485000000000001),
                    op: 1,
                },
            );
        }
        self.gear.left = random.next_float() < 0.05;
    }

    pub(crate) fn roll_gear(
        &mut self,
        random: &mut impl RandomSource,
        effective: f32,
        hard: bool,
        group: Option<bool>,
        defer_drowned_shell: bool,
    ) {
        if let Some(pillager) = &mut self.pillager {
            pillager.leader = random.next_float() < 0.06;
            self.spawn_traits(random);
            return;
        }
        let special = ((effective - 2.) / 2.).clamp(0., 1.);
        self.spawn_traits(random);
        if self.kind == Kind::WitherSkeleton {
            return;
        }
        let zombie = self.kind.zombie();
        if zombie {
            // Zombie.finalizeSpawn shares a single baby roll across a group.
            self.can_pick_up = random.next_float() < 0.55 * special;
            self.baby_zombie = group.unwrap_or_else(|| random.next_float() < 0.05);
            self.brain.jockey = if !self.baby_zombie {
                None
            } else if random.next_float() < 0.05 {
                Some(false)
            } else if random.next_float() < 0.05 {
                Some(true)
            } else {
                None
            };
            // Zombie.supportsBreakDoorGoal excludes drowned and piglins, but
            // the roll is still consumed to keep the random sequence intact.
            let door_roll = random.next_float() < special * 0.1;
            self.gear.break_doors =
                door_roll && !matches!(self.kind, Kind::Drowned | Kind::ZombifiedPiglin);
            if self.kind == Kind::Drowned {
                if f64::from(random.next_float()) > 0.9 {
                    self.gear.weapon = Some(if random.next_bounded(16) < 10 { 3 } else { 4 });
                }
                if !defer_drowned_shell {
                    self.gear.shell = random.next_float() < 0.03;
                }
                return;
            }
            if self.kind == Kind::ZombifiedPiglin {
                self.brain.piglin.spear = random.next_bounded(20) == 0;
                return;
            }
        }
        if random.next_float() < 0.15 * special {
            let mut tier = random.next_bounded(3) as u8;
            for _ in 0..3 {
                tier += u8::from(random.next_float() < 0.1087);
            }
            let stop = if hard { 0.1 } else { 0.25 };
            for slot in (0..4).rev() {
                if slot != 3 && random.next_float() < stop {
                    break;
                }
                self.gear.pieces[slot] = Some(tier);
            }
        }
        if zombie && random.next_float() < (if hard { 0.05 } else { 0.01 }) {
            self.gear.weapon = Some(random.next_bounded(6).min(2) as u8);
        }
    }
}

pub(crate) struct SpawnEnchanting {
    definitions: EnchantmentRegistry,
    provider: EnchantmentProvider,
}

impl SpawnEnchanting {
    pub(crate) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        let provider = VanillaEnchantmentProviders::bootstrap(&crate::components::NbtValues)?
            .into_iter()
            .find(|(name, _)| name == VanillaEnchantmentProviders::MOB_SPAWN_EQUIPMENT)
            .ok_or_else(|| invalid("missing mob equipment provider"))?
            .1;
        Ok(Self {
            definitions: registry.enchantment_definitions()?,
            provider,
        })
    }

    pub(crate) fn finish(
        &self,
        registry: &RegistrySnapshot,
        mob: &mut Mob,
        random: &mut impl RandomSource,
        special: f32,
        halloween: bool,
    ) {
        if mob.kind.rolls_gear() && !mob.trial_spawned {
            let tags = crate::components::predicates::RegistryContext {
                registry,
                brewing: None,
                prototypes: &|_| None,
            };
            for slot in [0, 2, 3, 4, 5] {
                let Some(mut item) = mob.equipped_item(slot) else {
                    continue;
                };
                let chance = if slot == 0 { 0.25 } else { 0.5 };
                if random.next_float() >= chance * special {
                    continue;
                }
                let enchantable = crate::item_behaviors_inventory::Items::by_name(&item.id)
                    .and_then(|i| i.component("enchantable"))
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                    .and_then(|v| Enchantable::from_json(&v).ok());
                if self
                    .provider
                    .apply(
                        &mut item,
                        Some(Default::default()),
                        enchantable,
                        random,
                        special,
                        &self.definitions,
                        &tags,
                    )
                    .is_ok_and(|levels| !levels.is_empty())
                {
                    mob.exact_gear(slot, item);
                }
            }
        }
        if mob.kind.skeleton_family() {
            mob.can_pick_up =
                AbstractSkeleton::can_pick_up_loot(false, special, || random.next_float());
        }
        if !mob.trial_spawned
            && (mob.kind.rolls_gear() || mob.kind == Kind::WitherSkeleton)
            && let Some(head) =
                AbstractSkeleton::halloween_head(mob.equipped_item(5).is_none(), halloween, || {
                    random.next_float()
                })
        {
            let id = match head {
                HalloweenHead::CarvedPumpkin => "minecraft:carved_pumpkin",
                HalloweenHead::JackOLantern => "minecraft:jack_o_lantern",
            };
            mob.exact_gear(5, Item::new(id, 1).expect("valid Halloween head"));
            mob.gear.seasonal = true;
        }
    }
}

impl Mob {
    fn exact_gear(&mut self, slot: usize, item: Item) {
        self.gear.exact |= 1 << slot;
        self.plugin_equipment.get_or_insert_with(Default::default)[slot] = Some(Some(item));
    }

    pub(super) fn helmet_blocks_sun(&mut self, random: &mut impl RandomSource) -> bool {
        let Some(slot) = self
            .plugin_equipment
            .as_mut()
            .and_then(|slots| slots[5].as_mut())
        else {
            return self.gear.block_sun(random);
        };
        let Some(helmet) = slot else { return false };
        if let Some(item) = crate::item_behaviors_inventory::Items::by_name(&helmet.id)
            && item.max_damage != 0
            && !helmet.unbreakable()
        {
            let wear = helmet.damage() + random.next_bounded(2) as u32;
            if wear >= u32::from(item.max_damage) {
                *slot = None;
                self.gear.pieces[3] = None;
                self.gear.helmet_wear = 0;
            } else {
                helmet.set_damage(wear).expect("bounded helmet damage");
            }
        }
        true
    }

    pub(crate) fn set_spawner_equipment(
        &mut self,
        slot: usize,
        item: Item,
        chance: Option<f32>,
    ) -> io::Result<()> {
        let chance = chance
            .or_else(|| self.drop_chance(slot))
            .or_else(|| match self.gear_chances() {
                Some(Tag::Compound(chances)) => chances
                    .get(DROP_SLOTS[slot])
                    .and_then(DropChances::probability),
                _ => None,
            })
            .unwrap_or(0.085);
        if !chance.is_finite() || chance < 0. {
            return Err(invalid("invalid spawner equipment drop chance"));
        }
        match slot {
            0..=5 => {
                if slot == 0 && self.kind.skeleton_family() {
                    self.reset_bow();
                }
                if slot == 5 {
                    self.gear.seasonal = false;
                }
                self.exact_gear(slot, item);
            }
            6 if self.kind == Kind::Wolf && item.id == "minecraft:wolf_armor" => {
                self.wolf.armor = Some(item);
            }
            6 if super::Horse::equippable(self.kind, 1, &item) => self.horse.armor = Some(item),
            7 if super::Horse::equippable(self.kind, 0, &item)
                || matches!(self.kind, Kind::Pig | Kind::Strider)
                    && item.id == "minecraft:saddle" =>
            {
                self.saddle = Some(item);
            }
            _ => return Ok(()),
        }
        self.drop_chances.get_or_insert_with(Default::default).0[slot] =
            Some(Tag::Float(chance.to_bits()));
        Ok(())
    }

    pub(crate) fn acquired_gear(&mut self, slot: usize, item: Item) {
        if slot == 5 {
            self.gear.seasonal = false;
        }
        if slot == 0 && self.kind.skeleton_family() {
            self.reset_bow();
        }
        self.gear.preserve(slot);
        if let Some(chances) = &mut self.drop_chances {
            chances.0[slot] = Some(Tag::Float(2f32.to_bits()));
        }
        self.exact_gear(slot, item);
        self.persistent = true;
    }

    pub(crate) fn replacement_drop(&self, slot: usize, roll: f32) -> bool {
        if let Some(chance) = self.drop_chance(slot) {
            return (roll - 0.1).max(0.) < chance;
        }
        if self.gear.preserved(slot) {
            return true;
        }
        if slot == 5 && self.gear.seasonal
            || self
                .gear
                .trial
                .is_some_and(|t| slot == 0 || slot >= 2 && t.armor(slot - 2))
        {
            return false;
        }
        slot == 1 && self.gear.shell || (roll - 0.1).max(0.) < 0.085
    }

    pub(super) fn gear_chances(&self) -> Option<Tag> {
        let mut chances = match self.gear.trial_chances() {
            Some(Tag::Compound(slots)) => slots,
            _ => Compound::new(),
        };
        for (slot, name) in super::saved::SLOTS.iter().enumerate() {
            if (self.gear.preserved(slot) || slot == 1 && self.gear.shell)
                && self.equipped_item(slot).is_some()
            {
                chances.insert(*name, Tag::Float(2f32.to_bits()));
            }
        }
        if self.gear.seasonal {
            chances.insert("head", Tag::Float(0));
        }
        (!chances.is_empty()).then_some(Tag::Compound(chances))
    }
}

impl Gear {
    pub(crate) fn preserve(&mut self, slot: usize) {
        self.preserved |= 1 << slot;
    }

    pub(super) fn preserved(self, slot: usize) -> bool {
        self.preserved & (1 << slot) != 0
    }

    pub(crate) fn wear_gold(&mut self, slot: usize) {
        self.pieces[slot] = Some(2);
    }
    pub(super) fn trident(self) -> bool {
        self.weapon == Some(3)
    }

    pub(crate) fn shell_item(self) -> Option<Item> {
        self.shell
            .then(|| Item::new("minecraft:nautilus_shell", 1).expect("shell"))
    }

    pub(super) fn weapon(self) -> Option<Item> {
        let (id, _) = WEAPONS[self.weapon? as usize];
        Some(Item::new(id, 1).expect("valid mob weapon"))
    }

    pub(super) fn damage_bonus(self) -> Option<f64> {
        if let Some(trial) = self.trial {
            return trial.damage_bonus();
        }
        Some(WEAPONS[self.weapon? as usize].1)
    }

    pub(crate) fn tiers(self) -> [Option<u8>; 4] {
        self.pieces
    }

    pub(super) fn leather_boots(self) -> bool {
        self.pieces[0] == Some(0)
    }
    pub(crate) fn helmet(self) -> bool {
        self.pieces[3].is_some()
    }

    // LivingEntity.hurtArmor and hurtHelmet are empty for these species.
    // Mob.burnUndead damages only the head slot, even on the tick it breaks.
    pub(super) fn block_sun(&mut self, random: &mut impl RandomSource) -> bool {
        let Some(tier) = self.pieces[3] else {
            return false;
        };
        self.helmet_wear += random.next_bounded(2) as u16;
        if self.helmet_wear >= durability(tier, 3) {
            self.pieces[3] = None;
            self.helmet_wear = 0;
        }
        true
    }

    pub(crate) fn piece(self, slot: usize) -> Option<Item> {
        let tier = self.pieces[slot]?;
        let mut item = Item::new(&identifier(tier, slot), 1).expect("valid armor");
        if let Some(trial) = self.trial {
            trial.decorate(&mut item, tier, slot);
        }
        if slot == 3 && self.helmet_wear > 0 {
            item.set_damage(self.helmet_wear.into())
                .expect("bounded helmet damage");
        }
        Some(item)
    }
}

fn identifier(tier: u8, slot: usize) -> String {
    format!(
        "minecraft:{}_{}",
        MATERIALS[tier as usize].0, PIECES[slot].0
    )
}
fn durability(tier: u8, slot: usize) -> u16 {
    MATERIALS[tier as usize].1 * PIECES[slot].1
}

impl Mob {
    pub(super) fn equipment(&self) -> Option<Tag> {
        let mut values = Compound::new();
        if let Some(item) = self.main_hand() {
            values.insert("mainhand", item.compound(None));
        }
        if let Some(item) = self.offhand() {
            values.insert("offhand", item.compound(None));
        }
        for (index, slot) in SLOTS.into_iter().enumerate() {
            if let Some(item) = self.gear.piece(index) {
                values.insert(slot, item.compound(None));
            }
        }
        if self.captain() {
            values.insert("head", Item::ominous_banner().compound(None));
        }
        for (slot, name) in super::saved::SLOTS.iter().enumerate() {
            if self.gear.preserved(slot) || self.gear.exact & (1 << slot) != 0 {
                if let Some(item) = self.equipped_item(slot) {
                    values.insert(*name, item.compound(None));
                } else {
                    values.remove(*name);
                }
            }
        }
        (!values.is_empty()).then_some(Tag::Compound(values))
    }

    pub(super) fn load_gear(&mut self, tag: &Compound) -> io::Result<()> {
        fn stack(tag: Option<&Tag>) -> io::Result<Option<Item>> {
            match tag {
                None => Ok(None),
                Some(Tag::Compound(item)) => Item::parse(item).map(Some),
                _ => Err(invalid("invalid equipment stack")),
            }
        }
        let empty = Compound::new();
        let slots = match tag.get("equipment") {
            Some(Tag::Compound(slots)) => slots,
            None => &empty,
            _ => return Err(invalid("invalid equipment")),
        };
        self.gear.shell = self.kind == Kind::Drowned
            && stack(slots.get("offhand"))?.is_some_and(|i| i.id == "minecraft:nautilus_shell");
        {
            let chances = match tag.get("drop_chances") {
                Some(Tag::Compound(values)) => values,
                None => &empty,
                _ => return Err(invalid("invalid equipment drop chances")),
            };
            for (slot, name) in super::saved::SLOTS.iter().enumerate() {
                let Some(item) = stack(slots.get(name))? else {
                    continue;
                };
                if slot >= 2 && item.count != 1 {
                    return Err(invalid("invalid armor count"));
                }
                if chances.get(name).and_then(DropChances::probability) == Some(2.)
                    && !(slot == 1 && self.gear.shell)
                {
                    self.gear.preserve(slot);
                    self.exact_gear(slot, item);
                } else if self.trial_spawned {
                    // The trial table reconstructs its own components below.
                    continue;
                } else if slot == 5
                    && matches!(
                        item.id.as_str(),
                        "minecraft:carved_pumpkin" | "minecraft:jack_o_lantern"
                    )
                {
                    self.gear.seasonal = true;
                    self.exact_gear(slot, item);
                } else if (slot <= 1
                    && self.kind.skeleton_family()
                    && item.id == "minecraft:bow"
                    && (slot == 1 || self.kind == Kind::WitherSkeleton || item.has_components()))
                    || item.components().get("minecraft:enchantments").is_some()
                {
                    self.exact_gear(slot, item);
                }
            }
        }
        let hand = stack(slots.get("mainhand"))?;
        if matches!(
            self.kind,
            Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched
        ) {
            // Older snapshots deliberately retain their empty hands.
            self.brain.bow.unarmed = hand.is_none();
        } else if let Some(item) = &hand {
            self.gear.weapon = WEAPONS[..if self.kind == Kind::Drowned {
                WEAPONS.len()
            } else {
                3
            }]
                .iter()
                .position(|&(id, _)| id == item.id)
                .map(|i| i as u8);
        }
        for (index, slot) in SLOTS.into_iter().enumerate() {
            if self.gear.preserved(index + 2) || index == 3 && self.gear.seasonal {
                continue;
            }
            if let Some(item) = stack(slots.get(slot))? {
                let Some(tier) =
                    (0..MATERIALS.len() as u8).find(|&tier| identifier(tier, index) == item.id)
                else {
                    self.exact_gear(index + 2, item);
                    continue;
                };
                if index == 3 {
                    let wear =
                        u16::try_from(item.damage()).map_err(|_| invalid("invalid helmet wear"))?;
                    if wear >= durability(tier, index) {
                        return Err(invalid("broken mob helmet"));
                    }
                    self.gear.helmet_wear = wear;
                }
                self.gear.pieces[index] = Some(tier);
            }
        }
        if self.trial_spawned
            && let Some(chances @ Tag::Compound(values)) = tag.get("drop_chances")
            && values.iter().any(|(_, v)| *v == Tag::Float(0))
            && let Some(weapon) = hand
        {
            // A zero chance can also belong to an ordinary item obtained
            // after spawning. Reconstruct the preset only when it fits.
            let mut trial = self.gear;
            if trial.load_trial(self.kind, &weapon, chances).is_ok() {
                self.gear = trial;
            }
        }
        // An item can have changed since the equipment preset was applied.
        // Retain the actual stack wherever the preset fails to reproduce it.
        let generated = self.equipment();
        let generated = match &generated {
            Some(Tag::Compound(slots)) => slots,
            _ => &empty,
        };
        for (slot, name) in super::saved::SLOTS.into_iter().enumerate() {
            if slots.get(name) != generated.get(name) {
                if let Some(item) = stack(slots.get(name))? {
                    self.exact_gear(slot, item);
                } else {
                    self.gear.exact |= 1 << slot;
                    self.plugin_equipment.get_or_insert_with(Default::default)[slot] = Some(None);
                }
            }
        }
        if tag.get("equipment") != self.equipment().as_ref() {
            return Err(invalid("unsupported mob equipment"));
        }
        Ok(())
    }

    pub(crate) fn drop_chance(&self, slot: usize) -> Option<f32> {
        DropChances::probability(self.drop_chances.as_ref()?.0[slot].as_ref()?)
    }

    pub(super) fn drop_custom_equipment(
        &self,
        rng: &mut impl RandomSource,
        credit: super::LootCredit,
        blocked: u8,
        drops: &mut Vec<Item>,
    ) -> io::Result<u8> {
        let Some(chances) = self.drop_chances.as_ref() else {
            return Ok(0);
        };
        let mut dropped = 0;
        for (slot, chance) in chances.0.iter().enumerate() {
            let Some(chance) = chance.as_ref().and_then(DropChances::probability) else {
                continue;
            };
            let preserved = chance > 1.;
            if blocked & (1 << slot) != 0 || chance == 0. || !(credit.player_kill || preserved) {
                continue;
            }
            let stack = match slot {
                0 if self.kind == Kind::Dolphin && self.plugin_equipment_slot(0).is_none() => {
                    self.mouth.as_deref().cloned()
                }
                6 => self
                    .wolf
                    .armor
                    .as_ref()
                    .or(self.horse.armor.as_ref())
                    .cloned()
                    .or_else(|| self.sulfur_body_item().cloned()),
                7 => self.saddle.clone(),
                _ => self.equipped_item(slot),
            };
            let Some(mut item) = stack else {
                continue;
            };
            if item.enchantment("minecraft:vanishing_curse") != 0
                || (!preserved && rng.next_float() >= chance + f32::from(credit.looting) * 0.01)
            {
                continue;
            }
            let default = crate::item_behaviors_inventory::Items::by_name(&item.id)
                .map_or(0, |definition| u32::from(definition.max_damage));
            let max = item.durability(default) as i32;
            if !preserved && !item.unbreakable() && max > 0 {
                let inner = rng.next_bounded((max - 3).max(1));
                item.set_damage((max - rng.next_bounded(1 + inner)) as u32)?;
            }
            drops.push(item);
            dropped |= 1 << slot;
        }
        Ok(dropped)
    }

    pub(super) fn drop_overrides(
        &self,
        rng: &mut impl RandomSource,
        credit: super::LootCredit,
        blocked: u8,
        drops: &mut Vec<Item>,
    ) -> u8 {
        let mut dropped = 0;
        if let Some(equipment) = self.plugin_equipment.as_deref() {
            for (slot, entry) in equipment.iter().enumerate() {
                if let Some(Some(item)) = entry
                    && blocked & (1 << slot) == 0
                    && self.drop_chance(slot).is_none()
                    && !(slot == 5 && self.gear.seasonal)
                    && item.enchantment("minecraft:vanishing_curse") == 0
                    && (self.gear.preserved(slot)
                        || credit.player_kill && rng.next_float() < credit.equipment_chance())
                {
                    drops.push(item.clone());
                    dropped |= 1 << slot;
                }
            }
        }
        dropped
    }

    pub(super) fn gear_loot(
        &self,
        rng: &mut impl RandomSource,
        credit: super::LootCredit,
        drops: &mut Vec<Item>,
    ) -> io::Result<i32> {
        let mut roll = |mut item: Item, max: i32, locked: bool| -> io::Result<()> {
            if locked {
                // Zero chance omits the drop RNG even with Looting. Mob
                // still receives the occupied-slot experience bonus.
                return Ok(());
            }
            if rng.next_float() < credit.equipment_chance() {
                let upper = rng.next_bounded(max - 3);
                item.set_damage((max - rng.next_bounded(1 + upper)) as u32)?;
                drops.push(item);
            }
            Ok(())
        };
        if self.drop_chance(0).is_none()
            && self.plugin_equipment_slot(0).is_none()
            && let Some(item) = self.main_hand()
        {
            let nether_weapon = match item.id.as_str() {
                "minecraft:crossbow" => Some(465),
                "minecraft:golden_axe" | "minecraft:golden_spear" | "minecraft:golden_sword" => {
                    Some(32)
                }
                _ => None,
            };
            roll(
                item,
                if let Some(max) = nether_weapon {
                    max
                } else if self.armed_archer() {
                    384
                } else if self.gear.weapon == Some(4) {
                    64
                } else {
                    250
                },
                self.gear.trial.is_some(),
            )?;
        }
        for (slot, tier) in self.gear.pieces.into_iter().enumerate() {
            if self.drop_chance(slot + 2).is_none()
                && self.plugin_equipment_slot(slot + 2).is_none()
                && let Some(tier) = tier
            {
                roll(
                    self.gear.piece(slot).expect("occupied armor slot"),
                    i32::from(durability(tier, slot)),
                    self.gear.trial.is_some_and(|trial| trial.armor(slot)),
                )?;
            }
        }
        Ok(self.gear_experience(rng))
    }

    pub(super) fn gear_experience(&self, rng: &mut impl RandomSource) -> i32 {
        let pieces = self
            .gear
            .pieces
            .iter()
            .enumerate()
            .filter(|(i, piece)| piece.is_some() && !self.gear.preserved(i + 2))
            .count()
            + usize::from(!self.gear.preserved(0) && self.main_hand().is_some())
            + self
                .protectors
                .as_ref()
                .map_or(0, |hands| hands.iter().flatten().count());
        (0..pieces).map(|_| 1 + rng.next_bounded(3)).sum()
    }
}

#[test]
fn spawn_equipment_scales_with_difficulty_and_round_trips() -> io::Result<()> {
    use crate::random::LegacyRandomSource;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let enchanting = SpawnEnchanting::load(&registry)?;
    for kind in [Kind::Zombie, Kind::Skeleton] {
        let mut found = [false; 3];
        for seed in 0..2048 {
            let mut random = LegacyRandomSource::new(seed);
            let mut mob = Mob::new(1, kind, Default::default(), false)?;
            mob.roll_gear(&mut random, 4., true, Some(false), false);
            enchanting.finish(&registry, &mut mob, &mut random, 1., false);
            let enchanted = |i| {
                mob.equipped_item(i)
                    .is_some_and(|item| item.components().get("minecraft:enchantments").is_some())
            };
            let flags = [mob.can_pick_up, enchanted(0), (2..6).any(enchanted)];
            if (0..3).any(|i| flags[i] && !found[i]) {
                let saved = Mob::load(2, &mob.save())?;
                assert_eq!(saved.can_pick_up, mob.can_pick_up);
                assert_ne!(mob.follow_range(), kind.follow_range());
                assert_eq!(saved.follow_range(), mob.follow_range());
                for slot in 0..6 {
                    assert_eq!(saved.equipped_item(slot), mob.equipped_item(slot));
                }
                for i in 0..3 {
                    found[i] |= flags[i];
                }
            }
            if found == [true; 3] {
                break;
            }
        }
        assert_eq!(found, [true; 3], "{kind:?}");
        let mut easy = Mob::new(1, kind, Default::default(), false)?;
        let mut rng = LegacyRandomSource::new(11);
        easy.roll_gear(&mut rng, 1., false, Some(false), false);
        enchanting.finish(&registry, &mut easy, &mut rng, 0., false);
        assert!(!easy.can_pick_up && easy.plugin_equipment.is_none());
    }
    Ok(())
}

#[test]
fn halloween_heads_have_zero_drop_chance_and_never_replace_armor() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let enchanting = SpawnEnchanting::load(&registry)?;
    let mut rng = crate::random::LegacyRandomSource::new(51);
    let mut seen = [false; 2];
    for _ in 0..512 {
        let mut mob = Mob::new(1, Kind::Zombie, Default::default(), false)?;
        enchanting.finish(&registry, &mut mob, &mut rng, 0., true);
        if let Some(head) = mob.equipped_item(5) {
            seen[match head.id.as_str() {
                "minecraft:carved_pumpkin" => 0,
                "minecraft:jack_o_lantern" => 1,
                _ => unreachable!(),
            }] = true;
            let loaded = Mob::load(2, &mob.save())?;
            assert_eq!(loaded.equipped_item(5), Some(head));
            assert!(!loaded.replacement_drop(5, 0.));
            let mut drops = Vec::new();
            loaded.drop_overrides(
                &mut rng,
                super::LootCredit {
                    player_kill: true,
                    looting: 255,
                    lightning: false,
                },
                0,
                &mut drops,
            );
            assert!(drops.is_empty());
        }
        if seen == [true; 2] {
            break;
        }
    }
    assert_eq!(seen, [true; 2]);
    let mut armored = Mob::new(1, Kind::Skeleton, Default::default(), false)?;
    armored.arm_horseman();
    let helmet = armored.equipped_item(5);
    for _ in 0..64 {
        enchanting.finish(&registry, &mut armored, &mut rng, 0., true);
    }
    assert_eq!(armored.equipped_item(5), helmet);
    Ok(())
}

#[test]
fn picked_up_hands_and_trial_armor_round_trip_without_duplicate_drops() -> io::Result<()> {
    let mut zombie = Mob::new(1, Kind::Zombie, Default::default(), false)?;
    let totem = Item::new("totem_of_undying", 1)?;
    zombie.acquired_gear(0, totem.clone());
    let mut restored = Mob::load(2, &zombie.save())?;
    assert_eq!(restored.hand_item(0), Some(&totem));
    restored.consume_protector(0);
    assert!(Mob::load(3, &restored.save())?.equipped_item(0).is_none());

    for seed in 0..16 {
        let mut trial = Mob::new(4, Kind::Zombie, Default::default(), true)?;
        trial.from_spawner = true;
        trial.trial_spawned = true;
        trial
            .gear
            .roll_trial(&mut crate::random::LegacyRandomSource::new(seed), false);
        for (slot, name) in [(5, "netherite_helmet"), (0, "netherite_sword")] {
            trial.acquired_gear(slot, Item::new(name, 1)?);
            let restored = Mob::load(5, &trial.save())?;
            assert_eq!(trial.gear_chances(), restored.gear_chances());
            assert!(restored.replacement_drop(slot, 0.99));
            for i in 0..6 {
                assert_eq!(trial.equipped_item(i), restored.equipped_item(i));
            }
        }
    }
    Ok(())
}

#[test]
fn wither_skeleton_drop_probabilities_round_trip_and_control_live_loot() -> io::Result<()> {
    let original = Mob::new(1, Kind::WitherSkeleton, Default::default(), false)?;
    let mut fields = original.save();
    let mut random = crate::random::XoroshiroRandomSource::new(517);
    for (chance, player, drops) in [
        (0.0f32, true, false),
        (0.25, false, false),
        (1.0, true, true),
        (1.0, false, false),
        (1.25, false, true),
    ] {
        let chances = Tag::Compound(
            [
                ("mainhand", Tag::Float(chance.to_bits())),
                ("offhand", Tag::Float(0.25f32.to_bits())),
            ]
            .into_iter()
            .collect(),
        );
        fields.insert("drop_chances", chances.clone());
        let restored = Mob::load(2, &fields)?;
        assert_eq!(restored.uuid, original.uuid);
        assert_eq!(restored.save().get("drop_chances"), Some(&chances));
        let (items, _) = restored.death_drops(
            &mut random,
            super::LootCredit {
                player_kill: player,
                looting: 3,
                ..Default::default()
            },
            Some(Vec::new()),
        )?;
        assert_eq!(items.len(), usize::from(drops));
        if let Some(sword) = items.first() {
            assert_eq!(sword.id, "minecraft:stone_sword");
            assert_eq!(sword.damage() == 0, chance > 1.);
        }
    }
    let fractional = Tag::Compound(
        [
            ("mainhand", Tag::Double(0.25f64.to_bits())),
            ("offhand", Tag::Float(0.25f32.to_bits())),
        ]
        .into_iter()
        .collect(),
    );
    fields.insert("drop_chances", fractional.clone());
    let restored = Mob::load(2, &fields)?;
    assert_eq!(restored.save().get("drop_chances"), Some(&fractional));
    let mut dropped = 0;
    for _ in 0..128 {
        let (items, _) = restored.death_drops(
            &mut random,
            super::LootCredit {
                player_kill: true,
                ..Default::default()
            },
            Some(Vec::new()),
        )?;
        dropped += items.len();
    }
    assert!((16..=48).contains(&dropped));

    let mut restored = Mob::load(2, &fields)?;
    restored.acquired_gear(0, Item::new("minecraft:diamond_sword", 1)?);
    let checkpoint = restored.save();
    let restored = Mob::load(3, &checkpoint)?;
    assert_eq!(restored.drop_chance(0), Some(2.));
    assert_eq!(restored.drop_chance(1), Some(0.25));
    assert_eq!(
        restored.equipped_item(0).unwrap().id,
        "minecraft:diamond_sword"
    );
    Ok(())
}
