use super::{Anvils, Input, Rule};
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use serde::Deserialize;
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read},
    path::Path,
};

const LIMIT: u64 = 1024 * 1024;
const ITEMS: &str = "minecraft:item";
const ENCHANTMENTS: &str = "minecraft:enchantment";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    format: u32,
    protocol: u32,
    data_version: u32,
    menu_id: u32,
    items: Vec<Stack>,
    rules: Vec<Entry>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stack {
    name: String,
    title: String,
    stores: bool,
    materials: Vec<String>,
    accepts: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    max: u8,
    fee: i32,
    conflicts: Vec<String>,
}

impl Anvils {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes, registry)
    }
    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        if bytes.len() as u64 > LIMIT {
            return Err(invalid("oversized anvil snapshot"));
        }
        let mut raw: Snapshot =
            serde_json::from_slice(bytes).map_err(|_| invalid("invalid anvil snapshot"))?;
        if raw.format != 1
            || raw.protocol != registry.protocol_version()
            || raw.data_version != registry.data_version()
            || Some(raw.menu_id) != registry.id("minecraft:menu", "minecraft:anvil")
            || !(1..=64).contains(&raw.rules.len())
            // The export covers the base rules. The active registry can
            // contain additional rules supplied by world datapacks.
            || registry
                .entries(ENCHANTMENTS)
                .is_none_or(|v| v.len() < raw.rules.len())
            || registry
                .entries(ITEMS)
                .is_none_or(|v| v.len() != raw.items.len() + 1)
        {
            return Err(invalid("incompatible anvil snapshot"));
        }
        raw.rules.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        let mask = |names: &[String]| -> io::Result<u64> {
            let mut bits = 0;
            for name in names {
                let index = raw
                    .rules
                    .binary_search_by(|r| r.name.cmp(name))
                    .map_err(|_| invalid("missing anvil rule"))?;
                if bits & (1 << index) != 0 {
                    return Err(invalid("duplicate anvil rule reference"));
                }
                bits |= 1 << index;
            }
            Ok(bits)
        };
        let mut rules = Vec::<Rule>::new();
        for (i, r) in raw.rules.iter().enumerate() {
            let conflicts = mask(&r.conflicts)?;
            if registry.id(ENCHANTMENTS, &r.name).is_none()
                || r.max == 0
                || !(1..=1024).contains(&r.fee)
                || conflicts & (1 << i) != 0
                || rules.iter().enumerate().any(|(n, a)| {
                    a.name == r.name || (a.conflicts & (1 << i) != 0) != (conflicts & (1 << n) != 0)
                })
            {
                return Err(invalid("invalid anvil rule"));
            }
            rules.push(Rule {
                name: r.name.clone(),
                max: r.max,
                fee: r.fee,
                conflicts,
            });
        }
        let mut items = HashMap::new();
        for mut item in raw.items {
            item.materials.sort_unstable();
            if item.name == "minecraft:air"
                || registry.id(ITEMS, &item.name).is_none()
                || items.contains_key(&item.name)
                || item.title.len() > 512
                || item.materials.windows(2).any(|p| p[0] == p[1])
                || item
                    .materials
                    .iter()
                    .any(|n| n == "minecraft:air" || registry.id(ITEMS, n).is_none())
            {
                return Err(invalid("invalid anvil item"));
            }
            items.insert(
                item.name,
                Input {
                    title: item.title,
                    stores: item.stores,
                    materials: item.materials,
                    accepts: mask(&item.accepts)?,
                },
            );
        }
        Ok(Self { items, rules })
    }
}
