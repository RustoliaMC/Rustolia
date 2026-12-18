use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use super::{
    Ingredient, ItemStack, RecipeAdvancement, RecipeBuilder, RecipeCategory,
    RecipeUnlockAdvancementBuilder, book_info, encode_stack, invalid, recipe,
};
use crate::data_core::Identifier;

struct Unlock {
    category: RecipeCategory,
    advancement: RecipeUnlockAdvancementBuilder,
}

impl Unlock {
    fn new(category: RecipeCategory) -> Self {
        Self {
            category,
            advancement: RecipeUnlockAdvancementBuilder::default(),
        }
    }

    fn finish(
        &self,
        id: &Identifier,
        recipe: Value,
    ) -> io::Result<(Value, Option<RecipeAdvancement>)> {
        Ok((recipe, Some(self.advancement.build(id, self.category)?)))
    }
}

macro_rules! unlock_methods {
    () => {
        pub fn unlocked_by(&mut self, name: impl Into<String>, criterion: Value) -> &mut Self {
            self.unlock.advancement.unlocked_by(name, criterion);
            self
        }
    };
}
macro_rules! group_method {
    () => {
        pub fn group(&mut self, group: impl Into<String>) -> &mut Self {
            self.group = group.into();
            self
        }
    };
}

pub struct ShapedRecipeBuilder {
    unlock: Unlock,
    result: ItemStack,
    key: BTreeMap<char, Ingredient>,
    pattern: Vec<String>,
    group: String,
    notify: bool,
}

impl ShapedRecipeBuilder {
    pub fn new(category: RecipeCategory, result: ItemStack) -> Self {
        Self {
            unlock: Unlock::new(category),
            result,
            key: BTreeMap::new(),
            pattern: Vec::new(),
            group: String::new(),
            notify: true,
        }
    }

    unlock_methods!();
    group_method!();

    pub fn define(&mut self, symbol: char, ingredient: Ingredient) -> io::Result<&mut Self> {
        if symbol == ' ' || symbol.len_utf16() != 1 || self.key.contains_key(&symbol) {
            return Err(invalid(format!(
                "invalid or duplicate recipe symbol {symbol:?}"
            )));
        }
        self.key.insert(symbol, ingredient);
        Ok(self)
    }

    pub fn pattern(&mut self, row: impl Into<String>) -> io::Result<&mut Self> {
        let row = row.into();
        let width = row.encode_utf16().count();
        if !(1..=3).contains(&width)
            || self.pattern.len() == 3
            || self
                .pattern
                .first()
                .is_some_and(|first| first.encode_utf16().count() != width)
        {
            return Err(invalid(
                "shaped recipe must have equal-width rows in a 3×3 grid",
            ));
        }
        self.pattern.push(row);
        Ok(self)
    }

    pub fn show_notification(&mut self, notify: bool) -> &mut Self {
        self.notify = notify;
        self
    }
}

impl RecipeBuilder for ShapedRecipeBuilder {
    fn default_id(&self) -> Option<Identifier> {
        Some(self.result.item.clone())
    }

    fn build(&self, id: &Identifier) -> io::Result<(Value, Option<RecipeAdvancement>)> {
        let used: BTreeSet<_> = self
            .pattern
            .iter()
            .flat_map(|row| row.chars())
            .filter(|&ch| ch != ' ')
            .collect();
        if used.is_empty() || used.into_iter().ne(self.key.keys().copied()) {
            return Err(invalid(
                "pattern must use exactly the defined recipe symbols",
            ));
        }
        let key: Map<_, _> = self
            .key
            .iter()
            .map(|(ch, ingredient)| Ok((ch.to_string(), ingredient.encode()?)))
            .collect::<io::Result<_>>()?;
        let mut value = recipe("crafting_shaped");
        book_info(
            &mut value,
            self.unlock.category.crafting_book(),
            &self.group,
        );
        value["key"] = json!(key);
        value["pattern"] = json!(self.pattern);
        value["result"] = self.result.encode()?;
        if !self.notify {
            value["show_notification"] = json!(false);
        }
        self.unlock.finish(id, value)
    }
}

pub struct ShapelessRecipeBuilder {
    unlock: Unlock,
    result: ItemStack,
    ingredients: Vec<Ingredient>,
    group: String,
}

impl ShapelessRecipeBuilder {
    pub fn new(category: RecipeCategory, result: ItemStack) -> Self {
        Self {
            unlock: Unlock::new(category),
            result,
            ingredients: Vec::new(),
            group: String::new(),
        }
    }

    unlock_methods!();
    group_method!();

    pub fn requires(&mut self, ingredient: Ingredient, count: usize) -> io::Result<&mut Self> {
        if count > 9 - self.ingredients.len() {
            return Err(invalid("shapeless recipe has more than nine ingredients"));
        }
        self.ingredients
            .extend(std::iter::repeat_n(ingredient, count));
        Ok(self)
    }
}

impl RecipeBuilder for ShapelessRecipeBuilder {
    fn default_id(&self) -> Option<Identifier> {
        Some(self.result.item.clone())
    }

    fn build(&self, id: &Identifier) -> io::Result<(Value, Option<RecipeAdvancement>)> {
        if self.ingredients.is_empty() {
            return Err(invalid("shapeless recipe has no ingredients"));
        }
        let mut value = recipe("crafting_shapeless");
        book_info(
            &mut value,
            self.unlock.category.crafting_book(),
            &self.group,
        );
        value["ingredients"] = Value::Array(
            self.ingredients
                .iter()
                .map(Ingredient::encode)
                .collect::<io::Result<_>>()?,
        );
        value["result"] = self.result.encode()?;
        self.unlock.finish(id, value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CookingKind {
    Smelting,
    Blasting,
    Smoking,
    CampfireCooking,
}

impl CookingKind {
    pub const fn serializer(self) -> &'static str {
        match self {
            Self::Smelting => "smelting",
            Self::Blasting => "blasting",
            Self::Smoking => "smoking",
            Self::CampfireCooking => "campfire_cooking",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CookingBookCategory {
    Food,
    Blocks,
    Misc,
}

pub struct SimpleCookingRecipeBuilder {
    unlock: Unlock,
    pub kind: CookingKind,
    pub book: CookingBookCategory,
    pub ingredient: Ingredient,
    pub result: ItemStack,
    pub experience: f32,
    pub cooking_time: i32,
    group: String,
}

impl SimpleCookingRecipeBuilder {
    pub fn new(
        kind: CookingKind,
        category: RecipeCategory,
        book: CookingBookCategory,
        ingredient: Ingredient,
        result: ItemStack,
        experience: f32,
        cooking_time: i32,
    ) -> Self {
        Self {
            unlock: Unlock::new(category),
            kind,
            book,
            ingredient,
            result,
            experience,
            cooking_time,
            group: String::new(),
        }
    }

    unlock_methods!();
    group_method!();

    pub(super) fn for_ingredient(&self, ingredient: Ingredient) -> Self {
        let mut recipe = Self::new(
            self.kind,
            self.unlock.category,
            self.book,
            ingredient,
            self.result.clone(),
            self.experience,
            self.cooking_time,
        );
        recipe.group.clone_from(&self.group);
        recipe
    }
}

impl RecipeBuilder for SimpleCookingRecipeBuilder {
    fn default_id(&self) -> Option<Identifier> {
        Some(self.result.item.clone())
    }

    fn build(&self, id: &Identifier) -> io::Result<(Value, Option<RecipeAdvancement>)> {
        if !self.experience.is_finite() || self.cooking_time <= 0 {
            return Err(invalid("invalid cooking recipe experience or duration"));
        }
        let mut value = recipe(self.kind.serializer());
        let category = match self.book {
            CookingBookCategory::Food => "food",
            CookingBookCategory::Blocks => "blocks",
            CookingBookCategory::Misc => "misc",
        };
        book_info(&mut value, category, &self.group);
        value["ingredient"] = self.ingredient.encode()?;
        value["result"] = self.result.encode()?;
        value["cookingtime"] = json!(self.cooking_time);
        if self.experience != 0.0 {
            value["experience"] = serde_json::from_str(&format!("{:?}", self.experience))?;
        }
        self.unlock.finish(id, value)
    }
}

pub struct SingleItemRecipeBuilder {
    unlock: Unlock,
    serializer: Identifier,
    ingredient: Ingredient,
    result: ItemStack,
}

impl SingleItemRecipeBuilder {
    pub fn new(
        serializer: Identifier,
        category: RecipeCategory,
        ingredient: Ingredient,
        result: ItemStack,
    ) -> Self {
        Self {
            unlock: Unlock::new(category),
            serializer,
            ingredient,
            result,
        }
    }

    pub fn stonecutting(
        category: RecipeCategory,
        ingredient: Ingredient,
        result: ItemStack,
    ) -> Self {
        Self::new(
            Identifier::parse("stonecutting").expect("valid serializer"),
            category,
            ingredient,
            result,
        )
    }

    unlock_methods!();
}

impl RecipeBuilder for SingleItemRecipeBuilder {
    fn default_id(&self) -> Option<Identifier> {
        Some(self.result.item.clone())
    }

    fn build(&self, id: &Identifier) -> io::Result<(Value, Option<RecipeAdvancement>)> {
        self.unlock.finish(id, json!({"type": self.serializer.to_string(), "ingredient": self.ingredient.encode()?, "result": self.result.encode()?}))
    }
}

pub struct SmithingTransformRecipeBuilder {
    unlock: Unlock,
    pub template: Option<Ingredient>,
    pub base: Ingredient,
    pub addition: Option<Ingredient>,
    pub result: ItemStack,
}

impl SmithingTransformRecipeBuilder {
    pub fn new(
        category: RecipeCategory,
        template: Ingredient,
        base: Ingredient,
        addition: Ingredient,
        result: ItemStack,
    ) -> Self {
        Self {
            unlock: Unlock::new(category),
            template: Some(template),
            base,
            addition: Some(addition),
            result,
        }
    }
    unlock_methods!();
}

impl RecipeBuilder for SmithingTransformRecipeBuilder {
    fn default_id(&self) -> Option<Identifier> {
        None
    }

    fn build(&self, id: &Identifier) -> io::Result<(Value, Option<RecipeAdvancement>)> {
        let mut value = recipe("smithing_transform");
        value["base"] = self.base.encode()?;
        value["result"] = self.result.encode()?;
        if let Some(template) = &self.template {
            value["template"] = template.encode()?;
        }
        if let Some(addition) = &self.addition {
            value["addition"] = addition.encode()?;
        }
        self.unlock.finish(id, value)
    }
}

pub struct SmithingTrimRecipeBuilder {
    unlock: Unlock,
    pub template: Ingredient,
    pub base: Ingredient,
    pub addition: Ingredient,
    pub pattern: Identifier,
}

impl SmithingTrimRecipeBuilder {
    pub fn new(
        category: RecipeCategory,
        template: Ingredient,
        base: Ingredient,
        addition: Ingredient,
        pattern: Identifier,
    ) -> Self {
        Self {
            unlock: Unlock::new(category),
            template,
            base,
            addition,
            pattern,
        }
    }
    unlock_methods!();
}

impl RecipeBuilder for SmithingTrimRecipeBuilder {
    fn default_id(&self) -> Option<Identifier> {
        None
    }

    fn build(&self, id: &Identifier) -> io::Result<(Value, Option<RecipeAdvancement>)> {
        self.unlock.finish(id, json!({"type": "minecraft:smithing_trim", "template": self.template.encode()?,
            "base": self.base.encode()?, "addition": self.addition.encode()?, "pattern": self.pattern.to_string()}))
    }
}

pub struct TransmuteRecipeBuilder {
    unlock: Unlock,
    pub input: Ingredient,
    pub material: Ingredient,
    pub result_item: Option<Identifier>,
    pub result_count: u8,
    pub result_components: Map<String, Value>,
    pub material_count: (Option<u32>, Option<u32>),
    pub add_material_count_to_result: bool,
    group: String,
}

impl TransmuteRecipeBuilder {
    pub fn new(
        category: RecipeCategory,
        input: Ingredient,
        material: Ingredient,
        result_item: Option<Identifier>,
    ) -> Self {
        Self {
            unlock: Unlock::new(category),
            input,
            material,
            result_item,
            result_count: 1,
            result_components: Map::new(),
            material_count: (Some(1), Some(1)),
            add_material_count_to_result: false,
            group: String::new(),
        }
    }
    unlock_methods!();
    group_method!();
}

impl RecipeBuilder for TransmuteRecipeBuilder {
    fn default_id(&self) -> Option<Identifier> {
        self.result_item.clone()
    }

    fn build(&self, id: &Identifier) -> io::Result<(Value, Option<RecipeAdvancement>)> {
        let mut value = recipe("crafting_transmute");
        book_info(
            &mut value,
            self.unlock.category.crafting_book(),
            &self.group,
        );
        value["input"] = self.input.encode()?;
        value["material"] = self.material.encode()?;
        value["result"] = encode_stack(
            self.result_item.as_ref(),
            self.result_count,
            &self.result_components,
        )?;
        let (min, max) = self.material_count;
        if min.zip(max).is_some_and(|(min, max)| min > max)
            || [min, max].into_iter().flatten().any(|n| n == 0 || n > 8)
        {
            return Err(invalid("invalid transmute material count"));
        }
        match (min, max) {
            (Some(1), Some(1)) => {}
            (Some(min), Some(max)) if min == max => value["material_count"] = json!(min),
            _ => value["material_count"] = json!({"min": min, "max": max}),
        }
        if self.add_material_count_to_result {
            value["add_material_count_to_result"] = json!(true);
        }
        self.unlock.finish(id, value)
    }
}

pub struct SpecialRecipeBuilder {
    recipe: Value,
    unlock: Option<Unlock>,
}

impl SpecialRecipeBuilder {
    pub fn new(serializer: Identifier, fields: Map<String, Value>) -> Self {
        let mut document = Value::Object(fields);
        document["type"] = json!(serializer.to_string());
        Self {
            recipe: document,
            unlock: None,
        }
    }

    pub fn unlocked_by(&mut self, name: impl Into<String>, criterion: Value) -> &mut Self {
        self.unlock
            .get_or_insert_with(|| Unlock::new(RecipeCategory::Misc))
            .advancement
            .unlocked_by(name, criterion);
        self
    }
}

impl RecipeBuilder for SpecialRecipeBuilder {
    fn default_id(&self) -> Option<Identifier> {
        None
    }

    fn build(&self, id: &Identifier) -> io::Result<(Value, Option<RecipeAdvancement>)> {
        if let Some(unlock) = &self.unlock {
            unlock.finish(id, self.recipe.clone())
        } else {
            Ok((self.recipe.clone(), None))
        }
    }
}

pub struct CustomCraftingRecipeBuilder<F> {
    unlock: Unlock,
    group: String,
    factory: F,
}

impl<F: Fn(&str, &str) -> Value> CustomCraftingRecipeBuilder<F> {
    pub fn new(category: RecipeCategory, factory: F) -> Self {
        Self {
            unlock: Unlock::new(category),
            group: String::new(),
            factory,
        }
    }
    unlock_methods!();
    group_method!();
}

impl<F: Fn(&str, &str) -> Value> RecipeBuilder for CustomCraftingRecipeBuilder<F> {
    fn default_id(&self) -> Option<Identifier> {
        None
    }

    fn build(&self, id: &Identifier) -> io::Result<(Value, Option<RecipeAdvancement>)> {
        let recipe = (self.factory)(self.unlock.category.crafting_book(), &self.group);
        if recipe.get("type").and_then(Value::as_str).is_none() {
            return Err(invalid("custom recipe requires a serializer type"));
        }
        self.unlock.finish(id, recipe)
    }
}
