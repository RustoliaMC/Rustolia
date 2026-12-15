//! Slot and recipe displays and their protocol dispatch identifiers.
use super::super::{
    HolderSet, Identifier, ItemStack, ItemTemplate, vanilla_id, with_default_component,
};
use super::super::{component::RegistryValue, equipment::trim::TrimPattern};
use super::{Ingredient, RecipeBookCategory, RecipeContext};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub mod slot_displays {
    super::super::super::identifiers! {
        EMPTY => "empty",
        ANY_FUEL => "any_fuel",
        WITH_ANY_POTION => "with_any_potion",
        ONLY_WITH_COMPONENT => "only_with_component",
        ITEM => "item",
        ITEM_STACK => "item_stack",
        TAG => "tag",
        DYED => "dyed",
        SMITHING_TRIM => "smithing_trim",
        WITH_REMAINDER => "with_remainder",
        COMPOSITE => "composite",
    }
}
pub mod recipe_displays {
    super::super::super::identifiers! {
        CRAFTING_SHAPELESS => "crafting_shapeless",
        CRAFTING_SHAPED => "crafting_shaped",
        FURNACE => "furnace",
        STONECUTTER => "stonecutter",
        SMITHING => "smithing",
    }
}

pub trait SlotDisplayContext: RecipeContext {
    fn cooking_fuels(&self) -> Vec<Identifier> {
        Vec::new()
    }
    fn potions(&self) -> Vec<Identifier> {
        Vec::new()
    }
    fn item_enabled(&self, _item: &Identifier) -> bool {
        true
    }
    fn has_component(&self, item: &ItemTemplate, component: &Identifier) -> bool {
        !item.components.contains_key(&format!("!{component}"))
            && (item.components.contains_key(component.as_str())
                || self
                    .item_template(&item.id)
                    .components
                    .contains_key(component.as_str()))
    }
    fn dye(&self, target: &ItemTemplate, dye: &ItemTemplate) -> ItemStack {
        use super::super::equipment::assets::DyeColor;
        let defaults = self.item_template(&dye.id);
        let name =
            component_value(dye, &defaults, "minecraft:dye").and_then(serde_json::Value::as_str);
        let color = DyeColor::ALL
            .into_iter()
            .find(|color| Some(color.name()) == name)
            .unwrap_or(DyeColor::White);
        let target_defaults = self.item_template(&target.id);
        let current = component_value(target, &target_defaults, "minecraft:dyed_color")
            .and_then(serde_json::Value::as_i64);
        let colors =
            std::iter::once(color.texture_diffuse_color()).chain(current.map(|value| value as u32));
        let count = if current.is_some() { 2 } else { 1 };
        let mut rgb = [0_u32; 3];
        let mut brightness = 0_u32;
        for color in colors {
            let channels = [(color >> 16) & 255, (color >> 8) & 255, color & 255];
            for (sum, value) in rgb.iter_mut().zip(channels) {
                *sum += value;
            }
            brightness += channels.into_iter().max().unwrap_or(0);
        }
        rgb = rgb.map(|value| value / count);
        let peak = rgb.into_iter().max().unwrap_or(0);
        if peak != 0 {
            rgb = rgb.map(|value| {
                (value as f32 * (brightness as f32 / count as f32) / peak as f32) as u32
            });
        }
        let [r, g, b] = rgb;
        let mut target = target.clone();
        target.count = 1;
        Some(with_default_component(
            target,
            "minecraft:dyed_color",
            json!((r << 16) | (g << 8) | b),
        ))
    }
    fn smithing_trim(
        &self,
        base: &ItemTemplate,
        material: &ItemTemplate,
        pattern: &RegistryValue<TrimPattern>,
    ) -> ItemStack {
        let defaults = self.item_template(&material.id);
        let material = component_value(material, &defaults, "minecraft:provides_trim_material")?;
        let trim = json!({"material": material, "pattern": pattern});
        if component_value(base, &self.item_template(&base.id), "minecraft:trim") == Some(&trim) {
            return None;
        }
        let mut base = base.clone();
        base.count = 1;
        Some(with_default_component(base, "minecraft:trim", trim))
    }
    /// A stable seed for one display instance.
    fn smithing_demo_seed(&self, _slot: &SlotDisplay) -> u64 {
        0
    }
}
fn component_value<'a>(
    item: &'a ItemTemplate,
    defaults: &'a ItemTemplate,
    component: &str,
) -> Option<&'a serde_json::Value> {
    if item.components.contains_key(&format!("!{component}")) {
        return None;
    }
    item.components
        .get(component)
        .or_else(|| defaults.components.get(component))
}
impl SlotDisplayContext for () {}

impl SlotDisplayContext for crate::registry::RegistrySnapshot {
    fn potions(&self) -> Vec<Identifier> {
        self.entries("minecraft:potion")
            .unwrap_or_default()
            .iter()
            .filter_map(|name| Identifier::parse(name).ok())
            .collect()
    }

    fn item_enabled(&self, item: &Identifier) -> bool {
        self.id("minecraft:item", item.as_str()).is_some()
    }
}

pub trait DisplayContentsFactory<T> {
    fn for_stack(&self, stack: ItemTemplate) -> Option<T>;
    fn supports_remainders(&self) -> bool {
        false
    }
    fn add_remainder(&self, entry: T, _remainders: &[T]) -> T {
        entry
    }
}

struct StackFactory;
impl DisplayContentsFactory<ItemTemplate> for StackFactory {
    fn for_stack(&self, stack: ItemTemplate) -> Option<ItemTemplate> {
        Some(stack)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum SlotDisplay {
    #[serde(rename = "minecraft:empty", alias = "empty")]
    Empty,
    #[serde(rename = "minecraft:any_fuel", alias = "any_fuel")]
    AnyFuel,
    #[serde(rename = "minecraft:with_any_potion", alias = "with_any_potion")]
    WithAnyPotion { contents: Box<Self> },
    #[serde(
        rename = "minecraft:only_with_component",
        alias = "only_with_component"
    )]
    OnlyWithComponent {
        contents: Box<Self>,
        component: Identifier,
    },
    #[serde(rename = "minecraft:item", alias = "item")]
    Item { item: Identifier },
    #[serde(rename = "minecraft:item_stack", alias = "item_stack")]
    ItemStack { item: ItemTemplate },
    #[serde(rename = "minecraft:tag", alias = "tag")]
    Tag { tag: HolderSet },
    #[serde(rename = "minecraft:dyed", alias = "dyed")]
    Dyed { dye: Box<Self>, target: Box<Self> },
    #[serde(rename = "minecraft:smithing_trim", alias = "smithing_trim")]
    SmithingTrim {
        base: Box<Self>,
        material: Box<Self>,
        pattern: RegistryValue<TrimPattern>,
    },
    #[serde(rename = "minecraft:with_remainder", alias = "with_remainder")]
    WithRemainder {
        input: Box<Self>,
        remainder: Box<Self>,
    },
    #[serde(rename = "minecraft:composite", alias = "composite")]
    Composite { contents: Vec<Self> },
}

impl SlotDisplay {
    pub fn stream_id(&self) -> i32 {
        match self {
            Self::Empty => 0,
            Self::AnyFuel => 1,
            Self::WithAnyPotion { .. } => 2,
            Self::OnlyWithComponent { .. } => 3,
            Self::Item { .. } => 4,
            Self::ItemStack { .. } => 5,
            Self::Tag { .. } => 6,
            Self::Dyed { .. } => 7,
            Self::SmithingTrim { .. } => 8,
            Self::WithRemainder { .. } => 9,
            Self::Composite { .. } => 10,
        }
    }
    pub fn type_id(&self) -> &'static str {
        slot_displays::IDS[self.stream_id() as usize]
    }
    pub fn is_enabled(&self, context: &dyn SlotDisplayContext) -> bool {
        match self {
            Self::Item { item } => context.item_enabled(item),
            Self::ItemStack { item } => context.item_enabled(&item.id),
            Self::Composite { contents } => {
                contents.iter().all(|display| display.is_enabled(context))
            }
            Self::WithRemainder { input, remainder } => {
                input.is_enabled(context) && remainder.is_enabled(context)
            }
            _ => true,
        }
    }
    pub fn resolve_for_stacks(&self, context: &dyn SlotDisplayContext) -> Vec<ItemTemplate> {
        self.resolve(context, &StackFactory)
    }
    pub fn resolve_for_first_stack(&self, context: &dyn SlotDisplayContext) -> ItemStack {
        self.resolve_for_stacks(context).into_iter().next()
    }
    pub fn resolve<T>(
        &self,
        context: &dyn SlotDisplayContext,
        factory: &dyn DisplayContentsFactory<T>,
    ) -> Vec<T> {
        match self {
            Self::Empty => Vec::new(),
            Self::AnyFuel => context
                .cooking_fuels()
                .iter()
                .filter_map(|id| factory.for_stack(context.item_template(id)))
                .collect(),
            Self::Item { item } => factory
                .for_stack(context.item_template(item))
                .into_iter()
                .collect(),
            Self::ItemStack { item } => factory.for_stack(item.clone()).into_iter().collect(),
            Self::Tag { tag } => {
                let items = match tag {
                    HolderSet::Tag(tag) => context.item_tag(tag),
                    HolderSet::Direct(items) => items.clone(),
                };
                items
                    .iter()
                    .filter_map(|id| factory.for_stack(context.item_template(id)))
                    .collect()
            }
            Self::WithAnyPotion { contents } => {
                let stacks = contents.resolve_for_stacks(context);
                context
                    .potions()
                    .into_iter()
                    .flat_map(|potion| {
                        stacks.iter().filter_map(move |stack| {
                            factory.for_stack(with_default_component(
                                stack.clone(),
                                "minecraft:potion_contents",
                                json!({"potion": potion}),
                            ))
                        })
                    })
                    .collect()
            }
            Self::OnlyWithComponent {
                contents,
                component,
            } => contents
                .resolve_for_stacks(context)
                .into_iter()
                .filter(|item| context.has_component(item, component))
                .filter_map(|item| factory.for_stack(item))
                .collect(),
            Self::Dyed { dye, target } => {
                let targets = target.resolve_for_stacks(context);
                dye.resolve_for_stacks(context)
                    .iter()
                    .flat_map(|dye| targets.iter().filter_map(|item| context.dye(item, dye)))
                    .filter(|stack| !stack.is_empty())
                    .take(16)
                    .filter_map(|stack| factory.for_stack(stack))
                    .collect()
            }
            Self::SmithingTrim {
                base,
                material,
                pattern,
            } => {
                let bases = base.resolve_for_stacks(context);
                let materials = material.resolve_for_stacks(context);
                if bases.is_empty() || materials.is_empty() {
                    return Vec::new();
                }
                let mut random = JavaRandom::new(context.smithing_demo_seed(self));
                (0..256)
                    .filter_map(|_| {
                        let base = &bases[random.index(bases.len())];
                        let material = &materials[random.index(materials.len())];
                        context.smithing_trim(base, material, pattern)
                    })
                    .filter(|item| !item.is_empty())
                    .take(16)
                    .filter_map(|item| factory.for_stack(item))
                    .collect()
            }
            Self::WithRemainder { input, remainder } => {
                if factory.supports_remainders() {
                    let remainders = remainder.resolve(context, factory);
                    input
                        .resolve(context, factory)
                        .into_iter()
                        .map(|entry| factory.add_remainder(entry, &remainders))
                        .collect()
                } else {
                    input.resolve(context, factory)
                }
            }
            Self::Composite { contents } => contents
                .iter()
                .flat_map(|display| display.resolve(context, factory))
                .collect(),
        }
    }
}

struct JavaRandom(u64);
impl JavaRandom {
    fn new(seed: u64) -> Self {
        Self((seed ^ 0x5deece66d) & ((1 << 48) - 1))
    }
    fn index(&mut self, bound: usize) -> usize {
        let bound = bound as u64;
        loop {
            self.0 = self.0.wrapping_mul(0x5deece66d).wrapping_add(11) & ((1 << 48) - 1);
            let bits = self.0 >> 17;
            if bound.is_power_of_two() {
                return (((u128::from(bits) * u128::from(bound)) >> 31) as u64) as usize;
            }
            let value = bits % bound;
            if bits - value + bound - 1 < 1 << 31 || bound >= 1 << 31 {
                return value as usize;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapedCraftingRecipeDisplay {
    pub width: i32,
    pub height: i32,
    pub ingredients: Vec<SlotDisplay>,
    pub result: SlotDisplay,
    pub crafting_station: SlotDisplay,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapelessCraftingRecipeDisplay {
    pub ingredients: Vec<SlotDisplay>,
    pub result: SlotDisplay,
    pub crafting_station: SlotDisplay,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum RecipeDisplay {
    #[serde(rename = "minecraft:crafting_shapeless", alias = "crafting_shapeless")]
    CraftingShapeless(ShapelessCraftingRecipeDisplay),
    #[serde(rename = "minecraft:crafting_shaped", alias = "crafting_shaped")]
    CraftingShaped(ShapedCraftingRecipeDisplay),
    #[serde(rename = "minecraft:furnace", alias = "furnace")]
    Furnace {
        ingredient: SlotDisplay,
        fuel: SlotDisplay,
        result: SlotDisplay,
        crafting_station: SlotDisplay,
        duration: i32,
        experience: f32,
    },
    #[serde(rename = "minecraft:stonecutter", alias = "stonecutter")]
    Stonecutter {
        input: SlotDisplay,
        result: SlotDisplay,
        crafting_station: SlotDisplay,
    },
    #[serde(rename = "minecraft:smithing", alias = "smithing")]
    Smithing {
        template: SlotDisplay,
        base: SlotDisplay,
        addition: SlotDisplay,
        result: SlotDisplay,
        crafting_station: SlotDisplay,
    },
}
impl RecipeDisplay {
    pub fn stream_id(&self) -> i32 {
        match self {
            Self::CraftingShapeless(_) => 0,
            Self::CraftingShaped(_) => 1,
            Self::Furnace { .. } => 2,
            Self::Stonecutter { .. } => 3,
            Self::Smithing { .. } => 4,
        }
    }
    pub fn type_id(&self) -> &'static str {
        recipe_displays::IDS[self.stream_id() as usize]
    }
    pub fn result(&self) -> &SlotDisplay {
        match self {
            Self::CraftingShapeless(recipe) => &recipe.result,
            Self::CraftingShaped(recipe) => &recipe.result,
            Self::Furnace { result, .. }
            | Self::Stonecutter { result, .. }
            | Self::Smithing { result, .. } => result,
        }
    }
    pub fn crafting_station(&self) -> &SlotDisplay {
        match self {
            Self::CraftingShapeless(recipe) => &recipe.crafting_station,
            Self::CraftingShaped(recipe) => &recipe.crafting_station,
            Self::Furnace {
                crafting_station, ..
            }
            | Self::Stonecutter {
                crafting_station, ..
            }
            | Self::Smithing {
                crafting_station, ..
            } => crafting_station,
        }
    }
    pub fn is_enabled(&self, context: &dyn SlotDisplayContext) -> bool {
        let enabled = |slot: &SlotDisplay| slot.is_enabled(context);
        enabled(self.result())
            && enabled(self.crafting_station())
            && match self {
                Self::CraftingShapeless(recipe) => recipe.ingredients.iter().all(enabled),
                Self::CraftingShaped(recipe) => recipe.ingredients.iter().all(enabled),
                Self::Furnace {
                    ingredient, fuel, ..
                } => enabled(ingredient) && enabled(fuel),
                Self::Stonecutter { .. } | Self::Smithing { .. } => true,
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecipeDisplayId(pub i32);
#[derive(Clone, Debug, PartialEq)]
pub struct RecipeDisplayEntry {
    pub id: RecipeDisplayId,
    pub display: RecipeDisplay,
    pub group: Option<i32>,
    pub category: RecipeBookCategory,
    pub crafting_requirements: Option<Vec<Ingredient>>,
}
impl RecipeDisplayEntry {
    pub fn result_items(&self, context: &dyn SlotDisplayContext) -> Vec<ItemTemplate> {
        self.display.result().resolve_for_stacks(context)
    }
    pub fn can_craft(&self, check: impl FnOnce(&[Ingredient]) -> bool) -> bool {
        self.crafting_requirements.as_deref().is_some_and(check)
    }
}
pub(super) fn crafting_station(path: &str) -> SlotDisplay {
    SlotDisplay::Item {
        item: vanilla_id(path),
    }
}
