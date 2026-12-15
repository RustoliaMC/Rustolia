//! VanillaFishingLoot, including the two conditional entries. NestedLootTable
//! runs its pool against the parent's context and random source. XP is drawn
//! independently by FishingHook.retrieve after creation of the caught item.
use crate::enchanting::LootEnchanting;
use crate::menu::metadata;
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use std::io;

pub(crate) struct Context<'a> {
    pub registry: &'a RegistrySnapshot,
    pub enchanting: &'a LootEnchanting,
    pub open_water: bool,
    pub jungle: bool,
    /// Luck of the Sea at cast plus the player's current luck attribute.
    pub luck: f32,
}

pub(crate) fn roll(random: &mut impl RandomSource, context: Context<'_>) -> io::Result<Vec<Item>> {
    if !context.luck.is_finite() {
        return Err(invalid("invalid fishing luck"));
    }
    // UniformContainerBase.EntryBase, default Paper formula. The quality
    // calculation is performed in float before promotion and flooring.
    let weight = |base: f32, quality: f32| (base + quality * context.luck).floor().max(0.) as i32;
    let junk = weight(10., -2.);
    let treasure = if context.open_water {
        weight(5., 2.)
    } else {
        0
    };
    let fish = weight(85., -1.);
    let total = junk
        .checked_add(treasure)
        .and_then(|n| n.checked_add(fish))
        .ok_or_else(|| invalid("fishing loot weight overflow"))?;
    if total == 0 {
        return Ok(Vec::new());
    }
    // LootPool.addRandomItem skips the draw for a singleton. Closed
    // water and positive luck can leave just the fish subtable.
    let pick = if total == junk.max(treasure).max(fish) {
        0
    } else {
        random.next_bounded(total)
    };
    let item = if pick < junk {
        junk_item(random, &context)?
    } else if pick < junk + treasure {
        treasure_item(random, &context)?
    } else {
        fish_item(random)?
    };
    // Reject unsupported components or disabled items before committing
    // the shared RNG or making the stack available to the ground owner.
    metadata(context.registry, &item)?;
    Ok(vec![item])
}

fn fish_item(random: &mut impl RandomSource) -> io::Result<Item> {
        Item::new(
            match random.next_bounded(100) {
                0..60 => "cod",
                60..85 => "salmon",
                85..87 => "tropical_fish",
                _ => "pufferfish",
            },
            1,
        )
}

pub(crate) fn category(key: &str, random: &mut impl RandomSource, context: Context<'_>) -> io::Result<Vec<Item>> {
    let item = match key {
        "minecraft:gameplay/fishing/fish" => fish_item(random)?,
        "minecraft:gameplay/fishing/junk" => junk_item(random, &context)?,
        "minecraft:gameplay/fishing/treasure" => treasure_item(random, &context)?,
        _ => return Err(invalid("unknown fishing category")),
    };
    metadata(context.registry, &item)?;
    Ok(vec![item])
}

fn damaged(
    random: &mut impl RandomSource,
    registry: &RegistrySnapshot,
    id: &str,
    max_remaining: f32,
) -> io::Result<Item> {
    let mut item = Item::new(id, 1)?;
    let max_damage = metadata(registry, &item)?.max_damage;
    if max_damage == 0 {
        return Err(invalid("fishing loot requires damageable item"));
    }
    // SetItemDamageFunction samples durability remaining, not damage.
    let fraction = 1. - random.next_float() * max_remaining;
    item.set_damage((fraction * max_damage as f32).floor() as u32)?;
    Ok(item)
}

fn junk_item(random: &mut impl RandomSource, context: &Context<'_>) -> io::Result<Item> {
    match random.next_bounded(if context.jungle { 110 } else { 100 }) {
        0..17 => Item::new("lily_pad", 1),
        17..27 => damaged(random, context.registry, "leather_boots", 0.9),
        27..37 => Item::new("leather", 1),
        37..47 => Item::new("bone", 1),
        47..57 => {
            let mut bottle = Item::new("potion", 1)?;
            bottle.set_potion("minecraft:water", context.registry)?;
            Ok(bottle)
        }
        57..62 => Item::new("string", 1),
        62..64 => damaged(random, context.registry, "fishing_rod", 0.9),
        64..74 => Item::new("bowl", 1),
        74..79 => Item::new("stick", 1),
        79 => Item::new("ink_sac", 10),
        80..90 => Item::new("tripwire_hook", 1),
        90..100 => Item::new("rotten_flesh", 1),
        _ => Item::new("bamboo", 1),
    }
}

fn treasure_item(random: &mut impl RandomSource, context: &Context<'_>) -> io::Result<Item> {
    let item = match random.next_bounded(6) {
        0 => return Item::new("name_tag", 1),
        1 => return Item::new("saddle", 1),
        2 => damaged(random, context.registry, "bow", 0.25)?,
        3 => damaged(random, context.registry, "fishing_rod", 0.25)?,
        4 => Item::new("book", 1)?,
        _ => return Item::new("nautilus_shell", 1),
    };
    context
        .enchanting
        .enchant(&item, random, 30, context.registry)
}
