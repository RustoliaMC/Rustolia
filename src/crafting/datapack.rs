use super::*;
use crate::components::DataComponentPatch;
use crate::data_core::Identifier;
use crate::datapack::DataPackOverlay;
use crate::furnace::{FurnaceKind, Furnaces};
use crate::nbt::{Compound, Tag};
use crate::stonecutter::OptionDisplay;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};

static GENERATIONS: AtomicU64 = AtomicU64::new(1);

pub(super) fn ingredient_tag(value: &Value) -> io::Result<Option<String>> {
    value.as_str().and_then(|name| name.strip_prefix('#'))
        .map(|tag| Identifier::parse(tag).map(|id| id.to_string())).transpose()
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

/// Finalize one generation before publication. Display IDs and groups are
/// global across crafting, cooking and the two station menus.
pub(crate) struct ActiveRecipes {
    pub book: RecipeBook,
    pub cooking: Furnaces,
    pub brewing: Vec<crate::brewing::BrewingRule>,
    pub stonecutting: Vec<(Vec<String>, Option<String>, OptionDisplay)>,
    pub smithing: Vec<crate::smithing::Rule>,
    pub properties: BTreeMap<&'static str, BTreeSet<u32>>,
}

impl ActiveRecipes {
    pub(crate) fn build(overlay: &DataPackOverlay, registry: &RegistrySnapshot) -> Self {
        Self::with_definitions(overlay, registry, overlay.active_recipes(), None)
    }

    fn empty() -> Self {
        Self {
            book: RecipeBook {
                generation: GENERATIONS.fetch_add(1, Ordering::Relaxed),
                ..Default::default()
            },
            cooking: Furnaces::default(),
            brewing: Vec::new(),
            stonecutting: Vec::new(),
            smithing: Vec::new(),
            properties: [
                "minecraft:smithing_template", "minecraft:smithing_base", "minecraft:smithing_addition",
                "minecraft:furnace_input", "minecraft:blast_furnace_input", "minecraft:smoker_input",
                "minecraft:campfire_input", "minecraft:brewing_input", "minecraft:brewing_reagent",
            ].into_iter().map(|key| (key, BTreeSet::new())).collect(),
        }
    }

    pub(crate) fn validate_runtime(
        overlay: &DataPackOverlay,
        registry: &RegistrySnapshot,
        id: &Identifier,
        recipe: &Value,
        predicate: Option<&RecipePredicate>,
    ) -> io::Result<()> {
        let parser = read::Parser { registry, overlay: Some(overlay), tags: Default::default(), predicate };
        let mut active = Self::empty();
        active.add(&parser, overlay, id, recipe, 0, None)?;
        if !active.book.unavailable.is_empty() {
            return Err(invalid("unsupported runtime recipe"));
        }
        Ok(())
    }

    pub(crate) fn with_definitions<'a>(
        overlay: &DataPackOverlay,
        registry: &RegistrySnapshot,
        definitions: impl IntoIterator<Item = (&'a Identifier, &'a Value)>,
        predicate: Option<&RecipePredicate>,
    ) -> Self {
        let mut active = Self::empty();
        let parser = read::Parser {
            registry,
            overlay: Some(overlay),
            tags: Default::default(),
            predicate,
        };
        let mut groups = HashMap::new();
        let mut next = 0;
        for (id, raw) in definitions {
            let group = raw["group"].as_str().filter(|g| !g.is_empty());
            let group_id = group.map(|g| groups.get(g).copied().unwrap_or(groups.len() as u32));
            match active.add(&parser, overlay, id, raw, next, group_id) {
                Ok(count) => {
                    next += count;
                    if let (Some(group), Some(index)) = (group, group_id) {
                        groups.insert(group, index);
                    }
                }
                Err(error) => eprintln!("Ignoring recipe {id}: {error}"),
            }
        }
        active.add_unlocks(overlay, registry);
        active
    }

    fn add(
        &mut self,
        parser: &read::Parser<'_>,
        overlay: &DataPackOverlay,
        id: &Identifier,
        raw: &Value,
        next: u32,
        group: Option<u32>,
    ) -> io::Result<u32> {
        let registry = parser.registry;
        let name = id.to_string();
        let serializer = raw["type"].as_str().ok_or_else(|| invalid("missing recipe type"))?;
        let kind = Identifier::parse(serializer)?;
        if kind.namespace() != "minecraft" {
            return Err(invalid("unknown recipe namespace"));
        }
        let normalized = || {
            let mut value = raw.clone();
            value["type"] = kind.to_string().into();
            if let Some(result) = raw["result"].as_str() {
                value["result"] = serde_json::json!({"id": result});
            }
            value
        };
        let property_items = |ordinary: &[String], arbitrary: bool| {
            if arbitrary {
                registry.entries(ITEMS).unwrap_or_default().iter().enumerate()
                    .filter(|(id, name)| *name != "minecraft:air"
                        && registry.item_metadata(*id as u32).is_some_and(|meta| meta.enabled))
                    .map(|(_, name)| name.clone()).collect()
            } else {
                ordinary.to_vec()
            }
        };
        match kind.path() {
            "smelting" | "blasting" | "smoking" | "campfire_cooking" => {
                let (machine, key, ticks) = match kind.path() {
                    "smelting" => (Some(FurnaceKind::Furnace), "minecraft:furnace_input", 200),
                    "blasting" => (Some(FurnaceKind::BlastFurnace), "minecraft:blast_furnace_input", 100),
                    "smoking" => (Some(FurnaceKind::Smoker), "minecraft:smoker_input", 100),
                    _ => (None, "minecraft:campfire_input", 600),
                };
                let (inputs, recipe) = Furnaces::parse_cooking(id, raw, ticks, overlay, registry, parser.predicate)?;
                let display = machine.map(|machine| {
                    CookingHeader::active(next, group, raw)?
                        .encode_active(registry, machine, &recipe, &inputs)
                }).transpose()?;
                self.property(key, &property_items(&inputs, recipe.has_predicate()), registry);
                self.cooking.add_recipe(machine.zip(display), inputs, recipe);
                Ok(u32::from(machine.is_some()))
            }
            "brewing" => {
                let rule = crate::brewing::BrewingRule::parse(raw, overlay, registry, parser.predicate)?;
                for (key, ingredient) in [("minecraft:brewing_input", &rule.input), ("minecraft:brewing_reagent", &rule.reagent)] {
                    self.property(key, &property_items(&ingredient.items, ingredient.has_predicate()), registry);
                }
                self.brewing.push(rule);
                Ok(0)
            }
            "stonecutting" | "smithing_transform" | "smithing_trim" => {
                let raw = normalized();
                use display::Station;
                let station = parser.station(&raw)?;
                self.book.stations.add_station(
                    registry, &name, next, raw["show_notification"].as_bool().unwrap_or(true),
                    &station, group,
                )?;
                let names = |input: &Ingredient| {
                    let names = input.0.ids.iter().map(|&id| {
                        registry.name(ITEMS, id).expect("validated item").to_owned()
                    }).collect::<Vec<_>>();
                    property_items(&names, input.0.constraint.as_ref().is_some_and(StackChoice::is_predicate))
                };
                let (inputs, pattern, result) = match station {
                    Station::Stonecut(input, result) => {
                        self.stonecutting.push((
                            names(&input),
                            input.0.tag.clone(),
                            OptionDisplay { recipe: name, result, choice: input.0.constraint.clone() },
                        ));
                        return Ok(1);
                    }
                    Station::Upgrade(inputs, output) => (inputs, None, Some(output)),
                    Station::Trim(inputs, pattern) => {
                        let key = registry.name(crate::smithing::PATTERN, pattern)
                            .expect("validated trim pattern");
                        (inputs, Some(key.to_owned()), None)
                    }
                };
                let constraints = inputs.each_ref().map(|input| input.0.constraint.clone());
                let inputs = inputs.each_ref().map(names);
                let keys = [
                    "minecraft:smithing_template",
                    "minecraft:smithing_base",
                    "minecraft:smithing_addition",
                ];
                for (key, items) in keys.into_iter().zip(&inputs) {
                    self.property(key, items, registry);
                }
                self.smithing.push(crate::smithing::Rule::active(name, inputs, constraints, pattern, result));
                Ok(1)
            }
            path if path.starts_with("crafting_") => {
                let raw = normalized();
                let Some(rule) = parser.recipe(&raw)? else {
                    self.book.unavailable.push(name);
                    return Ok(0);
                };
                let count = self.book.displays
                    .add_active(registry, &name, &rule, &raw, next, group)?;
                for size in rule.counts() {
                    let candidates = &mut self.book.by_count[size];
                    let index = self.book.recipes.len();
                    if raw["rustolia_runtime"].as_bool() == Some(true) {
                        candidates.insert(0, index);
                    } else {
                        candidates.push(index);
                    }
                }
                self.book.recipes.push(Recipe { name, rule });
                Ok(count)
            }
            _ => Err(invalid("unknown recipe serializer")),
        }
    }

    fn property(&mut self, key: &'static str, names: &[String], registry: &RegistrySnapshot) {
        self.properties.get_mut(key).expect("known recipe property")
            .extend(names.iter().filter_map(|name| registry.id(ITEMS, name)));
    }

    // The legacy recipe-only listener needs the same tag binding as the
    // advancement rewards. A recipe without an advancement has no trigger.
    fn add_unlocks(&mut self, overlay: &DataPackOverlay, registry: &RegistrySnapshot) {
        for raw in overlay.recipe_advancements().into_values() {
            let Some(recipes) = raw["rewards"]["recipes"].as_array() else { continue };
            let Some(criteria) = raw["criteria"].as_object() else { continue };
            if raw["requirements"].as_array().is_some_and(|groups| groups.len() != 1) {
                continue;
            }
            let mut items = BTreeSet::new();
            let mut unlock = Unlock::default();
            for criterion in criteria.values() {
                let conditions = &criterion["conditions"];
                match criterion["trigger"].as_str() {
                    Some("minecraft:inventory_changed") => {
                        if let Some(min) = conditions["slots"]["occupied"].get("min") {
                            unlock.occupied = min.as_u64().and_then(|value| value.try_into().ok());
                        }
                        if let Some([item]) = conditions["items"].as_array().map(Vec::as_slice)
                            && let Ok(names) = ingredient_names(&item["items"], overlay, registry) {
                            items.extend(names);
                        }
                    }
                    Some("minecraft:tick") => unlock.tick = true,
                    Some("minecraft:enter_block") if conditions["blocks"] == "minecraft:water" => unlock.water = true,
                    _ => {}
                }
            }
            unlock.items = items.into_iter().collect();
            for raw_name in recipes.iter().filter_map(Value::as_str) {
                let Ok(id) = Identifier::parse(raw_name) else { continue };
                let name = &id.to_string();
                let target = if !self.book.displays_for(name).is_empty() {
                    &mut self.book.unlocks
                } else if !self.book.station_displays_for(name).is_empty() {
                    &mut self.book.station_unlocks
                } else if !self.cooking.displays_for(name).is_empty() {
                    &mut self.cooking.unlocks
                } else {
                    continue;
                };
                let _ = target.add(name, unlock.clone(), registry);
            }
        }
    }
}

impl RecipeBook {
    pub fn with_datapacks(&self, overlay: &DataPackOverlay, registry: &RegistrySnapshot) -> Self {
        ActiveRecipes::build(overlay, registry).book
    }

    pub(crate) fn attach_datapacks(&mut self, active: crate::play::ActivePackTable<Self>) {
        self.live = Some(active);
    }
}

#[cfg(test)]
#[path = "reload_tests.rs"]
mod reload_tests;
