use super::super::consume_effects::EffectInstance;
use super::super::{ComponentPatch, is_one, is_true, item_count, one, yes};
use super::*;
use crate::{
    components::NbtValues,
    predicates::{CollectionPredicate, MobEffectsPredicate, values::MobEffectInstance},
};
use display::{
    RecipeDisplay, ShapedCraftingRecipeDisplay, ShapelessCraftingRecipeDisplay, SlotDisplay,
    crafting_station,
};
use serde_json::Value;

pub mod recipe_book_categories {
    super::super::super::identifiers! {
        CRAFTING_BUILDING_BLOCKS => "crafting_building_blocks",
        CRAFTING_REDSTONE => "crafting_redstone",
        CRAFTING_EQUIPMENT => "crafting_equipment",
        CRAFTING_MISC => "crafting_misc",
        FURNACE_FOOD => "furnace_food",
        FURNACE_BLOCKS => "furnace_blocks",
        FURNACE_MISC => "furnace_misc",
        BLAST_FURNACE_BLOCKS => "blast_furnace_blocks",
        BLAST_FURNACE_MISC => "blast_furnace_misc",
        SMOKER_FOOD => "smoker_food",
        STONECUTTER => "stonecutter",
        SMITHING => "smithing",
        CAMPFIRE => "campfire",
    }
}
pub mod recipe_serializers {
    super::super::super::identifiers! {
        CRAFTING_SHAPED => "crafting_shaped",
        CRAFTING_SHAPELESS => "crafting_shapeless",
        CRAFTING_DYE => "crafting_dye",
        CRAFTING_IMBUE => "crafting_imbue",
        CRAFTING_TRANSMUTE => "crafting_transmute",
        CRAFTING_DECORATED_POT => "crafting_decorated_pot",
        CRAFTING_SPECIAL_BOOKCLONING => "crafting_special_bookcloning",
        CRAFTING_SPECIAL_MAPEXTENDING => "crafting_special_mapextending",
        CRAFTING_SPECIAL_FIREWORK_ROCKET => "crafting_special_firework_rocket",
        CRAFTING_SPECIAL_FIREWORK_STAR => "crafting_special_firework_star",
        CRAFTING_SPECIAL_FIREWORK_STAR_FADE => "crafting_special_firework_star_fade",
        CRAFTING_SPECIAL_BANNERDUPLICATE => "crafting_special_bannerduplicate",
        CRAFTING_SPECIAL_SHIELDDECORATION => "crafting_special_shielddecoration",
        CRAFTING_SPECIAL_REPAIRITEM => "crafting_special_repairitem",
        SMELTING => "smelting",
        BLASTING => "blasting",
        SMOKING => "smoking",
        CAMPFIRE_COOKING => "campfire_cooking",
        STONECUTTING => "stonecutting",
        SMITHING_TRANSFORM => "smithing_transform",
        BREWING => "brewing",
        SMITHING_TRIM => "smithing_trim",
    }

    pub fn bootstrap(mut register: impl FnMut(i32, &'static str)) {
        for (index, id) in IDS.iter().copied().enumerate() {
            register(index as i32, id);
        }
    }

    pub fn wire_id(id: &super::Identifier) -> Option<i32> {
        IDS.iter()
            .position(|key| *key == id.as_str())
            .map(|index| index as i32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipeType {
    Crafting,
    Smelting,
    Blasting,
    Smoking,
    CampfireCooking,
    Stonecutting,
    Smithing,
    Brewing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum CookingBookCategory {
    Food,
    Blocks,
    Misc,
}
impl CookingBookCategory {
    pub fn from_id(id: i32) -> Self {
        match id {
            1 => Self::Blocks,
            2 => Self::Misc,
            _ => Self::Food,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum CraftingBookCategory {
    Building,
    Redstone,
    Equipment,
    #[default]
    Misc,
}
impl CraftingBookCategory {
    pub fn from_id(id: i32) -> Self {
        match id {
            1 => Self::Redstone,
            2 => Self::Equipment,
            3 => Self::Misc,
            _ => Self::Building,
        }
    }
    pub fn recipe_book_category(self) -> RecipeBookCategory {
        match self {
            Self::Building => RecipeBookCategory::CraftingBuildingBlocks,
            Self::Redstone => RecipeBookCategory::CraftingRedstone,
            Self::Equipment => RecipeBookCategory::CraftingEquipment,
            Self::Misc => RecipeBookCategory::CraftingMisc,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum RecipeBookCategory {
    CraftingBuildingBlocks,
    CraftingRedstone,
    CraftingEquipment,
    CraftingMisc,
    FurnaceFood,
    FurnaceBlocks,
    FurnaceMisc,
    BlastFurnaceBlocks,
    BlastFurnaceMisc,
    SmokerFood,
    Stonecutter,
    Smithing,
    Campfire,
}
impl RecipeBookCategory {
    pub const ALL: [Self; 13] = [
        Self::CraftingBuildingBlocks,
        Self::CraftingRedstone,
        Self::CraftingEquipment,
        Self::CraftingMisc,
        Self::FurnaceFood,
        Self::FurnaceBlocks,
        Self::FurnaceMisc,
        Self::BlastFurnaceBlocks,
        Self::BlastFurnaceMisc,
        Self::SmokerFood,
        Self::Stonecutter,
        Self::Smithing,
        Self::Campfire,
    ];
    pub fn id(self) -> &'static str {
        recipe_book_categories::IDS[self as usize]
    }
    pub fn from_id(id: i32) -> Option<Self> {
        usize::try_from(id)
            .ok()
            .and_then(|i| Self::ALL.get(i))
            .copied()
    }
}
impl Serialize for RecipeBookCategory {
    fn serialize<S: serde::Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        out.serialize_str(self.id())
    }
}
impl<'de> Deserialize<'de> for RecipeBookCategory {
    fn deserialize<D: serde::Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        let id = Identifier::deserialize(source)?;
        Self::ALL
            .into_iter()
            .find(|category| category.id() == id.as_str())
            .ok_or_else(|| serde::de::Error::custom("unknown recipe book category"))
    }
}
pub trait ExtendedRecipeBookCategory {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommonInfo {
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub show_notification: bool,
}
impl Default for CommonInfo {
    fn default() -> Self {
        Self {
            show_notification: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftingBookInfo {
    #[serde(default, skip_serializing_if = "is_misc_crafting")]
    pub category: CraftingBookCategory,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
}
fn is_misc_crafting(category: &CraftingBookCategory) -> bool {
    *category == CraftingBookCategory::Misc
}

pub trait Recipe {
    fn recipe_type(&self) -> RecipeType;
    fn serializer_id(&self) -> &str;
    fn matches(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool;
    fn assemble(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> ItemStack;
    fn placement_info(&self, context: &dyn RecipeContext) -> PlacementInfo;
    fn recipe_book_category(&self) -> RecipeBookCategory;
    fn group(&self) -> &str {
        ""
    }
    fn show_notification(&self) -> bool {
        true
    }
    fn is_special(&self) -> bool {
        false
    }
    fn displays(&self) -> Vec<RecipeDisplay> {
        Vec::new()
    }
}
impl Recipe for Box<dyn Recipe> {
    fn recipe_type(&self) -> RecipeType {
        (**self).recipe_type()
    }
    fn serializer_id(&self) -> &str {
        (**self).serializer_id()
    }
    fn matches(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool {
        (**self).matches(input, context)
    }
    fn assemble(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> ItemStack {
        (**self).assemble(input, context)
    }
    fn placement_info(&self, context: &dyn RecipeContext) -> PlacementInfo {
        (**self).placement_info(context)
    }
    fn recipe_book_category(&self) -> RecipeBookCategory {
        (**self).recipe_book_category()
    }
    fn group(&self) -> &str {
        (**self).group()
    }
    fn show_notification(&self) -> bool {
        (**self).show_notification()
    }
    fn is_special(&self) -> bool {
        (**self).is_special()
    }
    fn displays(&self) -> Vec<RecipeDisplay> {
        (**self).displays()
    }
}
pub trait CraftingRecipe: Recipe {
    fn category(&self) -> CraftingBookCategory;
    fn remaining_items(
        &self,
        input: &dyn RecipeInput,
        context: &dyn RecipeContext,
    ) -> Vec<ItemStack> {
        (0..input.size())
            .map(|slot| {
                input
                    .get_item(slot)
                    .and_then(|item| context.crafting_remainder(item))
            })
            .collect()
    }
}
pub trait NormalCraftingRecipe: CraftingRecipe {
    fn common_info(&self) -> CommonInfo;
    fn book_info(&self) -> &CraftingBookInfo;
}
pub trait CustomRecipe {
    fn serializer_id(&self) -> &str;
    fn matches(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool;
    fn assemble(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> ItemStack;
}
pub struct CustomCrafting<R>(pub R);
impl<R: CustomRecipe> Recipe for CustomCrafting<R> {
    fn recipe_type(&self) -> RecipeType {
        RecipeType::Crafting
    }
    fn serializer_id(&self) -> &str {
        self.0.serializer_id()
    }
    fn matches(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool {
        self.0.matches(input, context)
    }
    fn assemble(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> ItemStack {
        self.0.assemble(input, context)
    }
    fn placement_info(&self, _: &dyn RecipeContext) -> PlacementInfo {
        PlacementInfo::NOT_PLACEABLE
    }
    fn recipe_book_category(&self) -> RecipeBookCategory {
        RecipeBookCategory::CraftingMisc
    }
    fn show_notification(&self) -> bool {
        false
    }
    fn is_special(&self) -> bool {
        true
    }
}
impl<R: CustomRecipe> CraftingRecipe for CustomCrafting<R> {
    fn category(&self) -> CraftingBookCategory {
        CraftingBookCategory::Misc
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapedRecipe {
    #[serde(flatten)]
    pub common: CommonInfo,
    #[serde(flatten)]
    pub book: CraftingBookInfo,
    #[serde(flatten)]
    pub pattern: ShapedRecipePattern,
    pub result: ItemTemplate,
}
impl NormalCraftingRecipe for ShapedRecipe {
    fn common_info(&self) -> CommonInfo {
        self.common
    }
    fn book_info(&self) -> &CraftingBookInfo {
        &self.book
    }
}
impl CraftingRecipe for ShapedRecipe {
    fn category(&self) -> CraftingBookCategory {
        self.book.category
    }
}
impl Recipe for ShapedRecipe {
    fn recipe_type(&self) -> RecipeType {
        RecipeType::Crafting
    }
    fn serializer_id(&self) -> &str {
        recipe_serializers::CRAFTING_SHAPED
    }
    fn matches(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool {
        self.pattern.matches(input, context)
    }
    fn assemble(&self, _: &dyn RecipeInput, _: &dyn RecipeContext) -> ItemStack {
        Some(self.result.clone())
    }
    fn placement_info(&self, context: &dyn RecipeContext) -> PlacementInfo {
        self.pattern.placement_info(context)
    }
    fn recipe_book_category(&self) -> RecipeBookCategory {
        self.category().recipe_book_category()
    }
    fn group(&self) -> &str {
        &self.book.group
    }
    fn show_notification(&self) -> bool {
        self.common.show_notification
    }
    fn displays(&self) -> Vec<RecipeDisplay> {
        vec![RecipeDisplay::CraftingShaped(ShapedCraftingRecipeDisplay {
            width: self.pattern.width() as i32,
            height: self.pattern.height() as i32,
            ingredients: self
                .pattern
                .ingredients()
                .iter()
                .map(|ingredient| {
                    ingredient
                        .as_ref()
                        .map_or(SlotDisplay::Empty, Ingredient::display)
                })
                .collect(),
            result: SlotDisplay::ItemStack {
                item: self.result.clone(),
            },
            crafting_station: crafting_station("crafting_table"),
        })]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapelessRecipe {
    #[serde(flatten)]
    pub common: CommonInfo,
    #[serde(flatten)]
    pub book: CraftingBookInfo,
    #[serde(deserialize_with = "shapeless_ingredients")]
    pub ingredients: Vec<Ingredient>,
    pub result: ItemTemplate,
}
fn shapeless_ingredients<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Vec<Ingredient>, D::Error> {
    let list = Vec::deserialize(input)?;
    if (1..=9).contains(&list.len()) {
        Ok(list)
    } else {
        Err(serde::de::Error::custom("expected 1 to 9 ingredients"))
    }
}
impl NormalCraftingRecipe for ShapelessRecipe {
    fn common_info(&self) -> CommonInfo {
        self.common
    }
    fn book_info(&self) -> &CraftingBookInfo {
        &self.book
    }
}
impl CraftingRecipe for ShapelessRecipe {
    fn category(&self) -> CraftingBookCategory {
        self.book.category
    }
}
impl Recipe for ShapelessRecipe {
    fn recipe_type(&self) -> RecipeType {
        RecipeType::Crafting
    }
    fn serializer_id(&self) -> &str {
        recipe_serializers::CRAFTING_SHAPELESS
    }
    fn matches(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool {
        let items: Vec<_> = (0..input.size())
            .filter_map(|index| input.get_item(index))
            .collect();
        fn assign(options: &[u16], used: u16) -> bool {
            let Some((options_for_slot, rest)) = options.split_first() else {
                return true;
            };
            (0..9).any(|slot| {
                let mask = 1 << slot;
                options_for_slot & mask != 0 && used & mask == 0 && assign(rest, used | mask)
            })
        }
        if !(1..=9).contains(&items.len()) || items.len() != self.ingredients.len() {
            return false;
        }
        let mut options: Vec<u16> = self
            .ingredients
            .iter()
            .map(|ingredient| {
                items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| ingredient.test(Some(item), context))
                    .map(|(index, _)| 1 << index)
                    .sum()
            })
            .collect();
        options.sort_by_key(|options| options.count_ones());
        assign(&options, 0)
    }
    fn assemble(&self, _: &dyn RecipeInput, _: &dyn RecipeContext) -> ItemStack {
        Some(self.result.clone())
    }
    fn placement_info(&self, context: &dyn RecipeContext) -> PlacementInfo {
        PlacementInfo::create(self.ingredients.iter().cloned(), context)
    }
    fn recipe_book_category(&self) -> RecipeBookCategory {
        self.category().recipe_book_category()
    }
    fn group(&self) -> &str {
        &self.book.group
    }
    fn show_notification(&self) -> bool {
        self.common.show_notification
    }
    fn displays(&self) -> Vec<RecipeDisplay> {
        vec![RecipeDisplay::CraftingShapeless(
            ShapelessCraftingRecipeDisplay {
                ingredients: self.ingredients.iter().map(Ingredient::display).collect(),
                result: SlotDisplay::ItemStack {
                    item: self.result.clone(),
                },
                crafting_station: crafting_station("crafting_table"),
            },
        )]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SingleItemRecipe {
    #[serde(flatten)]
    pub common: CommonInfo,
    pub ingredient: Ingredient,
    pub result: ItemTemplate,
}
impl SingleItemRecipe {
    pub fn matches(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool {
        self.ingredient.test(input.get_item(0), context)
    }
    pub fn assemble(&self) -> ItemTemplate {
        self.result.clone()
    }
    pub fn placement_info(&self, context: &dyn RecipeContext) -> PlacementInfo {
        PlacementInfo::create([self.ingredient.clone()], context)
    }
}

fn misc_cooking() -> CookingBookCategory {
    CookingBookCategory::Misc
}
fn is_misc_cooking(category: &CookingBookCategory) -> bool {
    *category == CookingBookCategory::Misc
}
fn no_exp(value: &f32) -> bool {
    *value == 0.0
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CampfireCookingRecipe {
    #[serde(flatten)]
    pub single: SingleItemRecipe,
    #[serde(default = "misc_cooking", skip_serializing_if = "is_misc_cooking")]
    pub category: CookingBookCategory,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "no_exp")]
    pub experience: f32,
    #[serde(rename = "cookingtime")]
    pub cooking_time: i32,
}
impl Recipe for CampfireCookingRecipe {
    fn recipe_type(&self) -> RecipeType {
        RecipeType::CampfireCooking
    }
    fn serializer_id(&self) -> &str {
        recipe_serializers::CAMPFIRE_COOKING
    }
    fn matches(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool {
        self.single.matches(input, context)
    }
    fn assemble(&self, _: &dyn RecipeInput, _: &dyn RecipeContext) -> ItemStack {
        Some(self.single.assemble())
    }
    fn placement_info(&self, context: &dyn RecipeContext) -> PlacementInfo {
        self.single.placement_info(context)
    }
    fn recipe_book_category(&self) -> RecipeBookCategory {
        RecipeBookCategory::Campfire
    }
    fn group(&self) -> &str {
        &self.group
    }
    fn show_notification(&self) -> bool {
        self.single.common.show_notification
    }
    fn displays(&self) -> Vec<RecipeDisplay> {
        vec![RecipeDisplay::Furnace {
            ingredient: self.single.ingredient.display(),
            fuel: SlotDisplay::AnyFuel,
            result: SlotDisplay::ItemStack {
                item: self.single.result.clone(),
            },
            crafting_station: crafting_station("campfire"),
            duration: self.cooking_time,
            experience: self.experience,
        }]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PotionIngredient {
    pub item: Ingredient,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub potion_contents: Option<PotionsPredicate>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PotionsPredicate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub potions: Option<HolderSet>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<PotionEffectsPredicate>,
}
/// The advancement collection predicate used by a brewing ingredient.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Value")]
pub struct PotionEffectsPredicate(Value);

impl TryFrom<Value> for PotionEffectsPredicate {
    type Error = CodecError;
    fn try_from(value: Value) -> Result<Self, CodecError> {
        parse_potion_effects_predicate(&value)?;
        Ok(Self(value))
    }
}

fn parse_potion_effects_predicate(
    value: &Value,
) -> Result<CollectionPredicate<MobEffectsPredicate>, CodecError> {
    CollectionPredicate::from_json(value, |p| MobEffectsPredicate::from_json(p, &NbtValues))
        .map_err(|_| CodecError("invalid potion collection predicate"))
}

impl PotionEffectsPredicate {
    pub fn value(&self) -> &Value {
        &self.0
    }

    fn matches(&self, effects: &[EffectInstance]) -> bool {
        parse_potion_effects_predicate(&self.0).is_ok_and(|predicate| {
            predicate.matches(effects, |predicate, effect| {
                let details = &effect.details;
                predicate.test(
                    effect.id.as_str(),
                    MobEffectInstance {
                        amplifier: i32::from(details.amplifier),
                        duration: details.duration,
                        ambient: details.ambient,
                        visible: details.show_particles,
                    },
                )
            })
        })
    }
}

impl PotionIngredient {
    pub fn matches(&self, stack: Option<&ItemTemplate>, context: &dyn RecipeContext) -> bool {
        if !self.item.test(stack, context) {
            return false;
        }
        let Some(predicate) = &self.potion_contents else {
            return true;
        };
        let Some(stack) = stack else {
            return false;
        };
        let defaults = context.item_template(&stack.id);
        if stack.components.contains_key("!minecraft:potion_contents") {
            return false;
        }
        let Some(contents) = stack
            .components
            .get("minecraft:potion_contents")
            .or_else(|| defaults.components.get("minecraft:potion_contents"))
        else {
            return false;
        };
        let potion = contents
            .as_str()
            .or_else(|| contents.get("potion").and_then(Value::as_str))
            .and_then(|value| Identifier::parse(value).ok());
        if predicate.potions.as_ref().is_some_and(|potions| {
            potion
                .as_ref()
                .is_none_or(|potion| !potions.contains(potion, &|tag| context.potion_tag(tag)))
        }) {
            return false;
        }
        predicate.effects.as_ref().is_none_or(|predicate| {
            let mut effects = potion
                .as_ref()
                .map_or_else(Vec::new, |potion| context.registered_potion_effects(potion));
            if let Some(custom) = contents.get("custom_effects") {
                let Ok(custom) = Vec::<EffectInstance>::deserialize(custom) else {
                    return false;
                };
                effects.extend(custom);
            }
            predicate.matches(&effects)
        })
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrewingRecipe {
    pub input: PotionIngredient,
    pub reagent: PotionIngredient,
    pub output: ItemTemplate,
}
impl Recipe for BrewingRecipe {
    fn recipe_type(&self) -> RecipeType {
        RecipeType::Brewing
    }
    fn serializer_id(&self) -> &str {
        recipe_serializers::BREWING
    }
    fn matches(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool {
        self.input.matches(input.get_item(0), context)
            && self.reagent.matches(input.get_item(1), context)
    }
    fn assemble(&self, _: &dyn RecipeInput, _: &dyn RecipeContext) -> ItemStack {
        Some(self.output.clone())
    }
    fn placement_info(&self, _: &dyn RecipeContext) -> PlacementInfo {
        PlacementInfo::NOT_PLACEABLE
    }
    fn recipe_book_category(&self) -> RecipeBookCategory {
        RecipeBookCategory::CraftingMisc
    }
    fn show_notification(&self) -> bool {
        false
    }
    fn is_special(&self) -> bool {
        true
    }
}

pub trait SmithingRecipe: Recipe {
    fn template_ingredient(&self) -> Option<&Ingredient>;
    fn base_ingredient(&self) -> &Ingredient;
    fn addition_ingredient(&self) -> Option<&Ingredient>;
    fn matches_smithing(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool {
        optional_matches(self.template_ingredient(), input.get_item(0), context)
            && self.base_ingredient().test(input.get_item(1), context)
            && optional_matches(self.addition_ingredient(), input.get_item(2), context)
    }
}
pub trait SimpleSmithingRecipe: SmithingRecipe {
    fn common_info(&self) -> CommonInfo;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "TransmuteData")]
pub struct TransmuteResult {
    #[serde(rename = "id", skip_serializing_if = "Option::is_none")]
    pub item: Option<Identifier>,
    #[serde(skip_serializing_if = "is_one")]
    pub count: i32,
    #[serde(skip_serializing_if = "ComponentPatch::is_empty")]
    pub components: ComponentPatch,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum TransmuteData {
    Item(Identifier),
    Map {
        #[serde(rename = "id", default)]
        item: Option<Identifier>,
        #[serde(default = "one", deserialize_with = "item_count")]
        count: i32,
        #[serde(default, deserialize_with = "super::super::component_patch")]
        components: ComponentPatch,
    },
}
impl From<TransmuteData> for TransmuteResult {
    fn from(value: TransmuteData) -> Self {
        match value {
            TransmuteData::Item(id) => Self {
                item: Some(id),
                ..Self::KEEP_INPUT_ITEM
            },
            TransmuteData::Map {
                item,
                count,
                components,
            } => Self {
                item,
                count,
                components,
            },
        }
    }
}
impl TransmuteResult {
    pub const KEEP_INPUT_ITEM: Self = Self {
        item: None,
        count: 1,
        components: ComponentPatch::new(),
    };
    pub fn resolve(&self, input_item: &Identifier) -> ItemTemplate {
        self.resolve_count(input_item, self.count)
    }
    pub fn resolve_count(&self, input_item: &Identifier, count: i32) -> ItemTemplate {
        ItemTemplate {
            id: self.item.as_ref().unwrap_or(input_item).clone(),
            count,
            components: self.components.clone(),
        }
    }
}

impl ExtendedRecipeBookCategory for RecipeBookCategory {}

/// A simple smithing recipe supplies its three ingredients and assembly rule.
pub struct SimpleSmithing<R> {
    pub common: CommonInfo,
    pub template: Option<Ingredient>,
    pub base: Ingredient,
    pub addition: Option<Ingredient>,
    pub behavior: R,
}

pub trait SmithingAssembly {
    fn serializer_id(&self) -> &str;
    fn assemble(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> ItemStack;
    fn displays(&self) -> Vec<RecipeDisplay> {
        Vec::new()
    }
}
impl<R: SmithingAssembly> Recipe for SimpleSmithing<R> {
    fn recipe_type(&self) -> RecipeType {
        RecipeType::Smithing
    }
    fn serializer_id(&self) -> &str {
        self.behavior.serializer_id()
    }
    fn matches(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool {
        self.matches_smithing(input, context)
    }
    fn assemble(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> ItemStack {
        self.behavior.assemble(input, context)
    }
    fn placement_info(&self, context: &dyn RecipeContext) -> PlacementInfo {
        PlacementInfo::create_from_optionals(
            [
                self.template.clone(),
                Some(self.base.clone()),
                self.addition.clone(),
            ],
            context,
        )
    }
    fn recipe_book_category(&self) -> RecipeBookCategory {
        RecipeBookCategory::Smithing
    }
    fn show_notification(&self) -> bool {
        self.common.show_notification
    }
    fn displays(&self) -> Vec<RecipeDisplay> {
        self.behavior.displays()
    }
}
impl<R: SmithingAssembly> SmithingRecipe for SimpleSmithing<R> {
    fn template_ingredient(&self) -> Option<&Ingredient> {
        self.template.as_ref()
    }
    fn base_ingredient(&self) -> &Ingredient {
        &self.base
    }
    fn addition_ingredient(&self) -> Option<&Ingredient> {
        self.addition.as_ref()
    }
}
impl<R: SmithingAssembly> SimpleSmithingRecipe for SimpleSmithing<R> {
    fn common_info(&self) -> CommonInfo {
        self.common
    }
}

impl PotionIngredient {
    pub fn is_potion_input(
        item: &ItemTemplate,
        brewing_inputs: &RecipePropertySet,
        context: &dyn RecipeContext,
    ) -> bool {
        brewing_inputs.test(item)
            || context
                .item_tag(&super::super::vanilla_id("brewing_potion_inputs"))
                .contains(&item.id)
    }
}
