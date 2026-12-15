use std::collections::BTreeMap;

use super::{ItemId, ItemInstance, ItemStack, ItemStackTemplate};

pub type BlockPos = [i32; 3];

#[derive(Clone, Debug, Default)]
pub enum ContainerLevelAccess<L> {
    #[default]
    Null,
    Block {
        level: L,
        position: BlockPos,
    },
}

impl<L> ContainerLevelAccess<L> {
    pub fn create(level: L, position: BlockPos) -> Self {
        Self::Block { level, position }
    }

    pub fn evaluate<T>(&self, action: impl FnOnce(&L, BlockPos) -> T) -> Option<T> {
        match self {
            Self::Null => None,
            Self::Block { level, position } => Some(action(level, *position)),
        }
    }

    pub fn evaluate_or<T>(&self, action: impl FnOnce(&L, BlockPos) -> T, default: T) -> T {
        self.evaluate(action).unwrap_or(default)
    }

    pub fn execute(&self, action: impl FnOnce(&L, BlockPos)) {
        self.evaluate(action);
    }
}

pub trait ContainerListener<M> {
    fn slot_changed(&mut self, menu: &M, index: usize, stack: &ItemStack);
    fn data_changed(&mut self, menu: &M, index: usize, value: i32);

    fn slot_replaced(&mut self, menu: &M, index: usize, _previous: &ItemStack, stack: &ItemStack) {
        self.slot_changed(menu, index, stack);
    }
}

pub trait MenuConstructor<I, P, M> {
    fn create_menu(&self, id: i32, inventory: &mut I, player: &P) -> Option<M>;
}

impl<I, P, M, F: Fn(i32, &mut I, &P) -> Option<M>> MenuConstructor<I, P, M> for F {
    fn create_menu(&self, id: i32, inventory: &mut I, player: &P) -> Option<M> {
        self(id, inventory, player)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecipeBookType {
    Crafting,
    Furnace,
    BlastFurnace,
    Smoker,
}

impl RecipeBookType {
    pub fn by_id(id: usize) -> Option<Self> {
        [
            Self::Crafting,
            Self::Furnace,
            Self::BlastFurnace,
            Self::Smoker,
        ]
        .get(id)
        .copied()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftingRecipeUse {
    pub id: String,
    pub special: bool,
}

pub trait RecipeCraftingHolder {
    fn used_recipe(&self) -> Option<&CraftingRecipeUse>;
    fn set_used_recipe(&mut self, recipe: Option<CraftingRecipeUse>);

    fn try_set_used_recipe(
        &mut self,
        recipe: CraftingRecipeUse,
        limited: bool,
        known: impl FnOnce(&str) -> bool,
    ) -> bool {
        if !recipe.special && limited && !known(&recipe.id) {
            return false;
        }
        self.set_used_recipe(Some(recipe));
        true
    }

    fn award_used_recipes(
        &mut self,
        ingredients: &[ItemStack],
        trigger: impl FnOnce(&CraftingRecipeUse, &[ItemStack]),
        award: impl FnOnce(&CraftingRecipeUse),
    ) {
        if let Some(recipe) = self.used_recipe() {
            trigger(recipe, ingredients);
            if !recipe.special {
                award(recipe);
                self.set_used_recipe(None);
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SimpleContainerData(Vec<i32>);

impl SimpleContainerData {
    pub fn new(count: usize) -> Option<Self> {
        let mut values = Vec::new();
        values.try_reserve_exact(count).ok()?;
        values.resize(count, 0);
        Some(Self(values))
    }

    pub fn get(&self, index: usize) -> Option<i32> {
        self.0.get(index).copied()
    }

    pub fn set(&mut self, index: usize, value: i32) -> bool {
        if let Some(entry) = self.0.get_mut(index) {
            *entry = value;
            true
        } else {
            false
        }
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }
}

type PlacementRule<'a> = Box<dyn Fn(&ItemStack) -> bool + 'a>;

pub struct SlotDefinition<'a> {
    pub index: usize,
    pub x: i32,
    pub y: i32,
    may_place: PlacementRule<'a>,
}

impl SlotDefinition<'_> {
    pub fn may_place(&self, stack: &ItemStack) -> bool {
        (self.may_place)(stack)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotDefinitionError {
    NonContiguousInput { expected: usize, actual: usize },
    ResultIndex { expected: usize, actual: usize },
    MissingInput,
    MissingResult,
}

pub struct ItemCombinerMenuSlotDefinition<'a> {
    inputs: Vec<SlotDefinition<'a>>,
    result: SlotDefinition<'a>,
}

impl<'a> ItemCombinerMenuSlotDefinition<'a> {
    pub fn builder() -> ItemCombinerMenuSlotBuilder<'a> {
        ItemCombinerMenuSlotBuilder::default()
    }

    pub fn slot(&self, index: usize) -> Option<&SlotDefinition<'a>> {
        self.inputs.get(index)
    }

    pub fn slots(&self) -> &[SlotDefinition<'a>] {
        &self.inputs
    }

    pub fn result_slot(&self) -> &SlotDefinition<'a> {
        &self.result
    }

    pub fn result_slot_index(&self) -> usize {
        self.inputs.len()
    }
}

#[derive(Default)]
pub struct ItemCombinerMenuSlotBuilder<'a> {
    inputs: Vec<SlotDefinition<'a>>,
    result: Option<SlotDefinition<'a>>,
}

impl<'a> ItemCombinerMenuSlotBuilder<'a> {
    pub fn with_slot(
        mut self,
        index: usize,
        x: i32,
        y: i32,
        may_place: impl Fn(&ItemStack) -> bool + 'a,
    ) -> Self {
        self.inputs.push(SlotDefinition {
            index,
            x,
            y,
            may_place: Box::new(may_place),
        });
        self
    }

    pub fn with_result_slot(mut self, index: usize, x: i32, y: i32) -> Self {
        self.result = Some(SlotDefinition {
            index,
            x,
            y,
            may_place: Box::new(|_| false),
        });
        self
    }

    pub fn build(self) -> Result<ItemCombinerMenuSlotDefinition<'a>, SlotDefinitionError> {
        for (expected, slot) in self.inputs.iter().enumerate() {
            if slot.index != expected {
                return Err(SlotDefinitionError::NonContiguousInput {
                    expected,
                    actual: slot.index,
                });
            }
        }
        if self.inputs.is_empty() {
            return Err(SlotDefinitionError::MissingInput);
        }
        let result = self.result.ok_or(SlotDefinitionError::MissingResult)?;
        if result.index != self.inputs.len() {
            return Err(SlotDefinitionError::ResultIndex {
                expected: self.inputs.len(),
                actual: result.index,
            });
        }
        Ok(ItemCombinerMenuSlotDefinition {
            inputs: self.inputs,
            result,
        })
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StackedContents(BTreeMap<ItemId, u32>);

impl StackedContents {
    pub fn count(&self, item: ItemId) -> u32 {
        self.0.get(&item).copied().unwrap_or(0)
    }

    pub fn account_simple_stack(&mut self, stack: &ItemStack) {
        if stack.is_simple_for_crafting() {
            let count = self.0.entry(stack.item_id()).or_default();
            *count = count.saturating_add(stack.count().min(stack.max_stack_size()));
        }
    }
}

pub trait StackedContentsCompatible {
    fn fill_stacked_contents(&self, contents: &mut StackedContents);
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CraftingInput {
    pub width: usize,
    pub height: usize,
    pub items: Vec<ItemStack>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PositionedCraftingInput {
    pub left: usize,
    pub top: usize,
    pub input: CraftingInput,
}

pub trait CraftingContainer: StackedContentsCompatible {
    fn width(&self) -> usize;
    fn height(&self) -> usize;
    fn items(&self) -> &[ItemStack];

    fn as_craft_input(&self) -> CraftingInput {
        self.as_positioned_craft_input().input
    }

    fn as_positioned_craft_input(&self) -> PositionedCraftingInput {
        let width = self.width();
        let height = self.height();
        if width == 0 || height == 0 || width.checked_mul(height) != Some(self.items().len()) {
            return PositionedCraftingInput::default();
        }

        let mut left = width;
        let mut top = height;
        let mut right = 0;
        let mut bottom = 0;
        for (index, _) in self
            .items()
            .iter()
            .enumerate()
            .filter(|(_, stack)| !stack.is_empty())
        {
            let (x, y) = (index % width, index / width);
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
        if left >= right || top >= bottom {
            return PositionedCraftingInput::default();
        }
        let items = self
            .items()
            .chunks_exact(width)
            .skip(top)
            .take(bottom - top)
            .flat_map(|row| row[left..right].iter().cloned())
            .collect();
        PositionedCraftingInput {
            left,
            top,
            input: CraftingInput {
                width: right - left,
                height: bottom - top,
                items,
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct TransientCraftingContainer {
    width: usize,
    height: usize,
    items: Vec<ItemStack>,
    current_recipe: Option<CraftingRecipeUse>,
    max_stack_size: u32,
}

impl TransientCraftingContainer {
    pub fn new(width: usize, height: usize) -> Option<Self> {
        let count = width.checked_mul(height)?;
        let mut items = Vec::new();
        items.try_reserve_exact(count).ok()?;
        items.resize(count, ItemStack::EMPTY);
        Some(Self {
            width,
            height,
            items,
            current_recipe: None,
            max_stack_size: 99,
        })
    }

    pub fn size(&self) -> usize {
        self.items.len()
    }

    pub fn still_valid(&self) -> bool {
        true
    }

    pub fn is_empty(&self) -> bool {
        self.items.iter().all(ItemStack::is_empty)
    }

    pub fn get_item(&self, index: usize) -> &ItemStack {
        static EMPTY: ItemStack = ItemStack::EMPTY;
        self.items.get(index).unwrap_or(&EMPTY)
    }

    pub fn slot_index(&self, x: usize, y: usize) -> Option<usize> {
        (x < self.width && y < self.height).then(|| y * self.width + x)
    }

    pub fn set_item(
        &mut self,
        index: usize,
        stack: ItemStack,
        changed: impl FnOnce(&Self),
    ) -> bool {
        let Some(item) = self.items.get_mut(index) else {
            return false;
        };
        *item = stack;
        changed(self);
        true
    }

    pub fn remove_item(
        &mut self,
        index: usize,
        count: u32,
        changed: impl FnOnce(&Self),
    ) -> ItemStack {
        let Some(item) = self.items.get_mut(index) else {
            return ItemStack::EMPTY;
        };
        let result = item.split(count);
        if !result.is_empty() {
            changed(self);
        }
        result
    }

    pub fn remove_item_no_update(&mut self, index: usize) -> ItemStack {
        self.items
            .get_mut(index)
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub fn clear_content(&mut self) {
        self.items.fill(ItemStack::EMPTY);
    }

    pub fn current_recipe(&self) -> Option<&CraftingRecipeUse> {
        self.current_recipe.as_ref()
    }

    pub fn set_current_recipe(&mut self, recipe: Option<CraftingRecipeUse>) {
        self.current_recipe = recipe;
    }

    pub fn max_stack_size(&self) -> u32 {
        self.max_stack_size
    }

    pub fn set_max_stack_size(&mut self, size: u32) {
        self.max_stack_size = size;
    }
}

impl CraftingContainer for TransientCraftingContainer {
    fn width(&self) -> usize {
        self.width
    }

    fn height(&self) -> usize {
        self.height
    }

    fn items(&self) -> &[ItemStack] {
        &self.items
    }
}

impl StackedContentsCompatible for TransientCraftingContainer {
    fn fill_stacked_contents(&self, contents: &mut StackedContents) {
        for stack in &self.items {
            contents.account_simple_stack(stack);
        }
    }
}

#[derive(Clone, Debug)]
pub struct AbstractCraftingMenu {
    pub grid: TransientCraftingContainer,
    pub result: ItemStack,
    used: Option<CraftingRecipeUse>,
}

impl AbstractCraftingMenu {
    pub fn new(width: usize, height: usize) -> Option<Self> {
        Some(Self {
            grid: TransientCraftingContainer::new(width, height)?,
            result: ItemStack::EMPTY,
            used: None,
        })
    }

    pub fn grid_positions(
        &self,
        left: i32,
        top: i32,
    ) -> impl Iterator<Item = (usize, i32, i32)> + '_ {
        (0..self.grid.height()).flat_map(move |y| {
            (0..self.grid.width()).filter_map(move |x| {
                let index = self.grid.slot_index(x, y)?;
                let px = i32::try_from(x).ok()?.checked_mul(18)?.checked_add(left)?;
                let py = i32::try_from(y).ok()?.checked_mul(18)?.checked_add(top)?;
                Some((index, px, py))
            })
        })
    }

    pub fn handle_placement<R>(
        &mut self,
        recipe: &CraftingRecipeUse,
        use_max_items: bool,
        allow_dropping: bool,
        begin: impl FnOnce(&mut Self),
        place: impl FnOnce(&mut Self, &CraftingRecipeUse, bool, bool) -> R,
        finish: impl FnOnce(&mut Self, &CraftingRecipeUse),
    ) -> R {
        begin(self);
        let result = place(self, recipe, use_max_items, allow_dropping);
        finish(self, recipe);
        result
    }

    pub fn clear_crafting_content(&mut self) {
        self.grid.clear_content();
        self.result = ItemStack::EMPTY;
    }
}

impl RecipeCraftingHolder for AbstractCraftingMenu {
    fn used_recipe(&self) -> Option<&CraftingRecipeUse> {
        self.used.as_ref()
    }

    fn set_used_recipe(&mut self, recipe: Option<CraftingRecipeUse>) {
        self.used = recipe;
    }
}

impl StackedContentsCompatible for AbstractCraftingMenu {
    fn fill_stacked_contents(&self, contents: &mut StackedContents) {
        self.grid.fill_stacked_contents(contents);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EquipmentSlot {
    MainHand,
    OffHand,
    Feet,
    Legs,
    Chest,
    Head,
    Body,
    Saddle,
}

impl EquipmentSlot {
    pub fn name(self) -> &'static str {
        match self {
            Self::MainHand => "mainhand",
            Self::OffHand => "offhand",
            Self::Feet => "feet",
            Self::Legs => "legs",
            Self::Chest => "chest",
            Self::Head => "head",
            Self::Body => "body",
            Self::Saddle => "saddle",
        }
    }
}

pub struct ArmorSlot {
    pub slot: EquipmentSlot,
    pub index: usize,
    pub x: i32,
    pub y: i32,
    pub empty_icon: Option<String>,
}

impl ArmorSlot {
    pub const MAX_STACK_SIZE: u32 = 1;

    pub fn is_active(&self, can_use_slot: impl FnOnce(EquipmentSlot) -> bool) -> bool {
        can_use_slot(self.slot)
    }

    pub fn may_place(
        &self,
        stack: &ItemStack,
        can_use_slot: impl FnOnce(EquipmentSlot) -> bool,
        can_equip: impl FnOnce(&str) -> bool,
    ) -> bool {
        let Some(equippable) = stack.component("equippable") else {
            return self.slot == EquipmentSlot::MainHand && can_use_slot(self.slot);
        };
        super::item::object_field(equippable, "slot")
            .is_some_and(|slot| slot.trim_matches('"') == self.slot.name())
            && can_use_slot(self.slot)
            && can_equip(equippable)
    }

    pub fn may_pickup(
        &self,
        stack: &ItemStack,
        creative: bool,
        prevents_armor_change: bool,
        base_may_pickup: bool,
    ) -> bool {
        base_may_pickup && (stack.is_empty() || creative || !prevents_armor_change)
    }

    pub fn set_by_player(
        &self,
        contents: &mut [ItemStack],
        item: ItemStack,
        notify: impl FnOnce(EquipmentSlot, &ItemStack, &ItemStack),
    ) -> bool {
        let Some(previous) = contents.get_mut(self.index) else {
            return false;
        };
        notify(self.slot, previous, &item);
        *previous = item;
        true
    }
}

pub struct ShulkerBoxSlot {
    pub index: usize,
    pub x: i32,
    pub y: i32,
}

impl ShulkerBoxSlot {
    pub fn may_place(&self, stack: &ItemStack) -> bool {
        stack.item().can_fit_inside_container_items()
    }
}

pub trait TooltipComponent {}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BundleContents {
    items: Vec<ItemStackTemplate>,
    selected_item: Option<usize>,
}

impl BundleContents {
    pub const MAX_ENTRIES: usize = 256;

    pub fn new(items: Vec<ItemStackTemplate>, selected_item: Option<usize>) -> Option<Self> {
        if items.len() > Self::MAX_ENTRIES
            || selected_item.is_some_and(|index| index >= items.len())
        {
            return None;
        }
        Some(Self {
            items,
            selected_item,
        })
    }

    pub fn items(&self) -> &[ItemStackTemplate] {
        &self.items
    }

    pub fn selected_item(&self) -> Option<&ItemStackTemplate> {
        self.selected_item.and_then(|index| self.items.get(index))
    }

    pub fn number_of_items_to_show(&self) -> usize {
        let count = self.items.len();
        let available: usize = if count > 12 { 11 } else { 12 };
        let remainder = (4 - count % 4) % 4;
        count.min(available - remainder)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BundleTooltip {
    pub contents: BundleContents,
}

impl TooltipComponent for BundleTooltip {}
