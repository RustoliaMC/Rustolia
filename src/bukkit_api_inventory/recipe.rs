//! Bukkit recipe contracts, validated choices and recipe construction.
use super::{InventoryError, InventoryResult, ItemStack, ItemType, Key, Material, TrimPattern};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct MaterialChoice(Vec<Material>);

impl MaterialChoice {
    pub fn new(choices: Vec<Material>) -> InventoryResult<Self> {
        if choices.is_empty() {
            return Err(InventoryError::EmptyChoice);
        }
        if choices
            .iter()
            .any(|material| material.is_air() || !material.is_item())
        {
            return Err(InventoryError::InvalidMaterial);
        }
        Ok(Self(choices))
    }
    pub fn choices(&self) -> &[Material] {
        &self.0
    }
    pub fn test(&self, stack: &ItemStack) -> bool {
        self.0.contains(&stack.material())
    }
    pub fn example(&self) -> InventoryResult<ItemStack> {
        representative(self.0.first(), self.0.len())
    }
}

fn representative(material: Option<&Material>, size: usize) -> InventoryResult<ItemStack> {
    let mut stack = ItemStack::new(material.ok_or(InventoryError::EmptyChoice)?.clone(), 1)?;
    if size > 1 {
        stack.set_durability(i16::MAX)?;
    }
    Ok(stack)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExactChoice(Vec<ItemStack>);

impl ExactChoice {
    pub fn new(choices: Vec<ItemStack>) -> InventoryResult<Self> {
        if choices.is_empty() {
            return Err(InventoryError::EmptyChoice);
        }
        if choices.iter().any(|stack| stack.material().is_air()) {
            return Err(InventoryError::InvalidMaterial);
        }
        Ok(Self(choices))
    }
    pub fn choices(&self) -> &[ItemStack] {
        &self.0
    }
    pub fn test(&self, stack: &ItemStack) -> bool {
        self.0.iter().any(|choice| stack.is_similar(choice))
    }
    pub fn example(&self) -> InventoryResult<ItemStack> {
        self.0.first().cloned().ok_or(InventoryError::EmptyChoice)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EmptyRecipeChoice;
impl EmptyRecipeChoice {
    pub fn test(self, _stack: &ItemStack) -> bool {
        false
    }
    pub fn example(self) -> InventoryResult<ItemStack> {
        Err(InventoryError::EmptyChoice)
    }
    pub fn validate(self, allow_empty: bool) -> InventoryResult<()> {
        if allow_empty {
            Ok(())
        } else {
            Err(InventoryError::EmptyChoice)
        }
    }
}

#[derive(Clone, Debug)]
pub struct ItemTypeChoice(Vec<ItemType>);
impl ItemTypeChoice {
    pub fn new(types: impl IntoIterator<Item = ItemType>) -> InventoryResult<Self> {
        let mut seen = BTreeSet::new();
        let types: Vec<_> = types
            .into_iter()
            .filter(|ty| seen.insert(ty.clone()))
            .collect();
        if types.is_empty() {
            return Err(InventoryError::EmptyChoice);
        }
        if types.iter().any(|ty| ty.material().is_air()) {
            return Err(InventoryError::InvalidMaterial);
        }
        Ok(Self(types))
    }
    pub fn item_types(&self) -> &[ItemType] {
        &self.0
    }
    pub fn test(&self, stack: &ItemStack) -> bool {
        stack.item_type().is_some_and(|ty| self.0.contains(ty))
    }
    pub fn example(&self) -> InventoryResult<ItemStack> {
        representative(self.0.first().map(ItemType::material), self.0.len())
    }
}
impl PartialEq for ItemTypeChoice {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.0.iter().all(|ty| other.0.contains(ty))
    }
}

/// Standalone equivalent of Paper's ItemTypeRecipeChoiceImpl.
pub type ItemTypeRecipeChoiceImpl = ItemTypeChoice;

type StackPredicate = dyn Fn(&ItemStack) -> bool + Send + Sync;
#[derive(Clone)]
pub struct PredicateChoice {
    predicate: Arc<StackPredicate>,
    example: ItemStack,
}
impl PredicateChoice {
    pub fn new(
        predicate: impl Fn(&ItemStack) -> bool + Send + Sync + 'static,
        example: ItemStack,
    ) -> InventoryResult<Self> {
        if example.is_empty() {
            return Err(InventoryError::EmptyChoice);
        }
        Ok(Self {
            predicate: Arc::new(predicate),
            example,
        })
    }
    pub fn test(&self, stack: &ItemStack) -> bool {
        (self.predicate)(stack)
    }
    pub fn example(&self) -> ItemStack {
        self.example.clone()
    }
}
impl fmt::Debug for PredicateChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PredicateChoice")
            .field("example", &self.example)
            .finish_non_exhaustive()
    }
}
impl PartialEq for PredicateChoice {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.predicate, &other.predicate) && self.example == other.example
    }
}
pub type PredicateRecipeChoiceImpl = PredicateChoice;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum RecipeChoice {
    #[default]
    Empty,
    Material(MaterialChoice),
    Exact(ExactChoice),
    ItemType(ItemTypeChoice),
    Predicate(PredicateChoice),
}

impl RecipeChoice {
    pub fn material(material: Material) -> InventoryResult<Self> {
        Ok(Self::Material(MaterialChoice::new(vec![material])?))
    }
    pub fn exact(stack: ItemStack) -> InventoryResult<Self> {
        Ok(Self::Exact(ExactChoice::new(vec![stack])?))
    }
    pub fn test(&self, stack: &ItemStack) -> bool {
        match self {
            Self::Empty => EmptyRecipeChoice.test(stack),
            Self::Material(choice) => choice.test(stack),
            Self::Exact(choice) => choice.test(stack),
            Self::ItemType(choice) => choice.test(stack),
            Self::Predicate(choice) => choice.test(stack),
        }
    }
    pub fn example(&self) -> InventoryResult<ItemStack> {
        match self {
            Self::Empty => EmptyRecipeChoice.example(),
            Self::Material(choice) => choice.example(),
            Self::Exact(choice) => choice.example(),
            Self::ItemType(choice) => choice.example(),
            Self::Predicate(choice) => Ok(choice.example()),
        }
    }
    pub fn validate(&self, allow_empty: bool) -> InventoryResult<()> {
        if matches!(self, Self::Empty) {
            EmptyRecipeChoice.validate(allow_empty)?;
        }
        Ok(())
    }
}

pub trait Recipe {
    fn result(&self) -> ItemStack;
}
pub trait KeyedRecipe: Recipe {
    fn key(&self) -> &Key;
}
pub trait ComplexRecipe: KeyedRecipe {}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CraftingBookCategory {
    Building,
    Redstone,
    Equipment,
    #[default]
    Misc,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CookingBookCategory {
    Food,
    Blocks,
    #[default]
    Misc,
}

fn check_result(result: &ItemStack) -> InventoryResult<()> {
    if result.is_empty() {
        Err(InventoryError::EmptyResult)
    } else {
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftingRecipe {
    key: Key,
    result: ItemStack,
    pub group: String,
    pub category: CraftingBookCategory,
}

impl CraftingRecipe {
    pub fn new(key: Key, result: ItemStack) -> InventoryResult<Self> {
        check_result(&result)?;
        Ok(Self {
            key,
            result,
            group: String::new(),
            category: CraftingBookCategory::default(),
        })
    }
}
impl Recipe for CraftingRecipe {
    fn result(&self) -> ItemStack {
        self.result.clone()
    }
}
impl KeyedRecipe for CraftingRecipe {
    fn key(&self) -> &Key {
        &self.key
    }
}

macro_rules! keyed_recipe {
    ($ty:ident, $base:tt) => {
        impl Recipe for $ty {
            fn result(&self) -> ItemStack {
                self.$base.result()
            }
        }
        impl KeyedRecipe for $ty {
            fn key(&self) -> &Key {
                self.$base.key()
            }
        }
    };
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShapedRecipe {
    pub crafting: CraftingRecipe,
    rows: Vec<String>,
    ingredients: BTreeMap<u16, Option<RecipeChoice>>,
}

impl ShapedRecipe {
    pub fn new(key: Key, result: ItemStack) -> InventoryResult<Self> {
        Ok(Self {
            crafting: CraftingRecipe::new(key, result)?,
            rows: Vec::new(),
            ingredients: BTreeMap::new(),
        })
    }
    pub fn shape(&mut self, rows: &[impl AsRef<str>]) -> InventoryResult<&mut Self> {
        let Some(first) = rows.first() else {
            return Err(InventoryError::InvalidShape);
        };
        let width = first.as_ref().encode_utf16().count();
        if !(1..=3).contains(&width)
            || rows.len() > 3
            || rows
                .iter()
                .any(|row| row.as_ref().encode_utf16().count() != width)
        {
            return Err(InventoryError::InvalidShape);
        }
        let mut ingredients = BTreeMap::new();
        for symbol in rows
            .iter()
            .flat_map(|row| row.as_ref().encode_utf16())
            .filter(|&symbol| symbol != u16::from(b' '))
        {
            ingredients
                .entry(symbol)
                .or_insert_with(|| self.ingredients.get(&symbol).cloned().flatten());
        }
        self.rows = rows.iter().map(|row| row.as_ref().to_owned()).collect();
        self.ingredients = ingredients;
        Ok(self)
    }
    pub fn rows(&self) -> &[String] {
        &self.rows
    }
    pub fn choice_map(&self) -> &BTreeMap<u16, Option<RecipeChoice>> {
        &self.ingredients
    }
    pub fn ingredient_map(&self) -> InventoryResult<BTreeMap<u16, Option<ItemStack>>> {
        self.ingredients
            .iter()
            .map(|(&symbol, choice)| {
                Ok((
                    symbol,
                    choice.as_ref().map(RecipeChoice::example).transpose()?,
                ))
            })
            .collect()
    }
    pub fn set_ingredient(
        &mut self,
        symbol: char,
        ingredient: RecipeChoice,
    ) -> InventoryResult<&mut Self> {
        let symbol = u16::try_from(u32::from(symbol))
            .map_err(|_| InventoryError::InvalidValue("ingredient symbol"))?;
        self.set_ingredient_unit(symbol, ingredient)
    }
    /// Java recipe symbols are UTF-16 code units.
    pub fn set_ingredient_unit(
        &mut self,
        symbol: u16,
        ingredient: RecipeChoice,
    ) -> InventoryResult<&mut Self> {
        let target = self
            .ingredients
            .get_mut(&symbol)
            .ok_or(InventoryError::UndefinedIngredient(symbol))?;
        ingredient.validate(false)?;
        *target = Some(ingredient);
        Ok(self)
    }
}
keyed_recipe!(ShapedRecipe, crafting);

#[derive(Clone, Debug, PartialEq)]
pub struct ShapelessRecipe {
    pub crafting: CraftingRecipe,
    ingredients: Vec<RecipeChoice>,
}

impl ShapelessRecipe {
    pub fn new(key: Key, result: ItemStack) -> InventoryResult<Self> {
        Ok(Self {
            crafting: CraftingRecipe::new(key, result)?,
            ingredients: Vec::new(),
        })
    }
    pub fn choices(&self) -> &[RecipeChoice] {
        &self.ingredients
    }
    pub fn ingredients(&self) -> InventoryResult<Vec<ItemStack>> {
        self.ingredients.iter().map(RecipeChoice::example).collect()
    }
    pub fn add_choice(&mut self, choice: RecipeChoice) -> InventoryResult<&mut Self> {
        self.add_choices(1, choice)
    }
    pub fn add_choices(&mut self, count: i32, choice: RecipeChoice) -> InventoryResult<&mut Self> {
        let count = count.max(0) as usize;
        if count > 9 - self.ingredients.len() {
            return Err(InventoryError::TooManyIngredients);
        }
        choice.validate(false)?;
        self.ingredients.extend(std::iter::repeat_n(choice, count));
        Ok(self)
    }
    pub fn add_material(&mut self, count: i32, material: Material) -> InventoryResult<&mut Self> {
        if count <= 0 {
            return Ok(self);
        }
        self.add_choices(count, RecipeChoice::material(material)?)
    }
    pub fn add_stack(&mut self, stack: ItemStack) -> InventoryResult<&mut Self> {
        self.add_choices(stack.amount(), RecipeChoice::exact(stack)?)
    }
    pub fn remove_stack(&mut self, mut count: usize, stack: &ItemStack) -> &mut Self {
        self.ingredients.retain(|choice| {
            if count > 0 && choice.test(stack) {
                count -= 1;
                false
            } else {
                true
            }
        });
        self
    }
    pub fn remove_choice(&mut self, choice: &RecipeChoice) -> bool {
        if let Some(index) = self.ingredients.iter().position(|entry| entry == choice) {
            self.ingredients.remove(index);
            return true;
        }
        false
    }
    pub fn remove_material_damage(&mut self, mut count: usize, material: &Material, damage: i32) {
        self.ingredients.retain(|choice| {
            let matches = count > 0
                && choice.example().is_ok_and(|stack| {
                    &stack.material() == material
                        && stack
                            .meta()
                            .is_some_and(|meta| meta.damageable.damage() == damage)
                });
            count -= usize::from(matches);
            !matches
        });
    }
}
keyed_recipe!(ShapelessRecipe, crafting);

#[derive(Clone, Debug, PartialEq)]
pub struct CookingRecipe {
    key: Key,
    result: ItemStack,
    input: RecipeChoice,
    pub experience: f32,
    cooking_time: i32,
    pub group: String,
    pub category: CookingBookCategory,
}

impl CookingRecipe {
    pub fn new(
        key: Key,
        result: ItemStack,
        input: RecipeChoice,
        experience: f32,
        cooking_time: i32,
    ) -> InventoryResult<Self> {
        check_result(&result)?;
        input.validate(false)?;
        Ok(Self {
            key,
            result,
            input,
            experience,
            cooking_time,
            group: String::new(),
            category: CookingBookCategory::default(),
        })
    }
    pub fn input_choice(&self) -> &RecipeChoice {
        &self.input
    }
    pub fn input(&self) -> InventoryResult<ItemStack> {
        self.input.example()
    }
    pub fn set_input(&mut self, input: RecipeChoice) -> InventoryResult<&mut Self> {
        input.validate(false)?;
        self.input = input;
        Ok(self)
    }
    pub fn cooking_time(&self) -> i32 {
        self.cooking_time
    }
    pub fn set_cooking_time(&mut self, ticks: i32) -> InventoryResult<()> {
        if ticks < 0 {
            return Err(InventoryError::InvalidValue("cooking time"));
        }
        self.cooking_time = ticks;
        Ok(())
    }
}
impl Recipe for CookingRecipe {
    fn result(&self) -> ItemStack {
        self.result.clone()
    }
}
impl KeyedRecipe for CookingRecipe {
    fn key(&self) -> &Key {
        &self.key
    }
}

macro_rules! cooking_recipes {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name(pub CookingRecipe);
        impl $name {
            pub fn new(key: Key, result: ItemStack, input: RecipeChoice, experience: f32, cooking_time: i32) -> InventoryResult<Self> {
                CookingRecipe::new(key, result, input, experience, cooking_time).map(Self)
            }
        }
        keyed_recipe!($name, 0);
    )+};
}
cooking_recipes!(BlastingRecipe, CampfireRecipe, FurnaceRecipe, SmokingRecipe);

#[derive(Clone, Debug, PartialEq)]
pub struct StonecuttingRecipe {
    key: Key,
    result: ItemStack,
    input: RecipeChoice,
}

impl StonecuttingRecipe {
    pub fn new(key: Key, result: ItemStack, input: RecipeChoice) -> InventoryResult<Self> {
        check_result(&result)?;
        input.validate(false)?;
        Ok(Self { key, result, input })
    }
    pub fn input_choice(&self) -> &RecipeChoice {
        &self.input
    }
    pub fn input(&self) -> InventoryResult<ItemStack> {
        self.input.example()
    }
    pub fn set_input(&mut self, input: RecipeChoice) -> InventoryResult<&mut Self> {
        input.validate(false)?;
        self.input = input;
        Ok(self)
    }
    pub const fn group(&self) -> &'static str {
        ""
    }
    pub fn set_group(&mut self, _group: &str) {}
}
impl Recipe for StonecuttingRecipe {
    fn result(&self) -> ItemStack {
        self.result.clone()
    }
}
impl KeyedRecipe for StonecuttingRecipe {
    fn key(&self) -> &Key {
        &self.key
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BrewingRecipe {
    key: Key,
    result: ItemStack,
    pub input: RecipeChoice,
    pub ingredient: RecipeChoice,
}
impl BrewingRecipe {
    pub fn new(key: Key, result: ItemStack, input: RecipeChoice, ingredient: RecipeChoice) -> Self {
        Self {
            key,
            result,
            input,
            ingredient,
        }
    }
}
impl Recipe for BrewingRecipe {
    fn result(&self) -> ItemStack {
        self.result.clone()
    }
}
impl KeyedRecipe for BrewingRecipe {
    fn key(&self) -> &Key {
        &self.key
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SmithingRecipe {
    key: Key,
    result: ItemStack,
    pub base: RecipeChoice,
    pub addition: RecipeChoice,
    pub copy_data_components: bool,
}

impl SmithingRecipe {
    pub fn new(
        key: Key,
        result: ItemStack,
        base: Option<RecipeChoice>,
        addition: Option<RecipeChoice>,
        copy_data_components: bool,
    ) -> InventoryResult<Self> {
        check_result(&result)?;
        Ok(Self::with_result(
            key,
            result,
            base,
            addition,
            copy_data_components,
        ))
    }
    fn with_result(
        key: Key,
        result: ItemStack,
        base: Option<RecipeChoice>,
        addition: Option<RecipeChoice>,
        copy_data_components: bool,
    ) -> Self {
        Self {
            key,
            result,
            base: base.unwrap_or_default(),
            addition: addition.unwrap_or_default(),
            copy_data_components,
        }
    }
}
impl Recipe for SmithingRecipe {
    fn result(&self) -> ItemStack {
        self.result.clone()
    }
}
impl KeyedRecipe for SmithingRecipe {
    fn key(&self) -> &Key {
        &self.key
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SmithingTransformRecipe {
    pub smithing: SmithingRecipe,
    pub template: RecipeChoice,
}
impl SmithingTransformRecipe {
    pub fn new(smithing: SmithingRecipe, template: Option<RecipeChoice>) -> Self {
        Self {
            smithing,
            template: template.unwrap_or_default(),
        }
    }
}
keyed_recipe!(SmithingTransformRecipe, smithing);

#[derive(Clone, Debug, PartialEq)]
pub struct SmithingTrimRecipe {
    smithing: SmithingRecipe,
    pub template: RecipeChoice,
    pub pattern: TrimPattern,
}
impl SmithingTrimRecipe {
    pub fn new(
        key: Key,
        template: Option<RecipeChoice>,
        base: Option<RecipeChoice>,
        addition: Option<RecipeChoice>,
        pattern: TrimPattern,
        copy_data_components: bool,
    ) -> Self {
        Self {
            smithing: SmithingRecipe::with_result(
                key,
                ItemStack::empty(),
                base,
                addition,
                copy_data_components,
            ),
            template: template.unwrap_or_default(),
            pattern,
        }
    }
    pub fn smithing(&self) -> &SmithingRecipe {
        &self.smithing
    }
    pub fn infer_pattern(template: &RecipeChoice) -> InventoryResult<TrimPattern> {
        let candidate = match template {
            RecipeChoice::Material(_) | RecipeChoice::Exact(_) | RecipeChoice::ItemType(_) => {
                let material = template.example()?.material();
                material
                    .key()
                    .as_str()
                    .strip_suffix("_armor_trim_smithing_template")
                    .map(str::to_owned)
            }
            _ => None,
        };
        TrimPattern::vanilla(candidate.as_deref().unwrap_or("minecraft:bolt"))
            .or_else(|| TrimPattern::vanilla("minecraft:bolt"))
            .ok_or(InventoryError::InvalidValue("trim pattern"))
    }
}
keyed_recipe!(SmithingTrimRecipe, smithing);
impl ComplexRecipe for SmithingTrimRecipe {}

#[derive(Clone, Debug, PartialEq)]
pub struct TransmuteRecipe {
    pub crafting: CraftingRecipe,
    pub input: RecipeChoice,
    pub material: RecipeChoice,
}
impl TransmuteRecipe {
    pub fn new(
        key: Key,
        result: Material,
        input: RecipeChoice,
        material: RecipeChoice,
    ) -> InventoryResult<Self> {
        input.validate(false)?;
        material.validate(false)?;
        Ok(Self {
            crafting: CraftingRecipe::new(key, ItemStack::new(result, 1)?)?,
            input,
            material,
        })
    }
}
keyed_recipe!(TransmuteRecipe, crafting);
impl ComplexRecipe for TransmuteRecipe {}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemCraftResult {
    pub result: ItemStack,
    pub resulting_matrix: Vec<ItemStack>,
    pub overflow_items: Vec<ItemStack>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MerchantRecipe {
    result: ItemStack,
    ingredients: Vec<ItemStack>,
    pub uses: i32,
    pub max_uses: i32,
    pub experience_reward: bool,
    pub special_price: i32,
    pub demand: i32,
    pub villager_experience: i32,
    pub price_multiplier: f32,
    pub ignore_discounts: bool,
}
impl MerchantRecipe {
    pub fn new(result: ItemStack, max_uses: i32) -> InventoryResult<Self> {
        check_result(&result)?;
        Ok(Self {
            result,
            ingredients: Vec::new(),
            uses: 0,
            max_uses,
            experience_reward: false,
            special_price: 0,
            demand: 0,
            villager_experience: 0,
            price_multiplier: 0.0,
            ignore_discounts: false,
        })
    }
    pub fn ingredients(&self) -> &[ItemStack] {
        &self.ingredients
    }
    pub fn set_ingredients(&mut self, ingredients: Vec<ItemStack>) -> InventoryResult<()> {
        if ingredients.len() > 2 {
            return Err(InventoryError::TooManyIngredients);
        }
        if ingredients.iter().any(ItemStack::is_empty) {
            return Err(InventoryError::EmptyChoice);
        }
        self.ingredients = ingredients;
        Ok(())
    }
    pub fn add_ingredient(&mut self, ingredient: ItemStack) -> InventoryResult<()> {
        if self.ingredients.len() >= 2 {
            return Err(InventoryError::TooManyIngredients);
        }
        if ingredient.is_empty() {
            return Err(InventoryError::EmptyChoice);
        }
        self.ingredients.push(ingredient);
        Ok(())
    }
    pub fn remove_ingredient(&mut self, index: usize) -> Option<ItemStack> {
        (index < self.ingredients.len()).then(|| self.ingredients.remove(index))
    }
    pub fn adjusted_ingredient(&self) -> Option<ItemStack> {
        let mut item = self.ingredients.first()?.clone();
        self.adjust(&mut item);
        Some(item)
    }
    pub fn adjust(&self, item: &mut ItemStack) {
        if item.is_empty() {
            return;
        }
        let demand = ((item.amount().wrapping_mul(self.demand) as f32) * self.price_multiplier)
            .floor() as i32;
        let count = item
            .amount()
            .wrapping_add(demand.max(0))
            .wrapping_add(self.special_price);
        item.set_amount(count.min(item.max_stack_size()).max(1));
    }
}
impl Recipe for MerchantRecipe {
    fn result(&self) -> ItemStack {
        self.result.clone()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merchant {
    recipes: Vec<MerchantRecipe>,
    trader: Option<Key>,
}
impl Merchant {
    pub fn recipes(&self) -> &[MerchantRecipe] {
        &self.recipes
    }
    pub fn set_recipes(&mut self, recipes: Vec<MerchantRecipe>) {
        self.recipes = recipes;
    }
    pub fn recipe(&self, index: usize) -> Option<&MerchantRecipe> {
        self.recipes.get(index)
    }
    pub fn set_recipe(&mut self, index: usize, recipe: MerchantRecipe) -> InventoryResult<()> {
        *self
            .recipes
            .get_mut(index)
            .ok_or(InventoryError::InvalidValue("merchant recipe index"))? = recipe;
        Ok(())
    }
    pub fn trader(&self) -> Option<&Key> {
        self.trader.as_ref()
    }
    pub fn is_trading(&self) -> bool {
        self.trader.is_some()
    }
    pub fn set_trader(&mut self, trader: Option<Key>) {
        self.trader = trader;
    }
}
