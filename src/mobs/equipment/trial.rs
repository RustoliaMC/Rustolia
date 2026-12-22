//! EquipmentUser.equip fills a subset of slots from the named trial table.
//! Keep untouched slots (including any existing leggings and boots) and
//! give a zero drop chance only to the slots that table actually filled.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hand {
    Sword,
    Sharpness,
    Knockback,
    Diamond,
    Bow,
    Power,
    Punch,
}

impl Hand {
    const RANGED: [Self; 3] = [Self::Bow, Self::Power, Self::Punch];
    const MELEE: [Self; 4] = [Self::Sword, Self::Sharpness, Self::Knockback, Self::Diamond];

    fn item(self) -> Item {
        let id = match self {
            Self::Bow | Self::Power | Self::Punch => "minecraft:bow",
            Self::Diamond => "minecraft:diamond_sword",
            _ => "minecraft:iron_sword",
        };
        let mut item = Item::new(id, 1).expect("valid trial equipment");
        let key = match self {
            Self::Power => "minecraft:power",
            Self::Punch => "minecraft:punch",
            Self::Sharpness => "minecraft:sharpness",
            Self::Knockback => "minecraft:knockback",
            _ => return item,
        };
        item.set_exact_levels(
            "minecraft:enchantments",
            [(key, Tag::Int(1))].into_iter().collect(),
        );
        item
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TrialGear {
    hand: Hand,
    armor: u8,
}

impl TrialGear {
    pub(super) fn armor(self, slot: usize) -> bool {
        self.armor & (1 << slot) != 0
    }

    pub(super) fn damage_bonus(self) -> Option<f64> {
        match self.hand {
            Hand::Bow | Hand::Power | Hand::Punch => None,
            Hand::Diamond | Hand::Sharpness => Some(6.),
            Hand::Sword | Hand::Knockback => Some(5.),
        }
    }

    pub(super) fn decorate(self, item: &mut Item, tier: u8, slot: usize) {
        if !self.armor(slot) {
            return;
        }
        let pattern = if tier == 3 {
            "minecraft:bolt"
        } else {
            "minecraft:flow"
        };
        item.set_exact_levels(
            "minecraft:trim",
            [
                ("material", Tag::String("minecraft:copper".into())),
                ("pattern", Tag::String(pattern.into())),
            ]
            .into_iter()
            .collect(),
        );
        item.set_exact_levels(
            "minecraft:enchantments",
            [
                ("minecraft:fire_protection", Tag::Int(4)),
                ("minecraft:projectile_protection", Tag::Int(4)),
                ("minecraft:protection", Tag::Int(4)),
            ]
            .into_iter()
            .collect(),
        );
    }
}

impl Gear {
    pub(crate) fn trial_knockback(self) -> bool {
        self.trial.is_some_and(|g| g.hand == Hand::Knockback)
    }

    pub(crate) fn roll_trial(&mut self, rng: &mut impl RandomSource, ranged: bool) {
        // Nested loot pools share the caller's RNG. An unweighted
        // single-entry pool (including the reference) makes no choice.
        let tier = match rng.next_bounded(7) {
            0..=3 => 3,
            4 | 5 => 4,
            _ => 5,
        };
        let mut armor = 0;
        for slot in [3, 2] {
            if rng.next_float() < 0.5 {
                armor |= 1 << slot;
                self.pieces[slot] = Some(tier);
                if slot == 3 {
                    self.helmet_wear = 0;
                }
            }
        }
        let hand = if ranged {
            match rng.next_bounded(4) {
                0 | 1 => Hand::Bow,
                2 => Hand::Power,
                _ => Hand::Punch,
            }
        } else {
            match rng.next_bounded(7) {
                0..=3 => Hand::Sword,
                4 => Hand::Sharpness,
                5 => Hand::Knockback,
                _ => Hand::Diamond,
            }
        };
        self.weapon = None;
        self.trial = Some(TrialGear { hand, armor });
    }

    pub(in crate::mobs) fn trial_item(self) -> Option<Item> {
        self.trial.map(|equipment| equipment.hand.item())
    }

    pub(in crate::mobs) fn trial_chances(self) -> Option<Tag> {
        let trial = self.trial?;
        let mut values = Compound::new();
        values.insert("mainhand", Tag::Float(0));
        for slot in [2, 3] {
            if trial.armor(slot) {
                values.insert(SLOTS[slot], Tag::Float(0));
            }
        }
        Some(Tag::Compound(values))
    }

    pub(super) fn load_trial(&mut self, kind: Kind, hand: &Item, tag: &Tag) -> io::Result<()> {
        let Tag::Compound(chances) = tag else {
            return Err(invalid("invalid trial equipment drops"));
        };
        let weapons: &[Hand] = match kind {
            Kind::Zombie | Kind::Husk => &Hand::MELEE,
            Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched => &Hand::RANGED,
            _ => return Err(invalid("unsupported trial equipment")),
        };
        // A pickup supersedes the table's hand. Retain the trial armor
        // without reapplying any displaced weapon enchantments.
        let hand = if self.preserved(0) {
            weapons[0]
        } else {
            weapons
                .iter()
                .copied()
                .find(|v| &v.item() == hand)
                .ok_or_else(|| invalid("unsupported trial weapon"))?
        };
        let mut tier = None;
        let mut armor = 0;
        for slot in [2, 3] {
            if chances.get(SLOTS[slot]) == Some(&Tag::Float(0)) {
                armor |= 1 << slot;
                match self.pieces[slot] {
                    // A worn-out helmet leaves a zero slot drop chance.
                    None if slot == 3 => {}
                    Some(t @ 3..=5) if tier.is_none() || tier == Some(t) => tier = Some(t),
                    _ => return Err(invalid("invalid trial equipment tier")),
                }
            }
        }
        self.weapon = None;
        self.trial = Some(TrialGear { hand, armor });
        Ok(())
    }
}

impl Mob {
    pub(in crate::mobs) fn after_armor_protection(
        &self,
        registry: &crate::registry::RegistrySnapshot,
        cause: &str,
        damage: f32,
    ) -> f32 {
        let tags = crate::armor::tags::DamageTags::new(registry, cause);

        if damage <= 0. || tags.bypasses_protection() {
            return damage;
        }
        let modifiers = [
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
        ];
        let body = self.wolf.armor.as_ref().or(self.horse.armor.as_ref());
        let points: i32 = (2..=5)
            .filter_map(|slot| self.equipped_item(slot))
            .chain(body.cloned())
            .map(|item| {
                i32::from(item.enchantment("minecraft:protection"))
                    + modifiers
                        .iter()
                        .filter(|(applies, _, _)| *applies)
                        .map(|(_, name, weight)| weight * i32::from(item.enchantment(name)))
                        .sum::<i32>()
            })
            .sum();
        damage * (1. - points.clamp(0, 20) as f32 / 25.)
    }
}
