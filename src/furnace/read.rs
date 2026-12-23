use super::*;
use serde::Deserialize;
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Dump {
    format: u32,
    protocol: u32,
    data_version: u32,
    kinds: [Kind; 3],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kind {
    fuels: Vec<FuelEntry>,
    recipes: Vec<Cooking>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FuelEntry {
    item: String,
    ticks: i32,
    speed: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cooking {
    id: String,
    ticks: i32,
    experience: f32,
    output: String,
    count: u8,
    input: Vec<String>,
    display: Option<crate::crafting::CookingHeader>,
    unlock: Option<crate::crafting::Unlock>,
}

impl Furnaces {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        const LIMIT: u64 = 4 * 1024 * 1024;
        let mut bytes = Vec::new();
        File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid("oversized furnace snapshot"));
        }
        let dump: Dump = serde_json::from_slice(&bytes)?;
        if dump.format != 1
            || dump.protocol != registry.protocol_version()
            || dump.data_version != registry.data_version()
        {
            return Err(invalid("incompatible furnace snapshot"));
        }
        let mut kinds: [KindData; 3] = Default::default();
        let mut displays = Vec::new();
        let mut unlocks = crate::crafting::RecipeUnlocks::default();
        let machines = [
            FurnaceKind::Furnace,
            FurnaceKind::BlastFurnace,
            FurnaceKind::Smoker,
        ];
        for ((data, kind), machine) in kinds.iter_mut().zip(dump.kinds).zip(machines) {
            if kind.fuels.is_empty() || kind.recipes.is_empty() {
                return Err(invalid("empty furnace data"));
            }
            for entry in kind.fuels {
                let meta = registry
                    .id("minecraft:item", &entry.item)
                    .and_then(|id| registry.item_metadata(id))
                    .ok_or_else(|| invalid("unknown fuel"))?;
                if !meta.enabled
                    || entry.item == "minecraft:air"
                    || entry.ticks < 0
                    || !entry.speed.is_finite()
                    || entry.speed < 0.
                {
                    return Err(invalid("invalid furnace fuel"));
                }
                let remainder = if let Some((id, count)) = meta.crafting_remainder {
                    let name = registry
                        .name("minecraft:item", id)
                        .ok_or_else(|| invalid("missing fuel remainder"))?;
                    let stack = Item::new(name, count)?;
                    stack_limit(&stack, registry)?;
                    Some(stack)
                } else {
                    None
                };
                let fuel = Fuel {
                    ticks: entry.ticks,
                    speed: entry.speed,
                    remainder,
                };
                if data.fuels.insert(entry.item, fuel).is_some() {
                    return Err(invalid("duplicate fuel"));
                }
            }
            for entry in kind.recipes {
                if entry.input.is_empty()
                    || entry.ticks <= 0
                    || !entry.experience.is_finite()
                    || entry.experience < 0.
                    || data
                        .experience
                        .insert(entry.id.clone(), entry.experience)
                        .is_some()
                {
                    return Err(invalid("invalid cooking recipe"));
                }
                let output = Item::new(&entry.output, entry.count)?;
                let limit = stack_limit(&output, registry)?;
                let recipe = Recipe {
                    id: entry.id,
                    output,
                    ticks: entry.ticks,
                    experience: entry.experience,
                    limit,
                    choice: None,
                };
                if let Some(header) = entry.display {
                    displays.push(header.encode(registry, machine, &recipe, &entry.input)?);
                    if let Some(rule) = entry.unlock {
                        unlocks.add(&recipe.id, rule, registry)?;
                    }
                } else if entry.unlock.is_some() {
                    return Err(invalid("cooking trigger has no display"));
                }
                for name in entry.input {
                    stack_limit(&Item::new(&name, 1)?, registry)?;
                    data.recipes.entry(name).or_insert_with(|| recipe.clone());
                }
            }
        }
        displays.sort_unstable_by_key(|entry| entry.id);
        let mut display_index = HashMap::new();
        for (index, entry) in displays.iter().enumerate() {
            if (index != 0 && displays[index - 1].id == entry.id)
                || display_index.insert(entry.recipe.clone(), index).is_some()
            {
                return Err(invalid("duplicate furnace display"));
            }
        }
        Ok(Self {
            kinds,
            displays,
            display_index,
            unlocks,
        })
    }
}
