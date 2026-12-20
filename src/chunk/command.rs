//! BlockDataAccessor exposes saveWithFullMetadata. Location and the block
//! entity type belong to the block, and keepPacked belongs to the chunk.
use super::{BEACON, Banner, CRAFTER, ChunkData, HOPPER, Hive, LECTERN, Sign, StorageGrid};
use crate::chunk_wire::ChunkIds;
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

type Pos = [i32; 3];
const INVALID: &str = "The target block is not a block entity";
const UNSUPPORTED: &str = "Unsupported block entity data change";

fn normalize_item(raw: &mut Tag, slot: bool) -> io::Result<()> {
    let Tag::Compound(item) = raw else {
        return Err(invalid("Expected an item"));
    };
    if let Some(Tag::String(id)) = item.get_mut("id") {
        let name = id.to_string_lossy();
        if !name.contains(':') {
            *id = format!("minecraft:{name}").into();
        }
    }
    if let Some(Tag::Compound(fields)) = item.get_mut("components") {
        *fields = crate::commands::normalize_item_components(fields)
            .ok_or_else(|| invalid("Unsupported item components"))?;
    }
    if slot {
        let n = match item.get("Slot") {
            None => 0,
            Some(Tag::Byte(n)) => *n,
            Some(Tag::Int(n)) => i8::try_from(*n).map_err(|_| invalid("Invalid container slot"))?,
            _ => return Err(invalid("Invalid container slot")),
        };
        item.insert("Slot", Tag::Byte(n));
    }
    Ok(())
}

impl ChunkData {
    pub(crate) fn command_fields(
        &self,
        pos @ [x, y, z]: Pos,
        registry: &RegistrySnapshot,
    ) -> io::Result<Compound> {
        if !self
            .block(x, y, z)
            .and_then(|s| registry.chunk_metadata(s))
            .is_some_and(|m| m.has_block_entity)
        {
            return Err(invalid(INVALID));
        }
        let kind = self
            .block_entities()
            .map_err(io::Error::other)?
            .iter()
            .find_map(|tag| {
                let Tag::Compound(fields) = tag else {
                    return None;
                };
                if !["x", "y", "z"]
                    .into_iter()
                    .zip(pos)
                    .all(|(k, n)| fields.get(k) == Some(&Tag::Int(n)))
                {
                    return None;
                }
                let Tag::String(id) = fields.get("id")? else {
                    return None;
                };
                Some(id.to_string_lossy())
            })
            .ok_or_else(|| invalid(INVALID))?;
        if registry.block_entity_id(&kind).is_none() {
            return Err(invalid(INVALID));
        }
        let (_, record) = self
            .find_block_entity_id(pos, &kind)?
            .ok_or_else(|| invalid(INVALID))?;
        let mut data = record.clone();
        data.remove("keepPacked");
        Ok(data)
    }

    /// Only the listed properties may change. Leave foreign, locked or
    /// packed data alone, and validate both the source and the result using
    /// the codec used by the live simulation before returning the snapshot.
    pub(crate) fn command_edit(
        &self,
        pos @ [x, y, z]: Pos,
        before: &Compound,
        mut data: Compound,
        registry: &RegistrySnapshot,
        barrel_rows: u8,
    ) -> io::Result<Self> {
        let block = self.block(x, y, z).ok_or_else(|| invalid(INVALID))?;
        let name = block.name().to_string_lossy();
        let grid = StorageGrid::for_block(block, barrel_rows);
        let keys: &[&str] = if grid.is_some() {
            &["Items", "CustomName"]
        } else if Sign::entity_id(&name).is_some() {
            &["front_text", "back_text", "is_waxed"]
        } else if Banner::dye(block).is_some() {
            &["patterns", "CustomName"]
        } else if super::skull(block) {
            &["profile", "custom_name", "note_block_sound"]
        } else if Hive::is_hive(&name) {
            &["bees", "flower_pos"]
        } else {
            match name.as_str() {
                HOPPER => &["Items", "TransferCooldown", "CustomName"],
                LECTERN => &["Book", "Page"],
                CRAFTER => &["Items", "disabled_slots", "CustomName"],
                BEACON => &["primary_effect", "secondary_effect", "CustomName"],
                "minecraft:enchanting_table" => &["CustomName"],
                id if super::WoodenShelf::named(id) => &["Items", "align_items_to_bottom"],
                id if super::Campfire::named(id) => &[
                    "Items",
                    "CookingTimes",
                    "CookingTotalTimes",
                    "Paper.StopCooking",
                ],
                "minecraft:decorated_pot" => &["item", "sherds"],
                "minecraft:chiseled_bookshelf" => &["Items", "last_interacted_slot"],
                "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => &[
                    "Items",
                    "CustomName",
                    "lit_time_remaining",
                    "lit_total_time",
                    "cooking_time_spent",
                    "cooking_total_time",
                ],
                "minecraft:brewing_stand" => &[
                    "Items",
                    "BrewTime",
                    "Fuel",
                    "total_brew_time",
                    "total_fuel",
                    "CustomName",
                ],
                "minecraft:spawner" => &[
                    "SpawnData",
                    "SpawnPotentials",
                    "Delay",
                    "MinSpawnDelay",
                    "MaxSpawnDelay",
                    "SpawnCount",
                    "MaxNearbyEntities",
                    "RequiredPlayerRange",
                    "SpawnRange",
                ],
                _ => return Err(invalid(UNSUPPORTED)),
            }
        };
        for (k, _) in before.iter().chain(data.iter()) {
            if before.get_utf16(k.as_utf16()) != data.get_utf16(k.as_utf16())
                && !keys.iter().any(|key| *k == *key)
            {
                return Err(invalid(UNSUPPORTED));
            }
        }
        let Some(Tag::String(id)) = before.get("id") else {
            return Err(invalid(INVALID));
        };
        let (index, original) = self
            .find_block_entity_id(pos, &id.to_string_lossy())?
            .ok_or_else(|| invalid(INVALID))?;
        if original.get("keepPacked").is_some() {
            data.insert("keepPacked", Tag::Byte(0));
        }
        if keys.contains(&"Items") && data.get("Items") != before.get("Items") {
            if data.get("Items").is_none() && !grid.is_some_and(|g| g.is_shulker()) {
                data.insert("Items", Tag::List(Vec::new()));
            }
            if let Some(Tag::List(items)) = data.get_mut("Items") {
                if items.len() > 54 {
                    return Err(invalid("Too many container items"));
                }
                for raw in items {
                    if !matches!(before.get("Items"), Some(Tag::List(old)) if old.contains(raw)) {
                        normalize_item(raw, true)?;
                    }
                }
            }
        }
        for key in ["Book", "item"] {
            if keys.contains(&key)
                && data.get(key) != before.get(key)
                && let Some(raw) = data.get_mut(key)
            {
                normalize_item(raw, false)?;
            }
        }
        if super::skull(block) {
            for (key, value) in super::music::head_fields(&data)?.iter() {
                data.insert(key.clone(), value.clone());
            }
        }
        let mut next = self.clone();
        let Some(Tag::List(records)) = Arc::make_mut(&mut next.fields).get_mut("block_entities")
        else {
            return Err(invalid(INVALID));
        };
        records[index] = Tag::Compound(data);
        for chunk in [self, &next] {
            if Self::nameable_machine(&name) {
                chunk.machine_name(pos)?;
            }
            if let Some(grid) = grid {
                grid.read(chunk, pos, registry)?;
                grid.menu_name(chunk, pos)?;
            } else if Sign::entity_id(&name).is_some() {
                chunk.sign(x, y, z)?.update_tag()?;
            } else if Banner::dye(block).is_some() {
                chunk
                    .banner_at(pos)?
                    .ok_or_else(|| invalid(INVALID))?
                    .item(registry)?;
            } else if super::skull(block) {
                chunk.pick_skull(pos)?;
            } else if Hive::is_hive(&name) {
                chunk.hive(x, y, z)?;
            } else {
                match name.as_str() {
                    HOPPER => {
                        chunk.hopper(x, y, z, registry)?.to_nbt(pos, registry)?;
                    }
                    CRAFTER => {
                        chunk.crafter(pos, registry)?;
                    }
                    "minecraft:enchanting_table" => {
                        chunk.enchanting_table(x, y, z)?;
                    }
                    id if super::WoodenShelf::named(id) => {
                        chunk.wooden_shelf(pos, registry)?;
                    }
                    id if super::Campfire::named(id) => {
                        chunk.campfire(pos, registry)?;
                    }
                    LECTERN => {
                        let book = chunk.lectern(x, y, z, registry)?;
                        if book.has_book()
                            != block.property("has_book").is_some_and(|s| *s == "true")
                        {
                            return Err(invalid(UNSUPPORTED));
                        }
                    }
                    BEACON => {
                        let beacon = chunk.beacon_menu(pos)?;
                        if !beacon.accepts(beacon.primary, beacon.secondary) {
                            return Err(invalid(UNSUPPORTED));
                        }
                    }
                    "minecraft:decorated_pot" => {
                        chunk.pot(pos, registry)?;
                    }
                    "minecraft:chiseled_bookshelf" => {
                        chunk.shelf(x, y, z, registry)?;
                    }
                    "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => {
                        chunk.furnace(x, y, z, registry)?.to_nbt(pos, registry)?;
                    }
                    "minecraft:brewing_stand" => {
                        chunk
                            .brewing_stand(x, y, z, registry)?
                            .to_nbt(pos, registry)?;
                    }
                    "minecraft:spawner" => {
                        chunk.spawner(pos)?;
                    }
                    _ => return Err(invalid(UNSUPPORTED)),
                }
            }
        }
        // Re-encode clamped lectern pages. Updating the lease-free copy
        // leaves the original available to an already-open menu.
        if name == LECTERN {
            let value = next.lectern(x, y, z, registry)?;
            next.set_lectern(x, y, z, &value, registry)?;
        }
        next.advance_sign_revision();
        Ok(next)
    }
}
