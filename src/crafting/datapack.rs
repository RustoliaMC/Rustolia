use super::*;
use crate::components::DataComponentPatch;
use crate::data_core::Identifier;
use crate::datapack::DataPackOverlay;
use crate::nbt::{Compound, Tag};
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};

static GENERATIONS: AtomicU64 = AtomicU64::new(1);

pub(crate) fn recipe_retained(overlay: &DataPackOverlay, id: &str, custom: bool) -> bool {
    Identifier::parse(id).is_ok_and(|id| !custom && !overlay.filters_vanilla("recipe", &id))
}

pub(crate) fn recipe_result(value: &Value, registry: &RegistrySnapshot) -> io::Result<Item> {
    let result = if let Some(name) = value.as_str() {
        Item::new(name, 1)?
    } else {
        let name = value["id"]
            .as_str()
            .ok_or_else(|| invalid("missing recipe result"))?;
        let count = value
            .get("count")
            .map_or(Some(1), Value::as_u64)
            .and_then(|count| u8::try_from(count).ok())
            .ok_or_else(|| invalid("invalid result count"))?;
        let item = Item::new(name, count)?;
        match value.get("components") {
            Some(patch) if patch.as_object().is_none_or(|obj| !obj.is_empty()) => {
                let patch = DataComponentPatch::from_json(patch, registry)?;
                let Tag::Compound(mut fields) = item.compound(None) else {
                    return Err(invalid("invalid recipe result stack"));
                };
                fields.insert("components", Tag::Compound(patch.to_nbt(registry)?));
                Item::parse(&fields)?
            }
            _ => item,
        }
    };
    menu::metadata(registry, &result)?;
    Ok(result)
}

/// Apply a recipe result's component patch onto an existing stack, the way
/// `SmithingTransformRecipe.assemble` copies the base and then applies the
/// result components. Removal markers (`!key`) drop the base value.
pub(crate) fn merge_result_patch(base: &Item, result: &Item) -> io::Result<Item> {
    if result.components().is_empty() {
        return Ok(base.clone());
    }
    let Tag::Compound(mut fields) = base.compound(None) else {
        return Err(invalid("invalid smithing base stack"));
    };
    let mut merged = match fields.get("components") {
        Some(Tag::Compound(existing)) => existing.clone(),
        _ => Compound::new(),
    };
    for (key, value) in result.components().iter() {
        let key = String::from_utf16(key.as_utf16())
            .map_err(|_| invalid("invalid recipe component key"))?;
        match key.strip_prefix('!') {
            Some(removed) => {
                merged.remove(removed);
                merged.insert(key.as_str(), value.clone());
            }
            None => {
                merged.remove(&format!("!{key}"));
                merged.insert(key.as_str(), value.clone());
            }
        }
    }
    fields.insert("components", Tag::Compound(merged));
    Item::parse(&fields)
}

pub(crate) fn ingredient_names(
    value: &Value,
    overlay: &DataPackOverlay,
    registry: &RegistrySnapshot,
) -> io::Result<Vec<String>> {
    let values = value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
    let valid = |id: &Identifier| {
        id.to_string() != "minecraft:air"
            && registry
                .id(ITEMS, &id.to_string())
                .and_then(|id| registry.item_metadata(id))
                .is_some_and(|meta| meta.enabled)
    };
    let mut names = Vec::new();
    for value in values {
        let raw = value
            .as_str()
            .ok_or_else(|| invalid("invalid recipe ingredient"))?;
        if let Some(tag) = raw.strip_prefix('#') {
            let items = overlay
                .resolve_tag_with("item", tag, valid)?
                .ok_or_else(|| invalid("missing ingredient tag"))?;
            names.extend(items.into_iter().map(|id| id.to_string()));
        } else {
            let id = Identifier::parse(raw)?;
            if !valid(&id) {
                return Err(invalid("unknown recipe ingredient"));
            }
            names.push(id.to_string());
        }
    }
    if names.is_empty() {
        return Err(invalid("empty recipe ingredient"));
    }
    Ok(names)
}

impl RecipeBook {
    pub fn with_datapacks(&self, overlay: &DataPackOverlay, registry: &RegistrySnapshot) -> Self {
        let mut book = self.clone();
        book.live = None;
        book.generation = GENERATIONS.fetch_add(1, Ordering::Relaxed);
        let custom = overlay.custom_recipes();
        let retain = |name: &str| {
            recipe_retained(
                overlay,
                name,
                Identifier::parse(name).is_ok_and(|id| custom.contains_key(&id)),
            )
        };
        book.recipes.retain(|recipe| retain(&recipe.name));
        book.unavailable.retain(|name| retain(name));
        book.displays.retain(retain);
        book.stations.retain(retain);
        book.unlocks.retain(retain);
        book.station_unlocks.retain(retain);

        let mut definitions = Vec::new();
        for (id, value) in custom {
            let kind = value["type"].as_str().unwrap_or_default();
            if !matches!(
                kind,
                "minecraft:crafting_shaped" | "minecraft:crafting_shapeless"
            ) {
                continue;
            }
            let name = id.to_string();
            let parsed = (|| {
                let mut raw = value.clone();
                if let Some(result) = raw["result"]["id"].as_str() {
                    raw["result"]["id"] = Identifier::parse(result)?.to_string().into();
                }
                let normalize = |value: &mut Value| {
                    *value = serde_json::to_value(ingredient_names(value, overlay, registry)?)?;
                    Ok::<_, io::Error>(())
                };
                if kind == "minecraft:crafting_shaped" {
                    for ingredient in raw["key"]
                        .as_object_mut()
                        .ok_or_else(|| invalid("missing crafting pattern key"))?
                        .values_mut()
                    {
                        normalize(ingredient)?;
                    }
                } else {
                    for ingredient in raw["ingredients"]
                        .as_array_mut()
                        .ok_or_else(|| invalid("missing shapeless ingredients"))?
                    {
                        normalize(ingredient)?;
                    }
                }
                read::Parser {
                    registry,
                    tags: Default::default(),
                }
                .recipe(&raw)
            })();
            match parsed {
                Ok(Some(rule)) => definitions.push(Recipe { name, rule }),
                Ok(None) => {}
                Err(error) => eprintln!("Ignoring recipe {name}: {error}"),
            }
        }
        definitions.append(&mut book.recipes);
        book.recipes = definitions;
        book.by_count = Default::default();
        for (index, recipe) in book.recipes.iter().enumerate() {
            for count in recipe.rule.counts() {
                book.by_count[count].push(index);
            }
        }
        book
    }

    pub(crate) fn attach_datapacks(&mut self, active: crate::play::ActivePackTable<Self>) {
        self.live = Some(active);
    }
}
