use super::containers::{Clearable, Container, ItemStack};
use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
};

pub type BlockPos = [i32; 3];
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(i8)]
pub enum TickPriority {
    ExtremelyHigh = -3,
    VeryHigh,
    High,
    #[default]
    Normal,
    Low,
    VeryLow,
    ExtremelyLow,
}
impl TickPriority {
    pub fn by_value(value: i32) -> Self {
        [
            Self::ExtremelyHigh,
            Self::VeryHigh,
            Self::High,
            Self::Normal,
            Self::Low,
            Self::VeryLow,
            Self::ExtremelyLow,
        ][(value.clamp(-3, 3) + 3) as usize]
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledTick<T> {
    pub kind: T,
    pub pos: BlockPos,
    pub trigger_tick: i64,
    pub priority: TickPriority,
    pub sub_tick_order: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedTick<T> {
    pub kind: T,
    pub pos: BlockPos,
    pub delay: i32,
    pub priority: TickPriority,
}
impl<T> SavedTick<T> {
    pub fn unpack(self, current_tick: i64, sub_tick_order: i64) -> ScheduledTick<T> {
        ScheduledTick {
            kind: self.kind,
            pos: self.pos,
            trigger_tick: current_tick.wrapping_add(i64::from(self.delay)),
            priority: self.priority,
            sub_tick_order,
        }
    }
}
pub trait TickAccess<T> {
    fn schedule(&mut self, tick: ScheduledTick<T>);
    fn has_scheduled_tick(&self, pos: BlockPos, kind: &T) -> bool;
    fn count(&self) -> usize;
}
pub trait TickContainerAccess<T>: TickAccess<T> {}
pub trait LevelTickAccess<T>: TickAccess<T> {
    fn will_tick_this_tick(&self, pos: BlockPos, kind: &T) -> bool;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BlackholeTickAccess;
impl BlackholeTickAccess {
    pub fn empty_container() -> Self {
        Self
    }
    pub fn empty_level_list() -> Self {
        Self
    }
}
impl<T> TickAccess<T> for BlackholeTickAccess {
    fn schedule(&mut self, _tick: ScheduledTick<T>) {}
    fn has_scheduled_tick(&self, _pos: BlockPos, _kind: &T) -> bool {
        false
    }
    fn count(&self) -> usize {
        0
    }
}
impl<T> TickContainerAccess<T> for BlackholeTickAccess {}
impl<T> LevelTickAccess<T> for BlackholeTickAccess {
    fn will_tick_this_tick(&self, _pos: BlockPos, _kind: &T) -> bool {
        false
    }
}
#[derive(Clone, Debug)]
pub struct ProtoChunkTicks<T> {
    ticks: Vec<SavedTick<T>>,
    kinds_by_position: HashMap<BlockPos, HashSet<T>>,
}
impl<T> Default for ProtoChunkTicks<T> {
    fn default() -> Self {
        Self {
            ticks: Vec::new(),
            kinds_by_position: HashMap::new(),
        }
    }
}
impl<T: Clone + Eq + Hash> ProtoChunkTicks<T> {
    pub fn load(ticks: impl IntoIterator<Item = SavedTick<T>>) -> Self {
        let mut result = Self::default();
        for tick in ticks {
            result.insert(tick);
        }
        result
    }
    fn insert(&mut self, tick: SavedTick<T>) {
        if self
            .kinds_by_position
            .entry(tick.pos)
            .or_default()
            .insert(tick.kind.clone())
        {
            self.ticks.push(tick);
        }
    }
    pub fn pack(&self, _current_tick: i64) -> &[SavedTick<T>] {
        &self.ticks
    }
    pub fn scheduled_ticks(&self) -> &[SavedTick<T>] {
        &self.ticks
    }
}
impl<T: Clone + Eq + Hash> TickAccess<T> for ProtoChunkTicks<T> {
    fn schedule(&mut self, tick: ScheduledTick<T>) {
        self.insert(SavedTick {
            kind: tick.kind,
            pos: tick.pos,
            delay: 0,
            priority: tick.priority,
        });
    }
    fn has_scheduled_tick(&self, pos: BlockPos, kind: &T) -> bool {
        self.kinds_by_position
            .get(&pos)
            .is_some_and(|kinds| kinds.contains(kind))
    }
    fn count(&self) -> usize {
        self.ticks.len()
    }
}
impl<T: Clone + Eq + Hash> TickContainerAccess<T> for ProtoChunkTicks<T> {}
pub trait TickContainerLookup<T> {
    fn at(&self, pos: BlockPos) -> Option<&dyn TickContainerAccess<T>>;
    fn at_mut(&mut self, pos: BlockPos) -> Option<&mut dyn TickContainerAccess<T>>;
}
#[derive(Clone, Debug)]
pub struct WorldGenTickAccess<L> {
    pub containers: L,
}
impl<T, L: TickContainerLookup<T>> TickAccess<T> for WorldGenTickAccess<L> {
    fn schedule(&mut self, tick: ScheduledTick<T>) {
        if let Some(container) = self.containers.at_mut(tick.pos) {
            container.schedule(tick);
        }
    }
    fn has_scheduled_tick(&self, pos: BlockPos, kind: &T) -> bool {
        self.containers
            .at(pos)
            .is_some_and(|container| container.has_scheduled_tick(pos, kind))
    }
    fn count(&self) -> usize {
        0
    }
}
impl<T, L: TickContainerLookup<T>> LevelTickAccess<T> for WorldGenTickAccess<L> {
    fn will_tick_this_tick(&self, _pos: BlockPos, _kind: &T) -> bool {
        false
    }
}

pub trait ContainerSingleItem: Container {
    fn the_item(&self) -> &ItemStack;
    fn set_the_item(&mut self, item: ItemStack);
    fn split_the_item(&mut self, count: u32) -> ItemStack;
    fn remove_the_item(&mut self) -> ItemStack {
        self.split_the_item(self.max_stack_size())
    }
}
#[derive(Clone, Debug)]
pub struct SingleItemContainer {
    item: ItemStack,
    max: u32,
}
impl SingleItemContainer {
    pub fn new(item: ItemStack, max: u32) -> Self {
        Self { item, max }
    }
}
impl ContainerSingleItem for SingleItemContainer {
    fn the_item(&self) -> &ItemStack {
        &self.item
    }
    fn set_the_item(&mut self, item: ItemStack) {
        self.item = item;
    }
    fn split_the_item(&mut self, count: u32) -> ItemStack {
        self.item.split(count)
    }
}
impl Clearable for SingleItemContainer {
    fn clear_content(&mut self) {
        self.remove_the_item();
    }
}
impl Container for SingleItemContainer {
    fn size(&self) -> usize {
        1
    }
    fn get_item(&self, slot: usize) -> Option<&ItemStack> {
        (slot == 0).then(|| self.the_item())
    }
    fn remove_item(&mut self, slot: usize, count: u32) -> ItemStack {
        if slot == 0 {
            self.split_the_item(count)
        } else {
            ItemStack::default()
        }
    }
    fn remove_item_no_update(&mut self, slot: usize) -> ItemStack {
        self.remove_item(slot, self.max)
    }
    fn set_item(&mut self, slot: usize, item: ItemStack) -> bool {
        if slot != 0 {
            return false;
        }
        self.set_the_item(item);
        true
    }
    fn max_stack_size(&self) -> u32 {
        self.max
    }
    fn set_max_stack_size(&mut self, max: u32) {
        self.max = max;
    }
    fn set_changed(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proto_ticks_preserve_load_delay_and_deduplicate_by_type_and_position() {
        let pos = [2, 5, 7];
        let mut ticks = ProtoChunkTicks::load([SavedTick {
            kind: 1,
            pos,
            delay: 23,
            priority: TickPriority::Low,
        }]);
        for kind in [1, 2] {
            ticks.schedule(ScheduledTick {
                kind,
                pos,
                trigger_tick: 90,
                priority: TickPriority::High,
                sub_tick_order: 25,
            });
        }
        assert!(ticks.has_scheduled_tick(pos, &2));
        assert_eq!(ticks.count(), 2);
        assert_eq!(
            ticks
                .pack(100)
                .iter()
                .map(|tick| tick.delay)
                .collect::<Vec<_>>(),
            [23, 0]
        );
    }
}
