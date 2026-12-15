//! Craft container, lootable, inventory and lid projections.

use std::collections::BTreeMap;

use super::Uuid;
use super::block::{
    BlockEntityData, BlockEntityKind, BlockError, BlockWorld, CraftBlock, CraftBlockEntityState,
    Direction, ItemStack, TileProjection,
};
use super::loot::PaperLootableInventory;
use super::tiles::DyeColor;

#[derive(Clone, Debug, PartialEq)]
pub struct Inventory<const N: usize>([Option<ItemStack>; N]);

impl<const N: usize> Default for Inventory<N> {
    fn default() -> Self {
        Self(std::array::from_fn(|_| None))
    }
}

impl<const N: usize> Inventory<N> {
    pub fn slots(&self) -> &[Option<ItemStack>; N] {
        &self.0
    }
    pub fn slot(&self, slot: usize) -> Option<&Option<ItemStack>> {
        self.0.get(slot)
    }
    pub fn replace(
        &mut self,
        slot: usize,
        item: Option<ItemStack>,
    ) -> Result<Option<ItemStack>, InvalidSlot> {
        let target = self.0.get_mut(slot).ok_or(InvalidSlot(slot))?;
        Ok(std::mem::replace(
            target,
            item.filter(|stack| stack.count > 0),
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidSlot(pub usize);

#[derive(Clone, Debug, PartialEq)]
pub enum ContainerLock {
    Name(String),
    Item(ItemStack),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CraftContainer {
    pub custom_name: Option<String>,
    pub lock: Option<ContainerLock>,
}

impl CraftContainer {
    pub fn is_locked(&self) -> bool {
        self.lock.is_some()
    }

    pub fn legacy_lock(&self) -> Option<&str> {
        match &self.lock {
            Some(ContainerLock::Name(name)) => Some(name),
            _ => None,
        }
    }

    pub fn set_legacy_lock(&mut self, name: Option<String>) {
        self.lock = name
            .filter(|name| !name.is_empty())
            .map(ContainerLock::Name);
    }

    pub fn set_lock_item(&mut self, item: Option<ItemStack>) {
        self.lock = item.filter(|item| item.count != 0).map(ContainerLock::Item);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CraftLootable {
    pub container: CraftContainer,
    pub loot: PaperLootableInventory,
}

pub trait HasInventory<const N: usize>: TileProjection {
    fn inventory(&self) -> &Inventory<N>;
    fn inventory_mut(&mut self) -> &mut Inventory<N>;
}

impl<T: TileProjection> CraftBlockEntityState<T> {
    pub fn snapshot_inventory<'a, const N: usize>(
        &'a self,
        world: &'a impl BlockWorld,
    ) -> Result<&'a Inventory<N>, BlockError>
    where
        T: HasInventory<N>,
    {
        Ok(self.data(world)?.inventory())
    }

    pub fn inventory<'a, const N: usize>(
        &'a self,
        world: &'a impl BlockWorld,
    ) -> Result<&'a Inventory<N>, BlockError>
    where
        T: HasInventory<N>,
    {
        let Some(at) = self.state().handle() else {
            return self.snapshot_inventory(world);
        };
        let tile = world.block_entity(at).ok_or(BlockError::Unavailable)?;
        Ok(T::project(&tile.snapshot.data)
            .ok_or(BlockError::WrongEntity)?
            .inventory())
    }

    pub fn edit_inventory<const N: usize, R>(
        &mut self,
        world: &mut impl BlockWorld,
        edit: impl FnOnce(&mut Inventory<N>) -> R,
    ) -> Result<R, BlockError>
    where
        T: HasInventory<N>,
    {
        let Some(at) = self.state().handle() else {
            return self.edit(world, |data| edit(data.inventory_mut()));
        };
        let tile = world.block_entity_mut(at).ok_or(BlockError::Unavailable)?;
        let data = T::project_mut(&mut tile.snapshot.data).ok_or(BlockError::WrongEntity)?;
        let result = edit(data.inventory_mut());
        world.block_entity_changed(at);
        Ok(result)
    }
}

macro_rules! inventory_projection {
    ($data:ident, $craft:ident, $size:literal, {$($fields:tt)*}) => {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $data {
            pub inventory: Inventory<$size>,
            $($fields)*
        }

        impl HasInventory<$size> for $data {
            fn inventory(&self) -> &Inventory<$size> { &self.inventory }
            fn inventory_mut(&mut self) -> &mut Inventory<$size> { &mut self.inventory }
        }

        pub type $craft = CraftBlockEntityState<$data>;
    };
}

inventory_projection!(Chest, CraftChest, 27, { pub lootable: CraftLootable, });
inventory_projection!(Barrel, CraftBarrel, 27, { pub lootable: CraftLootable, });
inventory_projection!(Hopper, CraftHopper, 5, {
    pub lootable: CraftLootable,
    pub cooldown: i32,
});
inventory_projection!(Dispenser, CraftDispenser, 9, { pub lootable: CraftLootable, });
inventory_projection!(Dropper, CraftDropper, 9, { pub lootable: CraftLootable, });
inventory_projection!(ShulkerBox, CraftShulkerBox, 27, {
    pub lootable: CraftLootable,
    pub color: Option<DyeColor>,
});
inventory_projection!(ChiseledBookshelf, CraftChiseledBookshelf, 6, {
    pub last_interacted_slot: Option<usize>,
});
inventory_projection!(Shelf, CraftShelf, 3, {});
inventory_projection!(BrewingStand, CraftBrewingStand, 5, {
    pub container: CraftContainer,
    pub brewing_time: i32,
    pub fuel_level: i32,
    recipe_brew_time: Option<i32>,
});
inventory_projection!(Furnace, CraftFurnaceFurnace, 3, {
    pub container: CraftContainer,
    pub timing: FurnaceTiming,
});
inventory_projection!(BlastFurnace, CraftBlastFurnace, 3, {
    pub container: CraftContainer,
    pub timing: FurnaceTiming,
});
inventory_projection!(Smoker, CraftSmoker, 3, {
    pub container: CraftContainer,
    pub timing: FurnaceTiming,
});
inventory_projection!(Crafter, CraftCrafter, 9, {
    pub container: CraftContainer,
    pub crafting_ticks: i32,
    pub triggered: bool,
    disabled_slots: [bool; 9],
});
inventory_projection!(DecoratedPot, CraftDecoratedPot, 1, {
    pub loot: PaperLootableInventory,
    pub sherds: [Option<String>; 4],
});
inventory_projection!(Jukebox, CraftJukebox, 1, { pub ticks_since_song_started: u64, });
inventory_projection!(Lectern, CraftLectern, 1, { pub page: i32, });

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnderChest;
pub type CraftEnderChest = CraftBlockEntityState<EnderChest>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrushableBlock {
    pub item: Option<ItemStack>,
    pub loot: PaperLootableInventory,
}
pub type CraftBrushableBlock = CraftBlockEntityState<BrushableBlock>;

#[derive(Clone, Debug, PartialEq)]
pub struct FurnaceTiming {
    pub burn_time: i32,
    pub burn_duration: i32,
    pub cook_time: i32,
    pub cook_time_total: i32,
    pub cook_speed_multiplier: f64,
    pub recipes_used: BTreeMap<String, i32>,
}

impl Default for FurnaceTiming {
    fn default() -> Self {
        Self {
            burn_time: 0,
            burn_duration: 0,
            cook_time: 0,
            cook_time_total: 0,
            cook_speed_multiplier: 1.0,
            recipes_used: BTreeMap::new(),
        }
    }
}

pub trait FurnaceState: TileProjection {
    fn timing(&self) -> &FurnaceTiming;
    fn timing_mut(&mut self) -> &mut FurnaceTiming;
}
pub type CraftFurnace = CraftFurnaceFurnace;

macro_rules! furnace_state {
    ($($data:ty),*) => { $(impl FurnaceState for $data {
        fn timing(&self) -> &FurnaceTiming { &self.timing }
        fn timing_mut(&mut self) -> &mut FurnaceTiming { &mut self.timing }
    })* };
}
furnace_state!(Furnace, BlastFurnace, Smoker);

impl BrewingStand {
    pub fn recipe_brew_time(&self) -> i32 {
        self.recipe_brew_time.unwrap_or(400)
    }

    pub fn set_recipe_brew_time(&mut self, ticks: i32) -> bool {
        if ticks <= 0 {
            return false;
        }
        self.recipe_brew_time = Some(ticks);
        true
    }
}

impl ChiseledBookshelf {
    pub fn slot_for_click(facing: Direction, [x, y, z]: [f64; 3]) -> Option<usize> {
        let horizontal = match facing {
            Direction::North => 1.0 - x,
            Direction::South => x,
            Direction::West => z,
            Direction::East => 1.0 - z,
            _ => return None,
        };
        let section = |coordinate: f64, size: usize| {
            ((coordinate.clamp(0.0, 1.0) * size as f64) as usize).min(size - 1)
        };
        Some(section(1.0 - y, 2) * 3 + section(horizontal, 3))
    }
}

impl Crafter {
    pub fn is_slot_disabled(&self, slot: usize) -> Result<bool, InvalidSlot> {
        self.disabled_slots
            .get(slot)
            .copied()
            .ok_or(InvalidSlot(slot))
    }

    pub fn set_slot_disabled(&mut self, slot: usize, disabled: bool) -> Result<(), InvalidSlot> {
        let flag = self.disabled_slots.get_mut(slot).ok_or(InvalidSlot(slot))?;
        if self.inventory.slot(slot).is_some_and(Option::is_none) {
            *flag = disabled;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CampfireSlot {
    pub item: Option<ItemStack>,
    pub cook_time: i32,
    pub cook_time_total: i32,
    pub cooking_disabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Campfire(pub [CampfireSlot; 4]);
pub type CraftCampfire = CraftBlockEntityState<Campfire>;

impl Campfire {
    pub fn slot(&self, slot: usize) -> Result<&CampfireSlot, InvalidSlot> {
        self.0.get(slot).ok_or(InvalidSlot(slot))
    }

    pub fn slot_mut(&mut self, slot: usize) -> Result<&mut CampfireSlot, InvalidSlot> {
        self.0.get_mut(slot).ok_or(InvalidSlot(slot))
    }

    pub fn set_cooking_disabled(
        &mut self,
        slot: usize,
        disabled: bool,
    ) -> Result<bool, InvalidSlot> {
        Ok(std::mem::replace(
            &mut self.slot_mut(slot)?.cooking_disabled,
            disabled,
        ))
    }

    pub fn set_all_cooking_disabled(&mut self, disabled: bool) {
        for slot in &mut self.0 {
            slot.cooking_disabled = disabled;
        }
    }
}

impl CraftJukebox {
    pub fn set_record(
        &mut self,
        world: &mut impl BlockWorld,
        item: Option<ItemStack>,
    ) -> Result<(), BlockError> {
        let present = item.as_ref().is_some_and(|item| item.count > 0);
        self.edit(world, |data| data.inventory.0[0] = item.filter(|_| present))?;
        self.state_mut()
            .block
            .properties
            .insert("has_record".into(), present.to_string());
        Ok(())
    }

    pub fn has_record(&self, world: &impl BlockWorld) -> Result<bool, BlockError> {
        Ok(self
            .state()
            .block
            .properties
            .get("has_record")
            .is_some_and(|value| value == "true")
            && self.data(world)?.inventory.0[0].is_some())
    }
}

macro_rules! loot_accessor {
    ($name:ident, $($mutable:tt)?) => {
        pub(crate) fn $name(data: &$($mutable)? BlockEntityData) -> Option<&$($mutable)? PaperLootableInventory> {
            match data {
                BlockEntityData::Chest(tile) => Some(&$($mutable)? tile.lootable.loot),
                BlockEntityData::Barrel(tile) => Some(&$($mutable)? tile.lootable.loot),
                BlockEntityData::Hopper(tile) => Some(&$($mutable)? tile.lootable.loot),
                BlockEntityData::Dispenser(tile) => Some(&$($mutable)? tile.lootable.loot),
                BlockEntityData::Dropper(tile) => Some(&$($mutable)? tile.lootable.loot),
                BlockEntityData::ShulkerBox(tile) => Some(&$($mutable)? tile.lootable.loot),
                BlockEntityData::DecoratedPot(tile) => Some(&$($mutable)? tile.loot),
                BlockEntityData::BrushableBlock(tile) => Some(&$($mutable)? tile.loot),
                _ => None,
            }
        }
    };
}
loot_accessor!(lootable,);
loot_accessor!(lootable_mut, mut);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerAction {
    Open,
    Close,
    Dispense,
    Drop,
    StartPlaying,
    StopPlaying,
    EjectRecord,
    WobblePositive,
    WobbleNegative,
}

/// Native operations that may notify viewers, play sounds or spawn an item.
pub trait ContainerWorld: BlockWorld {
    fn container_action(&mut self, at: CraftBlock, action: ContainerAction) -> bool;
    fn lid_open(&self, at: CraftBlock) -> bool;
    fn chest_blocked(&self, at: CraftBlock) -> bool;
    fn adjoining_chest(&self, at: CraftBlock) -> Option<CraftBlock>;
    fn jukebox_playing(&self, at: CraftBlock) -> bool;
    fn dispenser_projectile_source(&self, at: CraftBlock) -> Option<Uuid>;
}

fn container_action(
    state: &super::block::CraftBlockState,
    world: &mut impl ContainerWorld,
    kind: BlockEntityKind,
    action: ContainerAction,
) -> Result<bool, BlockError> {
    let at = state.handle().ok_or(BlockError::Unplaced)?;
    if world.is_world_generation(at) {
        return Err(BlockError::WorldGeneration);
    }
    if !world
        .block_entity(at)
        .is_some_and(|tile| tile.snapshot.data.kind() == kind)
    {
        return Ok(false);
    }
    Ok(world.container_action(at, action))
}

macro_rules! container_operations {
    ($craft:ident, $kind:ident, $($fun:ident: $action:ident),*) => {
        impl $craft {
            $(pub fn $fun(&self, world: &mut impl ContainerWorld) -> Result<bool, BlockError> {
                container_action(self.state(), world, BlockEntityKind::$kind, ContainerAction::$action)
            })*
        }
    };
}
container_operations!(CraftChest, Chest, open: Open, close: Close);
container_operations!(CraftShulkerBox, ShulkerBox, open: Open, close: Close);
container_operations!(CraftDispenser, Dispenser, dispense: Dispense);
container_operations!(CraftDropper, Dropper, drop_item: Drop);
container_operations!(CraftJukebox, Jukebox, start_playing: StartPlaying, stop_playing: StopPlaying, eject: EjectRecord);

impl CraftDecoratedPot {
    pub fn wobble(
        &self,
        world: &mut impl ContainerWorld,
        positive: bool,
    ) -> Result<bool, BlockError> {
        let action = if positive {
            ContainerAction::WobblePositive
        } else {
            ContainerAction::WobbleNegative
        };
        container_action(self.state(), world, BlockEntityKind::DecoratedPot, action)
    }
}

pub enum ChestInventory<'a> {
    Single(&'a Inventory<27>),
    Double {
        left: &'a Inventory<27>,
        right: &'a Inventory<27>,
    },
}

impl CraftChest {
    pub fn chest_inventory<'a>(
        &'a self,
        world: &'a impl ContainerWorld,
    ) -> Result<ChestInventory<'a>, BlockError> {
        let inventory = self.inventory(world)?;
        let Some(at) = self
            .state()
            .handle()
            .filter(|&at| !world.is_world_generation(at))
        else {
            return Ok(ChestInventory::Single(inventory));
        };
        let other = world
            .adjoining_chest(at)
            .and_then(|neighbor| world.block_entity(neighbor))
            .and_then(|tile| Chest::project(&tile.snapshot.data));
        let Some(other) = other else {
            return Ok(ChestInventory::Single(inventory));
        };
        let left = self
            .state()
            .block
            .properties
            .get("type")
            .is_some_and(|value| value == "left");
        Ok(if left {
            ChestInventory::Double {
                left: inventory,
                right: &other.inventory,
            }
        } else {
            ChestInventory::Double {
                left: &other.inventory,
                right: inventory,
            }
        })
    }

    pub fn is_blocked(&self, world: &impl ContainerWorld) -> bool {
        self.state().handle().is_some_and(|at| {
            world.chest_blocked(at)
                || world
                    .adjoining_chest(at)
                    .is_some_and(|other| world.chest_blocked(other))
        })
    }

    pub fn is_open(&self, world: &impl ContainerWorld) -> bool {
        self.state().handle().is_some_and(|at| world.lid_open(at))
    }
}

impl CraftShulkerBox {
    pub fn is_open(&self, world: &impl ContainerWorld) -> bool {
        self.state().handle().is_some_and(|at| world.lid_open(at))
    }
}

impl CraftJukebox {
    pub fn is_playing(&self, world: &impl ContainerWorld) -> Result<bool, BlockError> {
        Ok(world.jukebox_playing(self.state().handle().ok_or(BlockError::Unplaced)?))
    }
}

impl CraftDispenser {
    pub fn projectile_source(&self, world: &impl ContainerWorld) -> Option<Uuid> {
        world.dispenser_projectile_source(self.state().handle()?)
    }
}

pub trait FurnaceWorld: BlockWorld {
    fn total_cook_time<T: FurnaceState + HasInventory<3>>(
        &self,
        at: Option<CraftBlock>,
        data: &T,
    ) -> i32;
    fn is_cooking_recipe(&self, at: Option<CraftBlock>, recipe: &str) -> bool;
}

impl<T: FurnaceState + HasInventory<3>> CraftBlockEntityState<T> {
    pub fn set_burn_time(
        &mut self,
        world: &mut impl BlockWorld,
        ticks: i16,
    ) -> Result<(), BlockError> {
        self.edit(world, |data| data.timing_mut().burn_time = ticks.into())?;
        if let Some(lit) = self.state_mut().block.properties.get_mut("lit") {
            *lit = (ticks > 0).to_string();
        }
        Ok(())
    }

    pub fn set_cook_speed(
        &mut self,
        world: &mut impl FurnaceWorld,
        speed: f64,
    ) -> Result<bool, BlockError> {
        if !(0.0..=200.0).contains(&speed) {
            return Ok(false);
        }
        let mut proposed = self.data(world)?.clone();
        proposed.timing_mut().cook_speed_multiplier = speed;
        let time = world.total_cook_time(self.state().handle(), &proposed);
        self.edit(world, |data| {
            let timing = data.timing_mut();
            timing.cook_speed_multiplier = speed;
            timing.cook_time_total = time;
        })?;
        Ok(true)
    }

    pub fn set_recipe_used_count(
        &mut self,
        world: &mut impl FurnaceWorld,
        recipe: &str,
        count: i32,
    ) -> Result<bool, BlockError> {
        if !world.is_cooking_recipe(self.state().handle(), recipe) {
            return Ok(false);
        }
        self.edit(world, |data| {
            let recipes = &mut data.timing_mut().recipes_used;
            if count > 0 {
                recipes.insert(recipe.into(), count);
            } else {
                recipes.remove(recipe);
            }
        })?;
        Ok(true)
    }
}
