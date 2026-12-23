//! ItemContainerContents uses a sparse list of numbered templates on
//! disk. Live block inventories have fixed capacities, independent of
//! the index of the last populated template.
use super::{Compound, Item, Tag, banner::DYE_COLORS, invalid};
use std::io;

impl Item {
    pub(crate) const CONTAINER_LOOT: &'static str = "minecraft:container_loot";

    pub(crate) fn container_loot(
        &self,
    ) -> io::Result<Option<crate::loot::treasure::ChestRoll<String>>> {
        let Some(value) = self.components().get(Self::CONTAINER_LOOT) else {
            return Ok(None);
        };
        let Tag::Compound(value) = value else {
            return Err(invalid("invalid container loot component"));
        };
        let Some(Tag::String(table)) = value.get("loot_table") else {
            return Err(invalid("missing container loot table"));
        };
        let table = crate::data_core::Identifier::parse(&table.to_string_lossy())?.to_string();
        let seed = match value.get("seed") {
            None => 0,
            Some(Tag::Long(value)) => *value,
            _ => return Err(invalid("invalid container loot seed")),
        };
        Ok(Some(crate::loot::treasure::ChestRoll { table, seed }))
    }

    pub(crate) const CONTAINER: &str = "minecraft:container";

    pub fn shulker_box_id(id: &str) -> bool {
        id == "minecraft:shulker_box"
            || id
                .strip_prefix("minecraft:")
                .and_then(|s| s.strip_suffix("_shulker_box"))
                .is_some_and(|color| DYE_COLORS.contains(&color))
    }

    pub fn is_shulker_box(&self) -> bool {
        Self::shulker_box_id(&self.id)
    }

    pub(crate) fn container_capacity(&self) -> Option<usize> {
        use crate::chunk::{self, ChestPair, WoodenShelf};
        Some(match self.id.as_str() {
            chunk::pot::ID => 1,
            "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => 3,
            chunk::HOPPER | "minecraft:brewing_stand" => 5,
            chunk::Campfire::ID | chunk::Campfire::SOUL => 4,
            chunk::SHELF => 6,
            chunk::CRAFTER | "minecraft:dropper" | "minecraft:dispenser" => 9,
            "minecraft:chest" => 27,
            // Canvas permits a configurable barrel size. Placement also
            // checks the actual capacity of the receiving inventory.
            "minecraft:barrel" => 54,
            name if WoodenShelf::named(name) => 3,
            name if ChestPair::named_variant(name) || self.is_shulker_box() => 27,
            _ => return None,
        })
    }

    pub(crate) fn has_container(&self) -> bool {
        self.components.get(Self::CONTAINER).is_some()
    }

    pub(crate) fn spills_contents(&self) -> bool {
        self.has_container() || self.is_bundle()
    }

    pub fn container_items(&self) -> io::Result<Vec<Option<Self>>> {
        let capacity = self
            .container_capacity()
            .ok_or_else(|| invalid("unknown container"))?;
        let mut slots = vec![None; capacity];
        let Some(tag) = self.components.get(Self::CONTAINER) else {
            return Ok(slots);
        };
        let malformed = || invalid("invalid container contents");
        let Tag::List(entries) = tag else {
            return Err(malformed());
        };
        if entries.len() > slots.len() {
            return Err(malformed());
        }
        for entry in entries {
            let Tag::Compound(fields) = entry else {
                return Err(malformed());
            };
            let (Some(&Tag::Int(index @ 0..)), Some(template @ Tag::Compound(data))) =
                (fields.get("slot"), fields.get("item"))
            else {
                return Err(malformed());
            };
            let slot = slots.get_mut(index as usize).ok_or_else(malformed)?;
            if fields.len() != 2 || slot.is_some() {
                return Err(malformed());
            }
            let child = Self::parse_template(data)?;
            if (self.is_shulker_box() && child.is_shulker_box())
                || child.id == "minecraft:air"
                || &child.template_tag() != template
            {
                return Err(malformed());
            }
            *slot = Some(child);
        }
        Ok(slots)
    }

    /// ItemContainerContents.copyInto resolves each template against its
    /// own defaults. Never silently discard occupied slots on placement.
    pub(crate) fn placed_contents(&self, capacity: usize) -> io::Result<Vec<Option<Self>>> {
        let mut slots = self.container_items()?;
        if capacity > slots.len() || slots[capacity..].iter().any(Option::is_some) {
            return Err(invalid("contents exceed block capacity"));
        }
        slots.truncate(capacity);
        for item in slots.iter_mut().flatten() {
            let Tag::Compound(fields) = item.compound(None) else {
                unreachable!()
            };
            *item = Self::parse(&fields)?;
        }
        Ok(slots)
    }

    pub fn set_container_items(&mut self, slots: &[Option<Self>]) -> io::Result<()> {
        self.set_container_templates(slots, false)
    }

    pub(crate) fn set_container_templates(
        &mut self,
        slots: &[Option<Self>],
        template: bool,
    ) -> io::Result<()> {
        if self
            .container_capacity()
            .is_none_or(|max| slots.len() > max)
        {
            return Err(invalid("invalid container slots"));
        }
        let mut entries = Vec::new();
        for (i, stack) in slots.iter().enumerate() {
            let Some(stack) = stack else {
                continue;
            };
            if (self.is_shulker_box() && stack.is_shulker_box())
                || stack.id == "minecraft:air"
                || stack.count == 0
                || stack.map_post_processing().is_some()
            {
                return Err(invalid("invalid container item"));
            }
            let mut entry = Compound::new();
            entry.insert("slot", Tag::Int(i as i32));
            entry.insert("item", stack.template_tag());
            entries.push(Tag::Compound(entry));
        }
        if entries.is_empty() && !template {
            self.components.remove(Self::CONTAINER);
        } else {
            self.components.insert(Self::CONTAINER, Tag::List(entries));
        }
        Ok(())
    }
}
