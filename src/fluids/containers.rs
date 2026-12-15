//! CauldronInteractions dispatches on the clicked block and the held stack.
//! Ordinary buckets and bottles ray cast and can target another cell.
use crate::chunk::BlockState;
use crate::chunk_wire::ChunkIds;
use crate::menu::Inventory;
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;

const EMPTY: &str = "minecraft:cauldron";
const WATER: &str = "minecraft:water_cauldron";
const LAVA: &str = "minecraft:lava_cauldron";
const SNOW: &str = "minecraft:powder_snow_cauldron";
pub(crate) const BOTTLE_FILL: &str = "minecraft:item.bottle.fill";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    BucketFill,
    BucketEmpty,
    BottleFill,
    BottleEmpty,
    ArmorWash,
    ShulkerWash,
    NaturalFill,
    Extinguish,
    BannerWash,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CauldronUse {
    /// Try the regular empty-hand or item interaction.
    Pass,
    /// Underwater lava and powder snow pours consume the click only.
    Consume,
    Exchange {
        reason: Reason,
        sound: u32,
        block: BlockState,
        result: Item,
    },
    /// Washing consumes one level without a sound or a bucket event.
    Wash {
        reason: Reason,
        block: BlockState,
        result: Item,
    },
}

pub(crate) fn is_cauldron(state: &BlockState) -> bool {
    [EMPTY, WATER, LAVA, SNOW]
        .iter()
        .any(|name| state.name() == name)
}

pub(crate) fn needs_dry(item: &Item) -> bool {
    matches!(
        item.id.as_str(),
        "minecraft:lava_bucket" | "minecraft:powder_snow_bucket"
    )
}

/// FluidTags.WATER tests the fluid state, including flowing water and
/// waterlogged blocks. There is no block above the build limit.
pub(crate) fn submerged(
    registry: &RegistrySnapshot,
    block: Option<&BlockState>,
) -> io::Result<bool> {
    let Some(block) = block else {
        return Ok(false);
    };
    let meta = registry
        .chunk_metadata(block)
        .ok_or_else(|| invalid("unknown block at fluid check"))?;
    Ok(matches!(
        registry.fluid_properties(meta)?,
        Some(("water", _))
    ))
}

pub(crate) fn water_bottle(registry: &RegistrySnapshot) -> io::Result<Item> {
    let mut potion = Item::new("potion", 1)?;
    potion.set_potion("water", registry)?;
    Ok(potion)
}

fn water(level: u8) -> BlockState {
    if level == 0 {
        BlockState::new(EMPTY)
    } else {
        BlockState::new(WATER).with_property("level", level.to_string())
    }
}

fn wash(registry: &RegistrySnapshot, level: u8, item: &Item) -> io::Result<CauldronUse> {
    let reason = match item.id.as_str() {
        // ItemTags.CAULDRON_CAN_REMOVE_DYE
        "minecraft:leather_helmet"
        | "minecraft:leather_chestplate"
        | "minecraft:leather_leggings"
        | "minecraft:leather_boots"
        | "minecraft:leather_horse_armor"
        | "minecraft:wolf_armor" => Reason::ArmorWash,
        id if id.starts_with("minecraft:") && id.ends_with("_shulker_box") => Reason::ShulkerWash,
        id if crate::player_data::is_banner(id) => Reason::BannerWash,
        _ => return Ok(CauldronUse::Pass),
    };
    // Reject unsupported patches before changing either the hand or the
    // world. In particular the wire codec cannot yet carry box contents.
    if crate::menu::metadata(registry, item).is_err() {
        return Ok(CauldronUse::Pass);
    }
    let mut result = item.clone();
    if reason == Reason::ArmorWash {
        if !result.clear_dyed_color() {
            return Ok(CauldronUse::Pass);
        }
    } else if reason == Reason::BannerWash {
        // bannerInteraction copies one banner and removes only its top layer.
        let mut layers = result.banner_patterns()?;
        if layers.pop().is_none() {
            return Ok(CauldronUse::Pass);
        }
        result.count = 1;
        result.set_banner_patterns(&layers)?;
    } else {
        // ItemStack.transmuteCopy keeps the entire component patch.
        result.id = "minecraft:shulker_box".into();
        result.count = 1;
    }
    if crate::menu::metadata(registry, &result).is_err() {
        return Ok(CauldronUse::Pass);
    }
    let block = water(level - 1);
    registry
        .block_id(&block)
        .ok_or_else(|| invalid("missing washed cauldron state"))?;
    Ok(CauldronUse::Wash {
        reason,
        block,
        result,
    })
}

/// Determine the exchange without mutating the inventory. Commit the world
/// change first, rechecking the old state and water above on the owner.
pub fn cauldron(
    registry: &RegistrySnapshot,
    clicked: &BlockState,
    item: &Item,
    above: Option<&BlockState>,
) -> io::Result<CauldronUse> {
    if !is_cauldron(clicked) {
        return Ok(CauldronUse::Pass);
    }
    if needs_dry(item) && submerged(registry, above)? {
        return Ok(CauldronUse::Consume);
    }
    let state = registry
        .block_id(clicked)
        .and_then(|id| registry.block_state(id))
        .ok_or_else(|| invalid("unknown cauldron state"))?;
    let name = state.name.as_str();
    let level = match name {
        WATER | SNOW => state
            .pairs()
            .find(|(key, _)| *key == "level")
            .and_then(|(_, value)| value.parse::<u8>().ok())
            .filter(|level| (1..=3).contains(level))
            .ok_or_else(|| invalid("invalid cauldron level"))?,
        _ => 0,
    };
    let (reason, block, result, sound) = match item.id.as_str() {
        "minecraft:water_bucket" => (
            Reason::BucketEmpty,
            water(3),
            Item::new("bucket", 1)?,
            "minecraft:item.bucket.empty",
        ),
        "minecraft:lava_bucket" => (
            Reason::BucketEmpty,
            BlockState::new(LAVA),
            Item::new("bucket", 1)?,
            "minecraft:item.bucket.empty_lava",
        ),
        "minecraft:powder_snow_bucket" => (
            Reason::BucketEmpty,
            BlockState::new(SNOW).with_property("level", "3"),
            Item::new("bucket", 1)?,
            "minecraft:item.bucket.empty_powder_snow",
        ),
        "minecraft:bucket" => {
            let (result, sound) = match name {
                WATER if level == 3 => ("water_bucket", "minecraft:item.bucket.fill"),
                SNOW if level == 3 => (
                    "powder_snow_bucket",
                    "minecraft:item.bucket.fill_powder_snow",
                ),
                LAVA => ("lava_bucket", "minecraft:item.bucket.fill_lava"),
                _ => return Ok(CauldronUse::Pass),
            };
            (
                Reason::BucketFill,
                BlockState::new(EMPTY),
                Item::new(result, 1)?,
                sound,
            )
        }
        "minecraft:glass_bottle" if name == WATER => (
            Reason::BottleFill,
            water(level - 1),
            water_bottle(registry)?,
            BOTTLE_FILL,
        ),
        "minecraft:potion"
            if matches!(name, EMPTY | WATER)
                && level < 3
                && item.is_water_potion() =>
        {
            (
                Reason::BottleEmpty,
                water(level + 1),
                Item::new("glass_bottle", 1)?,
                "minecraft:item.bottle.empty",
            )
        }
        _ if name == WATER => return wash(registry, level, item),
        _ => return Ok(CauldronUse::Pass),
    };
    registry
        .block_id(&block)
        .ok_or_else(|| invalid("missing result cauldron state"))?;
    let sound = registry
        .id("minecraft:sound_event", sound)
        .ok_or_else(|| invalid("missing cauldron sound"))?;
    Ok(CauldronUse::Exchange {
        reason,
        sound,
        block,
        result,
    })
}

/// Apply a validated Wash result after the cauldron owner approves it.
/// Like exchange, return any survival overflow for the player to drop.
pub fn wash_inventory(
    inventory: &mut Inventory,
    slot: usize,
    selected: usize,
    reason: Reason,
    result: Item,
    creative: bool,
    registry: &RegistrySnapshot,
) -> io::Result<Option<Item>> {
    if selected >= 9 || (slot != selected && slot != 40) || inventory[slot].is_none() {
        return Err(invalid("invalid washing hand"));
    }
    match reason {
        // The dye is removed from the held stack in both game modes.
        Reason::ArmorWash => inventory[slot] = Some(result),
        Reason::ShulkerWash | Reason::BannerWash if creative => {
            // ItemUtils.createFilledResult(..., false) bypasses the creative
            // duplicate check. Inventory.add discards excess.
            crate::drops::give(&result, inventory, selected, registry)?;
        }
        Reason::ShulkerWash | Reason::BannerWash => {
            return exchange(inventory, slot, selected, Some(result), false, registry);
        }
        _ => return Err(invalid("invalid washing reason")),
    }
    Ok(None)
}

/// ItemUtils.createFilledResult. Creative keeps the input and receives a
/// result only once. Survival overflow is dropped by the caller.
pub fn exchange(
    inventory: &mut Inventory,
    slot: usize,
    selected: usize,
    result: Option<Item>,
    creative: bool,
    registry: &RegistrySnapshot,
) -> io::Result<Option<Item>> {
    if selected >= 9 || (slot != selected && slot != 40) {
        return Err(invalid("invalid container hand"));
    }
    if let Some(item) = &result {
        crate::drops::stack_limit(item, registry)?;
    }
    let stack = inventory[slot]
        .as_mut()
        .filter(|item| item.count > 0)
        .ok_or_else(|| invalid("missing held container"))?;
    if !creative {
        stack.count -= 1;
        if stack.count == 0 {
            inventory[slot] = result;
            return Ok(None);
        }
    }
    if let Some(mut item) = result {
        if creative
            && inventory
                .iter()
                .flatten()
                .any(|i| i.id == item.id && i.components() == item.components())
        {
            return Ok(None);
        }
        let left = crate::drops::give(&item, inventory, selected, registry)?;
        if left > 0 && !creative {
            item.count = left;
            return Ok(Some(item));
        }
    }
    Ok(None)
}

/// Entity-inside shapes union the cauldron's solid collision with its
/// contents. Return zero for lava, or the layered water or snow level.
pub(crate) fn cauldron_contact(
    registry: &RegistrySnapshot,
    id: u32,
    pos: [i32; 3],
    body: crate::registry::CollisionBox,
) -> Option<u8> {
    let state = registry.block_state(id)?;
    let (level, height) = match state.name.as_str() {
        WATER | SNOW => {
            let level = state
                .pairs()
                .find(|(key, _)| *key == "level")?
                .1
                .parse::<u8>()
                .ok()
                .filter(|n| (1..=3).contains(n))?;
            (level, (6. + 3. * f64::from(level)) / 16.)
        }
        LAVA => (0, 15. / 16.),
        _ => return None,
    };
    let contents = crate::registry::CollisionBox {
        min: [0.125, 0.25, 0.125],
        max: [0.875, height, 0.875],
    };
    let origin = pos.map(f64::from);
    (body.intersects(&contents.translated(origin))
        || registry
            .collision_boxes(id)?
            .iter()
            .any(|part| body.intersects(&part.translated(origin))))
    .then_some(level)
}

/// The remaining powder snow melts into water when a burning entity enters.
pub(crate) fn lowered_cauldron(level: u8) -> BlockState {
    water(level - 1)
}
