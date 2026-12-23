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
use std::sync::Arc;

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

#[derive(Clone, Debug, Deserialize)]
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

#[derive(Clone)]
struct BrewingRegistry(Arc<RegistrySnapshot>);

impl std::fmt::Debug for BrewingRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("BrewingRegistry")
            .field(&self.0.data_version())
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct Brewing {
    providers: crate::furnace::FuelProviders,
    rules: Option<Vec<BrewingRule>>,
    live: Option<crate::play::ActivePackTable<Self>>,
    registry: Option<BrewingRegistry>,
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
            providers: Default::default(),
            rules: None,
            live: None,
            registry: None,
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
        let active = self.active();
        let table = active.as_deref().unwrap_or(self);
        table.bottles.contains(&item.id) || table.rules.iter().flatten().any(|rule| {
            rule.input.choice.as_ref().is_some_and(|choice| choice.test(item))
        })
    }
    pub fn is_reagent(&self, item: &Item) -> bool {
        let active = self.active();
        let table = active.as_deref().unwrap_or(self);
        table.reagents.contains(&item.id) || table.rules.iter().flatten().any(|rule| {
            rule.reagent.choice.as_ref().is_some_and(|choice| choice.test(item))
        })
    }
    pub fn is_fuel(&self, item: &Item) -> bool {
        self.fuel(item, None, &[]).is_some()
    }

    fn fuel(
        &self,
        item: &Item,
        site: Option<&crate::furnace::FuelSite<'_>>,
        slots: &[Option<Item>],
    ) -> Option<(i32, f32)> {
        if let Some(active) = self.active() {
            return active.fuel(item, site, slots);
        }
        let default = self.fuels.get(&item.id).map(|f| (f.uses, f.speed));
        self.providers.resolve(item, STAND, crate::furnace::BREWING_FUEL, default, site, slots)
    }

    pub(crate) fn active(&self) -> Option<Arc<Self>> {
        self.live.as_ref()?.get()
    }

    pub(crate) fn attach_datapacks(&mut self, active: crate::play::ActivePackTable<Self>) {
        self.live = Some(active);
    }

    pub(crate) fn registry<'a>(&'a self, fallback: &'a RegistrySnapshot) -> &'a RegistrySnapshot {
        self.registry
            .as_ref()
            .map_or(fallback, |registry| registry.0.as_ref())
    }

    /// BrewingRecipe creates its output template without copying an input patch.
    pub fn resolve(&self, bottle: &Item, reagent: &Item) -> Option<&Item> {
        if let Some(rules) = &self.rules {
            let customized = |rule: &&BrewingRule| rule.input.choice.is_some() || rule.reagent.choice.is_some();
            return rules.iter().rev().filter(customized)
                .chain(rules.iter().filter(|rule| !customized(rule)))
                .find(|rule| rule.input.matches(bottle, self) && rule.reagent.matches(reagent, self))
                .map(|rule| &rule.output);
        }
        self.mixes
            .get(&bottle.id)?
            .get(&bottle.base_potion()?)?
            .get(&reagent.id)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct BrewingRule {
    pub input: PotionIngredient,
    pub reagent: PotionIngredient,
    pub output: Item,
}

impl BrewingRule {
    pub(crate) fn parse(
        raw: &serde_json::Value,
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
        choice: Option<&crate::crafting::RecipePredicate>,
    ) -> io::Result<Self> {
        Ok(Self {
            input: PotionIngredient::parse(&raw["input"], overlay, registry, choice)?,
            reagent: PotionIngredient::parse(&raw["reagent"], overlay, registry, choice)?,
            output: crate::crafting::recipe_result(&raw["output"], registry)?,
        })
    }

    pub(crate) fn load(
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
    ) -> Vec<Self> {
        overlay
            .active_recipes()
            .into_iter()
            .filter_map(|(id, raw)| {
                if !matches!(raw["type"].as_str(), Some("minecraft:brewing" | "brewing")) {
                    return None;
                }
                match Self::parse(raw, overlay, registry, None) {
                    Ok(rule) => Some(rule),
                    Err(error) => {
                        eprintln!("Ignoring recipe {id}: {error}");
                        None
                    }
                }
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PotionIngredient {
    pub items: Vec<String>,
    choice: Option<crate::crafting::StackChoice>,
    predicate: Option<crate::components::predicates::DataComponentPredicate>,
}

impl PotionIngredient {
    pub(crate) fn has_predicate(&self) -> bool {
        self.choice.as_ref().is_some_and(crate::crafting::StackChoice::is_predicate)
    }

    fn parse(
        raw: &serde_json::Value,
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
        callback: Option<&crate::crafting::RecipePredicate>,
    ) -> io::Result<Self> {
        use crate::components::predicates::{DataComponentPredicate, HolderSet};
        let choice = crate::crafting::StackChoice::read(&raw["item"], registry, callback)?;
        let items = match &choice {
            Some(choice) => choice.input_names(),
            None => crate::crafting::ingredient_names(&raw["item"], overlay, registry)?,
        };
        let mut predicate = raw.get("potion_contents")
            .map(|value| DataComponentPredicate::from_json(CONTENTS, value, registry))
            .transpose()?;
        if let Some(DataComponentPredicate::Potions(potions)) = &mut predicate
            && let Some(HolderSet::Tag(name)) = &potions.potions
        {
            let ids = registry.tag_ids(POTIONS, name)?
                .ok_or_else(|| invalid("missing potion tag"))?;
            let names = ids.into_iter()
                .filter_map(|id| registry.name(POTIONS, id).map(str::to_owned))
                .collect();
            potions.potions = Some(HolderSet::Direct(names));
        }
        Ok(Self { items, choice, predicate })
    }

    fn matches(&self, item: &Item, brewing: &Brewing) -> bool {
        self.choice.as_ref().map_or_else(|| self.items.contains(&item.id), |choice| choice.test(item))
            && self.predicate.as_ref().is_none_or(|test| {
            let components = item.components();
            if components.get(CONTENTS).is_none()
                && components.get("!minecraft:potion_contents").is_none()
                && matches!(
                    item.id.as_str(),
                    "minecraft:potion"
                        | "minecraft:splash_potion"
                        | "minecraft:lingering_potion"
                        | "minecraft:tipped_arrow"
                )
            {
                let mut defaults = Compound::new();
                defaults.insert(CONTENTS, Tag::Compound(Compound::new()));
                test.matches(&defaults, brewing)
            } else {
                test.matches(components, brewing)
            }
        })
    }
}

impl crate::components::predicates::PredicateContext for Brewing {
    fn potion_effects(&self, potion: &str) -> Option<&[Effect]> {
        self.effects(potion)
    }
}

impl Brewing {
    pub(crate) fn with_rules(
        &self,
        rules: Vec<BrewingRule>,
        providers: crate::furnace::FuelProviders,
        overlay: &crate::datapack::DataPackOverlay,
        registry: Arc<RegistrySnapshot>,
    ) -> Self {
        let fallback_bottles = overlay
            .resolve_tag_with("item", "minecraft:brewing_potion_inputs", |id| {
                registry.id("minecraft:item", &id.to_string()).is_some()
            })
            .ok()
            .flatten()
            .unwrap_or_default();
        Self {
            bottles: rules.iter()
                .flat_map(|rule| rule.input.items.iter().cloned())
                .chain(fallback_bottles.into_iter().map(|id| id.to_string()))
                .collect(),
            reagents: rules.iter()
                .flat_map(|rule| rule.reagent.items.iter().cloned())
                .collect(),
            mixes: Default::default(),
            rules: Some(rules),
            providers,
            live: None,
            registry: Some(BrewingRegistry(registry)),
            fuels: self.fuels.clone(),
            remainders: self.remainders.clone(),
            potions: self.potions.clone(),
        }
    }
}
