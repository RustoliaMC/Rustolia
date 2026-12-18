//! Vanilla smithing templates, recipe property sets and registered armor trims.
//! The client can suggest slot changes but cannot choose a recipe or result.
use crate::menu;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, Read},
    path::Path,
};

pub const VANILLA_SMITHING: &str = "target/registry/smithing.json";
const MAX_BYTES: u64 = 128 * 1024;
pub(crate) const TRIM: &str = "minecraft:trim";
pub(crate) const MATERIAL: &str = "minecraft:trim_material";
pub(crate) const PATTERN: &str = "minecraft:trim_pattern";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArmorTrim {
    pub material: String,
    pub pattern: String,
}

impl ArmorTrim {
    pub(crate) fn parse(fields: &Compound, registry: Option<&RegistrySnapshot>) -> Option<Self> {
        let read = |key, table| {
            let Tag::String(value) = fields.get(key)? else {
                return None;
            };
            let name = String::from_utf16(value.as_utf16()).ok()?;
            if let Some(registry) = registry {
                registry.id(table, &name)?;
            } else {
                let path = name.strip_prefix("minecraft:")?;
                if path.is_empty() || !path.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                    return None;
                }
            }
            Some(name)
        };
        // Inline holders use a different codec and can carry arbitrary text.
        if fields.len() != 2 {
            return None;
        }
        Some(Self {
            material: read("material", MATERIAL)?,
            pattern: read("pattern", PATTERN)?,
        })
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    format: u32,
    protocol: u32,
    data_version: u32,
    menu_id: u32,
    slots: [Vec<String>; 3],
    materials: HashMap<String, String>,
    rules: Vec<Rule>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    name: String,
    inputs: [Vec<String>; 3],
    pattern: Option<String>,
    transform: Option<String>,
    #[serde(skip)]
    count: Option<u8>,
    /// Datapack transform result whose component patch merges onto the base.
    #[serde(skip)]
    patch: Option<Item>,
}

#[derive(Clone, Debug)]
pub struct Smithing(Snapshot);

impl Smithing {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes, registry)
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("oversized smithing snapshot"));
        }
        let data: Snapshot =
            serde_json::from_slice(bytes).map_err(|_| invalid("invalid smithing snapshot"))?;
        if data.format != 1
            || data.protocol != registry.protocol_version()
            || data.data_version != registry.data_version()
            || Some(data.menu_id) != registry.id("minecraft:menu", "minecraft:smithing")
            || !(1..=64).contains(&data.rules.len())
            || data.materials.len() != data.slots[2].len()
            || data.materials.iter().any(|(item, material)| {
                !data.slots[2].contains(item) || registry.id(MATERIAL, material).is_none()
            })
        {
            return Err(invalid("incompatible smithing snapshot"));
        }
        let meta = |name: &str| {
            let item = Item::new(name, 1)?;
            if item.id != name {
                return Err(invalid("unqualified smithing item"));
            }
            menu::metadata(registry, &item)
        };
        for (index, slot) in data.slots.iter().enumerate() {
            let mut names = HashSet::new();
            if !(1..=64).contains(&slot.len()) {
                return Err(invalid("invalid smithing slot"));
            }
            for name in slot {
                if !names.insert(name)
                    || (meta(name)?.max_stack_size != 1 && index == 1)
                    || !data
                        .rules
                        .iter()
                        .any(|rule| rule.inputs[index].contains(name))
                {
                    return Err(invalid("invalid smithing ingredient"));
                }
            }
        }
        let mut seen = HashSet::new();
        for rule in &data.rules {
            if !seen.insert(&rule.name) || registry.id("minecraft:recipe", &rule.name).is_none() {
                return Err(invalid("unknown or duplicate smithing recipe"));
            }
            for (ingredients, slot) in rule.inputs.iter().zip(&data.slots) {
                if ingredients.is_empty() || ingredients.iter().any(|name| !slot.contains(name)) {
                    return Err(invalid("invalid smithing property set"));
                }
            }
            match (&rule.pattern, &rule.transform) {
                (Some(pattern), None) if registry.id(PATTERN, pattern).is_some() => (),
                (None, Some(name)) if meta(name)?.max_stack_size == 1 => (),
                _ => return Err(invalid("invalid smithing output")),
            }
        }
        Ok(Self(data))
    }

    pub fn with_datapacks(
        &self,
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
    ) -> Self {
        use crate::crafting::{ingredient_names, recipe_result, recipe_retained};
        let mut next = self.clone();
        let definitions = overlay.custom_recipes();
        next.0.rules.retain(|rule| {
            let replaced = crate::data_core::Identifier::parse(&rule.name)
                .is_ok_and(|id| definitions.contains_key(&id));
            recipe_retained(overlay, &rule.name, replaced)
        });
        let mut rules = Vec::new();
        for (id, raw) in definitions {
            let transform = match raw["type"].as_str() {
                Some("minecraft:smithing_transform") => true,
                Some("minecraft:smithing_trim") => false,
                _ => continue,
            };
            let parsed = (|| {
                let inputs = ["template", "base", "addition"]
                    .map(|key| ingredient_names(&raw[key], overlay, registry));
                let [template, base, addition] = inputs;
                let (pattern, result) = if transform {
                    (None, Some(recipe_result(&raw["result"], registry)?))
                } else {
                    let pattern = raw["pattern"]
                        .as_str()
                        .ok_or_else(|| invalid("missing smithing trim pattern"))?;
                    let pattern = crate::data_core::Identifier::parse(pattern)?.to_string();
                    registry
                        .id(PATTERN, &pattern)
                        .ok_or_else(|| invalid("unknown smithing trim pattern"))?;
                    (Some(pattern), None)
                };
                Ok::<_, io::Error>(Rule {
                    name: id.to_string(),
                    inputs: [template?, base?, addition?],
                    pattern,
                    count: result.as_ref().map(|item| item.count),
                    transform: result.as_ref().map(|item| item.id.clone()),
                    patch: result.filter(|item| !item.components().is_empty()),
                })
            })();
            match parsed {
                Ok(rule) => rules.push(rule),
                Err(error) => eprintln!("Ignoring smithing recipe {id}: {error}"),
            }
        }
        rules.append(&mut next.0.rules);
        next.0.rules = rules;
        for (index, slot) in next.0.slots.iter_mut().enumerate() {
            *slot = next
                .0
                .rules
                .iter()
                .flat_map(|rule| rule.inputs[index].iter())
                .cloned()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
        }
        next
    }

    pub fn accepted(&self, slot: usize) -> &[String] {
        self.0.slots.get(slot).map_or(&[], Vec::as_slice)
    }

    pub fn may_place(&self, slot: usize, item: &Item) -> bool {
        self.accepted(slot).contains(&item.id)
    }

    /// Resolve a smithing input without spending it. Vanilla transform
    /// recipes apply the base component patch to the new item's defaults.
    pub fn resolve(
        &self,
        template: &Item,
        base: &Item,
        addition: &Item,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Item>> {
        Ok(self
            .resolve_named(template, base, addition, registry)?
            .map(|(_, output)| output))
    }

    pub(crate) fn resolve_named(
        &self,
        template: &Item,
        base: &Item,
        addition: &Item,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<(&str, Item)>> {
        let inputs = [template, base, addition];
        for item in inputs {
            menu::metadata(registry, item)?;
        }
        let Some(rule) = self.0.rules.iter().find(|rule| {
            rule.inputs
                .iter()
                .zip(inputs)
                .all(|(set, item)| set.contains(&item.id))
        }) else {
            return Ok(None);
        };
        let mut output = base.clone();
        output.count = rule.count.unwrap_or(1);
        if let Some(pattern) = &rule.pattern {
            let Some(material) = self.0.materials.get(&addition.id) else {
                return Ok(None);
            };
            if base
                .trim()
                .is_some_and(|old| old.material == *material && old.pattern == *pattern)
            {
                return Ok(None);
            }
            output.set_trim(material, pattern, registry)?;
        } else if let Some(name) = &rule.transform {
            output.id.clone_from(name);
            if let Some(patch) = &rule.patch {
                let count = output.count;
                output = crate::crafting::merge_result_patch(&output, patch)?;
                output.count = count;
            }
        }
        menu::metadata(registry, &output)?;
        Ok(Some((&rule.name, output)))
    }
}
