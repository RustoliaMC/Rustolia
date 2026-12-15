//! BlockBehaviour.getCloneItemStack and the overrides whose picked
//! item differs from the block. No loot table is opened by a pick.
use super::*;

pub(super) fn pick(
    chunk: &ChunkData,
    registry: &RegistrySnapshot,
    pos @ [x, y, z]: [i32; 3],
    request: &Request,
    player: i32,
    barrel_rows: u8,
) -> Option<Item> {
    let state = chunk.block(x, y, z)?;
    let name = state.name().to_string_lossy();
    if crate::chunk::statue::named(&name) {
        return chunk.statue_item(pos).ok();
    }
    if crate::chunk::Banner::dye(state).is_some() {
        return chunk.banner_at(pos).ok()??.item(registry).ok();
    }
    if name.starts_with("minecraft:potted_") {
        return flower_pot::plant(registry, state);
    }
    let mut item = if name == crate::chunk::pot::ID {
        chunk.pot(pos, registry).ok()?.harvest(false).ok()?.pop()?
    } else {
        block_item(registry, state, &name)?
    };
    let nameable = ChunkData::nameable_machine(&item.id);
    if request.creative
        && request.include_data
        && (item.container_capacity().is_some()
            || item.is_hive()
            || nameable
            || crate::chunk::skull(state))
    {
        // CraftDefaultPermissions defaults minecraft.nbt.copy to true.
        // A failed live permission lookup must not disclose the contents.
        let permitted = request
            .permissions
            .as_ref()
            .is_none_or(|provider| provider(player, "minecraft.nbt.copy") == Some(true));
        if item.is_hive() {
            // BeehiveBlock supplies the honey level before the permission
            // check. The occupants come from the block entity afterwards.
            let honey = state
                .property("honey_level")?
                .to_string_lossy()
                .parse()
                .ok()?;
            let hive = if permitted {
                chunk.hive(x, y, z)
            } else {
                item.hive()
            }
            .ok()?;
            item.set_hive(&hive, honey).ok()?;
        } else if permitted {
            if crate::chunk::skull(state) {
                return chunk.pick_skull(pos).ok();
            }
            if item.container_capacity().is_some() {
                let slots = chunk.filled_slots(pos, registry, barrel_rows).ok()?;
                item.set_container_items(&slots).ok()?;
            }
            if let Some(grid) = StorageGrid::for_block(state, barrel_rows) {
                let label = grid.menu_name(chunk, pos).ok()?;
                item.set_custom_name(label.as_deref()).ok()?;
            } else if nameable {
                let label = chunk.machine_name(pos).ok()?;
                item.set_custom_name(label.as_deref()).ok()?;
            }
        }
    }
    Some(item)
}

fn block_item(registry: &RegistrySnapshot, state: &BlockState, name: &str) -> Option<Item> {
    let path = name.strip_prefix("minecraft:")?;
    let id = match path {
        "air" | "void_air" | "cave_air" | "water" | "lava" | "frosted_ice" | "moving_piston"
        | "end_gateway" | "end_portal" | "nether_portal" => return None,
        "piston_head" if *state.property("type")? == "sticky" => "sticky_piston",
        "piston_head" => "piston",
        "sweet_berry_bush" => "sweet_berries",
        "cave_vines" | "cave_vines_plant" => "glow_berries",
        "bamboo_sapling" => "bamboo",
        "big_dripleaf_stem" => "big_dripleaf",
        "tall_seagrass" => "seagrass",
        "attached_pumpkin_stem" | "pumpkin_stem" => "pumpkin_seeds",
        "attached_melon_stem" | "melon_stem" => "melon_seeds",
        "wheat" => "wheat_seeds",
        "carrots" => "carrot",
        "potatoes" => "potato",
        "beetroots" => "beetroot_seeds",
        "torchflower_crop" => "torchflower_seeds",
        "pitcher_crop" => "pitcher_pod",
        "cocoa" => "cocoa_beans",
        "redstone_wire" => "redstone",
        "tripwire" => "string",
        "wall_torch" => "torch",
        "kelp_plant" => "kelp",
        "twisting_vines_plant" => "twisting_vines",
        "weeping_vines_plant" => "weeping_vines",
        "candle_cake" => "cake",
        _ if path.ends_with("_candle_cake") => "cake",
        _ if path.contains("_wall_") => {
            return Item::new(&path.replacen("_wall_", "_", 1), 1).ok();
        }
        _ if registry.id("minecraft:item", name).is_some() => path,
        _ => {
            // Aliased BlockItems, e.g. a crop whose placed block and
            // seed have different registry names.
            let base = registry.default_block_state(name)?;
            let items = registry.entries("minecraft:item")?;
            items.iter().enumerate().find_map(|(index, id)| {
                (registry.placement_state(index as u32) == Some(base)).then_some(id.as_str())
            })?
        }
    };
    Item::new(id, 1).ok()
}
