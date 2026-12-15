//! Vanilla stonecutting options and the client recipe property sets.
//! Recipe indices are local to an input item. Preserve the order of
//! RecipeManager.getSynchronizedStonecutterRecipes throughout.
use crate::menu;
use crate::player_data::Item;
use crate::protocol::{invalid, put_string, put_varint};
use crate::registry::RegistrySnapshot;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io::{self, Read},
    path::Path,
};

pub const VANILLA_STONECUTTER: &str = "target/registry/stonecutter.json";
pub const UPDATE_RECIPES: u32 = 136;
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    format: u32,
    protocol: u32,
    data_version: u32,
    packet: u32,
    menu_id: u32,
    properties: BTreeMap<String, Vec<String>>,
    rules: Vec<Rule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    name: String,
    input: String,
    output: String,
    count: u8,
}

#[derive(Debug)]
pub struct OptionDisplay {
    pub recipe: String,
    pub result: Item,
}

#[derive(Debug)]
pub struct Stonecutters {
    inputs: HashMap<String, Vec<OptionDisplay>>,
    update: Vec<u8>,
}

impl Stonecutters {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes, registry)
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("oversized stonecutter snapshot"));
        }
        let data: Snapshot =
            serde_json::from_slice(bytes).map_err(|_| invalid("invalid stonecutter snapshot"))?;
        if data.format != 1
            || data.protocol != registry.protocol_version()
            || data.data_version != registry.data_version()
            || Some(data.menu_id) != registry.id("minecraft:menu", "minecraft:stonecutter")
            || data.packet != UPDATE_RECIPES
            || !(1..=1024).contains(&data.rules.len())
            || data.properties.len() != 9
        {
            return Err(invalid("incompatible stonecutter snapshot"));
        }
        let display = registry
            .id("minecraft:slot_display", "minecraft:item_stack")
            .ok_or_else(|| invalid("unknown slot display"))?;
        let id = |name: &str| -> io::Result<usize> {
            let id = registry
                .id("minecraft:item", name)
                .ok_or_else(|| invalid("unknown recipe item"))?;
            if name == "minecraft:air" || registry.item_metadata(id).is_none_or(|m| !m.enabled) {
                return Err(invalid("unavailable recipe item"));
            }
            Ok(id as usize)
        };
        let mut update = Vec::new();
        put_varint(&mut update, data.properties.len());
        // RecipePropertySet is unordered. Encode each once, in registry order.
        for (key, entries) in &data.properties {
            if !matches!(
                key.as_str(),
                "minecraft:smithing_base"
                    | "minecraft:smithing_template"
                    | "minecraft:smithing_addition"
                    | "minecraft:furnace_input"
                    | "minecraft:blast_furnace_input"
                    | "minecraft:smoker_input"
                    | "minecraft:campfire_input"
                    | "minecraft:brewing_input"
                    | "minecraft:brewing_reagent"
            ) || entries.is_empty()
            {
                return Err(invalid("invalid recipe property set"));
            }
            put_string(&mut update, key);
            put_varint(&mut update, entries.len());
            let mut last = None;
            for entry in entries {
                let next = id(entry)?;
                if last.is_some_and(|n| n >= next) {
                    return Err(invalid("duplicate or unordered recipe property"));
                }
                put_varint(&mut update, next);
                last = Some(next);
            }
        }

        put_varint(&mut update, data.rules.len());
        let mut inputs = HashMap::<String, Vec<OptionDisplay>>::new();
        let mut names = HashSet::new();
        for rule in data.rules {
            if !names.insert(rule.name.clone())
                || registry.id("minecraft:recipe", &rule.name).is_none()
            {
                return Err(invalid("unknown or duplicate stonecutter recipe"));
            }
            let result = Item::new(&rule.output, rule.count)?;
            menu::metadata(registry, &result)?;
            // Ingredient.CONTENTS_STREAM_CODEC encodes a direct holder set
            // with size + 1. Every stock recipe has one direct input.
            put_varint(&mut update, 2);
            put_varint(&mut update, id(&rule.input)?);
            put_varint(&mut update, display as usize);
            // ItemStackTemplate sends the item ID before the count.
            put_varint(&mut update, id(&rule.output)?);
            put_varint(&mut update, usize::from(rule.count));
            update.extend([0, 0]);
            inputs.entry(rule.input).or_default().push(OptionDisplay {
                recipe: rule.name,
                result,
            });
        }
        Ok(Self { inputs, update })
    }

    pub fn options(&self, item: &Item) -> &[OptionDisplay] {
        self.inputs.get(&item.id).map_or(&[], Vec::as_slice)
    }

    /// ClientboundUpdateRecipesPacket body with property sets and displays.
    pub fn update_packet(&self) -> &[u8] {
        &self.update
    }
}
