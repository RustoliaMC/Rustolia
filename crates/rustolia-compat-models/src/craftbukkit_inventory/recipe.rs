use super::{
    ComponentChange, ComponentValue, CraftItemStack, CraftTrimMaterial, CraftTrimPattern,
    InventoryError, InventoryResult, Material,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

type ChoicePredicate = Arc<dyn Fn(&CraftItemStack) -> bool + Send + Sync>;

#[derive(Clone)]
pub enum CraftRecipeChoice {
    Empty,
    Materials(BTreeSet<Material>),
    ItemTypes(BTreeSet<Material>),
    Exact(Vec<CraftItemStack>),
    Predicate {
        sample: CraftItemStack,
        predicate: ChoicePredicate,
    },
}

impl fmt::Debug for CraftRecipeChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Empty"),
            Self::Materials(values) => f.debug_tuple("Materials").field(values).finish(),
            Self::ItemTypes(values) => f.debug_tuple("ItemTypes").field(values).finish(),
            Self::Exact(values) => f.debug_tuple("Exact").field(values).finish(),
            Self::Predicate { sample, .. } => f
                .debug_struct("Predicate")
                .field("sample", sample)
                .finish_non_exhaustive(),
        }
    }
}

impl CraftRecipeChoice {
    pub fn materials(choices: impl IntoIterator<Item = Material>) -> InventoryResult<Self> {
        let choice = Self::Materials(choices.into_iter().collect());
        choice.require_ingredient()?;
        Ok(choice)
    }

    pub fn item_types(choices: impl IntoIterator<Item = Material>) -> InventoryResult<Self> {
        let choice = Self::ItemTypes(choices.into_iter().collect());
        choice.require_ingredient()?;
        Ok(choice)
    }

    pub fn exact(choices: impl IntoIterator<Item = CraftItemStack>) -> InventoryResult<Self> {
        let choice = Self::Exact(choices.into_iter().collect());
        choice.require_ingredient()?;
        Ok(choice)
    }

    pub fn predicate(
        sample: CraftItemStack,
        predicate: impl Fn(&CraftItemStack) -> bool + Send + Sync + 'static,
    ) -> InventoryResult<Self> {
        let choice = Self::Predicate {
            sample,
            predicate: Arc::new(predicate),
        };
        choice.require_ingredient()?;
        Ok(choice)
    }

    pub fn matches(&self, item: &CraftItemStack) -> bool {
        match self {
            Self::Empty => item.is_empty(),
            Self::Materials(values) | Self::ItemTypes(values) => {
                !item.is_empty() && values.contains(item.material())
            }
            Self::Exact(values) => {
                !item.is_empty() && values.iter().any(|value| value.is_similar(item))
            }
            Self::Predicate { predicate, .. } => !item.is_empty() && predicate(item),
        }
    }

    pub fn require_ingredient(&self) -> InventoryResult<()> {
        let valid = match self {
            Self::Empty => false,
            Self::Materials(values) | Self::ItemTypes(values) => values
                .iter()
                .any(|value| value.is_item() && !value.is_air()),
            Self::Exact(values) => values.iter().any(|value| !value.is_empty()),
            Self::Predicate { sample, .. } => !sample.is_empty(),
        };
        if valid {
            Ok(())
        } else {
            Err(InventoryError::EmptyIngredient)
        }
    }
}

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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecipeKey(Material);

impl RecipeKey {
    pub fn new(key: &str) -> InventoryResult<Self> {
        Ok(Self(
            Material::new(key).map_err(|_| InventoryError::InvalidRecipe)?,
        ))
    }
    pub fn as_str(&self) -> &str {
        self.0.key()
    }
}

#[derive(Clone, Debug)]
pub struct CraftShapedRecipe {
    pub key: RecipeKey,
    pub group: String,
    pub category: CraftingBookCategory,
    result: CraftItemStack,
    rows: Vec<Vec<u16>>,
    ingredients: BTreeMap<u16, CraftRecipeChoice>,
}

impl CraftShapedRecipe {
    pub fn new(key: RecipeKey, result: CraftItemStack) -> InventoryResult<Self> {
        require_result(&result)?;
        Ok(Self {
            key,
            result,
            group: String::new(),
            category: CraftingBookCategory::Misc,
            rows: Vec::new(),
            ingredients: BTreeMap::new(),
        })
    }

    pub fn shape(&mut self, rows: &[impl AsRef<str>]) -> InventoryResult<&mut Self> {
        if !(1..=3).contains(&rows.len()) {
            return Err(InventoryError::InvalidShape);
        }
        let shape: Vec<Vec<u16>> = rows
            .iter()
            .map(|row| row.as_ref().encode_utf16().collect())
            .collect();
        let width = shape[0].len();
        if !(1..=3).contains(&width) || shape.iter().any(|row| row.len() != width) {
            return Err(InventoryError::InvalidShape);
        }
        self.ingredients
            .retain(|symbol, _| shape.iter().any(|row| row.contains(symbol)));
        self.rows = shape;
        Ok(self)
    }

    pub fn rows(&self) -> Vec<String> {
        self.rows
            .iter()
            .map(|row| String::from_utf16_lossy(row))
            .collect()
    }

    pub fn result(&self) -> &CraftItemStack {
        &self.result
    }

    pub fn set_ingredient(
        &mut self,
        symbol: char,
        choice: CraftRecipeChoice,
    ) -> InventoryResult<&mut Self> {
        let unit = u16::try_from(u32::from(symbol))
            .map_err(|_| InventoryError::UndefinedIngredient(symbol))?;
        self.set_ingredient_unit(unit, choice)?;
        Ok(self)
    }

    /// Java recipe symbols occupy one UTF-16 code unit.
    pub fn set_ingredient_unit(
        &mut self,
        symbol: u16,
        choice: CraftRecipeChoice,
    ) -> InventoryResult<&mut Self> {
        if symbol == u16::from(b' ') || !self.rows.iter().any(|row| row.contains(&symbol)) {
            return Err(InventoryError::UndefinedIngredient(
                char::from_u32(u32::from(symbol)).unwrap_or(char::REPLACEMENT_CHARACTER),
            ));
        }
        choice.require_ingredient()?;
        self.ingredients.insert(symbol, choice);
        Ok(self)
    }

    pub fn pattern(&self) -> InventoryResult<ShapedPattern> {
        let cells: Vec<Vec<Option<CraftRecipeChoice>>> = self
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|symbol| self.ingredients.get(symbol).cloned())
                    .collect()
            })
            .collect();
        let mut occupied = cells.iter().enumerate().flat_map(|(y, row)| {
            row.iter()
                .enumerate()
                .filter_map(move |(x, item)| item.as_ref().map(|_| (x, y)))
        });
        let (x, y) = occupied.next().ok_or(InventoryError::InvalidShape)?;
        let (left, right, top, bottom) =
            occupied.fold((x, x, y, y), |(left, right, top, bottom), (x, y)| {
                (left.min(x), right.max(x), top.min(y), bottom.max(y))
            });
        let ingredients = cells[top..=bottom]
            .iter()
            .flat_map(|row| row[left..=right].iter().cloned())
            .collect();
        Ok(ShapedPattern {
            width: right - left + 1,
            height: bottom - top + 1,
            ingredients,
        })
    }
}

#[derive(Clone, Debug)]
pub struct ShapedPattern {
    width: usize,
    height: usize,
    ingredients: Vec<Option<CraftRecipeChoice>>,
}

impl ShapedPattern {
    pub fn width(&self) -> usize {
        self.width
    }
    pub fn height(&self) -> usize {
        self.height
    }
    pub fn ingredients(&self) -> &[Option<CraftRecipeChoice>] {
        &self.ingredients
    }

    pub fn matches(&self, width: usize, height: usize, grid: &[CraftItemStack]) -> bool {
        if !(1..=3).contains(&width)
            || !(1..=3).contains(&height)
            || grid.len() != width * height
            || self.width > width
            || self.height > height
        {
            return false;
        }
        (0..=height - self.height).any(|top| {
            (0..=width - self.width).any(|left| {
                [false, true].into_iter().any(|mirror| {
                    grid.iter().enumerate().all(|(index, item)| {
                        let x = index % width;
                        let y = index / width;
                        if x < left || y < top || x >= left + self.width || y >= top + self.height {
                            return item.is_empty();
                        }
                        let x = if mirror {
                            self.width - 1 - (x - left)
                        } else {
                            x - left
                        };
                        self.ingredients[(y - top) * self.width + x]
                            .as_ref()
                            .map_or_else(|| item.is_empty(), |choice| choice.matches(item))
                    })
                })
            })
        })
    }
}

#[derive(Clone, Debug)]
pub struct CraftShapelessRecipe {
    pub key: RecipeKey,
    pub group: String,
    pub category: CraftingBookCategory,
    result: CraftItemStack,
    ingredients: Vec<CraftRecipeChoice>,
}

impl CraftShapelessRecipe {
    pub fn new(key: RecipeKey, result: CraftItemStack) -> InventoryResult<Self> {
        require_result(&result)?;
        Ok(Self {
            key,
            result,
            group: String::new(),
            category: CraftingBookCategory::Misc,
            ingredients: Vec::new(),
        })
    }

    pub fn add_ingredient(&mut self, choice: CraftRecipeChoice) -> InventoryResult<&mut Self> {
        choice.require_ingredient()?;
        if self.ingredients.len() == 9 {
            return Err(InventoryError::InvalidRecipe);
        }
        self.ingredients.push(choice);
        Ok(self)
    }

    pub fn remove_ingredient(&mut self, index: usize) -> Option<CraftRecipeChoice> {
        (index < self.ingredients.len()).then(|| self.ingredients.remove(index))
    }

    pub fn ingredients(&self) -> &[CraftRecipeChoice] {
        &self.ingredients
    }
    pub fn result(&self) -> &CraftItemStack {
        &self.result
    }

    pub fn matches(&self, grid: &[CraftItemStack]) -> bool {
        let inputs: Vec<_> = grid.iter().filter(|item| !item.is_empty()).collect();
        if inputs.is_empty() || inputs.len() != self.ingredients.len() || grid.len() > 9 {
            return false;
        }
        let mut masks: Vec<u16> = self
            .ingredients
            .iter()
            .map(|choice| {
                inputs
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| choice.matches(item))
                    .map(|(index, _)| 1 << index)
                    .fold(0, |mask, bit| mask | bit)
            })
            .collect();
        masks.sort_by_key(|mask| mask.count_ones());
        fn assign(masks: &[u16], used: u16) -> bool {
            let Some((&mask, rest)) = masks.split_first() else {
                return true;
            };
            let mut candidates = mask & !used;
            while candidates != 0 {
                let bit = 1 << candidates.trailing_zeros();
                if assign(rest, used | bit) {
                    return true;
                }
                candidates ^= bit;
            }
            false
        }
        assign(&masks, 0)
    }
}

fn require_result(result: &CraftItemStack) -> InventoryResult<()> {
    if result.is_empty() {
        Err(InventoryError::EmptyResult)
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CookingKind {
    Furnace,
    Blasting,
    Smoking,
    Campfire,
}

#[derive(Clone, Debug)]
pub struct CookingRecipe {
    pub key: RecipeKey,
    pub group: String,
    pub category: CookingBookCategory,
    pub experience: f32,
    pub cooking_time: i32,
    pub kind: CookingKind,
    pub input: CraftRecipeChoice,
    pub result: CraftItemStack,
}

macro_rules! cooking_recipe {
    ($name:ident, $kind:ident) => {
        #[derive(Clone, Debug)]
        pub struct $name(CookingRecipe);
        impl $name {
            pub fn new(
                key: RecipeKey,
                result: CraftItemStack,
                input: CraftRecipeChoice,
                experience: f32,
                cooking_time: i32,
            ) -> InventoryResult<Self> {
                require_result(&result)?;
                input.require_ingredient()?;
                Ok(Self(CookingRecipe {
                    key,
                    result,
                    input,
                    experience,
                    cooking_time,
                    group: String::new(),
                    category: CookingBookCategory::Misc,
                    kind: CookingKind::$kind,
                }))
            }
            pub fn data(&self) -> &CookingRecipe {
                &self.0
            }
            pub fn with_book_info(mut self, group: String, category: CookingBookCategory) -> Self {
                self.0.group = group;
                self.0.category = category;
                self
            }
        }
    };
}

cooking_recipe!(CraftFurnaceRecipe, Furnace);
cooking_recipe!(CraftBlastingRecipe, Blasting);
cooking_recipe!(CraftSmokingRecipe, Smoking);
cooking_recipe!(CraftCampfireRecipe, Campfire);

#[derive(Clone, Debug)]
pub struct CraftStonecuttingRecipe {
    pub key: RecipeKey,
    pub group: String,
    pub input: CraftRecipeChoice,
    pub result: CraftItemStack,
}

impl CraftStonecuttingRecipe {
    pub fn new(
        key: RecipeKey,
        result: CraftItemStack,
        input: CraftRecipeChoice,
    ) -> InventoryResult<Self> {
        require_result(&result)?;
        input.require_ingredient()?;
        Ok(Self {
            key,
            group: String::new(),
            input,
            result,
        })
    }
}

#[derive(Clone, Debug)]
pub struct CraftBrewingRecipe {
    pub key: RecipeKey,
    pub input: CraftRecipeChoice,
    pub ingredient: CraftRecipeChoice,
    pub result: CraftItemStack,
}

impl CraftBrewingRecipe {
    pub fn new(
        key: RecipeKey,
        result: CraftItemStack,
        input: CraftRecipeChoice,
        ingredient: CraftRecipeChoice,
    ) -> InventoryResult<Self> {
        require_result(&result)?;
        input.require_ingredient()?;
        ingredient.require_ingredient()?;
        Ok(Self {
            key,
            input,
            ingredient,
            result,
        })
    }
}

#[derive(Clone, Debug)]
pub struct SmithingIngredients {
    pub template: CraftRecipeChoice,
    pub base: CraftRecipeChoice,
    pub addition: CraftRecipeChoice,
}

impl SmithingIngredients {
    pub fn matches(
        &self,
        template: &CraftItemStack,
        base: &CraftItemStack,
        addition: &CraftItemStack,
    ) -> bool {
        self.template.matches(template)
            && self.base.matches(base)
            && self.addition.matches(addition)
    }
}

#[derive(Clone, Debug)]
pub struct CraftSmithingTransformRecipe {
    pub key: RecipeKey,
    pub ingredients: SmithingIngredients,
    pub result: CraftItemStack,
    pub copy_data_components: bool,
}

impl CraftSmithingTransformRecipe {
    pub fn new(
        key: RecipeKey,
        result: CraftItemStack,
        ingredients: SmithingIngredients,
        copy_data_components: bool,
    ) -> InventoryResult<Self> {
        require_result(&result)?;
        Ok(Self {
            key,
            result,
            ingredients,
            copy_data_components,
        })
    }

    pub fn assemble(&self, base: &CraftItemStack) -> CraftItemStack {
        copy_patch(&self.result, base, self.copy_data_components)
    }
}

#[derive(Clone, Debug)]
pub struct CraftSmithingTrimRecipe {
    pub key: RecipeKey,
    pub ingredients: SmithingIngredients,
    pub pattern: CraftTrimPattern,
    pub copy_data_components: bool,
}

impl CraftSmithingTrimRecipe {
    pub fn assemble(
        &self,
        base: &CraftItemStack,
        material: &CraftTrimMaterial,
    ) -> Option<CraftItemStack> {
        if base.is_empty() {
            return None;
        }
        let trim = ComponentValue::Map(BTreeMap::from([
            ("material".into(), material.key.clone().into()),
            ("pattern".into(), self.pattern.key.clone().into()),
        ]));
        if base.component("trim") == Some(&trim) {
            return None;
        }
        let mut patch = if self.copy_data_components {
            base.patch().clone()
        } else {
            BTreeMap::new()
        };
        patch.insert("minecraft:trim".into(), ComponentChange::Set(trim));
        Some(CraftItemStack::from_patch(
            base.material().clone(),
            1,
            patch,
        ))
    }
}

#[derive(Clone, Debug)]
pub struct CraftTransmuteRecipe {
    pub key: RecipeKey,
    pub group: String,
    pub category: CraftingBookCategory,
    pub input: CraftRecipeChoice,
    pub material: CraftRecipeChoice,
    pub result: CraftItemStack,
}

impl CraftTransmuteRecipe {
    pub fn new(
        key: RecipeKey,
        result: Material,
        input: CraftRecipeChoice,
        material: CraftRecipeChoice,
    ) -> InventoryResult<Self> {
        let result = CraftItemStack::new(result, 1);
        require_result(&result)?;
        input.require_ingredient()?;
        material.require_ingredient()?;
        Ok(Self {
            key,
            group: String::new(),
            category: CraftingBookCategory::Misc,
            input,
            material,
            result,
        })
    }

    pub fn assemble(&self, input: &CraftItemStack) -> CraftItemStack {
        copy_patch(&self.result, input, true)
    }
}

fn copy_patch(result: &CraftItemStack, input: &CraftItemStack, copy: bool) -> CraftItemStack {
    if !copy {
        return result.clone();
    }
    let mut patch = input.patch().clone();
    patch.extend(result.patch().clone());
    CraftItemStack::from_patch(result.material().clone(), result.amount() as i32, patch)
}

type ComplexAssembler = Arc<dyn Fn(&[CraftItemStack]) -> Option<CraftItemStack> + Send + Sync>;

#[derive(Clone)]
pub struct CraftComplexRecipe {
    pub key: RecipeKey,
    pub display_result: CraftItemStack,
    assembler: ComplexAssembler,
}

impl CraftComplexRecipe {
    pub fn from_native(
        key: RecipeKey,
        display_result: CraftItemStack,
        assembler: impl Fn(&[CraftItemStack]) -> Option<CraftItemStack> + Send + Sync + 'static,
    ) -> Self {
        Self {
            key,
            display_result,
            assembler: Arc::new(assembler),
        }
    }

    pub fn assemble(&self, grid: &[CraftItemStack]) -> Option<CraftItemStack> {
        (self.assembler)(grid)
    }
}

#[derive(Clone)]
pub enum CraftRecipe {
    Shaped(CraftShapedRecipe),
    Shapeless(CraftShapelessRecipe),
    Cooking(CookingRecipe),
    Brewing(CraftBrewingRecipe),
    Stonecutting(CraftStonecuttingRecipe),
    SmithingTransform(CraftSmithingTransformRecipe),
    SmithingTrim(CraftSmithingTrimRecipe),
    Complex(CraftComplexRecipe),
    Transmute(CraftTransmuteRecipe),
}

impl CraftRecipe {
    pub fn key(&self) -> &RecipeKey {
        match self {
            Self::Shaped(recipe) => &recipe.key,
            Self::Shapeless(recipe) => &recipe.key,
            Self::Cooking(recipe) => &recipe.key,
            Self::Brewing(recipe) => &recipe.key,
            Self::Stonecutting(recipe) => &recipe.key,
            Self::SmithingTransform(recipe) => &recipe.key,
            Self::SmithingTrim(recipe) => &recipe.key,
            Self::Complex(recipe) => &recipe.key,
            Self::Transmute(recipe) => &recipe.key,
        }
    }

    pub fn validate(&self) -> InventoryResult<()> {
        match self {
            Self::Shaped(recipe) => {
                recipe.pattern()?;
            }
            Self::Shapeless(recipe) if recipe.ingredients.is_empty() => {
                return Err(InventoryError::EmptyIngredient);
            }
            Self::Cooking(recipe) => {
                recipe.input.require_ingredient()?;
                require_result(&recipe.result)?;
            }
            Self::Brewing(recipe) => {
                recipe.input.require_ingredient()?;
                recipe.ingredient.require_ingredient()?;
                require_result(&recipe.result)?;
            }
            Self::Stonecutting(recipe) => {
                recipe.input.require_ingredient()?;
                require_result(&recipe.result)?;
            }
            Self::SmithingTransform(recipe) => {
                require_result(&recipe.result)?;
            }
            Self::Transmute(recipe) => {
                recipe.input.require_ingredient()?;
                recipe.material.require_ingredient()?;
                require_result(&recipe.result)?;
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct RecipeRegistry(BTreeMap<String, CraftRecipe>);

impl RecipeRegistry {
    pub fn register(&mut self, recipe: CraftRecipe) -> InventoryResult<()> {
        recipe.validate()?;
        let key = recipe.key().as_str().to_owned();
        if self.0.contains_key(&key) {
            return Err(InventoryError::InvalidRecipe);
        }
        self.0.insert(key, recipe);
        Ok(())
    }

    pub fn get(&self, key: &RecipeKey) -> Option<&CraftRecipe> {
        self.0.get(key.as_str())
    }
    pub fn remove(&mut self, key: &RecipeKey) -> Option<CraftRecipe> {
        self.0.remove(key.as_str())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftItemCraftResult {
    pub result: CraftItemStack,
    pub resulting_matrix: [Option<CraftItemStack>; 9],
    pub overflow_items: Vec<CraftItemStack>,
}

impl CraftItemCraftResult {
    pub fn new(result: CraftItemStack) -> Self {
        Self {
            result,
            resulting_matrix: std::array::from_fn(|_| None),
            overflow_items: Vec::new(),
        }
    }

    pub fn set_result_matrix(
        &mut self,
        slot: usize,
        item: Option<CraftItemStack>,
    ) -> InventoryResult<()> {
        *self
            .resulting_matrix
            .get_mut(slot)
            .ok_or(InventoryError::InvalidSlot(slot as i32))? = item;
        Ok(())
    }
}

impl RecipeRegistry {
    pub fn iter_mut(&mut self) -> RecipeIterator<'_> {
        let keys = self.0.keys().cloned().collect::<Vec<_>>().into_iter();
        RecipeIterator {
            registry: self,
            keys,
            current: None,
        }
    }
}

/// Removing during iteration updates the same registry used for keyed lookup.
pub struct RecipeIterator<'a> {
    registry: &'a mut RecipeRegistry,
    keys: std::vec::IntoIter<String>,
    current: Option<String>,
}

impl Iterator for RecipeIterator<'_> {
    type Item = CraftRecipe;

    fn next(&mut self) -> Option<Self::Item> {
        let key = self.keys.next()?;
        let recipe = self.registry.0.get(&key)?.clone();
        self.current = Some(key);
        Some(recipe)
    }
}

impl RecipeIterator<'_> {
    pub fn remove_current(&mut self) -> Option<CraftRecipe> {
        self.registry.0.remove(&self.current.take()?)
    }
}
