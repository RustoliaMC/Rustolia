//! Default humanoid equipment from Mob and Zombie.populateDefaultEquipmentSlots.
//! Slot order here follows EquipmentSlot.VALUES, not the population order.
use super::{Kind, Mob};
use crate::armor::ArmorStats;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use std::io;

mod trial;

const SLOTS: [&str; 4] = ["feet", "legs", "chest", "head"];

// Species-specific gear still supplies slots that the plugin has never set.
// An explicit empty slot overrides that gear just like a nonempty stack.
pub(crate) type PluginEquipment = [Option<Option<Item>>; 6];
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
    /// Mob.canPickUpLoot, rolled during zombie spawn finalization.
    pub pick_up_loot: bool,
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
        self.rolls_gear() || matches!(self, Kind::ZombifiedPiglin | Kind::Pillager)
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

    pub(crate) fn roll_gear(
        &mut self,
        random: &mut impl RandomSource,
        effective: f32,
        hard: bool,
        group: Option<bool>,
    ) {
        if let Some(pillager) = &mut self.pillager {
            pillager.leader = random.next_float() < 0.06;
            let _ = random.triangle(0., 0.11485000000000001);
            self.gear.left = random.next_float() < 0.05;
            return;
        }
        let special = ((effective - 2.) / 2.).clamp(0., 1.);
        let _ = random.triangle(0., 0.11485000000000001);
        self.gear.left = random.next_float() < 0.05;
        let zombie = self.kind.zombie();
        if zombie {
            // Zombie.finalizeSpawn shares a single baby roll across a group.
            self.gear.pick_up_loot = random.next_float() < 0.55 * special;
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
                self.gear.shell = random.next_float() < 0.03;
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

    pub(super) fn shell_chances(self) -> Option<Tag> {
        self.shell.then(|| {
            let mut chances = Compound::new();
            chances.insert("offhand", Tag::Float(2f32.to_bits()));
            Tag::Compound(chances)
        })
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
    pub(super) fn insulated(self) -> bool {
        self.pieces.contains(&Some(0))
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
            if self.gear.preserved(slot) {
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
        self.gear.shell = self.kind == Kind::Drowned && slots.get("offhand").is_some();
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
            if let Some(item) = stack(slots.get(slot))? {
                let tier = (0..MATERIALS.len() as u8)
                    .find(|&tier| identifier(tier, index) == item.id)
                    .ok_or_else(|| invalid("unsupported armor type"))?;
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
            && let Some(chances) = tag.get("drop_chances")
            && let Some(weapon) = hand
        {
            self.gear.load_trial(self.kind, &weapon, chances)?;
        }
        // Reject noncanonical counts, components, unknown slots and item variants.
        if tag.get("drop_chances")
            != self
                .gear
                .trial_chances()
                .or_else(|| self.gear.shell_chances())
                .as_ref()
            || tag.get("equipment") != self.equipment().as_ref()
        {
            return Err(invalid("unsupported mob equipment"));
        }
        Ok(())
    }

    pub(super) fn drop_overrides(
        &self,
        rng: &mut impl RandomSource,
        credit: super::LootCredit,
        drops: &mut Vec<Item>,
    ) {
        if let Some(equipment) = self.plugin_equipment.as_deref() {
            for (slot, entry) in equipment.iter().enumerate() {
                if let Some(Some(item)) = entry
                    && item.enchantment("minecraft:vanishing_curse") == 0
                    && (self.gear.preserved(slot)
                        || credit.player_kill && rng.next_float() < credit.equipment_chance())
                {
                    drops.push(item.clone());
                }
            }
        }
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
        if self.plugin_equipment_slot(0).is_none()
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
            if self.plugin_equipment_slot(slot + 2).is_none()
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
