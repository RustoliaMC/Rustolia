use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemStack {
    pub item: String,
    pub count: u32,
    pub max_stack_size: u32,
    /// Canonically encoded component values supplied by the item layer.
    pub components: BTreeMap<String, Vec<u8>>,
}
impl Default for ItemStack {
    fn default() -> Self {
        Self::new("minecraft:air", 0, 64)
    }
}
impl ItemStack {
    pub fn new(item: impl Into<String>, count: u32, max_stack_size: u32) -> Self {
        Self {
            item: item.into(),
            count,
            max_stack_size,
            components: BTreeMap::new(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0 || self.item == "minecraft:air"
    }
    pub fn same_item_and_components(&self, other: &Self) -> bool {
        self.item == other.item && self.components == other.components
    }
    pub fn split(&mut self, count: u32) -> Self {
        if self.is_empty() || count == 0 {
            return Self::default();
        }
        let count = self.count.min(count);
        let mut result = self.clone();
        result.count = count;
        self.count -= count;
        result
    }
}
pub trait Clearable {
    fn clear_content(&mut self);
}
pub trait Container: Clearable {
    fn size(&self) -> usize;
    fn get_item(&self, slot: usize) -> Option<&ItemStack>;
    fn remove_item(&mut self, slot: usize, count: u32) -> ItemStack;
    fn remove_item_no_update(&mut self, slot: usize) -> ItemStack;
    fn set_item(&mut self, slot: usize, stack: ItemStack) -> bool;
    fn max_stack_size(&self) -> u32;
    fn set_max_stack_size(&mut self, max: u32);
    fn set_changed(&mut self);
    fn still_valid(&self, _player: u128) -> bool {
        true
    }
    fn start_open(&mut self, _user: u128) {}
    fn stop_open(&mut self, _user: u128) {}
    fn viewers(&self) -> &[u128] {
        &[]
    }
    fn owner(&self) -> Option<u128> {
        None
    }
    fn location(&self) -> Option<[i32; 3]> {
        None
    }
    fn can_place_item(&self, _slot: usize, _item: &ItemStack) -> bool {
        true
    }
    fn can_take_item(&self, _into: &dyn Container, _slot: usize, _item: &ItemStack) -> bool {
        true
    }
    fn max_stack_size_for(&self, item: &ItemStack) -> u32 {
        self.max_stack_size().min(item.max_stack_size)
    }
    fn is_empty(&self) -> bool {
        (0..self.size()).all(|slot| self.get_item(slot).is_none_or(ItemStack::is_empty))
    }
    fn items(&self) -> Box<dyn Iterator<Item = &ItemStack> + '_> {
        Box::new((0..self.size()).filter_map(|slot| self.get_item(slot)))
    }
    fn count_item(&self, item: &str) -> u32 {
        self.items()
            .filter(|stack| !stack.is_empty() && stack.item == item)
            .fold(0, |sum, stack| sum.wrapping_add(stack.count))
    }
    fn has_any_of(&self, items: &BTreeSet<String>) -> bool {
        self.items()
            .any(|stack| !stack.is_empty() && items.contains(&stack.item))
    }
    fn has_any_matching(&self, predicate: &mut dyn FnMut(&ItemStack) -> bool) -> bool {
        self.items().any(predicate)
    }
}
pub const DEFAULT_DISTANCE_BUFFER: f32 = 4.0;
pub const ABSOLUTE_MAX_STACK_SIZE: u32 = 99;
pub fn still_valid_block_entity(
    present_at_position: bool,
    in_interaction_range: impl FnOnce(f32) -> bool,
    distance_buffer: f32,
) -> bool {
    present_at_position && in_interaction_range(distance_buffer)
}

#[derive(Clone, Debug)]
pub struct SimpleContainer {
    items: Vec<ItemStack>,
    max_stack_size: u32,
    viewers: Vec<u128>,
    pub owner: Option<u128>,
    pub location: Option<[i32; 3]>,
}
impl SimpleContainer {
    pub fn new(size: usize) -> Self {
        Self::from_items(vec![ItemStack::default(); size])
    }
    pub fn from_items(items: Vec<ItemStack>) -> Self {
        Self {
            items,
            max_stack_size: ABSOLUTE_MAX_STACK_SIZE,
            viewers: Vec::new(),
            owner: None,
            location: None,
        }
    }
    pub fn contents(&self) -> &[ItemStack] {
        &self.items
    }
    pub fn remove_all_items(&mut self) -> Vec<ItemStack> {
        let items = self
            .items
            .iter_mut()
            .filter(|item| !item.is_empty())
            .map(std::mem::take)
            .collect();
        self.clear_content();
        items
    }
    pub fn remove_item_type(&mut self, item: &str, count: u32) -> ItemStack {
        let mut removed = ItemStack::new(item, 0, 64);
        for current in self
            .items
            .iter_mut()
            .rev()
            .filter(|stack| stack.item == item)
        {
            removed.count += current.split(count - removed.count).count;
            if removed.count == count {
                break;
            }
        }
        if !removed.is_empty() {
            self.set_changed();
        }
        removed
    }
    pub fn add_item(&mut self, mut remaining: ItemStack) -> ItemStack {
        if remaining.is_empty() {
            return ItemStack::default();
        }
        for target in &mut self.items {
            if !target.is_empty() && target.same_item_and_components(&remaining) {
                let limit = self.max_stack_size.min(target.max_stack_size);
                let moved = remaining.count.min(limit.saturating_sub(target.count));
                remaining.count -= moved;
                target.count += moved;
                if remaining.is_empty() {
                    return ItemStack::default();
                }
            }
        }
        if let Some(slot) = self.items.iter().position(ItemStack::is_empty) {
            // Canvas transfers the entire remainder to one slot, then caps that slot.
            self.set_item(slot, remaining);
            return ItemStack::default();
        }
        remaining
    }
    pub fn can_add_item(&self, item: &ItemStack) -> bool {
        self.items.iter().any(|target| {
            target.is_empty()
                || target.same_item_and_components(item) && target.count < target.max_stack_size
        })
    }
    pub fn load_item_list(&mut self, items: impl IntoIterator<Item = ItemStack>) {
        self.clear_content();
        for item in items {
            self.add_item(item);
        }
    }
    pub fn store_item_list(&self) -> impl Iterator<Item = &ItemStack> {
        self.items.iter().filter(|item| !item.is_empty())
    }
}
impl Clearable for SimpleContainer {
    fn clear_content(&mut self) {
        self.items.fill(ItemStack::default());
        self.set_changed();
    }
}
impl Container for SimpleContainer {
    fn size(&self) -> usize {
        self.items.len()
    }
    fn get_item(&self, slot: usize) -> Option<&ItemStack> {
        self.items.get(slot)
    }
    fn remove_item(&mut self, slot: usize, count: u32) -> ItemStack {
        let item = self
            .items
            .get_mut(slot)
            .map_or_else(ItemStack::default, |item| item.split(count));
        if !item.is_empty() {
            self.set_changed();
        }
        item
    }
    fn remove_item_no_update(&mut self, slot: usize) -> ItemStack {
        self.items
            .get_mut(slot)
            .filter(|stack| !stack.is_empty())
            .map_or_else(ItemStack::default, std::mem::take)
    }
    fn set_item(&mut self, slot: usize, mut stack: ItemStack) -> bool {
        stack.count = stack.count.min(self.max_stack_size_for(&stack));
        let Some(target) = self.items.get_mut(slot) else {
            return false;
        };
        *target = stack;
        self.set_changed();
        true
    }
    fn max_stack_size(&self) -> u32 {
        self.max_stack_size
    }
    fn set_max_stack_size(&mut self, max: u32) {
        self.max_stack_size = max;
    }
    fn set_changed(&mut self) {}
    fn start_open(&mut self, user: u128) {
        self.viewers.push(user);
    }
    fn stop_open(&mut self, user: u128) {
        if let Some(index) = self.viewers.iter().position(|&viewer| viewer == user) {
            self.viewers.remove(index);
        }
    }
    fn viewers(&self) -> &[u128] {
        &self.viewers
    }
    fn owner(&self) -> Option<u128> {
        self.owner
    }
    fn location(&self) -> Option<[i32; 3]> {
        self.location
    }
}
#[derive(Debug)]
pub struct CompoundContainer<L, R> {
    pub first: L,
    pub second: R,
    viewers: Vec<u128>,
}
impl<L: Container, R: Container> CompoundContainer<L, R> {
    pub fn new(first: L, second: R) -> Self {
        Self {
            first,
            second,
            viewers: Vec::new(),
        }
    }
    pub fn contains(&self, container: &dyn Container) -> bool {
        std::ptr::addr_eq(&self.first as &dyn Container, container)
            || std::ptr::addr_eq(&self.second as &dyn Container, container)
    }
    fn side(&self, slot: usize) -> (&dyn Container, usize) {
        if slot < self.first.size() {
            (&self.first, slot)
        } else {
            (&self.second, slot - self.first.size())
        }
    }
    fn side_mut(&mut self, slot: usize) -> (&mut dyn Container, usize) {
        let size = self.first.size();
        if slot < size {
            (&mut self.first, slot)
        } else {
            (&mut self.second, slot - size)
        }
    }
}
impl<L: Container, R: Container> Clearable for CompoundContainer<L, R> {
    fn clear_content(&mut self) {
        self.first.clear_content();
        self.second.clear_content();
    }
}
impl<L: Container, R: Container> Container for CompoundContainer<L, R> {
    fn size(&self) -> usize {
        self.first.size() + self.second.size()
    }
    fn get_item(&self, slot: usize) -> Option<&ItemStack> {
        let (side, slot) = self.side(slot);
        side.get_item(slot)
    }
    fn remove_item(&mut self, slot: usize, count: u32) -> ItemStack {
        let (side, slot) = self.side_mut(slot);
        side.remove_item(slot, count)
    }
    fn remove_item_no_update(&mut self, slot: usize) -> ItemStack {
        let (side, slot) = self.side_mut(slot);
        side.remove_item_no_update(slot)
    }
    fn set_item(&mut self, slot: usize, stack: ItemStack) -> bool {
        let (side, slot) = self.side_mut(slot);
        side.set_item(slot, stack)
    }
    fn max_stack_size(&self) -> u32 {
        self.first
            .max_stack_size()
            .min(self.second.max_stack_size())
    }
    fn set_max_stack_size(&mut self, max: u32) {
        self.first.set_max_stack_size(max);
        self.second.set_max_stack_size(max);
    }
    fn set_changed(&mut self) {
        self.first.set_changed();
        self.second.set_changed();
    }
    fn still_valid(&self, player: u128) -> bool {
        self.first.still_valid(player) && self.second.still_valid(player)
    }
    fn start_open(&mut self, user: u128) {
        self.first.start_open(user);
        self.second.start_open(user);
        self.viewers.push(user);
    }
    fn stop_open(&mut self, user: u128) {
        self.first.stop_open(user);
        self.second.stop_open(user);
        if let Some(index) = self.viewers.iter().position(|&viewer| viewer == user) {
            self.viewers.remove(index);
        }
    }
    fn viewers(&self) -> &[u128] {
        &self.viewers
    }
    fn location(&self) -> Option<[i32; 3]> {
        self.first.location()
    }
    fn can_place_item(&self, slot: usize, item: &ItemStack) -> bool {
        let (side, slot) = self.side(slot);
        side.can_place_item(slot, item)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Down,
    Up,
    North,
    South,
    West,
    East,
}
pub trait WorldlyContainer: Container {
    fn slots_for_face(&self, side: Direction) -> &[usize];
    fn can_place_item_through_face(
        &self,
        slot: usize,
        item: &ItemStack,
        side: Option<Direction>,
    ) -> bool;
    fn can_take_item_through_face(&self, slot: usize, item: &ItemStack, side: Direction) -> bool;
}
pub trait WorldlyContainerHolder<State, Level> {
    fn container<'a>(
        &self,
        state: &State,
        level: &'a mut Level,
        pos: [i32; 3],
    ) -> &'a mut dyn WorldlyContainer;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemStackWithSlot {
    pub slot: i32,
    pub stack: ItemStack,
}
impl ItemStackWithSlot {
    pub fn from_saved(slot: Option<u8>, stack: ItemStack) -> Self {
        Self {
            slot: i32::from(slot.unwrap_or(0)),
            stack,
        }
    }
    pub fn saved_slot(&self) -> Result<u8, std::num::TryFromIntError> {
        u8::try_from(self.slot)
    }
    pub fn is_valid_in_container(&self, size: usize) -> bool {
        usize::try_from(self.slot).is_ok_and(|slot| slot < size)
    }
}
pub const LOOT_TABLE_TAG: &str = "LootTable";
pub const LOOT_TABLE_SEED_TAG: &str = "LootTableSeed";
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LootTableData {
    pub table: Option<String>,
    pub seed: i64,
}
pub trait RandomizableContainer: Container {
    fn loot(&self) -> &LootTableData;
    fn loot_mut(&mut self) -> &mut LootTableData;
    fn block_pos(&self) -> [i32; 3];
    fn supports_replenishment(&self) -> bool {
        false
    }
    fn try_load_loot_table(&mut self, loot: LootTableData) -> bool {
        *self.loot_mut() = loot;
        self.loot().table.is_some() && !self.supports_replenishment()
    }
    fn try_save_loot_table(&self) -> (Option<&LootTableData>, bool) {
        let table = self.loot().table.as_ref().map(|_| self.loot());
        (table, table.is_some() && !self.supports_replenishment())
    }
    fn unpack_loot_table(
        &mut self,
        server_available: bool,
        force_clear: bool,
        should_replenish: bool,
        should_clear: bool,
        fill: impl FnOnce(&mut Self, &str, i64, [i32; 3]),
    ) where
        Self: Sized,
    {
        let Some(table) = self.loot().table.clone().filter(|_| server_available) else {
            return;
        };
        if self.supports_replenishment() && !should_replenish {
            if force_clear {
                self.loot_mut().table = None;
            }
            return;
        }
        if force_clear || !self.supports_replenishment() || should_clear {
            self.loot_mut().table = None;
        }
        fill(self, &table, self.loot().seed, self.block_pos());
    }
}
pub trait Nameable<C = String> {
    fn name(&self) -> &C;
    fn display_name(&self) -> &C {
        self.name()
    }
    fn custom_name(&self) -> Option<&C> {
        None
    }
    fn has_custom_name(&self) -> bool {
        self.custom_name().is_some()
    }
}
pub trait MenuProvider<I, P, M, C = String> {
    fn display_name(&self) -> &C;
    fn create_menu(&self, container_id: i32, inventory: &mut I, player: &P) -> Option<M>;
}
pub struct SimpleMenuProvider<F, C = String> {
    pub title: C,
    pub constructor: F,
}
impl<F, I, P, M, C> MenuProvider<I, P, M, C> for SimpleMenuProvider<F, C>
where
    F: Fn(i32, &mut I, &P) -> Option<M>,
{
    fn display_name(&self) -> &C {
        &self.title
    }
    fn create_menu(&self, container_id: i32, inventory: &mut I, player: &P) -> Option<M> {
        (self.constructor)(container_id, inventory, player)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canvas_container_caps_the_first_empty_slot_and_merges_components() {
        let mut container = SimpleContainer::new(3);
        container.set_max_stack_size(16);
        let apple = |count| ItemStack::new("minecraft:apple", count, 64);
        container.set_item(1, apple(12));
        assert!(container.add_item(apple(40)).is_empty());
        assert_eq!(
            container
                .contents()
                .iter()
                .map(|stack| stack.count)
                .collect::<Vec<_>>(),
            [16, 16, 0]
        );
        assert_eq!(container.remove_item_type("minecraft:apple", 19).count, 19);
        assert_eq!(container.get_item(0).unwrap().count, 13);
        assert_eq!(container.remove_all_items().len(), 1);
        assert_eq!(container.size(), 3);
    }
}
