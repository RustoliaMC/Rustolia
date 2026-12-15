use super::super::{CodecError, Identifier, ItemStack, ItemTemplate};
use super::{
    CraftingInput, Ingredient, Recipe, RecipeContext, RecipeInput, RecipeType, display::SlotDisplay,
};
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    sync::{Arc, Weak},
};

#[derive(Clone, Debug)]
pub struct RecipeHolder<R> {
    pub id: Identifier,
    pub value: R,
    pub runtime_added: bool,
}
impl<R> RecipeHolder<R> {
    pub fn new(id: Identifier, value: R) -> Self {
        Self {
            id,
            value,
            runtime_added: false,
        }
    }
}

#[derive(Debug)]
pub struct RecipeMap<R> {
    by_key: HashMap<Identifier, Arc<RecipeHolder<R>>>,
    order: Vec<Arc<RecipeHolder<R>>>,
    by_type: HashMap<RecipeType, Vec<Arc<RecipeHolder<R>>>>,
    version: Arc<()>,
}
impl<R> Default for RecipeMap<R> {
    fn default() -> Self {
        Self {
            by_key: HashMap::new(),
            order: Vec::new(),
            by_type: HashMap::new(),
            version: Arc::new(()),
        }
    }
}
impl<R: Recipe> RecipeMap<R> {
    pub fn create(recipes: impl IntoIterator<Item = RecipeHolder<R>>) -> Result<Self, CodecError> {
        let mut map = Self::default();
        for recipe in recipes {
            map.insert(recipe)?;
        }
        Ok(map)
    }
    fn insert(&mut self, recipe: RecipeHolder<R>) -> Result<(), CodecError> {
        if self.by_key.contains_key(&recipe.id) {
            return Err(CodecError("duplicate recipe key"));
        }
        let kind = recipe.value.recipe_type();
        let recipe = Arc::new(recipe);
        self.by_key.insert(recipe.id.clone(), Arc::clone(&recipe));
        self.by_type
            .entry(kind)
            .or_default()
            .push(Arc::clone(&recipe));
        self.order.push(recipe);
        self.version = Arc::new(());
        Ok(())
    }
    pub fn add_recipe(&mut self, mut recipe: RecipeHolder<R>) -> Result<(), CodecError> {
        recipe.runtime_added = true;
        self.insert(recipe)
    }
    pub fn remove_recipe(&mut self, id: &Identifier) -> bool {
        let Some(holder) = self.by_key.remove(id) else {
            return false;
        };
        self.order.retain(|recipe| &recipe.id != id);
        if let Some(recipes) = self.by_type.get_mut(&holder.value.recipe_type()) {
            recipes.retain(|recipe| &recipe.id != id);
        }
        self.version = Arc::new(());
        true
    }
    pub fn by_type(&self, kind: RecipeType) -> &[Arc<RecipeHolder<R>>] {
        self.by_type.get(&kind).map_or(&[], Vec::as_slice)
    }
    pub fn values(&self) -> &[Arc<RecipeHolder<R>>] {
        &self.order
    }
    pub fn by_key(&self, key: &Identifier) -> Option<&Arc<RecipeHolder<R>>> {
        self.by_key.get(key)
    }
    pub fn get_recipes_for<'a>(
        &'a self,
        kind: RecipeType,
        input: &'a dyn RecipeInput,
        context: &'a dyn RecipeContext,
    ) -> impl Iterator<Item = &'a Arc<RecipeHolder<R>>> {
        let empty = input.is_empty();
        self.by_type(kind)
            .iter()
            .filter(move |recipe| !empty && recipe.value.matches(input, context))
    }
}

type CacheKey = ((usize, usize), Vec<ItemStack>);
struct CacheEntry<R> {
    key: CacheKey,
    value: Option<Arc<RecipeHolder<R>>>,
}
pub struct RecipeCache<R> {
    capacity: usize,
    version: Weak<()>,
    entries: VecDeque<CacheEntry<R>>,
}
impl<R: Recipe> RecipeCache<R> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            version: Weak::new(),
            entries: VecDeque::new(),
        }
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn get(
        &mut self,
        recipes: &RecipeMap<R>,
        input: &CraftingInput,
        context: &dyn RecipeContext,
    ) -> Option<Arc<RecipeHolder<R>>> {
        if input.is_empty() {
            return None;
        }
        let version = Arc::downgrade(&recipes.version);
        if !self.version.ptr_eq(&version) {
            self.entries.clear();
            self.version = version;
        }
        if let Some(index) = self.entries.iter().position(|entry| {
            entry.key.0 == input.dimensions()
                && entry
                    .key
                    .1
                    .iter()
                    .zip(input.items())
                    .all(|(a, b)| match (a, b) {
                        (Some(a), Some(b)) => a.same_item_and_components(b),
                        (None, None) => true,
                        _ => false,
                    })
        }) && let Some(entry) = self.entries.remove(index)
        {
            let value = entry.value.clone();
            self.entries.push_front(entry);
            return value;
        }
        let value = recipes
            .get_recipes_for(RecipeType::Crafting, input, context)
            .next()
            .cloned();
        if self.capacity > 0 {
            if self.entries.len() == self.capacity {
                self.entries.pop_back();
            }
            let items = input
                .items()
                .iter()
                .cloned()
                .map(|item| item.map(|item| ItemTemplate { count: 1, ..item }))
                .collect();
            self.entries.push_front(CacheEntry {
                key: (input.dimensions(), items),
                value: value.clone(),
            });
        }
        value
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecipePropertySet(pub BTreeSet<Identifier>);
impl RecipePropertySet {
    pub const TYPE_KEY: &'static str = "minecraft:recipe_property_set";
    pub const SMITHING_BASE: &'static str = "minecraft:smithing_base";
    pub const SMITHING_TEMPLATE: &'static str = "minecraft:smithing_template";
    pub const SMITHING_ADDITION: &'static str = "minecraft:smithing_addition";
    pub const FURNACE_INPUT: &'static str = "minecraft:furnace_input";
    pub const BLAST_FURNACE_INPUT: &'static str = "minecraft:blast_furnace_input";
    pub const SMOKER_INPUT: &'static str = "minecraft:smoker_input";
    pub const CAMPFIRE_INPUT: &'static str = "minecraft:campfire_input";
    pub const BREWING_INPUTS: &'static str = "minecraft:brewing_input";
    pub const BREWING_REAGENTS: &'static str = "minecraft:brewing_reagent";
    pub fn from_ingredients<'a>(
        ingredients: impl IntoIterator<Item = &'a Ingredient>,
        context: &dyn RecipeContext,
    ) -> Self {
        Self(
            ingredients
                .into_iter()
                .flat_map(|ingredient| match ingredient.holders() {
                    super::HolderSet::Tag(tag) => context.item_tag(tag),
                    super::HolderSet::Direct(items) => items.clone(),
                })
                .collect(),
        )
    }
    pub fn test(&self, item: &ItemTemplate) -> bool {
        self.0.contains(&item.id)
    }
}

#[derive(Clone, Debug)]
pub struct SelectableRecipe<R> {
    pub option_display: SlotDisplay,
    pub recipe: Option<Arc<RecipeHolder<R>>>,
}
#[derive(Clone, Debug)]
pub struct SingleInputEntry<R> {
    pub input: Ingredient,
    pub recipe: SelectableRecipe<R>,
}
#[derive(Clone, Debug)]
pub struct SingleInputSet<R> {
    pub entries: Vec<SingleInputEntry<R>>,
}
impl<R> SingleInputSet<R> {
    pub fn accepts_input(&self, stack: &ItemTemplate, context: &dyn RecipeContext) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.input.test(Some(stack), context))
    }
    pub fn select_by_input<'a>(
        &'a self,
        stack: &'a ItemTemplate,
        context: &'a dyn RecipeContext,
    ) -> impl Iterator<Item = &'a SingleInputEntry<R>> {
        self.entries
            .iter()
            .filter(move |entry| entry.input.test(Some(stack), context))
    }
}
pub trait RecipeAccess<R> {
    fn property_set(&self, key: &Identifier) -> &RecipePropertySet;
    fn stonecutter_recipes(&self) -> &SingleInputSet<R>;
}
