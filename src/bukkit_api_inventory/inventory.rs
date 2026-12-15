//! Inventory storage, holders and typed inventory layouts.
use super::{InventoryError, InventoryResult, ItemStack, Key, Material, Recipe};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub world: Key,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum InventoryType {
    Chest,
    Dispenser,
    Dropper,
    Furnace,
    Workbench,
    Crafting,
    Enchanting,
    Brewing,
    Player,
    Creative,
    Merchant,
    EnderChest,
    Anvil,
    Smithing,
    Beacon,
    Hopper,
    ShulkerBox,
    Barrel,
    BlastFurnace,
    Lectern,
    Smoker,
    Loom,
    Cartography,
    Grindstone,
    Stonecutter,
    Composter,
    ChiseledBookshelf,
    Shelf,
    Jukebox,
    DecoratedPot,
    Crafter,
    SmithingNew,
    Mount,
}

impl InventoryType {
    pub const fn default_size(self) -> usize {
        match self {
            Self::Chest | Self::EnderChest | Self::ShulkerBox | Self::Barrel => 27,
            Self::Dispenser | Self::Dropper | Self::Creative | Self::Crafter => 9,
            Self::Furnace
            | Self::BlastFurnace
            | Self::Smoker
            | Self::Merchant
            | Self::Anvil
            | Self::Cartography
            | Self::Grindstone
            | Self::Shelf => 3,
            Self::Workbench => 10,
            Self::Crafting | Self::Brewing | Self::Hopper => 5,
            Self::Enchanting | Self::Stonecutter | Self::Mount => 2,
            Self::Player => 43,
            Self::Smithing | Self::SmithingNew | Self::Loom => 4,
            Self::ChiseledBookshelf => 6,
            Self::Beacon | Self::Lectern | Self::Composter | Self::Jukebox | Self::DecoratedPot => {
                1
            }
        }
    }

    pub const fn default_title(self) -> &'static str {
        match self {
            Self::Chest => "Chest",
            Self::Dispenser => "Dispenser",
            Self::Dropper => "Dropper",
            Self::Furnace => "Furnace",
            Self::Workbench | Self::Crafting => "Crafting",
            Self::Enchanting => "Enchanting",
            Self::Brewing => "Brewing",
            Self::Player => "Player",
            Self::Creative => "Creative",
            Self::Merchant => "Villager",
            Self::EnderChest => "Ender Chest",
            Self::Anvil => "Repairing",
            Self::Smithing | Self::SmithingNew => "Upgrade Gear",
            Self::Beacon => "container.beacon",
            Self::Hopper => "Item Hopper",
            Self::ShulkerBox => "Shulker Box",
            Self::Barrel => "Barrel",
            Self::BlastFurnace => "Blast Furnace",
            Self::Lectern => "Lectern",
            Self::Smoker => "Smoker",
            Self::Loom => "Loom",
            Self::Cartography => "Cartography Table",
            Self::Grindstone => "Repair & Disenchant",
            Self::Stonecutter => "Stonecutter",
            Self::Composter => "Composter",
            Self::ChiseledBookshelf => "Chiseled Bookshelf",
            Self::Shelf => "Shelf",
            Self::Jukebox => "Jukebox",
            Self::DecoratedPot => "Decorated Pot",
            Self::Crafter => "Crafter",
            Self::Mount => "Mount",
        }
    }
}

pub trait InventoryHolder {
    fn inventory(&self) -> &Inventory;
    fn inventory_mut(&mut self) -> &mut Inventory;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Inventory {
    kind: InventoryType,
    slots: Vec<Option<ItemStack>>,
    storage_size: usize,
    max_stack_size: i32,
    pub holder: Option<Key>,
    pub location: Option<Location>,
    viewers: BTreeSet<Key>,
}

impl AsRef<Inventory> for Inventory {
    fn as_ref(&self) -> &Inventory {
        self
    }
}
impl AsMut<Inventory> for Inventory {
    fn as_mut(&mut self) -> &mut Inventory {
        self
    }
}

impl Inventory {
    pub fn new(kind: InventoryType) -> Self {
        let size = kind.default_size();
        let storage = if kind == InventoryType::Player {
            36
        } else {
            size
        };
        Self::with_slots(kind, vec![None; size], storage)
    }
    pub fn with_size(
        kind: InventoryType,
        size: usize,
        storage_size: usize,
    ) -> InventoryResult<Self> {
        if storage_size > size || i32::try_from(size).is_err() {
            return Err(InventoryError::InvalidSize);
        }
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(size)
            .map_err(|_| InventoryError::InvalidSize)?;
        slots.resize(size, None);
        Ok(Self::with_slots(kind, slots, storage_size))
    }
    fn with_slots(kind: InventoryType, slots: Vec<Option<ItemStack>>, storage_size: usize) -> Self {
        Self {
            kind,
            slots,
            storage_size,
            max_stack_size: 64,
            holder: None,
            location: None,
            viewers: BTreeSet::new(),
        }
    }
    pub fn kind(&self) -> InventoryType {
        self.kind
    }
    pub fn size(&self) -> usize {
        self.slots.len()
    }
    pub fn max_stack_size(&self) -> i32 {
        self.max_stack_size
    }
    pub fn set_max_stack_size(&mut self, size: i32) -> InventoryResult<()> {
        if size < 0 {
            return Err(InventoryError::InvalidSize);
        }
        self.max_stack_size = size;
        Ok(())
    }
    pub fn viewers(&self) -> &BTreeSet<Key> {
        &self.viewers
    }
    pub fn add_viewer(&mut self, viewer: Key) {
        self.viewers.insert(viewer);
    }
    pub fn remove_viewer(&mut self, viewer: &Key) {
        self.viewers.remove(viewer);
    }
    pub fn close(&mut self) -> usize {
        std::mem::take(&mut self.viewers).len()
    }
    pub fn item(&self, index: usize) -> Option<&ItemStack> {
        self.slots.get(index)?.as_ref()
    }
    pub fn set_item(&mut self, index: usize, item: Option<ItemStack>) -> InventoryResult<()> {
        let slot = self
            .slots
            .get_mut(index)
            .ok_or_else(|| InventoryError::InvalidSlot(i32::try_from(index).unwrap_or(i32::MAX)))?;
        *slot = item.filter(|stack| !stack.is_empty());
        Ok(())
    }
    pub fn contents(&self) -> &[Option<ItemStack>] {
        &self.slots
    }
    pub fn storage_contents(&self) -> &[Option<ItemStack>] {
        &self.slots[..self.storage_size]
    }
    pub fn set_contents(&mut self, items: Vec<Option<ItemStack>>) -> InventoryResult<()> {
        Self::replace(&mut self.slots, items)
    }
    pub fn set_storage_contents(&mut self, items: Vec<Option<ItemStack>>) -> InventoryResult<()> {
        Self::replace(&mut self.slots[..self.storage_size], items)
    }
    fn replace(
        slots: &mut [Option<ItemStack>],
        items: Vec<Option<ItemStack>>,
    ) -> InventoryResult<()> {
        if items.len() > slots.len() {
            return Err(InventoryError::InvalidSize);
        }
        for (slot, item) in slots
            .iter_mut()
            .zip(items.into_iter().chain(std::iter::repeat_with(|| None)))
        {
            *slot = item.filter(|stack| !stack.is_empty());
        }
        Ok(())
    }
    pub fn iter(&self) -> std::slice::Iter<'_, Option<ItemStack>> {
        self.slots.iter()
    }
    pub fn iter_from(&self, start: usize) -> Option<std::slice::Iter<'_, Option<ItemStack>>> {
        self.slots.get(start..).map(<[_]>::iter)
    }
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }
    pub fn first_empty(&self) -> Option<usize> {
        self.storage_contents().iter().position(Option::is_none)
    }
    pub fn first(&self, query: InventoryQuery<'_>) -> Option<usize> {
        self.storage_contents()
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|stack| query.matches(stack)))
    }
    pub fn all(&self, query: InventoryQuery<'_>) -> BTreeMap<usize, &ItemStack> {
        self.storage_contents()
            .iter()
            .enumerate()
            .filter_map(|(slot, item)| {
                item.as_ref()
                    .filter(|stack| query.matches(stack))
                    .map(|stack| (slot, stack))
            })
            .collect()
    }
    pub fn contains(&self, query: InventoryQuery<'_>) -> bool {
        self.first(query).is_some()
    }
    pub fn contains_amount(&self, query: InventoryQuery<'_>, amount: i32) -> bool {
        let count: i64 = self
            .storage_contents()
            .iter()
            .flatten()
            .filter(|stack| query.matches(stack))
            .map(|stack| match query {
                InventoryQuery::Material(_) => i64::from(stack.amount()),
                InventoryQuery::Stack(_) => 1,
            })
            .sum();
        count >= i64::from(amount)
    }
    pub fn contains_at_least(&self, item: &ItemStack, amount: i32) -> bool {
        self.storage_contents()
            .iter()
            .flatten()
            .filter(|stack| stack.is_similar(item))
            .map(|stack| i64::from(stack.amount()))
            .sum::<i64>()
            >= i64::from(amount)
    }
    pub fn clear(&mut self) {
        self.slots.fill(None);
    }
    pub fn clear_slot(&mut self, index: usize) -> InventoryResult<()> {
        self.set_item(index, None)
    }
    pub fn remove(&mut self, query: InventoryQuery<'_>) {
        for slot in &mut self.slots[..self.storage_size] {
            if slot.as_ref().is_some_and(|stack| query.matches(stack)) {
                *slot = None;
            }
        }
    }
    pub fn add_items(
        &mut self,
        items: impl IntoIterator<Item = ItemStack>,
    ) -> BTreeMap<usize, ItemStack> {
        let mut leftovers = BTreeMap::new();
        for (index, mut item) in items.into_iter().enumerate() {
            if item.is_empty() {
                continue;
            }
            let limit = self.max_stack_size.min(item.max_stack_size());
            let slots = &mut self.slots[..self.storage_size];
            for stack in slots.iter_mut().flatten() {
                if item.is_empty() {
                    break;
                }
                if !stack.is_similar(&item) {
                    continue;
                }
                let moved = item.amount().min((limit - stack.amount()).max(0));
                stack.set_amount(stack.amount() + moved);
                item.set_amount(item.amount() - moved);
            }
            if limit > 0 {
                for slot in slots.iter_mut().filter(|slot| slot.is_none()) {
                    if item.is_empty() {
                        break;
                    }
                    let moved = item.amount().min(limit);
                    *slot = Some(item.with_quantity(moved));
                    item.set_amount(item.amount() - moved);
                }
            }
            if !item.is_empty() {
                leftovers.insert(index, item);
            }
        }
        leftovers
    }
    pub fn remove_items(
        &mut self,
        items: impl IntoIterator<Item = ItemStack>,
    ) -> BTreeMap<usize, ItemStack> {
        self.remove_matching(items, self.storage_size)
    }
    pub fn remove_items_any_slot(
        &mut self,
        items: impl IntoIterator<Item = ItemStack>,
    ) -> BTreeMap<usize, ItemStack> {
        self.remove_matching(items, self.size())
    }
    fn remove_matching(
        &mut self,
        items: impl IntoIterator<Item = ItemStack>,
        slots: usize,
    ) -> BTreeMap<usize, ItemStack> {
        let mut leftovers = BTreeMap::new();
        for (index, mut item) in items.into_iter().enumerate() {
            for slot in &mut self.slots[..slots] {
                if item.is_empty() {
                    break;
                }
                if let Some(stack) = slot.as_mut().filter(|stack| stack.is_similar(&item)) {
                    let moved = stack.amount().min(item.amount());
                    stack.set_amount(stack.amount() - moved);
                    item.set_amount(item.amount() - moved);
                    if stack.is_empty() {
                        *slot = None;
                    }
                }
            }
            if !item.is_empty() {
                leftovers.insert(index, item);
            }
        }
        leftovers
    }
}

impl<'a> IntoIterator for &'a Inventory {
    type Item = &'a Option<ItemStack>;
    type IntoIter = std::slice::Iter<'a, Option<ItemStack>>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[derive(Clone, Copy, Debug)]
pub enum InventoryQuery<'a> {
    Material(&'a Material),
    Stack(&'a ItemStack),
}
impl InventoryQuery<'_> {
    fn matches(self, candidate: &ItemStack) -> bool {
        match self {
            Self::Material(material) => &candidate.material() == material,
            Self::Stack(stack) => candidate == stack,
        }
    }
}

macro_rules! typed_inventory {
    ($name:ident, $($kind:ident)|+, {$($get:ident, $set:ident = $slot:literal;)*}) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name(Inventory);
        impl AsRef<Inventory> for $name { fn as_ref(&self) -> &Inventory { &self.0 } }
        impl AsMut<Inventory> for $name { fn as_mut(&mut self) -> &mut Inventory { &mut self.0 } }
        impl TryFrom<Inventory> for $name {
            type Error = InventoryError;
            fn try_from(inventory: Inventory) -> InventoryResult<Self> {
                if matches!(inventory.kind(), $(InventoryType::$kind)|+) { Ok(Self(inventory)) } else { Err(InventoryError::WrongInventoryType) }
            }
        }
        impl $name {
            $(
                pub fn $get(&self) -> Option<&ItemStack> { self.0.item($slot) }
                pub fn $set(&mut self, stack: Option<ItemStack>) -> InventoryResult<()> { self.0.set_item($slot, stack) }
            )*
        }
    };
}

typed_inventory!(BeaconInventory, Beacon, { payment, set_payment = 0; });
typed_inventory!(CartographyInventory, Cartography, { result, set_result = 2; });
typed_inventory!(EnchantingInventory, Enchanting, { item, set_item = 0; secondary, set_secondary = 1; });
typed_inventory!(GrindstoneInventory, Grindstone, { upper, set_upper = 0; lower, set_lower = 1; result, set_result = 2; });
typed_inventory!(LoomInventory, Loom, {});
typed_inventory!(StonecutterInventory, Stonecutter, { input, set_input = 0; result, set_result = 1; });
typed_inventory!(AnvilInventory, Anvil, { first, set_first = 0; second, set_second = 1; result, set_result = 2; });
typed_inventory!(BrewerInventory, Brewing, { ingredient, set_ingredient = 3; fuel, set_fuel = 4; });
typed_inventory!(CrafterInventory, Crafter, { result, set_result = 9; });
typed_inventory!(FurnaceInventory, Furnace | BlastFurnace | Smoker, { smelting, set_smelting = 0; fuel, set_fuel = 1; result, set_result = 2; });
typed_inventory!(LecternInventory, Lectern, { book, set_book = 0; });
typed_inventory!(MerchantInventory, Merchant, { first, set_first = 0; second, set_second = 1; result, set_result = 2; });

#[derive(Clone)]
pub struct CraftingInventory {
    inventory: Inventory,
    pub recipe: Option<Arc<dyn Recipe + Send + Sync>>,
}
impl CraftingInventory {
    pub fn new(kind: InventoryType) -> InventoryResult<Self> {
        if !matches!(kind, InventoryType::Crafting | InventoryType::Workbench) {
            return Err(InventoryError::WrongInventoryType);
        }
        Ok(Self {
            inventory: Inventory::new(kind),
            recipe: None,
        })
    }
    pub fn result(&self) -> Option<&ItemStack> {
        self.inventory.item(0)
    }
    pub fn set_result(&mut self, result: Option<ItemStack>) -> InventoryResult<()> {
        self.inventory.set_item(0, result)
    }
    pub fn matrix(&self) -> &[Option<ItemStack>] {
        &self.inventory.slots[1..]
    }
    pub fn set_matrix(&mut self, contents: Vec<Option<ItemStack>>) -> InventoryResult<()> {
        Inventory::replace(&mut self.inventory.slots[1..], contents)
    }
}
impl AsRef<Inventory> for CraftingInventory {
    fn as_ref(&self) -> &Inventory {
        &self.inventory
    }
}
impl AsMut<Inventory> for CraftingInventory {
    fn as_mut(&mut self) -> &mut Inventory {
        &mut self.inventory
    }
}

typed_inventory!(SmithingSlots, Smithing | SmithingNew, {
    template, set_template = 0; equipment, set_equipment = 1; mineral, set_mineral = 2; result, set_result = 3;
});
#[derive(Clone)]
pub struct SmithingInventory {
    pub slots: SmithingSlots,
    pub recipe: Option<Arc<dyn Recipe + Send + Sync>>,
}
impl SmithingInventory {
    pub fn new(kind: InventoryType) -> InventoryResult<Self> {
        Ok(Self {
            slots: Inventory::new(kind).try_into()?,
            recipe: None,
        })
    }
}
impl AsRef<Inventory> for SmithingInventory {
    fn as_ref(&self) -> &Inventory {
        self.slots.as_ref()
    }
}
impl AsMut<Inventory> for SmithingInventory {
    fn as_mut(&mut self) -> &mut Inventory {
        self.slots.as_mut()
    }
}

pub trait MountInventory: AsRef<Inventory> + AsMut<Inventory> {}
pub trait SaddledMountInventory: MountInventory {
    fn saddle(&self) -> Option<&ItemStack>;
    fn set_saddle(&mut self, item: Option<ItemStack>) -> InventoryResult<()>;
}
pub trait ArmoredMountInventory: MountInventory {
    fn armor(&self) -> Option<&ItemStack>;
    fn set_armor(&mut self, item: Option<ItemStack>) -> InventoryResult<()>;
}
pub trait ArmoredSaddledMountInventory: ArmoredMountInventory + SaddledMountInventory {}
pub trait AbstractHorseInventory: SaddledMountInventory {}
pub trait SaddledHorseInventory: AbstractHorseInventory {}
pub trait ArmoredHorseInventory: AbstractHorseInventory + ArmoredSaddledMountInventory {}
pub trait HorseInventory: ArmoredHorseInventory {}
pub trait LlamaInventory: SaddledHorseInventory {
    fn decor(&self) -> Option<&ItemStack>;
    fn set_decor(&mut self, item: Option<ItemStack>) -> InventoryResult<()>;
}

pub struct Horse(pub Inventory);
impl AsRef<Inventory> for Horse {
    fn as_ref(&self) -> &Inventory {
        &self.0
    }
}
impl AsMut<Inventory> for Horse {
    fn as_mut(&mut self) -> &mut Inventory {
        &mut self.0
    }
}
impl MountInventory for Horse {}
impl SaddledMountInventory for Horse {
    fn saddle(&self) -> Option<&ItemStack> {
        self.0.item(0)
    }
    fn set_saddle(&mut self, item: Option<ItemStack>) -> InventoryResult<()> {
        self.0.set_item(0, item)
    }
}
impl ArmoredMountInventory for Horse {
    fn armor(&self) -> Option<&ItemStack> {
        self.0.item(1)
    }
    fn set_armor(&mut self, item: Option<ItemStack>) -> InventoryResult<()> {
        self.0.set_item(1, item)
    }
}
impl ArmoredSaddledMountInventory for Horse {}
impl AbstractHorseInventory for Horse {}
impl SaddledHorseInventory for Horse {}
impl ArmoredHorseInventory for Horse {}
impl HorseInventory for Horse {}

pub struct Llama(pub Inventory);
impl AsRef<Inventory> for Llama {
    fn as_ref(&self) -> &Inventory {
        &self.0
    }
}
impl AsMut<Inventory> for Llama {
    fn as_mut(&mut self) -> &mut Inventory {
        &mut self.0
    }
}
impl MountInventory for Llama {}
impl SaddledMountInventory for Llama {
    fn saddle(&self) -> Option<&ItemStack> {
        self.0.item(0)
    }
    fn set_saddle(&mut self, item: Option<ItemStack>) -> InventoryResult<()> {
        self.0.set_item(0, item)
    }
}
impl AbstractHorseInventory for Llama {}
impl SaddledHorseInventory for Llama {}
impl LlamaInventory for Llama {
    fn decor(&self) -> Option<&ItemStack> {
        self.0.item(1)
    }
    fn set_decor(&mut self, item: Option<ItemStack>) -> InventoryResult<()> {
        self.0.set_item(1, item)
    }
}
