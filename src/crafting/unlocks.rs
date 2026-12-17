//! Indexed vanilla recipe advancements. The exporter checks for one OR
//! group and resolves the item holder sets, including tags, before startup.
use super::*;
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Unlock {
    #[serde(default)]
    items: Vec<String>,
    occupied: Option<u8>,
    #[serde(default)]
    tick: bool,
    #[serde(default)]
    water: bool,
}

#[derive(Clone, Debug, Default)]
pub struct RecipeUnlocks {
    items: HashMap<String, Vec<String>>,
    occupied: Vec<(usize, String)>,
    tick: Vec<String>,
    water: Vec<String>,
    count: usize,
}

impl RecipeBook {
    pub fn unlocks(&self) -> &RecipeUnlocks {
        &self.unlocks
    }
}

impl RecipeUnlocks {
    pub(crate) fn retain(&mut self, retain: impl Fn(&str) -> bool) {
        for names in self.items.values_mut() {
            names.retain(|name| retain(name));
        }
        self.occupied.retain(|(_, name)| retain(name));
        self.tick.retain(|name| retain(name));
        self.water.retain(|name| retain(name));
        self.count = self
            .items
            .values()
            .flatten()
            .chain(self.occupied.iter().map(|(_, name)| name))
            .chain(&self.tick)
            .chain(&self.water)
            .collect::<std::collections::HashSet<_>>()
            .len();
    }

    pub(crate) fn add(
        &mut self,
        recipe: &str,
        rule: Unlock,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if rule.items.is_empty() && rule.occupied.is_none() && !rule.tick && !rule.water {
            return Err(invalid("empty recipe trigger"));
        }
        for item in rule.items {
            if item == "minecraft:air" || registry.id(ITEMS, &item).is_none() {
                return Err(invalid("unknown item in recipe trigger"));
            }
            let list = self.items.entry(item).or_default();
            if list.last().is_some_and(|last| last == recipe) {
                return Err(invalid("duplicate item in recipe trigger"));
            }
            list.push(recipe.to_owned());
        }
        if let Some(min) = rule.occupied {
            self.occupied.push((usize::from(min), recipe.to_owned()));
        }
        if rule.tick {
            self.tick.push(recipe.to_owned());
        }
        if rule.water {
            self.water.push(recipe.to_owned());
        }
        self.count += 1;
        Ok(())
    }

    pub fn recipe_count(&self) -> usize {
        self.count
    }

    /// InventoryChangeTrigger matches a single predicate against the
    /// changed stack, even when some other slot already holds the item.
    pub fn inventory(&self, changed: Option<&str>, occupied: usize) -> impl Iterator<Item = &str> {
        changed
            .and_then(|name| self.items.get(name))
            .into_iter()
            .flatten()
            .chain(
                self.occupied
                    .iter()
                    .filter(move |(n, _)| occupied >= *n)
                    .map(|(_, name)| name),
            )
            .map(String::as_str)
    }

    pub fn tick(&self) -> &[String] {
        &self.tick
    }

    pub fn water(&self) -> &[String] {
        &self.water
    }
}
