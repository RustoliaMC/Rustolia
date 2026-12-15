//! HorseInventoryMenu has two equipment slots even when BODY isn't
//! available. A chested llama supplies one column per point of strength.
use super::*;
use crate::mobs::{Horse, Kind};

impl Horse {
    pub(crate) fn can_carry_chest(kind: Kind) -> bool {
        kind.llama() || matches!(kind, Kind::Donkey | Kind::Mule)
    }

    pub(crate) fn accepts_armor(item: &Item) -> bool {
        matches!(
            item.id.as_str(),
            "minecraft:leather_horse_armor"
                | "minecraft:copper_horse_armor"
                | "minecraft:iron_horse_armor"
                | "minecraft:golden_horse_armor"
                | "minecraft:diamond_horse_armor"
                | "minecraft:netherite_horse_armor"
        )
    }

    pub(crate) fn chest_columns(&self, kind: Kind) -> u8 {
        if !self.chested || !Self::can_carry_chest(kind) {
            0
        } else if kind.llama() {
            self.strength.clamp(1, 5)
        } else {
            5
        }
    }

    pub(crate) fn accepts_nautilus_armor(item: &Item) -> bool {
        matches!(
            item.id.as_str(),
            "minecraft:copper_nautilus_armor"
                | "minecraft:iron_nautilus_armor"
                | "minecraft:golden_nautilus_armor"
                | "minecraft:diamond_nautilus_armor"
                | "minecraft:netherite_nautilus_armor"
        )
    }

    pub(crate) fn accepts_carpet(item: &Item) -> bool {
        // Exclude the uncoloured moss variants, which have no BODY equipment component.
        let Some(color) = item
            .id
            .strip_prefix("minecraft:")
            .and_then(|id| id.strip_suffix("_carpet"))
        else {
            return false;
        };
        matches!(
            color,
            "white"
                | "orange"
                | "magenta"
                | "light_blue"
                | "yellow"
                | "lime"
                | "pink"
                | "gray"
                | "light_gray"
                | "cyan"
                | "purple"
                | "blue"
                | "brown"
                | "green"
                | "red"
                | "black"
        )
    }

    pub(crate) fn valid_slots(kind: Kind, slots: &[Option<Item>]) -> bool {
        (kind.horse_family() || kind.nautilus() || kind == Kind::HappyGhast)
            && (slots.len() == 2
                || matches!(kind, Kind::Donkey | Kind::Mule) && slots.len() == 17
                || kind.llama() && matches!(slots.len(), 5 | 8 | 11 | 14 | 17))
            && (0..2).all(|i| {
                slots[i]
                    .as_ref()
                    .is_none_or(|item| item.count == 1 && Self::equippable(kind, i, item))
            })
    }

    pub(crate) fn harness(item: &Item) -> bool {
        let Some(dye) = item.id.strip_suffix("_harness") else {
            return false;
        };
        (0..16).any(|n| crate::mobs::wool_item(n).strip_suffix("_wool") == Some(dye))
    }

    pub(crate) fn equippable(kind: Kind, slot: usize, item: &Item) -> bool {
        match slot {
            0 => (kind.equine() || kind.nautilus()) && item.id == "minecraft:saddle",
            1 if kind == Kind::HappyGhast => Self::harness(item),
            1 if kind.nautilus() => Self::accepts_nautilus_armor(item),
            1 if kind.llama() => Self::accepts_carpet(item),
            1 => matches!(kind, Kind::Horse | Kind::ZombieHorse) && Self::accepts_armor(item),
            _ => false,
        }
    }
}

impl Menu {
    pub(crate) fn horse(id: u8, kind: Kind, slots: Vec<Option<Item>>) -> io::Result<Self> {
        if id == 0 || !Horse::valid_slots(kind, &slots) {
            return Err(invalid("invalid horse inventory"));
        }
        Ok(Self {
            id,
            horse: Some(kind),
            top: slots,
            ..Self::inventory()
        })
    }
}
