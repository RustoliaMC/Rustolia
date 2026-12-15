use super::super::{CodecError, Identifier};
use super::{ItemStack, ItemTemplate, TooltipContext, TooltipProvider};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub trait ContainerComponent: Sized {
    type Mutable;
    fn item_copies(&self) -> Vec<ItemStack>;
    fn size(&self) -> usize;
    fn copy_with_contents(
        &self,
        items: impl IntoIterator<Item = ItemStack>,
    ) -> Result<Self, CodecError>;
    fn as_mutable(&self) -> Self::Mutable;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SimpleMutableContainer {
    items: Vec<ItemStack>,
}
impl SimpleMutableContainer {
    pub fn new(items: Vec<ItemStack>) -> Self {
        Self { items }
    }
    pub fn item_copies(&self) -> Vec<ItemStack> {
        self.items.clone()
    }
    pub fn size(&self) -> usize {
        self.items.len()
    }
    pub fn get(&self, slot: usize) -> Option<&ItemStack> {
        self.items.get(slot)
    }
    pub fn set(&mut self, slot: usize, stack: ItemStack) -> bool {
        let Some(item) = self.items.get_mut(slot) else {
            return false;
        };
        *item = stack;
        true
    }
    pub fn replace_slot_items(
        &mut self,
        items: &mut std::iter::Peekable<impl Iterator<Item = ItemStack>>,
        selector: &mut impl FnMut(&ItemStack) -> bool,
    ) -> usize {
        let mut replaced = 0;
        for slot in &mut self.items {
            if items.peek().is_none() {
                break;
            }
            if selector(slot)
                && let Some(item) = items.next()
            {
                *slot = item;
                replaced += 1;
            }
        }
        replaced
    }
    pub fn modify_slots(
        &mut self,
        mut select: impl FnMut(&ItemStack) -> bool,
        mut modify: impl FnMut(&mut ItemStack),
    ) {
        for item in &mut self.items {
            if select(item) {
                modify(item);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GrowableMutableContainer {
    slots: SimpleMutableContainer,
    max: usize,
    skip_empty_new_slots: bool,
}
impl GrowableMutableContainer {
    pub fn new(
        items: Vec<ItemStack>,
        max: usize,
        skip_empty_new_slots: bool,
    ) -> Result<Self, CodecError> {
        if items.len() > max {
            return Err(CodecError("container exceeds slot limit"));
        }
        Ok(Self {
            slots: SimpleMutableContainer::new(items),
            max,
            skip_empty_new_slots,
        })
    }
    pub fn slots(&self) -> &SimpleMutableContainer {
        &self.slots
    }
    pub fn slots_mut(&mut self) -> &mut SimpleMutableContainer {
        &mut self.slots
    }
    pub fn can_insert_new_slots(&self) -> bool {
        self.slots.size() < self.max
    }
    pub fn replace_slot_items(
        &mut self,
        items: &mut std::iter::Peekable<impl Iterator<Item = ItemStack>>,
        mut selector: impl FnMut(&ItemStack) -> bool,
    ) -> usize {
        let mut replaced = self.slots.replace_slot_items(items, &mut selector);
        while items.peek().is_some() && self.can_insert_new_slots() && selector(&None) {
            let Some(item) = items.find(|item| {
                !self.skip_empty_new_slots || item.as_ref().is_some_and(|stack| !stack.is_empty())
            }) else {
                break;
            };
            self.slots.items.push(item);
            replaced += 1;
        }
        replaced
    }
    pub fn to_charged_projectiles(&self) -> Result<ChargedProjectiles, CodecError> {
        ChargedProjectiles::try_from(
            self.slots
                .items
                .iter()
                .flatten()
                .filter(|item| !item.is_empty())
                .take(ChargedProjectiles::MAX_SIZE + 1)
                .cloned()
                .collect::<Vec<_>>(),
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<ItemTemplate>")]
pub struct ChargedProjectiles(Vec<ItemTemplate>);
impl TryFrom<Vec<ItemTemplate>> for ChargedProjectiles {
    type Error = CodecError;
    fn try_from(items: Vec<ItemTemplate>) -> Result<Self, Self::Error> {
        if items.len() > Self::MAX_SIZE {
            return Err(CodecError("too many charged projectiles"));
        }
        Ok(Self(items))
    }
}
impl ChargedProjectiles {
    pub const MAX_SIZE: usize = 1024;
    pub fn items(&self) -> &[ItemTemplate] {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn contains(&self, item: &Identifier) -> bool {
        self.0.iter().any(|stack| &stack.id == item)
    }
    pub fn of_non_empty(items: impl IntoIterator<Item = ItemStack>) -> Self {
        Self(
            items
                .into_iter()
                .flatten()
                .filter(|item| !item.is_empty())
                .take(Self::MAX_SIZE)
                .collect(),
        )
    }
}
impl ContainerComponent for ChargedProjectiles {
    type Mutable = GrowableMutableContainer;
    fn item_copies(&self) -> Vec<ItemStack> {
        self.0.iter().cloned().map(Some).collect()
    }
    fn size(&self) -> usize {
        self.0.len()
    }
    fn copy_with_contents(
        &self,
        items: impl IntoIterator<Item = ItemStack>,
    ) -> Result<Self, CodecError> {
        Self::try_from(
            items
                .into_iter()
                .flatten()
                .filter(|item| !item.is_empty())
                .take(Self::MAX_SIZE + 1)
                .collect::<Vec<_>>(),
        )
    }
    fn as_mutable(&self) -> Self::Mutable {
        GrowableMutableContainer {
            slots: SimpleMutableContainer::new(self.item_copies()),
            max: Self::MAX_SIZE,
            skip_empty_new_slots: true,
        }
    }
}
impl TooltipProvider for ChargedProjectiles {
    fn add_to_tooltip(&self, context: &dyn TooltipContext, output: &mut dyn FnMut(Value)) {
        for run in self.0.chunk_by(|a, b| a == b) {
            let item = &run[0];
            let line = if run.len() == 1 {
                json!({"translate":"item.minecraft.crossbow.projectile.single","with":[context.display_name(item)]})
            } else {
                json!({"translate":"item.minecraft.crossbow.projectile.multiple","with":[run.len(),context.hover_name(item)]})
            };
            output(line);
            for line in context.item_details(item) {
                output(json!({"text":"  ","extra":[line],"color":"gray"}));
            }
        }
    }
}
