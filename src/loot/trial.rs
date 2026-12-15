//! VanillaChestLoot.spawnerLootTables. The trial spawner chooses the
//! table before resolving this reward with its own named random sequence.
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use std::io;
pub(crate) mod vault;

pub(crate) const SPAWNER_TABLES: [&str; 4] = [
    "minecraft:spawners/trial_chamber/key",
    "minecraft:spawners/trial_chamber/consumables",
    "minecraft:spawners/ominous/trial_chamber/key",
    "minecraft:spawners/ominous/trial_chamber/consumables",
];

fn stack(name: &str, count: i32) -> io::Result<Item> {
    Item::new(&format!("minecraft:{name}"), count as u8)
}

fn potion(registry: &RegistrySnapshot, item: &str, count: i32, potion: &str) -> io::Result<Item> {
    let mut stack = stack(item, count)?;
    stack.set_potion(potion, registry)?;
    Ok(stack)
}

pub(crate) fn spawner(
    key: &str,
    rng: &mut impl RandomSource,
    registry: &RegistrySnapshot,
) -> io::Result<Vec<Item>> {
    let item = match key {
        "minecraft:spawners/trial_chamber/key" => stack("trial_key", 1)?,
        "minecraft:spawners/ominous/trial_chamber/key" => stack("ominous_trial_key", 1)?,
        "minecraft:spawners/trial_chamber/consumables" => match rng.next_bounded(10) {
            0..=2 => stack("cooked_chicken", 1)?,
            3..=5 => stack("bread", rng.next_int_inclusive(1, 3))?,
            6..=7 => stack("baked_potato", rng.next_int_inclusive(1, 3))?,
            8 => potion(registry, "potion", 1, "regeneration")?,
            _ => potion(registry, "potion", 1, "swiftness")?,
        },
        "minecraft:spawners/ominous/trial_chamber/consumables" => match rng.next_bounded(10) {
            0..=2 => stack("cooked_beef", rng.next_int_inclusive(1, 2))?,
            3..=5 => stack("baked_potato", rng.next_int_inclusive(2, 4))?,
            6..=7 => stack("golden_carrot", rng.next_int_inclusive(1, 2))?,
            8 => potion(registry, "potion", 1, "regeneration")?,
            _ => potion(registry, "potion", 1, "strength")?,
        },
        _ => return Err(invalid("unsupported trial spawner reward")),
    };
    crate::menu::metadata(registry, &item)?;
    Ok(vec![item])
}

/// The caller supplies TrialSpawnerData's position-seeded random. An arrow
/// carrying POTION_CONTENTS is still an ordinary arrow in this particular
/// table. Stack counts become selection weights on the spawner.
pub(crate) fn ominous_items(
    rng: &mut impl RandomSource,
    registry: &RegistrySnapshot,
) -> io::Result<Vec<Item>> {
    let effect = [
        "wind_charged",
        "oozing",
        "weaving",
        "infested",
        "strength",
        "swiftness",
        "slow_falling",
    ][rng.next_bounded(7) as usize];
    let lingering = potion(registry, "lingering_potion", 1, effect)?;
    let projectile = match rng.next_bounded(5) {
        0 => stack("arrow", 1)?,
        1 => potion(registry, "arrow", 1, "poison")?,
        2 => potion(registry, "arrow", 1, "strong_slowness")?,
        3 => stack("fire_charge", rng.next_int_inclusive(1, 3))?,
        _ => stack("wind_charge", rng.next_int_inclusive(1, 3))?,
    };
    crate::menu::metadata(registry, &lingering)?;
    crate::menu::metadata(registry, &projectile)?;
    Ok(vec![lingering, projectile])
}
