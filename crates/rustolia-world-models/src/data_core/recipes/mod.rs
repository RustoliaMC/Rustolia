//! Recipe builders, unlock advancements and vanilla recipe packs.
mod brewing;
mod builders;
mod provider;

pub use brewing::{BrewingProvider, BrewingRecipeBuilder, VanillaBrewingProvider};
pub use builders::*;
pub use provider::{RecipeProvider, VanillaRecipeProvider, has_item};

use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    io,
};

use super::{CachedOutput, DataProvider, Identifier, PackOutput, invalid, output::save_json};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecipeCategory {
    BuildingBlocks,
    Decorations,
    Redstone,
    Transportation,
    Tools,
    Combat,
    Food,
    Brewing,
    Misc,
}

impl RecipeCategory {
    pub const fn folder(self) -> &'static str {
        match self {
            Self::BuildingBlocks => "building_blocks",
            Self::Decorations => "decorations",
            Self::Redstone => "redstone",
            Self::Transportation => "transportation",
            Self::Tools => "tools",
            Self::Combat => "combat",
            Self::Food => "food",
            Self::Brewing => "brewing",
            Self::Misc => "misc",
        }
    }

    pub const fn crafting_book(self) -> &'static str {
        match self {
            Self::BuildingBlocks => "building",
            Self::Tools | Self::Combat => "equipment",
            Self::Redstone => "redstone",
            _ => "misc",
        }
    }
}

#[derive(Clone, Debug)]
pub enum Ingredient {
    Item(Identifier),
    Tag(Identifier),
    Items(Vec<Identifier>),
}

impl Ingredient {
    pub fn encode(&self) -> io::Result<Value> {
        match self {
            Self::Tag(id) => Ok(json!(format!("#{id}"))),
            Self::Item(id) => item_id(id),
            Self::Items(ids) => match ids.as_slice() {
                [] => Err(invalid("ingredient must contain at least one item")),
                [id] => item_id(id),
                ids => Ok(Value::Array(
                    ids.iter().map(item_id).collect::<io::Result<_>>()?,
                )),
            },
        }
    }
}

fn item_id(id: &Identifier) -> io::Result<Value> {
    if id.namespace() == "minecraft" && id.path() == "air" {
        return Err(invalid("air is not a recipe item"));
    }
    Ok(json!(id.to_string()))
}

#[derive(Clone, Debug)]
pub struct ItemStack {
    pub item: Identifier,
    pub count: u8,
    pub components: Map<String, Value>,
}

impl ItemStack {
    pub fn new(item: Identifier, count: u8) -> Self {
        Self {
            item,
            count,
            components: Map::new(),
        }
    }
    pub fn encode(&self) -> io::Result<Value> {
        encode_stack(Some(&self.item), self.count, &self.components)
    }
}

fn encode_stack(
    item: Option<&Identifier>,
    count: u8,
    components: &Map<String, Value>,
) -> io::Result<Value> {
    if !(1..=99).contains(&count) {
        return Err(invalid("recipe stack count must be in 1..=99"));
    }
    let mut value = json!({});
    if let Some(item) = item {
        value["id"] = item_id(item)?;
    }
    if count != 1 {
        value["count"] = json!(count);
    }
    if !components.is_empty() {
        value["components"] = json!(components);
    }
    Ok(value)
}

#[derive(Clone, Debug)]
pub struct RecipeAdvancement {
    pub id: Identifier,
    pub document: Value,
}

#[derive(Default)]
pub struct RecipeUnlockAdvancementBuilder(Vec<(String, Value)>);

impl RecipeUnlockAdvancementBuilder {
    pub fn unlocked_by(&mut self, name: impl Into<String>, criterion: Value) -> &mut Self {
        let name = name.into();
        if let Some((_, existing)) = self.0.iter_mut().find(|(key, _)| *key == name) {
            *existing = criterion;
        } else {
            self.0.push((name, criterion));
        }
        self
    }

    pub fn build(
        &self,
        id: &Identifier,
        category: RecipeCategory,
    ) -> io::Result<RecipeAdvancement> {
        if self.0.is_empty() {
            return Err(invalid(format!("no way of obtaining recipe {id}")));
        }
        let mut criteria = Map::from_iter([(
            "has_the_recipe".into(),
            json!({
                "trigger": "minecraft:recipe_unlocked", "conditions": {"recipes": id.to_string()},
            }),
        )]);
        for (name, criterion) in &self.0 {
            if name.is_empty()
                || criterion.get("trigger").and_then(Value::as_str).is_none()
                || criteria.insert(name.clone(), criterion.clone()).is_some()
            {
                return Err(invalid(format!("invalid advancement criterion {name:?}")));
            }
        }
        let requirements = criteria.keys().collect::<Vec<_>>();
        Ok(RecipeAdvancement {
            id: id.with_path(&format!("recipes/{}/{}", category.folder(), id.path()))?,
            document: json!({
                "parent": "minecraft:recipes/root",
                "criteria": criteria,
                "requirements": [requirements],
                "rewards": {"recipes": [id.to_string()]},
            }),
        })
    }
}

pub trait RecipeOutput {
    fn accept(
        &mut self,
        id: Identifier,
        recipe: Value,
        advancement: Option<RecipeAdvancement>,
    ) -> io::Result<()>;
}

pub trait RecipeBuilder {
    fn default_id(&self) -> Option<Identifier>;
    fn build(&self, id: &Identifier) -> io::Result<(Value, Option<RecipeAdvancement>)>;

    fn save_as(&self, output: &mut dyn RecipeOutput, id: Identifier) -> io::Result<()> {
        let (recipe, advancement) = self.build(&id)?;
        output.accept(id, recipe, advancement)
    }

    fn save(&self, output: &mut dyn RecipeOutput) -> io::Result<()> {
        self.save_as(
            output,
            self.default_id()
                .ok_or_else(|| invalid("recipe requires an explicit id"))?,
        )
    }

    fn save_named(&self, output: &mut dyn RecipeOutput, name: &str) -> io::Result<()> {
        let id = Identifier::parse(name)?;
        if self.default_id().as_ref() == Some(&id) {
            return Err(invalid(format!(
                "explicit recipe id {id} equals its default"
            )));
        }
        self.save_as(output, id)
    }
}

#[derive(Default)]
pub struct RecipeSet {
    pub recipes: BTreeMap<Identifier, Value>,
    pub advancements: BTreeMap<Identifier, Value>,
}

impl RecipeSet {
    pub fn include_root_advancement(&mut self) {
        self.advancements.insert(
            Identifier::parse("recipes/root").expect("valid root advancement"),
            json!({
                "criteria": {"impossible": {"trigger": "minecraft:impossible"}},
                "requirements": [["impossible"]],
            }),
        );
    }
}

impl RecipeOutput for RecipeSet {
    fn accept(
        &mut self,
        id: Identifier,
        recipe: Value,
        advancement: Option<RecipeAdvancement>,
    ) -> io::Result<()> {
        let Entry::Vacant(slot) = self.recipes.entry(id) else {
            return Err(invalid("duplicate recipe id"));
        };
        if let Some(advancement) = advancement {
            let Entry::Vacant(adv) = self.advancements.entry(advancement.id) else {
                return Err(invalid("duplicate recipe advancement id"));
            };
            adv.insert(advancement.document);
        }
        slot.insert(recipe);
        Ok(())
    }
}

impl DataProvider for RecipeSet {
    fn name(&self) -> &str {
        "Recipes"
    }

    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        for (registry, entries) in [
            ("recipe", &self.recipes),
            ("advancement", &self.advancements),
        ] {
            let path = output.registry_elements(&Identifier::parse(registry)?)?;
            for (id, value) in entries {
                save_json(cache, &path.json(id), value)?;
            }
        }
        Ok(())
    }
}

fn recipe(serializer: &str) -> Value {
    json!({"type": format!("minecraft:{serializer}")})
}

fn book_info(value: &mut Value, category: &str, group: &str) {
    if category != "misc" {
        value["category"] = json!(category);
    }
    if !group.is_empty() {
        value["group"] = json!(group);
    }
}
