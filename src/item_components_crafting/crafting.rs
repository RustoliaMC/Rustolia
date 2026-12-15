//! Recipe inputs, matching, placement and lookup.
use super::{CodecError, HolderSet, Identifier, ItemStack, ItemTemplate};
use serde::{Deserialize, Serialize};

pub mod display;
mod lookup;
mod pattern;
mod recipes;
pub use lookup::*;
pub use pattern::*;
pub use recipes::*;

pub trait RecipeInput {
    fn get_item(&self, index: usize) -> Option<&ItemTemplate>;
    fn size(&self) -> usize;
    fn dimensions(&self) -> (usize, usize) {
        (self.size(), 1)
    }
    fn is_empty(&self) -> bool {
        (0..self.size()).all(|index| self.get_item(index).is_none())
    }
}

macro_rules! inputs {
    ($($name:ident { $($index:literal => $field:ident),+ }),+ $(,)?) => {$(
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $name { $(pub $field: ItemStack),+ }
        impl RecipeInput for $name {
            fn get_item(&self, index: usize) -> Option<&ItemTemplate> {
                match index { $($index => self.$field.as_ref().filter(|stack| !stack.is_empty())),+, _ => None }
            }
            fn size(&self) -> usize { [$(stringify!($field)),+].len() }
        }
    )+};
}
inputs! {
    BrewingInput { 0 => input, 1 => reagent },
    SingleRecipeInput { 0 => item },
    SmithingRecipeInput { 0 => template, 1 => base, 2 => addition },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "HolderSet")]
pub struct Ingredient(HolderSet);

impl TryFrom<HolderSet> for Ingredient {
    type Error = CodecError;
    fn try_from(items: HolderSet) -> Result<Self, Self::Error> {
        if let HolderSet::Direct(values) = &items
            && (values.is_empty() || values.iter().any(|id| id.as_str() == "minecraft:air"))
        {
            return Err(CodecError("ingredient must contain non-air items"));
        }
        Ok(Self(items))
    }
}
impl Ingredient {
    pub fn holders(&self) -> &HolderSet {
        &self.0
    }
    pub fn is_empty(&self, items: &dyn RecipeContext) -> bool {
        match &self.0 {
            HolderSet::Tag(tag) => items.item_tag(tag).is_empty(),
            HolderSet::Direct(values) => values.is_empty(),
        }
    }
    pub fn test(&self, stack: Option<&ItemTemplate>, items: &dyn RecipeContext) -> bool {
        stack.is_some_and(|item| {
            !item.is_empty() && self.0.contains(&item.id, &|tag| items.item_tag(tag))
        })
    }
    pub fn display(&self) -> display::SlotDisplay {
        display::SlotDisplay::Tag {
            tag: self.0.clone(),
        }
    }
}

pub trait RecipeContext {
    fn item_tag(&self, _tag: &Identifier) -> Vec<Identifier> {
        Vec::new()
    }
    fn potion_tag(&self, _tag: &Identifier) -> Vec<Identifier> {
        Vec::new()
    }
    fn item_template(&self, item: &Identifier) -> ItemTemplate {
        ItemTemplate::new(item.clone())
    }
    fn crafting_remainder(&self, _item: &ItemTemplate) -> ItemStack {
        None
    }
    fn registered_potion_effects(
        &self,
        _potion: &Identifier,
    ) -> Vec<super::consume_effects::EffectInstance> {
        Vec::new()
    }
}
impl RecipeContext for () {}

fn resolve_snapshot_tag(
    snapshot: &crate::registry::RegistrySnapshot,
    registry: &str,
    tag: &Identifier,
) -> Vec<Identifier> {
    snapshot
        .tag_ids(registry, tag.as_str())
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|id| Identifier::parse(snapshot.name(registry, id)?).ok())
        .collect()
}

impl RecipeContext for crate::registry::RegistrySnapshot {
    fn item_tag(&self, tag: &Identifier) -> Vec<Identifier> {
        resolve_snapshot_tag(self, "minecraft:item", tag)
    }

    fn potion_tag(&self, tag: &Identifier) -> Vec<Identifier> {
        resolve_snapshot_tag(self, "minecraft:potion", tag)
    }
}

fn optional_matches(
    expected: Option<&Ingredient>,
    actual: Option<&ItemTemplate>,
    context: &dyn RecipeContext,
) -> bool {
    expected.map_or_else(
        || actual.is_none_or(ItemTemplate::is_empty),
        |ingredient| ingredient.test(actual, context),
    )
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacementInfo {
    ingredients: Vec<Ingredient>,
    slots_to_ingredient_index: Vec<i32>,
}
impl PlacementInfo {
    pub const EMPTY_SLOT: i32 = -1;
    pub const NOT_PLACEABLE: Self = Self {
        ingredients: Vec::new(),
        slots_to_ingredient_index: Vec::new(),
    };
    pub fn create(
        ingredients: impl IntoIterator<Item = Ingredient>,
        context: &dyn RecipeContext,
    ) -> Self {
        Self::create_from_optionals(ingredients.into_iter().map(Some), context)
    }
    pub fn create_from_optionals(
        slots: impl IntoIterator<Item = Option<Ingredient>>,
        context: &dyn RecipeContext,
    ) -> Self {
        let mut placement = Self::NOT_PLACEABLE;
        for ingredient in slots {
            let index = if let Some(ingredient) = ingredient {
                if ingredient.is_empty(context) {
                    return Self::NOT_PLACEABLE;
                }
                let Ok(index) = i32::try_from(placement.ingredients.len()) else {
                    return Self::NOT_PLACEABLE;
                };
                placement.ingredients.push(ingredient);
                index
            } else {
                Self::EMPTY_SLOT
            };
            placement.slots_to_ingredient_index.push(index);
        }
        placement
    }
    pub fn ingredients(&self) -> &[Ingredient] {
        &self.ingredients
    }
    pub fn slots_to_ingredient_index(&self) -> &[i32] {
        &self.slots_to_ingredient_index
    }
    pub fn is_impossible_to_place(&self) -> bool {
        self.slots_to_ingredient_index.is_empty()
    }
}
