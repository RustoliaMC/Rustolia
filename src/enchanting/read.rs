use super::{Enchanting, Input, REGISTRY, Rule};
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use serde::Deserialize;
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

const MAX_BYTES: u64 = 512 * 1024;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    format: u32,
    data_version: u32,
    protocol: u32,
    menu_id: u32,
    items: Vec<Stack>,
    rules: Vec<Entry>,
    providers: Vec<u32>,
    transmitters: Vec<u32>,
    full: Vec<u32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stack {
    name: String,
    value: i32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    weight: i32,
    costs: Vec<[i32; 2]>,
    primary: Vec<usize>,
    conflicts: Vec<usize>,
}

impl Enchanting {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes, registry)
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("oversize enchanting data"));
        }
        let raw: Snapshot =
            serde_json::from_slice(bytes).map_err(|_| invalid("invalid enchanting data"))?;
        if raw.format != 1
            || raw.data_version != registry.data_version()
            || raw.protocol != registry.protocol_version()
            || raw.menu_id != crate::menu::ENCHANTMENT
            || Some(raw.menu_id) != registry.id("minecraft:menu", "minecraft:enchantment")
            || !(1..=64).contains(&raw.rules.len())
            || raw.items.is_empty()
        {
            return Err(invalid("incompatible enchanting snapshot"));
        }
        let items = registry
            .entries("minecraft:item")
            .ok_or_else(|| invalid("missing item registry"))?;
        let mut inputs = vec![Input::default(); items.len()];
        let mut ids = Vec::new();
        let mut book = None;
        for stack in raw.items {
            let id = registry
                .id("minecraft:item", &stack.name)
                .ok_or_else(|| invalid("unknown enchantable item"))? as usize;
            if inputs[id].value != 0 || !(1..=255).contains(&stack.value) {
                return Err(invalid("invalid enchantability"));
            }
            if stack.name == "minecraft:book" {
                book = Some(id);
            }
            inputs[id].value = stack.value;
            ids.push(id);
        }
        let book = book.ok_or_else(|| invalid("missing book"))?;
        let size = raw.rules.len();
        let mut rules: Vec<Rule> = Vec::new();
        for (index, entry) in raw.rules.into_iter().enumerate() {
            let id = registry
                .id(REGISTRY, &entry.name)
                .ok_or_else(|| invalid("unknown table enchantment"))?;
            if rules.iter().any(|r| r.id == id)
                || !(1..=1024).contains(&entry.weight)
                || !(1..=255).contains(&entry.costs.len())
                // Vanilla Quick Charge III has an intentionally empty 52..=50 interval.
                || entry.costs.iter().flatten().any(|&value| value < 0)
            {
                return Err(invalid("invalid enchantment rule"));
            }
            let mask = 1u64 << index;
            for i in entry.primary {
                let input =
                    &mut inputs[*ids.get(i).ok_or_else(|| invalid("invalid primary item"))?];
                if input.primary & mask != 0 {
                    return Err(invalid("duplicate primary item"));
                }
                input.primary |= mask;
            }
            if inputs[book].primary & mask == 0 {
                return Err(invalid("book cannot receive table enchantment"));
            }
            let mut conflicts = 0u64;
            for i in entry.conflicts {
                if i >= size || conflicts & (1 << i) != 0 {
                    return Err(invalid("invalid conflict index"));
                }
                conflicts |= 1 << i;
            }
            if conflicts & mask == 0
                || rules
                    .iter()
                    .enumerate()
                    .any(|(i, rule)| (rule.conflicts & mask != 0) != (conflicts & (1 << i) != 0))
            {
                return Err(invalid("inconsistent enchantment conflicts"));
            }
            rules.push(Rule {
                id,
                weight: entry.weight,
                costs: entry.costs,
                conflicts,
            });
        }
        let mut shelves = vec![0; registry.block_states().len()];
        for (flag, states) in [(1, raw.providers), (2, raw.transmitters), (4, raw.full)] {
            if states.is_empty() {
                return Err(invalid("empty enchanting block list"));
            }
            for id in states {
                let flags = shelves
                    .get_mut(id as usize)
                    .ok_or_else(|| invalid("unknown enchanting block state"))?;
                if *flags & flag != 0
                    || flag == 4
                        && registry.block_state(id).unwrap().name != "minecraft:chiseled_bookshelf"
                {
                    return Err(invalid("invalid enchanting block state"));
                }
                *flags |= flag;
            }
        }
        Ok(Self {
            menu_id: raw.menu_id,
            inputs,
            rules,
            shelves,
            loaded_enchantments: registry.enchantment_packet().map(<[u8]>::to_vec),
        })
    }
}
