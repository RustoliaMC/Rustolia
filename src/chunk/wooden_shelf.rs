//! ShelfBlockEntity stores three ordinary stacks from left to right.
//! Only the public item list and alignment flag belong on the client.
use super::{BlockState, ChunkData, chest};
use crate::nbt::Tag;
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WoodenShelf {
    pub slots: [Option<Item>; 3],
    align: bool,
}

impl WoodenShelf {
    pub(crate) const ID: &str = "minecraft:shelf";

    pub fn named(name: &str) -> bool {
        // VanillaBlockItemTagsProvider.WOODEN_SHELVES
        matches!(
            name.strip_prefix("minecraft:")
                .and_then(|s| s.strip_suffix("_shelf")),
            Some(
                "acacia"
                    | "bamboo"
                    | "birch"
                    | "cherry"
                    | "crimson"
                    | "dark_oak"
                    | "jungle"
                    | "mangrove"
                    | "oak"
                    | "pale_oak"
                    | "poplar"
                    | "spruce"
                    | "warped"
            )
        )
    }

    pub(crate) fn block(state: &BlockState) -> bool {
        state.name().as_utf16().last() == Some(&u16::from(b'f'))
            && Self::named(&state.name().to_string_lossy())
    }

    pub(crate) fn signal(&self) -> u8 {
        self.slots
            .iter()
            .enumerate()
            .fold(0, |bits, (i, item)| bits | (u8::from(item.is_some()) << i))
    }

    fn items(&self) -> Tag {
        Tag::List(
            self.slots
                .iter()
                .enumerate()
                .filter_map(|(i, slot)| Some(slot.as_ref()?.compound(Some(i))))
                .collect(),
        )
    }

    pub(crate) fn update(&self) -> Tag {
        Tag::Compound(
            [
                ("Items", self.items()),
                ("align_items_to_bottom", Tag::Byte(i8::from(self.align))),
            ]
            .into_iter()
            .collect(),
        )
    }
}

impl ChunkData {
    fn read_wooden_shelf(
        &self,
        pos @ [x, y, z]: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<(usize, WoodenShelf)> {
        if !self.block(x, y, z).is_some_and(WoodenShelf::block) {
            return Err(invalid("expected wooden shelf"));
        }
        let (index, fields) = self
            .find_block_entity_id(pos, WoodenShelf::ID)?
            .ok_or_else(|| invalid("missing shelf entity"))?;
        let align = match fields.get("align_items_to_bottom") {
            None | Some(Tag::Byte(0)) => false,
            Some(Tag::Byte(1)) => true,
            _ => return Err(invalid("invalid shelf alignment")),
        };
        let slots = chest::contents(fields, 3, registry)?
            .try_into()
            .map_err(|_| invalid("invalid wooden shelf size"))?;
        Ok((index, WoodenShelf { slots, align }))
    }

    pub fn wooden_shelf(
        &self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<WoodenShelf> {
        Ok(self.read_wooden_shelf(pos, registry)?.1)
    }

    pub(crate) fn add_wooden_shelf(&mut self, pos @ [x, y, z]: [i32; 3]) -> io::Result<bool> {
        if !self.block(x, y, z).is_some_and(WoodenShelf::block)
            || !self.add_empty_entity_id(pos, WoodenShelf::ID)?
        {
            return Ok(false);
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Some(Tag::Compound(root)) = entries.last_mut() else {
            unreachable!()
        };
        root.insert("Items", Tag::List(Vec::new()));
        root.insert("align_items_to_bottom", Tag::Byte(0));
        Ok(true)
    }

    pub(crate) fn update_wooden_shelf(
        &mut self,
        pos: [i32; 3],
        shelf: &WoodenShelf,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let (index, _) = self.read_wooden_shelf(pos, registry)?;
        for stack in shelf.slots.iter().flatten() {
            if stack.map_post_processing().is_some() {
                return Err(invalid("transient shelf stack"));
            }
            chest::validate(stack, registry)?;
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(root) = &mut entries[index] else {
            unreachable!()
        };
        root.insert("Items", shelf.items());
        // Only the block entity changed. Invalidate watcher snapshots without
        // invalidating lighting or rebuilding heightmaps.
        self.block_revision = self.block_revision.wrapping_add(1);
        Ok(())
    }

    pub(crate) fn remove_wooden_shelf(
        &mut self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<WoodenShelf> {
        let (index, shelf) = self.read_wooden_shelf(pos, registry)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &entries[index] else {
            unreachable!()
        };
        if fields.iter().any(|(key, _)| {
            !matches!(
                key.to_string_lossy().as_str(),
                "id" | "x"
                    | "y"
                    | "z"
                    | "components"
                    | "keepPacked"
                    | "Items"
                    | "align_items_to_bottom"
            )
        }) {
            return Err(invalid("removing shelf would lose custom data"));
        }
        entries.remove(index);
        Ok(shelf)
    }
}
