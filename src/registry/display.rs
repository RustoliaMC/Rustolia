//! GiveCommand uses ItemStack.getDisplayName for a one-count prototype.
use super::read::Reader;
use super::{RegistrySnapshot, invalid};
use crate::nbt::{self, Compound, Limits, Tag};
use std::io;

impl RegistrySnapshot {
    /// The component and its English rendering. Older v7 snapshots lack this table.
    pub fn item_display(&self, id: u32) -> Option<(Tag, &str)> {
        let (component, text) = self.displays.get(id as usize)?;
        Some((component.clone(), text))
    }
}

impl Reader<'_> {
    pub(super) fn item_displays(&mut self, items: &[String]) -> io::Result<Vec<(Tag, String)>> {
        if self.take(4)? != b"IDSP" || self.length(4096)? != items.len() {
            return Err(invalid("missing or misaligned item displays"));
        }
        let mut displays = Vec::with_capacity(items.len());
        for item in items {
            let len = self.length(256)?;
            let label = std::str::from_utf8(self.take(len)?)
                .map_err(|_| invalid("invalid item display encoding"))?;
            if label.len() < 3
                || !label.starts_with('[')
                || !label.ends_with(']')
                || label.bytes().any(|b| !(32..=126).contains(&b))
            {
                return Err(invalid("invalid English item display"));
            }

            let len = self.length(1024)?;
            let bytes = self.take(len)?;
            let component = nbt::read_network(
                bytes,
                Limits {
                    max_bytes: 8192,
                    max_depth: 8,
                    max_tags: 32,
                },
            )
            .map_err(|_| invalid("invalid item display NBT"))?;
            if !matches!(&component, Tag::Compound(root) if valid(root, item)) {
                return Err(invalid("invalid item display component"));
            }
            displays.push((component, label.to_owned()));
        }
        Ok(displays)
    }
}

fn field(tag: &Compound, key: &str, expected: &str) -> bool {
    matches!(tag.get(key), Some(Tag::String(value)) if *value == expected)
}

fn single<'a>(tag: &'a Compound, key: &str) -> Option<&'a Compound> {
    let Tag::List(values) = tag.get(key)? else {
        return None;
    };
    let [Tag::Compound(value)] = values.as_slice() else {
        return None;
    };
    Some(value)
}

// These components are replayed in chat. Accept only the pinned translation
// tree and the item's own hover identity, never arbitrary click actions.
fn valid(root: &Compound, item: &str) -> bool {
    let Some(name) = single(root, "with") else {
        return false;
    };
    let Some(label) = single(name, "extra") else {
        return false;
    };
    if !field(root, "translate", "chat.square_brackets")
        || name.len() != 2
        || !field(name, "text", "")
        || label.len() != 1
    {
        return false;
    }
    let Some(path) = item.strip_prefix("minecraft:") else {
        return false;
    };
    let translated = match path {
        "potion" | "splash_potion" | "lingering_potion" | "tipped_arrow" => field(
            label,
            "translate",
            &format!("item.minecraft.{path}.effect.empty"),
        ),
        _ => {
            field(label, "translate", &format!("item.minecraft.{path}"))
                || field(label, "translate", &format!("block.minecraft.{path}"))
        }
    };
    if !translated {
        return false;
    }
    if item == "minecraft:air" {
        return root.len() == 2;
    }
    let Some(Tag::Compound(hover)) = root.get("hover_event") else {
        return false;
    };
    root.len() == 4
        && ["white", "yellow", "aqua", "light_purple"]
            .into_iter()
            .any(|color| field(root, "color", color))
        && hover.len() == 2
        && field(hover, "action", "show_item")
        && field(hover, "id", item)
}
