//! Generated chest loot. All supported entries have zero quality and
//! every pool has zero bonus rolls.
mod city;
#[cfg(test)]
mod comparisons;
mod dungeon;
mod shuffle;
mod stronghold;
mod templates;
pub(super) use templates::stew_effect;

pub(crate) use city::{city_items, city_with_random};
pub(crate) use dungeon::{dungeon, dungeon_items, dungeon_with_random};
pub(crate) use stronghold::{stronghold_items, stronghold_with_random};
pub(crate) use templates::{MapLoot, MapReward, Template, TemplateEnchantments, camp_names};

use crate::chunk::CHEST_SLOTS;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::{LegacyRandomSource, RandomSource};
use std::io;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum ChestTable {
    Buried,
    Dungeon,
    EndCity,
    StrongholdCorridor,
    StrongholdCrossing,
    StrongholdLibrary,
    JungleDispenser,
    Template(templates::Template),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ChestRoll<T = ChestTable> {
    pub table: T,
    pub seed: i64,
}

impl ChestRoll<String> {
    // Keep the registry key until the world has checked for a data pack override.
    pub(crate) fn builtin(&self) -> Option<ChestRoll> {
        ChestTable::all()
            .find(|table| table.key() == self.table)
            .map(|table| ChestRoll {
                table,
                seed: self.seed,
            })
    }
}

#[test]
fn container_roll_keeps_the_seed_and_does_not_alias_custom_namespaces() {
    let mut roll = ChestRoll {
        table: ChestTable::Buried.key().to_owned(),
        seed: -92,
    };
    assert_eq!(
        roll.builtin(),
        Some(ChestRoll {
            table: ChestTable::Buried,
            seed: -92
        })
    );
    roll.table = "custom:chests/buried_treasure".into();
    assert_eq!(roll.builtin(), None);
}

impl ChestTable {
    pub(crate) fn all() -> impl Iterator<Item = Self> {
        [
            Self::Buried,
            Self::Dungeon,
            Self::EndCity,
            Self::StrongholdCorridor,
            Self::StrongholdCrossing,
            Self::StrongholdLibrary,
            Self::JungleDispenser,
        ]
        .into_iter()
        .chain(templates::Template::all().map(Self::Template))
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Buried => "minecraft:chests/buried_treasure",
            Self::Dungeon => "minecraft:chests/simple_dungeon",
            Self::EndCity => "minecraft:chests/end_city_treasure",
            Self::StrongholdCorridor => "minecraft:chests/stronghold_corridor",
            Self::StrongholdCrossing => "minecraft:chests/stronghold_crossing",
            Self::StrongholdLibrary => "minecraft:chests/stronghold_library",
            Self::JungleDispenser => "minecraft:chests/jungle_temple_dispenser",
            Self::Template(table) => table.key(),
        }
    }
}

pub(crate) use shuffle::fill as fill_datapack_slots;

/// VanillaChestLoot.JUNGLE_TEMPLE_DISPENSER. The pool's sole item has
/// weight 30, so LootPool skips the selection draw on both possible rolls.
pub(crate) fn jungle_dispenser(random: &mut impl RandomSource) -> io::Result<Vec<Option<Item>>> {
    let items = jungle_dispenser_items(random)?;
    shuffle::fill(
        random,
        items,
        crate::chunk::StorageGrid::DISPENSER.capacity(),
    )
}

pub(crate) fn jungle_dispenser_items(random: &mut impl RandomSource) -> io::Result<Vec<Item>> {
    let mut items = Vec::with_capacity(2);
    for _ in 0..random.next_int_inclusive(1, 2) {
        items.push(Item::new("arrow", random.next_int_inclusive(2, 7) as u8)?);
    }
    Ok(items)
}

pub(crate) fn buried(seed: i64) -> io::Result<Vec<Option<Item>>> {
    if seed == 0 {
        return Err(invalid(
            "unseeded buried treasure requires the world's random sequence",
        ));
    }
    buried_with_random(&mut LegacyRandomSource::new(seed))
}

/// LootTable.fill uses the same stream for every pool and the slot shuffle.
/// A chest without an explicit seed uses the world's named sequence.
pub(crate) fn buried_with_random(random: &mut impl RandomSource) -> io::Result<Vec<Option<Item>>> {
    let items = buried_items(random)?;
    shuffle::fill(random, items, CHEST_SLOTS)
}

pub(crate) fn buried_items(random: &mut impl RandomSource) -> io::Result<Vec<Item>> {
    let mut items = Vec::with_capacity(18);
    // LootPool.addRandomItem skips the selection draw for a single entry.
    items.push(Item::new("heart_of_the_sea", 1)?);
    for _ in 0..random.next_int_inclusive(5, 8) {
        let (id, max) = match random.next_bounded(35) {
            0..20 => ("iron_ingot", 4),
            20..30 => ("gold_ingot", 4),
            _ => ("tnt", 2),
        };
        items.push(Item::new(id, random.next_int_inclusive(1, max) as u8)?);
    }
    for _ in 0..random.next_int_inclusive(1, 3) {
        // Equal weights still use the original bound, not nextInt(3).
        let (id, min, max) = match random.next_bounded(15) {
            0..5 => ("emerald", 4, 8),
            5..10 => ("diamond", 1, 2),
            _ => ("prismarine_crystals", 1, 5),
        };
        items.push(Item::new(id, random.next_int_inclusive(min, max) as u8)?);
    }
    if random.next_int_inclusive(0, 1) == 1 {
        let id = match random.next_bounded(3) {
            0 => "leather_chestplate",
            1 => "iron_sword",
            _ => "iron_spear",
        };
        items.push(Item::new(id, 1)?);
    }
    for _ in 0..2 {
        let id = if random.next_bounded(2) == 0 {
            "cooked_cod"
        } else {
            "cooked_salmon"
        };
        items.push(Item::new(id, random.next_int_inclusive(2, 4) as u8)?);
    }
    for _ in 0..random.next_int_inclusive(0, 2) {
        items.push(water_breathing()?);
    }
    let armor = match random.next_bounded(185) {
        0..148 => None,
        148..168 => Some("copper_nautilus_armor"),
        168..178 => Some("iron_nautilus_armor"),
        178..183 => Some("golden_nautilus_armor"),
        _ => Some("diamond_nautilus_armor"),
    };
    if let Some(id) = armor {
        items.push(Item::new(id, 1)?);
    }
    Ok(items)
}

/// SetPotionFunction is the table's only component patch. Use the same
/// persistent stack decoder and component checks as stored inventories.
fn water_breathing() -> io::Result<Item> {
    let mut contents = Compound::new();
    contents.insert("potion", Tag::String("minecraft:water_breathing".into()));
    let mut components = Compound::new();
    components.insert(crate::brewing::CONTENTS, Tag::Compound(contents));
    let mut fields = Compound::new();
    fields.insert("id", Tag::String("minecraft:potion".into()));
    fields.insert("components", Tag::Compound(components));
    let potion = Item::parse(&fields)?;
    if !crate::menu::supported(&potion) {
        return Err(invalid("unsupported buried treasure potion"));
    }
    Ok(potion)
}
