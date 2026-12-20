//! BaseContainerBlockEntity.applyImplicitComponents copies templates to
//! the empty inventory, bypassing sided insertion and recipe processing.
//! Work only on the unpublished placement. Re-read the actual entity so
//! unsupported contents cannot produce a block we cannot subsequently open.
use super::{ChunkData, StorageGrid, WoodenShelf, chest};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::{borrow::Cow, io};
use std::sync::Arc;

pub(super) fn label(fields: &Compound) -> io::Result<Option<String>> {
    let text = match fields.get("CustomName") {
        None => return Ok(None),
        Some(Tag::String(name)) => name,
        Some(Tag::Compound(values)) if values.len() == 1 => match values.get("text") {
            Some(Tag::String(name)) => name,
            _ => return Err(invalid("unsupported container label")),
        },
        _ => return Err(invalid("unsupported container label")),
    };
    if !crate::anvil::valid_name(text) {
        return Err(invalid("invalid container label"));
    }
    Ok(Some(text.to_string_lossy()))
}

// The simulation types represent the slots and clocks only. The block
// owns the label, keeping its original encoding across automation ticks.
pub(super) fn inventory_fields(fields: &Compound) -> io::Result<Cow<'_, Compound>> {
    if label(fields)?.is_some() {
        let mut inventory = fields.clone();
        inventory.remove("CustomName");
        Ok(Cow::Owned(inventory))
    } else {
        Ok(Cow::Borrowed(fields))
    }
}

impl ChunkData {
    pub(crate) fn nameable_machine(id: &str) -> bool {
        matches!(
            id,
            super::HOPPER
                | super::CRAFTER
                | super::BEACON
                | crate::brewing::STAND
                | "minecraft:enchanting_table"
                | "minecraft:furnace"
                | "minecraft:blast_furnace"
                | "minecraft:smoker"
        )
    }

    fn machine_label(&self, pos @ [x, y, z]: [i32; 3]) -> io::Result<(usize, Option<String>)> {
        let state = self
            .block(x, y, z)
            .ok_or_else(|| invalid("missing machine"))?;
        let id = state.name().to_string_lossy();
        if !Self::nameable_machine(&id) {
            return Err(invalid("unsupported named block"));
        }
        let (index, root) = self
            .find_block_entity_id(pos, &id)?
            .ok_or_else(|| invalid("missing machine entity"))?;
        Ok((index, label(root)?))
    }

    pub(crate) fn machine_name(&self, pos: [i32; 3]) -> io::Result<Option<String>> {
        self.machine_label(pos).map(|(_, name)| name)
    }

    pub(crate) fn place_machine_name(
        &mut self,
        pos @ [x, y, z]: [i32; 3],
        item: &Item,
    ) -> io::Result<()> {
        let (index, previous) = self.machine_label(pos)?;
        if previous.is_some()
            || self
                .block(x, y, z)
                .is_none_or(|s| *s.name() != item.id.as_str())
            || item
                .components()
                .iter()
                .any(|(key, _)| *key != Item::CONTAINER && *key != crate::anvil::CUSTOM_NAME)
        {
            return Err(invalid("unexpected named machine"));
        }
        let name = item
            .custom_name()
            .ok_or_else(|| invalid("missing machine name"))?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(root) = &mut entries[index] else {
            unreachable!()
        };
        root.insert("CustomName", Tag::String(name.into()));
        Ok(())
    }

    pub(crate) fn take_machine_name(&mut self, pos: [i32; 3]) -> io::Result<Option<String>> {
        let (index, name) = self.machine_label(pos)?;
        if name.is_some() {
            let Some(Tag::List(entries)) =
                Arc::make_mut(&mut self.fields).get_mut("block_entities")
            else {
                unreachable!()
            };
            let Tag::Compound(root) = &mut entries[index] else {
                unreachable!()
            };
            root.remove("CustomName");
        }
        Ok(name)
    }

    pub(crate) fn filled_slots(
        &self,
        pos @ [x, y, z]: [i32; 3],
        registry: &RegistrySnapshot,
        barrel_rows: u8,
    ) -> io::Result<Vec<Option<Item>>> {
        let state = self
            .block(x, y, z)
            .ok_or_else(|| invalid("missing container block"))?;
        if let Some(grid) = StorageGrid::for_block(state, barrel_rows) {
            return grid.read(self, pos, registry);
        }
        Ok(match state.name().to_string_lossy().as_str() {
            super::pot::ID => {
                let pot = self.pot(pos, registry)?;
                if pot.roll.is_some() {
                    return Err(invalid("unresolved decorated pot"));
                }
                vec![pot.item]
            }
            super::SHELF => self.shelf(x, y, z, registry)?.slots.into(),
            name if super::Campfire::named(name) => self.campfire(pos, registry)?.slots.into(),
            super::HOPPER => self.hopper(x, y, z, registry)?.slots.into(),
            super::CRAFTER => self.crafter(pos, registry)?.slots.into(),
            crate::brewing::STAND => self.brewing_stand(x, y, z, registry)?.slots().to_vec(),
            name if WoodenShelf::named(name) => self.wooden_shelf(pos, registry)?.slots.into(),
            name if crate::furnace::FurnaceKind::from_block(name).is_some() => {
                self.furnace(x, y, z, registry)?.slots().to_vec()
            }
            _ => return Err(invalid("unsupported container block")),
        })
    }

    pub(crate) fn fill_from_item(
        &mut self,
        pos @ [x, y, z]: [i32; 3],
        item: &Item,
        registry: &RegistrySnapshot,
        barrel_rows: u8,
    ) -> io::Result<()> {
        let state = self
            .block(x, y, z)
            .ok_or_else(|| invalid("missing container"))?;
        let grid = StorageGrid::for_block(state, barrel_rows);
        if *state.name() != item.id.as_str()
            && !(grid.is_some_and(StorageGrid::is_half)
                && super::ChestPair::copper(&item.id)
                && super::ChestPair::copper(&state.name().to_string_lossy()))
        {
            return Err(invalid("unexpected placed container"));
        }
        let existing = self.filled_slots(pos, registry, barrel_rows)?;
        if existing.iter().any(Option::is_some) {
            return Err(invalid("container already occupied"));
        }
        let slots = item.placed_contents(existing.len())?;
        if let Some(grid) = grid {
            grid.write(self, pos, &slots, registry)?;
            return Ok(());
        }
        if item.id == super::pot::ID {
            let mut pot = self.pot(pos, registry)?;
            pot.item = slots.into_iter().next().flatten();
            return self.set_pot(pos, &pot, registry);
        }

        // Preserve default burn/brew timers, last-interacted slot, shelf
        // alignment, trigger state and all other initial block fields.
        let kind = if WoodenShelf::named(&item.id) {
            WoodenShelf::ID
        } else if super::Campfire::named(&item.id) {
            super::Campfire::ID
        } else {
            item.id.as_str()
        };
        let (index, _) = self
            .find_block_entity_id(pos, kind)?
            .ok_or_else(|| invalid("missing inventory entity"))?;
        let mut contents = Vec::new();
        for (index, stack) in slots.iter().enumerate() {
            if let Some(stack) = stack {
                chest::validate(stack, registry)?;
                contents.push(stack.compound(Some(index)));
            }
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(root) = &mut entries[index] else {
            unreachable!()
        };
        root.insert("Items", Tag::List(contents));
        if self.filled_slots(pos, registry, barrel_rows)? != slots {
            return Err(invalid("container rejected contents"));
        }
        Ok(())
    }
}
