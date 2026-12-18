//! Resolved 26.3 brewing recipe predicates, brewing fuel and vanilla
//! potion contents. Inline effects and custom colors stay opaque.
mod save;
mod stand;
pub use stand::{BrewingStand, Tick};

use crate::menu;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub const VANILLA_BREWING: &str = "target/registry/brewing.json";
pub(crate) const CONTENTS: &str = "minecraft:potion_contents";
pub(crate) const POTIONS: &str = "minecraft:potion";
pub const STAND: &str = "minecraft:brewing_stand";
const MAX_BYTES: u64 = 256 * 1024;

pub(crate) fn potion_name(
    fields: &Compound,
    registry: Option<&RegistrySnapshot>,
) -> Option<String> {
    if fields.len() != 1 {
        return None;
    }
    let Tag::String(value) = fields.get("potion")? else {
        return None;
    };
    let name = String::from_utf16(value.as_utf16()).ok()?;
    if let Some(registry) = registry {
        registry.id(POTIONS, &name)?;
    } else {
        let id = name.strip_prefix("minecraft:")?;
        if id.is_empty() || !id.bytes().all(|c| c.is_ascii_lowercase() || c == b'_') {
            return None;
        }
    }
    Some(name)
}

impl BrewingStand {
    pub(crate) fn normalize_java_timers(&mut self) {
        self.data[2] = self.data[2].max(self.data[0]);
        self.data[3] = self.data[3].max(self.data[1]);
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub effect: String,
    pub duration: i32,
    pub amplifier: u8,
    pub ambient: bool,
    pub visible: bool,
    pub icon: bool,
    pub instant: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fuel {
    item: String,
    uses: i32,
    speed: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mix {
    recipe: String,
    input: String,
    potion: String,
    reagent: String,
    output: String,
    result: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    format: u32,
    protocol: u32,
    data_version: u32,
    menu_id: u32,
    bottles: Vec<String>,
    reagents: Vec<String>,
    fuels: Vec<Fuel>,
    remainders: HashMap<String, String>,
    potions: HashMap<String, Vec<Effect>>,
    mixes: Vec<Mix>,
}

type ByReagent = HashMap<String, Item>;

#[derive(Debug)]
pub struct Brewing {
    bottles: HashSet<String>,
    reagents: HashSet<String>,
    fuels: HashMap<String, Fuel>,
    remainders: HashMap<String, Item>,
    potions: HashMap<String, Vec<Effect>>,
    mixes: HashMap<String, HashMap<String, ByReagent>>,
}

impl Brewing {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes, registry)
    }
    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("oversized brewing snapshot"));
        }
        let data: Snapshot =
            serde_json::from_slice(bytes).map_err(|_| invalid("invalid brewing snapshot"))?;
        if data.format != 1
            || data.protocol != registry.protocol_version()
            || data.data_version != registry.data_version()
            || registry.id("minecraft:menu", STAND) != Some(data.menu_id)
            || !(1..=64).contains(&data.potions.len())
            || !registry
                .entries(POTIONS)
                .is_some_and(|names| names.len() == data.potions.len())
            || !(1..=1024).contains(&data.mixes.len())
            || !(1..=8).contains(&data.fuels.len())
        {
            return Err(invalid("incompatible brewing snapshot"));
        }
        let item = |name: &str| -> io::Result<Item> {
            let stack = Item::new(name, 1)?;
            if stack.id != name {
                return Err(invalid("unqualified brewing item"));
            }
            menu::metadata(registry, &stack)?;
            Ok(stack)
        };
        let items = |names: Vec<String>| -> io::Result<HashSet<String>> {
            let mut set = HashSet::new();
            if !(1..=64).contains(&names.len()) {
                return Err(invalid("invalid brewing property set"));
            }
            for name in names {
                item(&name)?;
                if !set.insert(name) {
                    return Err(invalid("duplicate brewing item"));
                }
            }
            Ok(set)
        };
        let bottles = items(data.bottles)?;
        let reagents = items(data.reagents)?;
        let mut fuels = HashMap::new();
        for fuel in data.fuels {
            item(&fuel.item)?;
            if !(1..=32767).contains(&fuel.uses)
                || !(0.02..=400.).contains(&fuel.speed)
                || fuels.insert(fuel.item.clone(), fuel).is_some()
            {
                return Err(invalid("invalid brewing fuel"));
            }
        }
        let mut remainders = HashMap::new();
        for (name, remainder) in data.remainders {
            if !fuels.contains_key(&name) && !reagents.contains(&name) {
                return Err(invalid("unknown brewing remainder"));
            }
            remainders.insert(name, item(&remainder)?);
        }
        for (name, effects) in &data.potions {
            if registry.id(POTIONS, name).is_none()
                || effects.len() > 8
                || effects.iter().any(|e| {
                    registry.id("minecraft:mob_effect", &e.effect).is_none()
                        || !(1..=72000).contains(&e.duration)
                        || e.amplifier > 10
                })
            {
                return Err(invalid("invalid registered potion effect"));
            }
        }
        let mut recipes = HashSet::new();
        let mut mixes = HashMap::<String, HashMap<String, ByReagent>>::new();
        for mix in data.mixes {
            if !recipes.insert(mix.recipe.clone())
                || registry.id("minecraft:recipe", &mix.recipe).is_none()
                || !bottles.contains(&mix.input)
                || !bottles.contains(&mix.output)
                || !data.potions.contains_key(&mix.potion)
                || !data.potions.contains_key(&mix.result)
                || !reagents.contains(&mix.reagent)
            {
                return Err(invalid("invalid brewing rule"));
            }
            let mut result = item(&mix.output)?;
            result.set_potion(&mix.result, registry)?;
            if mixes
                .entry(mix.input)
                .or_default()
                .entry(mix.potion)
                .or_default()
                .insert(mix.reagent, result)
                .is_some()
            {
                return Err(invalid("duplicate brewing rule"));
            }
        }
        Ok(Self {
            bottles,
            reagents,
            fuels,
            remainders,
            potions: data.potions,
            mixes,
        })
    }

    pub fn effects(&self, potion: &str) -> Option<&[Effect]> {
        self.potions.get(potion).map(Vec::as_slice)
    }
    pub fn is_bottle(&self, item: &Item) -> bool {
        self.bottles.contains(&item.id)
    }
    pub fn is_reagent(&self, item: &Item) -> bool {
        self.reagents.contains(&item.id)
    }
    pub fn is_fuel(&self, item: &Item) -> bool {
        self.fuels.contains_key(&item.id)
    }

    /// BrewingRecipe creates its output template without copying an input patch.
    pub fn resolve(&self, bottle: &Item, reagent: &Item) -> Option<&Item> {
        self.mixes
            .get(&bottle.id)?
            .get(&bottle.base_potion()?)?
            .get(&reagent.id)
    }
}
