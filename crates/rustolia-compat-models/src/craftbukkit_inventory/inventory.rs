use super::{CraftItemStack, InventoryError, InventoryResult, Material};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

macro_rules! inventory_types {
    ($($kind:ident => ($size:literal, $title:literal, $menu:expr, $creatable:literal)),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum InventoryType { $($kind),+ }

        impl InventoryType {
            pub const ALL: &'static [Self] = &[$(Self::$kind),+];

            pub const fn default_size(self) -> usize {
                match self { $(Self::$kind => $size),+ }
            }

            pub const fn default_title(self) -> &'static str {
                match self { $(Self::$kind => $title),+ }
            }

            pub const fn menu_type(self) -> Option<&'static str> {
                match self { $(Self::$kind => $menu),+ }
            }

            pub const fn is_creatable(self) -> bool {
                match self { $(Self::$kind => $creatable),+ }
            }
        }
    }
}

inventory_types! {
    Chest => (27, "Chest", Some("generic_9x3"), true),
    Dispenser => (9, "Dispenser", Some("generic_3x3"), true),
    Dropper => (9, "Dropper", Some("generic_3x3"), true),
    Furnace => (3, "Furnace", Some("furnace"), true),
    Workbench => (10, "Crafting", Some("crafting"), true),
    Crafting => (5, "Crafting", None, false),
    Enchanting => (2, "Enchanting", Some("enchantment"), true),
    Brewing => (5, "Brewing", Some("brewing_stand"), true),
    Player => (43, "Player", Some("generic_9x4"), true),
    Creative => (9, "Creative", None, false),
    Merchant => (3, "Villager", Some("merchant"), false),
    EnderChest => (27, "Ender Chest", Some("generic_9x3"), true),
    Anvil => (3, "Repairing", Some("anvil"), true),
    Smithing => (4, "Upgrade Gear", Some("smithing"), true),
    Beacon => (1, "container.beacon", Some("beacon"), true),
    Hopper => (5, "Item Hopper", Some("hopper"), true),
    ShulkerBox => (27, "Shulker Box", Some("shulker_box"), true),
    Barrel => (27, "Barrel", Some("generic_9x3"), true),
    BlastFurnace => (3, "Blast Furnace", Some("blast_furnace"), true),
    Lectern => (1, "Lectern", Some("lectern"), true),
    Smoker => (3, "Smoker", Some("smoker"), true),
    Loom => (4, "Loom", Some("loom"), true),
    Cartography => (3, "Cartography Table", Some("cartography_table"), true),
    Grindstone => (3, "Repair & Disenchant", Some("grindstone"), true),
    Stonecutter => (2, "Stonecutter", Some("stonecutter"), true),
    Composter => (1, "Composter", None, false),
    ChiseledBookshelf => (6, "Chiseled Bookshelf", None, false),
    Shelf => (3, "Shelf", None, false),
    Jukebox => (1, "Jukebox", None, false),
    DecoratedPot => (1, "Decorated Pot", None, false),
    Crafter => (9, "Crafter", Some("crafter_3x3"), true),
    SmithingNew => (4, "Upgrade Gear", Some("smithing"), true),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CraftInventory(u64);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Location {
    pub world: u64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InventoryHolder {
    Block(CraftBlockInventoryHolder),
    Entity(u64),
    DoubleChest(CraftInventory, CraftInventory),
    Custom(u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CraftBlockInventoryHolder {
    pub location: Location,
    pub inventory: CraftInventory,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum InventoryStorage {
    Owned,
    Joined(CraftInventory, CraftInventory),
    Mount(CraftInventory, CraftInventory, CraftInventory),
}

struct InventoryData {
    kind: InventoryType,
    slots: Vec<CraftItemStack>,
    size: usize,
    storage: InventoryStorage,
    title: String,
    holder: Option<InventoryHolder>,
    max_stack_size: u32,
    selected: usize,
    viewers: BTreeMap<u64, usize>,
}

#[derive(Default)]
pub struct InventoryStore {
    inventories: BTreeMap<CraftInventory, InventoryData>,
    pub(super) views: super::ViewStore,
    pub(super) merchants: super::MerchantStore,
}

pub(super) fn next_handle() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl InventoryStore {
    pub fn create(&mut self, kind: InventoryType) -> CraftInventory {
        let size = match kind {
            InventoryType::Crafter => 10,
            _ => kind.default_size(),
        };
        self.create_owned(kind, size, None, None)
    }

    pub(super) fn create_result_slot(&mut self, kind: InventoryType) -> CraftInventory {
        self.create_owned(kind, 1, None, None)
    }

    pub fn create_chest(
        &mut self,
        size: usize,
        title: Option<String>,
    ) -> InventoryResult<CraftInventory> {
        if size > 54 || !size.is_multiple_of(9) {
            return Err(InventoryError::InvalidSize(size));
        }
        Ok(self.create_owned(InventoryType::Chest, size, title, None))
    }

    pub fn create_custom(
        &mut self,
        kind: InventoryType,
        title: Option<String>,
        holder: Option<InventoryHolder>,
    ) -> InventoryResult<CraftInventoryCustom> {
        if !kind.is_creatable() {
            return Err(InventoryError::NotCreatable);
        }
        let size = kind.default_size();
        Ok(CraftInventoryCustom(
            self.create_owned(kind, size, title, holder),
        ))
    }

    pub fn create_block(
        &mut self,
        kind: InventoryType,
        location: Location,
    ) -> InventoryResult<CraftBlockInventoryHolder> {
        let inventory = if let Some(&handle) = self.views.blocks.get(&location) {
            if handle.kind(self)? != kind {
                return Err(InventoryError::WrongInventoryType);
            }
            handle
        } else {
            self.create_owned(kind, kind.default_size(), None, None)
        };
        let holder = CraftBlockInventoryHolder {
            location,
            inventory,
        };
        self.data_mut(inventory)?.holder = Some(InventoryHolder::Block(holder));
        self.views.blocks.insert(location, inventory);
        Ok(holder)
    }

    pub fn create_double_chest(
        &mut self,
        left: CraftInventory,
        right: CraftInventory,
    ) -> InventoryResult<CraftInventoryDoubleChest> {
        if left == right
            || left.kind(self)? != InventoryType::Chest
            || right.kind(self)? != InventoryType::Chest
            || left.size(self)? != 27
            || right.size(self)? != 27
        {
            return Err(InventoryError::WrongInventoryType);
        }
        let handle = self.allocate(
            InventoryType::Chest,
            54,
            InventoryStorage::Joined(left, right),
            None,
            Some(InventoryHolder::DoubleChest(left, right)),
        );
        Ok(CraftInventoryDoubleChest {
            handle,
            left,
            right,
        })
    }

    fn create_owned(
        &mut self,
        kind: InventoryType,
        size: usize,
        title: Option<String>,
        holder: Option<InventoryHolder>,
    ) -> CraftInventory {
        self.allocate(kind, size, InventoryStorage::Owned, title, holder)
    }

    fn allocate(
        &mut self,
        kind: InventoryType,
        size: usize,
        storage: InventoryStorage,
        title: Option<String>,
        holder: Option<InventoryHolder>,
    ) -> CraftInventory {
        let handle = CraftInventory(next_handle());
        self.inventories.insert(
            handle,
            InventoryData {
                kind,
                size,
                slots: if storage == InventoryStorage::Owned {
                    vec![CraftItemStack::default(); size]
                } else {
                    Vec::new()
                },
                storage,
                title: title.unwrap_or_else(|| kind.default_title().into()),
                holder,
                max_stack_size: 64,
                selected: 0,
                viewers: BTreeMap::new(),
            },
        );
        handle
    }

    pub fn remove(&mut self, inventory: CraftInventory) -> InventoryResult<()> {
        self.data(inventory)?;
        let mut removed = vec![inventory];
        while let Some(handle) = removed.pop() {
            self.inventories.remove(&handle);
            for (top, bottom, player, merchant) in self.views.invalidate(handle) {
                self.change_viewer(top, player, false);
                self.change_viewer(bottom, player, false);
                if let Some(merchant) = merchant {
                    let _ = merchant.end_trade(self, player);
                }
            }
            removed.extend(
                self.inventories
                    .iter()
                    .filter_map(|(&key, data)| match data.storage {
                        InventoryStorage::Joined(left, right)
                            if [left, right].contains(&handle) =>
                        {
                            Some(key)
                        }
                        InventoryStorage::Mount(main, armor, saddle)
                            if [main, armor, saddle].contains(&handle) =>
                        {
                            Some(key)
                        }
                        _ => None,
                    }),
            );
        }
        Ok(())
    }

    fn data(&self, handle: CraftInventory) -> InventoryResult<&InventoryData> {
        self.inventories
            .get(&handle)
            .ok_or(InventoryError::MissingInventory)
    }

    fn data_mut(&mut self, handle: CraftInventory) -> InventoryResult<&mut InventoryData> {
        self.inventories
            .get_mut(&handle)
            .ok_or(InventoryError::MissingInventory)
    }

    fn resolve(
        &self,
        mut handle: CraftInventory,
        mut slot: usize,
    ) -> InventoryResult<(CraftInventory, usize)> {
        loop {
            let data = self.data(handle)?;
            if slot >= data.size {
                return Err(InventoryError::InvalidSlot(slot as i32));
            }
            match data.storage {
                InventoryStorage::Owned => return Ok((handle, slot)),
                InventoryStorage::Joined(left, right) => {
                    let size = self.data(left)?.size;
                    if slot < size {
                        handle = left;
                    } else {
                        handle = right;
                        slot -= size;
                    }
                }
                InventoryStorage::Mount(main, armor, saddle) => match slot {
                    0 => handle = saddle,
                    1 => {
                        handle = armor;
                        slot = 0;
                    }
                    _ => {
                        handle = main;
                        slot -= 2;
                    }
                },
            }
        }
    }

    pub(super) fn change_viewer(&mut self, handle: CraftInventory, viewer: u64, open: bool) {
        if let Ok(data) = self.data_mut(handle) {
            if open {
                *data.viewers.entry(viewer).or_default() += 1;
            } else if let Some(count) = data.viewers.get_mut(&viewer) {
                *count -= 1;
                if *count == 0 {
                    data.viewers.remove(&viewer);
                }
            }
        }
    }
}

impl CraftInventory {
    pub fn kind(self, store: &InventoryStore) -> InventoryResult<InventoryType> {
        Ok(store.data(self)?.kind)
    }

    pub fn size(self, store: &InventoryStore) -> InventoryResult<usize> {
        Ok(store.data(self)?.size)
    }

    pub fn title(self, store: &InventoryStore) -> InventoryResult<&str> {
        Ok(&store.data(self)?.title)
    }

    pub fn holder(self, store: &InventoryStore) -> InventoryResult<Option<InventoryHolder>> {
        Ok(store.data(self)?.holder)
    }

    pub fn viewers(
        self,
        store: &InventoryStore,
    ) -> InventoryResult<impl Iterator<Item = u64> + '_> {
        Ok(store.data(self)?.viewers.keys().copied())
    }

    pub fn get_item(
        self,
        store: &InventoryStore,
        slot: usize,
    ) -> InventoryResult<Option<CraftItemStack>> {
        let (handle, index) = store.resolve(self, slot)?;
        let stack = &store.data(handle)?.slots[index];
        Ok((!stack.is_empty()).then(|| stack.clone()))
    }

    pub fn set_item(
        self,
        store: &mut InventoryStore,
        slot: usize,
        item: Option<CraftItemStack>,
    ) -> InventoryResult<()> {
        let (handle, index) = store.resolve(self, slot)?;
        store.data_mut(handle)?.slots[index] = item.unwrap_or_default();
        Ok(())
    }

    pub fn contents(self, store: &InventoryStore) -> InventoryResult<Vec<Option<CraftItemStack>>> {
        (0..self.size(store)?)
            .map(|slot| self.get_item(store, slot))
            .collect()
    }

    fn storage_size(self, store: &InventoryStore) -> InventoryResult<usize> {
        let data = store.data(self)?;
        Ok(if data.kind == InventoryType::Player {
            36
        } else {
            data.size
        })
    }

    pub fn storage_contents(
        self,
        store: &InventoryStore,
    ) -> InventoryResult<Vec<Option<CraftItemStack>>> {
        (0..self.storage_size(store)?)
            .map(|slot| self.get_item(store, slot))
            .collect()
    }

    fn write_contents(
        self,
        store: &mut InventoryStore,
        start: usize,
        size: usize,
        items: Vec<Option<CraftItemStack>>,
    ) -> InventoryResult<()> {
        if items.len() > size {
            return Err(InventoryError::InvalidSize(items.len()));
        }
        let targets = (start..start + size)
            .map(|slot| store.resolve(self, slot))
            .collect::<InventoryResult<Vec<_>>>()?;
        for ((handle, index), stack) in targets
            .into_iter()
            .zip(items.into_iter().chain(std::iter::repeat(None)))
        {
            store.data_mut(handle)?.slots[index] = stack.unwrap_or_default();
        }
        Ok(())
    }

    pub fn set_contents(
        self,
        store: &mut InventoryStore,
        items: Vec<Option<CraftItemStack>>,
    ) -> InventoryResult<()> {
        self.write_contents(store, 0, self.size(store)?, items)
    }

    pub fn set_storage_contents(
        self,
        store: &mut InventoryStore,
        items: Vec<Option<CraftItemStack>>,
    ) -> InventoryResult<()> {
        self.write_contents(store, 0, self.storage_size(store)?, items)
    }

    pub fn clear(self, store: &mut InventoryStore) -> InventoryResult<()> {
        self.set_contents(store, Vec::new())
    }

    pub fn is_empty(self, store: &InventoryStore) -> InventoryResult<bool> {
        Ok(self.contents(store)?.iter().all(Option::is_none))
    }

    pub fn first_empty(self, store: &InventoryStore) -> InventoryResult<Option<usize>> {
        Ok(self
            .storage_contents(store)?
            .iter()
            .position(Option::is_none))
    }

    pub fn all_matching(
        self,
        store: &InventoryStore,
        predicate: impl Fn(&CraftItemStack) -> bool,
    ) -> InventoryResult<BTreeMap<usize, CraftItemStack>> {
        Ok(self
            .storage_contents(store)?
            .into_iter()
            .enumerate()
            .filter_map(|(slot, stack)| stack.filter(&predicate).map(|stack| (slot, stack)))
            .collect())
    }

    pub fn count_material(
        self,
        store: &InventoryStore,
        material: &Material,
    ) -> InventoryResult<u64> {
        Ok(self
            .all_matching(store, |stack| stack.material() == material)?
            .values()
            .map(|stack| u64::from(stack.amount()))
            .sum())
    }

    pub fn contains_at_least(
        self,
        store: &InventoryStore,
        item: &CraftItemStack,
        amount: u64,
    ) -> InventoryResult<bool> {
        let matching = self.all_matching(store, |stack| stack.is_similar(item))?;
        Ok(matching
            .values()
            .map(|stack| u64::from(stack.amount()))
            .sum::<u64>()
            >= amount)
    }

    pub fn max_stack_size(self, store: &InventoryStore) -> InventoryResult<u32> {
        Ok(store.data(self)?.max_stack_size)
    }

    pub fn set_max_stack_size(self, store: &mut InventoryStore, size: u32) -> InventoryResult<()> {
        if size > i32::MAX as u32 {
            return Err(InventoryError::InvalidSize(size as usize));
        }
        store.data_mut(self)?.max_stack_size = size;
        Ok(())
    }

    pub fn add_items(
        self,
        store: &mut InventoryStore,
        items: &[CraftItemStack],
    ) -> InventoryResult<BTreeMap<usize, CraftItemStack>> {
        let size = self.storage_size(store)?;
        let limit = self.max_stack_size(store)?;
        let mut leftovers = BTreeMap::new();
        for (index, item) in items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.is_empty())
        {
            let mut remaining = item.amount();
            for slot in 0..size {
                if remaining == 0 {
                    break;
                }
                if let Some(stack) = self
                    .get_item(store, slot)?
                    .filter(|stack| stack.is_similar(item))
                {
                    let count = remaining.min(
                        stack
                            .max_stack_size()
                            .min(limit)
                            .saturating_sub(stack.amount()),
                    );
                    if count != 0 {
                        self.set_item(
                            store,
                            slot,
                            Some(stack.with_amount(stack.amount() + count)),
                        )?;
                        remaining -= count;
                    }
                }
            }
            for slot in 0..size {
                if remaining == 0 || limit == 0 {
                    break;
                }
                if self.get_item(store, slot)?.is_none() {
                    let count = remaining.min(limit).min(item.max_stack_size());
                    self.set_item(store, slot, Some(item.with_amount(count)))?;
                    remaining -= count;
                }
            }
            if remaining != 0 {
                leftovers.insert(index, item.with_amount(remaining));
            }
        }
        Ok(leftovers)
    }

    pub fn remove_items(
        self,
        store: &mut InventoryStore,
        items: &[CraftItemStack],
        any_slot: bool,
    ) -> InventoryResult<BTreeMap<usize, CraftItemStack>> {
        let size = if any_slot {
            self.size(store)?
        } else {
            self.storage_size(store)?
        };
        let mut leftovers = BTreeMap::new();
        for (index, item) in items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.is_empty())
        {
            let mut remaining = item.amount();
            for slot in 0..size {
                if remaining == 0 {
                    break;
                }
                if let Some(stack) = self
                    .get_item(store, slot)?
                    .filter(|stack| stack.is_similar(item))
                {
                    let count = remaining.min(stack.amount());
                    self.set_item(store, slot, Some(stack.with_amount(stack.amount() - count)))?;
                    remaining -= count;
                }
            }
            if remaining != 0 {
                leftovers.insert(index, item.with_amount(remaining));
            }
        }
        Ok(leftovers)
    }

    pub fn iter(self, store: &InventoryStore, start: i32) -> InventoryResult<InventoryIterator> {
        let size = self.size(store)? as i32;
        let cursor = if start < 0 { size + 1 + start } else { start };
        if !(0..=size).contains(&cursor) {
            return Err(InventoryError::InvalidSlot(start));
        }
        Ok(InventoryIterator {
            handle: self,
            cursor: cursor as usize,
            last_slot: None,
        })
    }

    pub fn remove_matching(
        self,
        store: &mut InventoryStore,
        predicate: impl Fn(&CraftItemStack) -> bool,
    ) -> InventoryResult<()> {
        for slot in self.all_matching(store, predicate)?.into_keys() {
            self.set_item(store, slot, None)?;
        }
        Ok(())
    }
}

/// A bidirectional cursor over live slots. Each operation uses the inventory owner.
pub struct InventoryIterator {
    handle: CraftInventory,
    cursor: usize,
    last_slot: Option<usize>,
}

impl InventoryIterator {
    pub fn next_index(&self) -> usize {
        self.cursor
    }

    pub fn previous(
        &mut self,
        store: &InventoryStore,
    ) -> InventoryResult<Option<Option<CraftItemStack>>> {
        let Some(previous) = self.cursor.checked_sub(1) else {
            return Ok(None);
        };
        let item = self.handle.get_item(store, previous)?;
        self.cursor = previous;
        self.last_slot = Some(previous);
        Ok(Some(item))
    }

    pub fn next(
        &mut self,
        store: &InventoryStore,
    ) -> InventoryResult<Option<Option<CraftItemStack>>> {
        if self.cursor >= self.handle.size(store)? {
            return Ok(None);
        }
        let item = self.handle.get_item(store, self.cursor)?;
        self.last_slot = Some(self.cursor);
        self.cursor += 1;
        Ok(Some(item))
    }

    pub fn set(
        &self,
        store: &mut InventoryStore,
        item: Option<CraftItemStack>,
    ) -> InventoryResult<()> {
        let slot = self.last_slot.ok_or(InventoryError::InvalidSlot(-1))?;
        self.handle.set_item(store, slot, item)
    }
}

pub type ItemTypeIterator = std::vec::IntoIter<super::CraftItemType>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CraftInventoryCustom(pub CraftInventory);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CraftInventoryDoubleChest {
    pub handle: CraftInventory,
    pub left: CraftInventory,
    pub right: CraftInventory,
}

macro_rules! typed_inventory {
    ($name:ident: $($kind:ident)|+; $($get:ident / $set:ident => $slot:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub struct $name(pub(super) CraftInventory);
        impl $name {
            pub fn from_handle(store: &InventoryStore, handle: CraftInventory) -> InventoryResult<Self> {
                if matches!(handle.kind(store)?, $(InventoryType::$kind)|+) {
                    Ok(Self(handle))
                } else {
                    Err(InventoryError::WrongInventoryType)
                }
            }

            pub fn handle(self) -> CraftInventory { self.0 }

            $(
                pub fn $get(self, store: &InventoryStore) -> InventoryResult<Option<CraftItemStack>> {
                    self.0.get_item(store, $slot)
                }
                pub fn $set(self, store: &mut InventoryStore, stack: Option<CraftItemStack>) -> InventoryResult<()> {
                    self.0.set_item(store, $slot, stack)
                }
            )*
        }
    };
}

typed_inventory!(CraftInventoryPlayer: Player; offhand / set_offhand => 40);
typed_inventory!(CraftInventoryCrafting: Crafting | Workbench; result / set_result => 0);
typed_inventory!(CraftInventoryFurnace: Furnace | BlastFurnace | Smoker; smelting / set_smelting => 0, fuel / set_fuel => 1, result / set_result => 2);
typed_inventory!(CraftInventoryAnvil: Anvil; first / set_first => 0, second / set_second => 1, result / set_result => 2);
typed_inventory!(CraftInventoryBeacon: Beacon; payment / set_payment => 0);
typed_inventory!(CraftInventoryBrewer: Brewing; ingredient / set_ingredient => 3, fuel / set_fuel => 4);
typed_inventory!(CraftInventoryEnchanting: Enchanting; item / set_item => 0, secondary / set_secondary => 1);
typed_inventory!(CraftInventoryMerchant: Merchant; first / set_first => 0, second / set_second => 1, result / set_result => 2);
typed_inventory!(CraftInventorySmithing: Smithing | SmithingNew; template / set_template => 0, base / set_base => 1, addition / set_addition => 2, result / set_result => 3);
typed_inventory!(CraftInventoryStonecutter: Stonecutter; input / set_input => 0, result / set_result => 1);
typed_inventory!(CraftInventoryCrafter: Crafter; result / set_result => 9);
typed_inventory!(CraftInventoryCartography: Cartography; result / set_result => 2);
typed_inventory!(CraftInventoryGrindstone: Grindstone; result / set_result => 2);
typed_inventory!(CraftInventoryLoom: Loom; result / set_result => 3);
typed_inventory!(CraftInventoryLectern: Lectern; book / set_book => 0);
typed_inventory!(CraftInventoryChiseledBookshelf: ChiseledBookshelf;);
typed_inventory!(CraftInventoryShelf: Shelf;);
typed_inventory!(CraftInventoryDecoratedPot: DecoratedPot; item / set_item => 0);
typed_inventory!(CraftInventoryJukebox: Jukebox; record / set_record => 0);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CraftInventorySaddledMount(CraftInventory);
pub type CraftInventorySaddledHorse = CraftInventorySaddledMount;
pub type CraftInventoryHorse = CraftInventorySaddledHorse;
pub type CraftInventoryLlama = CraftInventorySaddledMount;

impl InventoryStore {
    pub fn create_mount(
        &mut self,
        cargo_slots: usize,
        owner: u64,
    ) -> InventoryResult<CraftInventorySaddledMount> {
        if cargo_slots > 15 {
            return Err(InventoryError::InvalidSize(cargo_slots));
        }
        let holder = Some(InventoryHolder::Entity(owner));
        let main = self.create_owned(InventoryType::Chest, cargo_slots, None, holder);
        let armor = self.create_owned(InventoryType::Chest, 1, None, holder);
        let saddle = self.create_owned(InventoryType::Chest, 1, None, holder);
        Ok(CraftInventorySaddledMount(self.allocate(
            InventoryType::Chest,
            cargo_slots + 2,
            InventoryStorage::Mount(main, armor, saddle),
            None,
            holder,
        )))
    }
}

impl CraftInventorySaddledMount {
    pub fn from_handle(store: &InventoryStore, handle: CraftInventory) -> InventoryResult<Self> {
        if matches!(store.data(handle)?.storage, InventoryStorage::Mount(..)) {
            Ok(Self(handle))
        } else {
            Err(InventoryError::WrongInventoryType)
        }
    }
    pub fn handle(self) -> CraftInventory {
        self.0
    }
    pub fn saddle(self, store: &InventoryStore) -> InventoryResult<Option<CraftItemStack>> {
        self.0.get_item(store, 0)
    }
    pub fn set_saddle(
        self,
        store: &mut InventoryStore,
        item: Option<CraftItemStack>,
    ) -> InventoryResult<()> {
        self.0.set_item(store, 0, item)
    }
    pub fn armor(self, store: &InventoryStore) -> InventoryResult<Option<CraftItemStack>> {
        self.0.get_item(store, 1)
    }
    pub fn set_armor(
        self,
        store: &mut InventoryStore,
        item: Option<CraftItemStack>,
    ) -> InventoryResult<()> {
        self.0.set_item(store, 1, item)
    }
    pub fn decor(self, store: &InventoryStore) -> InventoryResult<Option<CraftItemStack>> {
        self.armor(store)
    }
    pub fn set_decor(
        self,
        store: &mut InventoryStore,
        item: Option<CraftItemStack>,
    ) -> InventoryResult<()> {
        self.set_armor(store, item)
    }
    pub fn parts(
        self,
        store: &InventoryStore,
    ) -> InventoryResult<(CraftInventory, CraftInventory, CraftInventory)> {
        match store.data(self.0)?.storage {
            InventoryStorage::Mount(main, armor, saddle) => Ok((main, armor, saddle)),
            _ => Err(InventoryError::WrongInventoryType),
        }
    }
}

impl CraftInventoryCrafting {
    pub fn matrix(self, store: &InventoryStore) -> InventoryResult<Vec<Option<CraftItemStack>>> {
        (1..self.0.size(store)?)
            .map(|slot| self.0.get_item(store, slot))
            .collect()
    }

    pub fn set_matrix(
        self,
        store: &mut InventoryStore,
        contents: Vec<Option<CraftItemStack>>,
    ) -> InventoryResult<()> {
        self.0
            .write_contents(store, 1, self.0.size(store)? - 1, contents)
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

impl CraftInventoryPlayer {
    pub fn held_slot(self, store: &InventoryStore) -> InventoryResult<usize> {
        Ok(store.data(self.0)?.selected)
    }

    pub fn set_held_slot(self, store: &mut InventoryStore, slot: usize) -> InventoryResult<()> {
        if slot >= 9 {
            return Err(InventoryError::InvalidSlot(slot as i32));
        }
        store.data_mut(self.0)?.selected = slot;
        Ok(())
    }

    fn equipment_index(
        self,
        store: &InventoryStore,
        slot: EquipmentSlot,
    ) -> InventoryResult<usize> {
        Ok(match slot {
            EquipmentSlot::MainHand => self.held_slot(store)?,
            EquipmentSlot::Feet => 36,
            EquipmentSlot::Legs => 37,
            EquipmentSlot::Chest => 38,
            EquipmentSlot::Head => 39,
            EquipmentSlot::OffHand => 40,
            EquipmentSlot::Body => 41,
            EquipmentSlot::Saddle => 42,
        })
    }

    pub fn equipment(
        self,
        store: &InventoryStore,
        slot: EquipmentSlot,
    ) -> InventoryResult<Option<CraftItemStack>> {
        self.0.get_item(store, self.equipment_index(store, slot)?)
    }

    pub fn set_equipment(
        self,
        store: &mut InventoryStore,
        slot: EquipmentSlot,
        item: Option<CraftItemStack>,
    ) -> InventoryResult<()> {
        self.0
            .set_item(store, self.equipment_index(store, slot)?, item)
    }

    pub fn armor_contents(
        self,
        store: &InventoryStore,
    ) -> InventoryResult<Vec<Option<CraftItemStack>>> {
        (36..40).map(|slot| self.0.get_item(store, slot)).collect()
    }

    pub fn set_armor_contents(
        self,
        store: &mut InventoryStore,
        items: Vec<Option<CraftItemStack>>,
    ) -> InventoryResult<()> {
        self.0.write_contents(store, 36, 4, items)
    }

    pub fn extra_contents(
        self,
        store: &InventoryStore,
    ) -> InventoryResult<Vec<Option<CraftItemStack>>> {
        (40..43).map(|slot| self.0.get_item(store, slot)).collect()
    }

    pub fn set_extra_contents(
        self,
        store: &mut InventoryStore,
        items: Vec<Option<CraftItemStack>>,
    ) -> InventoryResult<()> {
        self.0.write_contents(store, 40, 3, items)
    }
}

#[derive(Clone, Debug, Default)]
pub struct CraftEntityEquipment {
    items: BTreeMap<u8, CraftItemStack>,
    drop_chances: BTreeMap<u8, f32>,
}

impl CraftEntityEquipment {
    pub fn item(&self, slot: EquipmentSlot) -> Option<&CraftItemStack> {
        self.items.get(&(slot as u8))
    }

    pub fn set_item(&mut self, slot: EquipmentSlot, item: Option<CraftItemStack>) {
        if let Some(item) = item.filter(|stack| !stack.is_empty()) {
            self.items.insert(slot as u8, item);
        } else {
            self.items.remove(&(slot as u8));
        }
    }

    pub fn drop_chance(&self, slot: EquipmentSlot) -> f32 {
        self.drop_chances
            .get(&(slot as u8))
            .copied()
            .unwrap_or(0.085)
    }

    pub fn set_drop_chance(&mut self, slot: EquipmentSlot, chance: f32) -> InventoryResult<()> {
        if !chance.is_finite() || chance < 0.0 {
            return Err(InventoryError::InvalidComponent);
        }
        self.drop_chances.insert(slot as u8, chance);
        Ok(())
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CraftResultInventory {
    pub inputs: CraftInventory,
    pub result: CraftInventory,
}

impl CraftResultInventory {
    pub fn handle(
        self,
        store: &mut InventoryStore,
        kind: InventoryType,
    ) -> InventoryResult<CraftInventory> {
        let size = self.inputs.size(store)? + self.result.size(store)?;
        Ok(store.allocate(
            kind,
            size,
            InventoryStorage::Joined(self.inputs, self.result),
            None,
            None,
        ))
    }
}
