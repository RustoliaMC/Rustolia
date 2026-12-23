//! RecipeManager assigns display IDs across all recipe types. The exporter
//! supplies those IDs and group numbers only. Encode the display, placement
//! requirements, result components and packet flags from the native rules.

use super::*;
use crate::protocol::{put_string, put_varint};
use serde::Deserialize;
use std::collections::HashMap;
use std::ops::Range;

mod station;
pub(super) use station::Station;

pub const PLACE_GHOST_RECIPE: u32 = 64;
pub const RECIPE_BOOK_ADD: u32 = 75;
pub const RECIPE_BOOK_REMOVE: u32 = 76;

#[derive(Clone, Debug)]
pub struct CraftingDisplay {
    pub id: u32,
    pub recipe: String,
    pub show_notification: bool,
    display: Vec<u8>,
    details: Vec<u8>,
}

impl CraftingDisplay {
    /// ClientboundPlaceGhostRecipePacket carries the display, without the
    /// display ID, book group, category or placement requirements.
    pub fn ghost(&self, menu: u8) -> Vec<u8> {
        let mut out = Vec::new();
        put_varint(&mut out, menu as usize);
        out.extend_from_slice(&self.display);
        out
    }
}

/// Each entry pairs one display with its highlight bit. ServerRecipeBook
/// suppresses notifications when replacing the client's entire book.
pub fn book_add(entries: &[(&CraftingDisplay, bool)], replace: bool) -> Vec<u8> {
    add_packet(
        entries
            .iter()
            .map(|&(entry, highlight)| (entry, entry.show_notification, highlight)),
        replace,
    )
}

/// One discover event per parent recipe can override its own notification
/// bit. All displays in a single award are highlighted together.
pub(crate) fn book_award(entries: &[(&CraftingDisplay, bool)]) -> Vec<u8> {
    add_packet(
        entries.iter().map(|&(entry, notify)| (entry, notify, true)),
        false,
    )
}

fn add_packet<'a>(
    entries: impl ExactSizeIterator<Item = (&'a CraftingDisplay, bool, bool)>,
    replace: bool,
) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, entries.len());
    for (entry, notify, highlight) in entries {
        put_varint(&mut out, entry.id as usize);
        out.extend_from_slice(&entry.display);
        out.extend_from_slice(&entry.details);
        out.push(u8::from(notify && !replace) | (u8::from(highlight) << 1));
    }
    out.push(u8::from(replace));
    out
}

pub fn book_remove(entries: &[&CraftingDisplay]) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, entries.len());
    for entry in entries {
        put_varint(&mut out, entry.id as usize);
    }
    out
}

#[derive(Clone, Debug, Default)]
pub(super) struct Displays {
    entries: Vec<CraftingDisplay>,
    ranges: HashMap<String, Range<usize>>,
}

impl RecipeBook {
    /// Empty for older snapshots without manager display IDs.
    pub fn displays(&self) -> &[CraftingDisplay] {
        &self.displays.entries
    }

    pub fn display(&self, id: u32) -> Option<&CraftingDisplay> {
        self.displays.lookup(id)
    }

    pub fn displays_for(&self, recipe: &str) -> &[CraftingDisplay] {
        self.displays.named(recipe)
    }
}

impl Displays {
    fn lookup(&self, id: u32) -> Option<&CraftingDisplay> {
        let index = self
            .entries
            .binary_search_by_key(&id, |entry| entry.id)
            .ok()?;
        Some(&self.entries[index])
    }

    fn named(&self, recipe: &str) -> &[CraftingDisplay] {
        self.ranges
            .get(recipe)
            .map_or(&[], |range| &self.entries[range.clone()])
    }
}

#[derive(Deserialize)]
struct Header<'a> {
    display_ids: Vec<u32>,
    display_group: Option<u32>,
    #[serde(borrow)]
    category: Option<&'a str>,
    show_notification: Option<bool>,
}

impl Displays {
    pub(super) fn add(
        &mut self,
        registry: &RegistrySnapshot,
        name: &str,
        rule: &Rule,
        raw: &serde_json::Value,
    ) -> io::Result<()> {
        if raw.get("display_ids").is_none() {
            // Format 1 snapshots predate this optional metadata.
            return Ok(());
        }
        let header =
            Header::deserialize(raw).map_err(|_| invalid("invalid crafting display metadata"))?;
        if header.display_ids.is_empty() {
            return Ok(());
        }
        if registry.id("minecraft:recipe", name).is_none() {
            return Err(invalid("incompatible crafting display"));
        }
        self.encode(registry, name, rule, header)
    }

    pub(super) fn add_active(
        &mut self, registry: &RegistrySnapshot, name: &str, rule: &Rule,
        raw: &serde_json::Value, first: u32, group: Option<u32>,
    ) -> io::Result<u32> {
        let count = Self::variants(rule);
        if count != 0 {
            let header = Header {
                display_ids: (first..first + count).collect(),
                display_group: group,
                category: raw["category"].as_str(),
                show_notification: raw["show_notification"].as_bool(),
            };
            self.encode(registry, name, rule, header)?;
        }
        Ok(count)
    }

    fn variants(rule: &Rule) -> u32 {
        match rule {
            Rule::Transmute { min, max, .. } => (max - min + 1) as u32,
            Rule::Shaped { .. } | Rule::Shapeless { .. } | Rule::Dye { .. } | Rule::Imbue { .. } => 1,
            _ => 0,
        }
    }

    fn encode(&mut self, registry: &RegistrySnapshot, name: &str, rule: &Rule, header: Header<'_>) -> io::Result<()> {
        if header.display_ids.len() != Self::variants(rule) as usize {
            return Err(invalid("incompatible crafting display"));
        }
        let category = match header.category.unwrap_or("misc") {
            "building" => "minecraft:crafting_building_blocks",
            "redstone" => "minecraft:crafting_redstone",
            "equipment" => "minecraft:crafting_equipment",
            "misc" => "minecraft:crafting_misc",
            _ => return Err(invalid("unknown crafting display category")),
        };
        let start = self.entries.len();
        let mut entries = Vec::new();
        for (variant, id) in header.display_ids.into_iter().enumerate() {
            if entries.last().or_else(|| self.entries.last()).is_some_and(|entry| entry.id >= id) {
                return Err(invalid("duplicate or unordered crafting display"));
            }
            let mut payload = Payload {
                registry,
                bytes: Vec::new(),
            };
            let required = payload.recipe(rule, variant)?;
            payload.slot("minecraft:item")?;
            payload.id(ITEMS, "minecraft:crafting_table")?;
            let display = std::mem::take(&mut payload.bytes);
            put_varint(
                &mut payload.bytes,
                header.display_group.map_or(0, |n| n as usize + 1),
            );
            payload.id("minecraft:recipe_book_category", category)?;
            // Every learnable crafting recipe has placement information.
            payload.bytes.push(1);
            put_varint(&mut payload.bytes, required.len());
            for ingredient in required {
                payload.holders(ingredient);
            }
            entries.push(CraftingDisplay {
                id,
                recipe: name.to_owned(),
                show_notification: header.show_notification.unwrap_or(true),
                display,
                details: payload.bytes,
            });
        }
        self.entries.extend(entries);
        self.ranges
            .insert(name.to_owned(), start..self.entries.len());
        Ok(())
    }
}

mod cooking;
pub(crate) use cooking::CookingHeader;

struct Payload<'a> {
    registry: &'a RegistrySnapshot,
    bytes: Vec<u8>,
}

impl Payload<'_> {
    fn id(&mut self, registry: &str, name: &str) -> io::Result<()> {
        let id = self
            .registry
            .id(registry, name)
            .ok_or_else(|| invalid("unknown crafting display registry entry"))?;
        put_varint(&mut self.bytes, id as usize);
        Ok(())
    }

    fn slot(&mut self, name: &str) -> io::Result<()> {
        self.id("minecraft:slot_display", name)
    }

    fn holders(&mut self, ingredient: &Ingredient) {
        self.holder_set(ingredient.0.tag.as_deref(), &ingredient.0.ids);
    }

    fn holder_set(&mut self, tag: Option<&str>, ids: &[u32]) {
        if let Some(tag) = tag {
            self.bytes.push(0);
            put_string(&mut self.bytes, tag);
        } else {
            put_varint(&mut self.bytes, ids.len() + 1);
            for &id in ids {
                put_varint(&mut self.bytes, id as usize);
            }
        }
    }

    fn input(&mut self, ingredient: &Ingredient) -> io::Result<()> {
        if ingredient.0.exact.is_empty() {
            self.slot("minecraft:tag")?;
            self.holders(ingredient);
        } else {
            self.slot("minecraft:composite")?;
            put_varint(&mut self.bytes, ingredient.0.exact.len());
            for item in &ingredient.0.exact {
                self.result(item)?;
            }
        }
        Ok(())
    }

    fn dye(&mut self, ingredient: &Ingredient) -> io::Result<()> {
        self.slot("minecraft:only_with_component")?;
        self.input(ingredient)?;
        self.id("minecraft:data_component_type", "minecraft:dye")
    }

    fn result(&mut self, item: &Item) -> io::Result<()> {
        // ItemStackTemplate puts the item ID before the count.
        self.slot("minecraft:item_stack")?;
        self.id(ITEMS, &item.id)?;
        put_varint(&mut self.bytes, item.count as usize);
        menu::write_patch(&mut self.bytes, self.registry, item)
    }

    fn shaped(&mut self, width: usize, height: usize) -> io::Result<()> {
        self.id("minecraft:recipe_display", "minecraft:crafting_shaped")?;
        put_varint(&mut self.bytes, width);
        put_varint(&mut self.bytes, height);
        put_varint(&mut self.bytes, width * height);
        Ok(())
    }

    fn shapeless(&mut self, len: usize) -> io::Result<()> {
        self.id("minecraft:recipe_display", "minecraft:crafting_shapeless")?;
        put_varint(&mut self.bytes, len);
        Ok(())
    }

    fn recipe<'a>(&mut self, rule: &'a Rule, variant: usize) -> io::Result<Vec<&'a Ingredient>> {
        match rule {
            Rule::Shaped { pattern, result } => {
                self.shaped(pattern.width, pattern.height)?;
                for cell in &pattern.slots {
                    if let Some(ingredient) = cell {
                        self.input(ingredient)?;
                    } else {
                        self.slot("minecraft:empty")?;
                    }
                }
                self.result(result)?;
                Ok(pattern.slots.iter().flatten().collect())
            }
            Rule::Shapeless {
                ingredients,
                result,
                ..
            } => {
                self.shapeless(ingredients.len())?;
                for ingredient in ingredients {
                    self.input(ingredient)?;
                }
                self.result(result)?;
                Ok(ingredients.iter().collect())
            }
            Rule::Imbue {
                source,
                material,
                result,
            } => {
                self.shaped(3, 3)?;
                let mut required = vec![material; 9];
                required[4] = source;
                for (i, ingredient) in required.iter().enumerate() {
                    if i == 4 {
                        self.slot("minecraft:with_any_potion")?;
                    }
                    self.input(ingredient)?;
                }
                self.slot("minecraft:with_any_potion")?;
                self.result(result)?;
                Ok(required)
            }
            Rule::Dye { target, dye, .. } => {
                self.shapeless(2)?;
                self.input(target)?;
                self.dye(dye)?;
                self.slot("minecraft:dyed")?;
                self.dye(dye)?;
                self.input(target)?;
                Ok(vec![target, dye])
            }
            Rule::Transmute {
                input,
                material,
                min,
                max,
                result,
                add_material,
            } => {
                // TransmuteRecipe.display varies the number of materials,
                // but createPlacementInfo uses the maximum in every variant.
                let amount = min + variant;
                self.shapeless(amount + 1)?;
                self.input(input)?;
                for _ in 0..amount {
                    self.input(material)?;
                }
                let extra = if *add_material { amount as u8 } else { 0 };
                if let Some(name) = &result.target {
                    self.result(&result.apply(&Item::new(name, 1)?, extra)?)?;
                } else {
                    self.slot("minecraft:composite")?;
                    put_varint(&mut self.bytes, input.0.ids.len());
                    for &id in &input.0.ids {
                        let name = self.registry.name(ITEMS, id)
                            .ok_or_else(|| invalid("invalid transmute item"))?;
                        self.result(&result.apply(&Item::new(name, 1)?, extra)?)?;
                    }
                }
                let mut required = vec![material; max + 1];
                required[0] = input;
                Ok(required)
            }
            _ => Err(invalid("special recipe has no crafting display")),
        }
    }
}
