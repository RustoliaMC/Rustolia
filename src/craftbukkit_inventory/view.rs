use super::{
    CraftInventory, CraftInventoryDoubleChest, CraftItemStack, CraftMerchant, CraftResultInventory,
    CraftStonecuttingRecipe, InventoryError, InventoryResult, InventoryStore, InventoryType,
    Location, next_handle,
};
use std::collections::{BTreeMap, BTreeSet};

pub const OUTSIDE_SLOT: i32 = -999;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotType {
    Result,
    Crafting,
    Armor,
    Container,
    Quickbar,
    Outside,
    Fuel,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotRoute {
    Top(usize),
    Bottom(usize),
    Outside,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SlotWrite {
    Stored,
    Outside(Option<CraftItemStack>),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CraftInventoryView(u64);

pub type CraftAbstractInventoryView = CraftInventoryView;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnchantmentOffer {
    pub enchantment: String,
    pub level: i32,
    pub cost: i32,
}

#[derive(Clone, Debug)]
pub struct AnvilProperties {
    pub rename_text: Option<String>,
    pub repair_item_count_cost: i32,
    pub repair_cost: i32,
    pub maximum_repair_cost: i32,
    pub bypasses_enchantment_level_restriction: bool,
}

impl Default for AnvilProperties {
    fn default() -> Self {
        Self {
            rename_text: None,
            repair_item_count_cost: 0,
            repair_cost: 0,
            maximum_repair_cost: 40,
            bypasses_enchantment_level_restriction: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BeaconProperties {
    pub tier: i32,
    pub primary_effect: Option<String>,
    pub secondary_effect: Option<String>,
}

#[derive(Clone, Debug)]
pub struct BrewingProperties {
    pub fuel_level: i32,
    pub brewing_ticks: i32,
    pub recipe_brew_time: i32,
}

impl Default for BrewingProperties {
    fn default() -> Self {
        Self {
            fuel_level: 0,
            brewing_ticks: 0,
            recipe_brew_time: 400,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CrafterProperties {
    pub powered: bool,
    disabled: [bool; 9],
}

impl CrafterProperties {
    pub fn is_slot_disabled(&self, slot: usize) -> InventoryResult<bool> {
        self.disabled
            .get(slot)
            .copied()
            .ok_or(InventoryError::InvalidSlot(slot as i32))
    }

    pub fn set_slot_disabled(&mut self, slot: usize, disabled: bool) -> InventoryResult<()> {
        *self
            .disabled
            .get_mut(slot)
            .ok_or(InventoryError::InvalidSlot(slot as i32))? = disabled;
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct EnchantmentProperties {
    pub seed: i32,
    pub offers: [Option<EnchantmentOffer>; 3],
}

#[derive(Clone, Debug, Default)]
pub struct FurnaceProperties {
    pub cook_progress: i32,
    pub cook_duration: i32,
    pub burn_progress: i32,
    pub burn_duration: i32,
}

impl FurnaceProperties {
    pub fn cook_time(&self) -> f32 {
        if self.cook_duration == 0 || self.cook_progress == 0 {
            0.0
        } else {
            (self.cook_progress as f32 / self.cook_duration as f32).clamp(0.0, 1.0)
        }
    }

    pub fn burn_time(&self) -> f32 {
        let duration = if self.burn_duration == 0 {
            200
        } else {
            self.burn_duration
        };
        (self.burn_progress as f32 / duration as f32).clamp(0.0, 1.0)
    }

    pub fn is_burning(&self) -> bool {
        self.burn_progress > 0
    }
}

#[derive(Clone, Debug, Default)]
pub struct LecternProperties {
    pub page: i32,
}

#[derive(Clone, Debug)]
pub struct LoomProperties {
    pub selectable_patterns: Vec<String>,
    pub selected_pattern_index: i32,
}

impl Default for LoomProperties {
    fn default() -> Self {
        Self {
            selectable_patterns: Vec::new(),
            selected_pattern_index: -1,
        }
    }
}

#[derive(Clone, Debug)]
pub struct StonecutterProperties {
    pub recipes: Vec<CraftStonecuttingRecipe>,
    pub selected_recipe_index: i32,
}

impl Default for StonecutterProperties {
    fn default() -> Self {
        Self {
            recipes: Vec::new(),
            selected_recipe_index: -1,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MerchantProperties {
    merchant: Option<CraftMerchant>,
    pub selected_recipe_index: Option<usize>,
    pub recipe_revision: u64,
}

#[derive(Clone, Debug)]
enum ViewProperties {
    Standard,
    Anvil(AnvilProperties),
    Beacon(BeaconProperties),
    Brewing(BrewingProperties),
    Crafter(CrafterProperties),
    Enchanting(EnchantmentProperties),
    Furnace(FurnaceProperties),
    Lectern(LecternProperties),
    Loom(LoomProperties),
    Merchant(MerchantProperties),
    Stonecutter(StonecutterProperties),
}

impl ViewProperties {
    fn new(kind: InventoryType) -> Self {
        match kind {
            InventoryType::Anvil => Self::Anvil(AnvilProperties::default()),
            InventoryType::Beacon => Self::Beacon(BeaconProperties::default()),
            InventoryType::Brewing => Self::Brewing(BrewingProperties::default()),
            InventoryType::Crafter => Self::Crafter(CrafterProperties::default()),
            InventoryType::Enchanting => Self::Enchanting(EnchantmentProperties::default()),
            InventoryType::Furnace | InventoryType::Smoker | InventoryType::BlastFurnace => {
                Self::Furnace(FurnaceProperties::default())
            }
            InventoryType::Lectern => Self::Lectern(LecternProperties::default()),
            InventoryType::Loom => Self::Loom(LoomProperties::default()),
            InventoryType::Merchant => Self::Merchant(MerchantProperties::default()),
            InventoryType::Stonecutter => Self::Stonecutter(StonecutterProperties::default()),
            _ => Self::Standard,
        }
    }
}

struct ViewData {
    player: u64,
    top: CraftInventory,
    bottom: CraftInventory,
    original_title: String,
    title: String,
    creative: bool,
    location: Option<Location>,
    check_reachable: bool,
    properties: ViewProperties,
}

#[derive(Default)]
pub(super) struct ViewStore {
    views: BTreeMap<CraftInventoryView, ViewData>,
    active: BTreeMap<u64, CraftInventoryView>,
    cursors: BTreeMap<u64, CraftItemStack>,
    pub(super) blocks: BTreeMap<Location, CraftInventory>,
}

impl ViewStore {
    pub(super) fn invalidate(
        &mut self,
        inventory: CraftInventory,
    ) -> Vec<(CraftInventory, CraftInventory, u64, Option<CraftMerchant>)> {
        self.blocks.retain(|_, handle| *handle != inventory);
        let ids: BTreeSet<_> = self
            .views
            .iter()
            .filter_map(|(&id, data)| {
                (data.top == inventory || data.bottom == inventory).then_some(id)
            })
            .collect();
        let mut active = Vec::new();
        for id in ids {
            if let Some(data) = self.views.remove(&id)
                && self.active.get(&data.player) == Some(&id)
            {
                self.active.remove(&data.player);
                let merchant = match data.properties {
                    ViewProperties::Merchant(properties) => properties.merchant,
                    _ => None,
                };
                active.push((data.top, data.bottom, data.player, merchant));
            }
        }
        active
    }
}

impl CraftInventoryView {
    pub fn new(
        store: &mut InventoryStore,
        player: u64,
        top: CraftInventory,
        bottom: CraftInventory,
        title: Option<String>,
    ) -> InventoryResult<Self> {
        let kind = top.kind(store)?;
        if bottom.kind(store)? != InventoryType::Player
            || top == bottom
            || (kind == InventoryType::Crafter && top.size(store)? != 10)
        {
            return Err(InventoryError::WrongInventoryType);
        }
        let title = title.unwrap_or(top.title(store)?.to_owned());
        let handle = Self(next_handle());
        store.views.views.insert(
            handle,
            ViewData {
                player,
                top,
                bottom,
                original_title: title.clone(),
                title,
                creative: false,
                location: None,
                check_reachable: true,
                properties: ViewProperties::new(kind),
            },
        );
        Ok(handle)
    }

    fn get(self, store: &InventoryStore) -> InventoryResult<&ViewData> {
        store
            .views
            .views
            .get(&self)
            .ok_or(InventoryError::MissingView)
    }

    fn get_mut(self, store: &mut InventoryStore) -> InventoryResult<&mut ViewData> {
        store
            .views
            .views
            .get_mut(&self)
            .ok_or(InventoryError::MissingView)
    }

    pub fn top(self, store: &InventoryStore) -> InventoryResult<CraftInventory> {
        Ok(self.get(store)?.top)
    }
    pub fn bottom(self, store: &InventoryStore) -> InventoryResult<CraftInventory> {
        Ok(self.get(store)?.bottom)
    }
    pub fn player(self, store: &InventoryStore) -> InventoryResult<u64> {
        Ok(self.get(store)?.player)
    }
    pub fn location(self, store: &InventoryStore) -> InventoryResult<Option<Location>> {
        Ok(self.get(store)?.location)
    }

    pub fn kind(self, store: &InventoryStore) -> InventoryResult<InventoryType> {
        let data = self.get(store)?;
        let kind = data.top.kind(store)?;
        Ok(if kind == InventoryType::Crafting && data.creative {
            InventoryType::Creative
        } else {
            kind
        })
    }

    pub fn set_creative(self, store: &mut InventoryStore, enabled: bool) -> InventoryResult<()> {
        self.get_mut(store)?.creative = enabled;
        Ok(())
    }

    pub fn count_slots(self, store: &InventoryStore) -> InventoryResult<usize> {
        Ok(self.top(store)?.size(store)? + self.bottom(store)?.size(store)?)
    }

    pub fn menu_slot_count(self, store: &InventoryStore) -> InventoryResult<usize> {
        let top = self.top(store)?.size(store)?;
        Ok(match self.kind(store)? {
            InventoryType::Crafting | InventoryType::Creative => top + 41,
            InventoryType::Lectern => top,
            _ => top + 36,
        })
    }

    /// Maps the slots used by InventoryView#getInventory and #convertSlot.
    pub fn route_slot(self, store: &InventoryStore, raw: i32) -> InventoryResult<SlotRoute> {
        self.get(store)?;
        if matches!(raw, OUTSIDE_SLOT | -1) {
            return Ok(SlotRoute::Outside);
        }
        if raw < 0 || raw as usize >= self.count_slots(store)? {
            return Err(InventoryError::InvalidSlot(raw));
        }
        let raw = raw as usize;
        let top = self.top(store)?.size(store)?;
        let kind = self.kind(store)?;
        if kind == InventoryType::Crafter {
            return Ok(match raw {
                0..=8 => SlotRoute::Top(raw),
                45 => SlotRoute::Top(9),
                36.. => SlotRoute::Bottom(raw - 36),
                _ => SlotRoute::Bottom(raw),
            });
        }
        if raw < top {
            return Ok(SlotRoute::Top(raw));
        }
        let mut slot = raw - top;
        if matches!(kind, InventoryType::Crafting | InventoryType::Creative) {
            match slot {
                0..=3 => return Ok(SlotRoute::Bottom(39 - slot)),
                40.. => return Ok(SlotRoute::Bottom(slot)),
                _ => slot -= 4,
            }
        }
        Ok(SlotRoute::Bottom(if slot >= 27 {
            slot - 27
        } else {
            slot + 9
        }))
    }

    pub fn slot_type(self, store: &InventoryStore, raw: i32) -> InventoryResult<SlotType> {
        use InventoryType as I;
        use SlotType as S;
        let top = self.top(store)?.size(store)? as i32;
        let kind = self.kind(store)?;
        if raw < 0 {
            return Ok(S::Outside);
        }
        if raw < top {
            return Ok(match (kind, raw) {
                (I::Furnace | I::BlastFurnace | I::Smoker, 2)
                | (I::Workbench | I::Crafting, 0)
                | (I::Anvil | I::Cartography | I::Grindstone | I::Merchant, 2)
                | (I::Stonecutter, 1)
                | (I::Loom | I::Smithing | I::SmithingNew, 3) => S::Result,
                (I::Furnace | I::BlastFurnace | I::Smoker, 1) | (I::Brewing, 3) => S::Fuel,
                (
                    I::Furnace
                    | I::BlastFurnace
                    | I::Smoker
                    | I::Brewing
                    | I::Enchanting
                    | I::Workbench
                    | I::Crafting
                    | I::Beacon
                    | I::Anvil
                    | I::Cartography
                    | I::Grindstone
                    | I::Merchant
                    | I::Stonecutter
                    | I::Loom
                    | I::Smithing
                    | I::SmithingNew,
                    _,
                ) => S::Crafting,
                _ => S::Container,
            });
        }
        Ok(match (kind, raw) {
            (I::Crafting, 0..=8) => S::Armor,
            (I::Crafter, 45) => S::Result,
            (I::Crafting | I::Crafter, 36..) => S::Quickbar,
            (I::Crafting | I::Crafter, _) => S::Container,
            _ if raw >= self.count_slots(store)? as i32 - 14 => S::Quickbar,
            _ => S::Container,
        })
    }

    pub fn get_item(
        self,
        store: &InventoryStore,
        raw: i32,
    ) -> InventoryResult<Option<CraftItemStack>> {
        self.get(store)?;
        if raw < 0 {
            return Ok(None);
        }
        if raw as usize >= self.menu_slot_count(store)? {
            return Err(InventoryError::InvalidSlot(raw));
        }
        match self.route_slot(store, raw)? {
            SlotRoute::Top(slot) => self.top(store)?.get_item(store, slot),
            SlotRoute::Bottom(slot) => self.bottom(store)?.get_item(store, slot),
            SlotRoute::Outside => Ok(None),
        }
    }

    /// The returned outside stack is a drop request for the owning world.
    pub fn set_item(
        self,
        store: &mut InventoryStore,
        raw: i32,
        item: Option<CraftItemStack>,
    ) -> InventoryResult<SlotWrite> {
        self.get(store)?;
        if raw < 0 {
            return Ok(SlotWrite::Outside(item.filter(|item| !item.is_empty())));
        }
        if raw as usize >= self.menu_slot_count(store)? {
            return Err(InventoryError::InvalidSlot(raw));
        }
        match self.route_slot(store, raw)? {
            SlotRoute::Top(slot) => self.top(store)?.set_item(store, slot, item)?,
            SlotRoute::Bottom(slot) => self.bottom(store)?.set_item(store, slot, item)?,
            SlotRoute::Outside => return Ok(SlotWrite::Outside(item)),
        }
        Ok(SlotWrite::Stored)
    }

    pub fn cursor(self, store: &InventoryStore) -> InventoryResult<Option<CraftItemStack>> {
        Ok(store.views.cursors.get(&self.player(store)?).cloned())
    }

    pub fn set_cursor(
        self,
        store: &mut InventoryStore,
        item: Option<CraftItemStack>,
    ) -> InventoryResult<()> {
        let player = self.player(store)?;
        match item.filter(|item| !item.is_empty()) {
            Some(item) => {
                store.views.cursors.insert(player, item);
            }
            None => {
                store.views.cursors.remove(&player);
            }
        }
        Ok(())
    }

    pub fn title(self, store: &InventoryStore) -> InventoryResult<&str> {
        Ok(&self.get(store)?.title)
    }
    pub fn original_title(self, store: &InventoryStore) -> InventoryResult<&str> {
        Ok(&self.get(store)?.original_title)
    }

    pub fn set_title(self, store: &mut InventoryStore, title: String) -> InventoryResult<()> {
        if !self.top(store)?.kind(store)?.is_creatable() {
            return Err(InventoryError::NotCreatable);
        }
        self.get_mut(store)?.title = title;
        Ok(())
    }

    pub fn open(self, store: &mut InventoryStore, reachable: bool) -> InventoryResult<()> {
        let data = self.get(store)?;
        if data.check_reachable && !reachable {
            return Err(InventoryError::NotReachable);
        }
        let (player, top, bottom) = (data.player, data.top, data.bottom);
        let merchant = self.merchant(store)?;
        let previous = store.views.active.get(&player).copied();
        if previous == Some(self) {
            return Ok(());
        }
        if let Some(merchant) = merchant
            && merchant
                .trader(store)?
                .is_some_and(|trader| trader != player)
        {
            return Err(InventoryError::AlreadyTrading);
        }
        if let Some(previous) = previous {
            previous.close(store)?;
        }
        if let Some(merchant) = merchant {
            merchant.begin_trade(store, player)?;
        }
        store.views.active.insert(player, self);
        store.change_viewer(top, player, true);
        store.change_viewer(bottom, player, true);
        Ok(())
    }

    pub fn close(self, store: &mut InventoryStore) -> InventoryResult<bool> {
        let data = self.get(store)?;
        let (player, top, bottom) = (data.player, data.top, data.bottom);
        if store.views.active.get(&player) != Some(&self) {
            return Ok(false);
        }
        if let Some(merchant) = self.merchant(store)? {
            merchant.end_trade(store, player)?;
        }
        store.views.active.remove(&player);
        store.change_viewer(top, player, false);
        store.change_viewer(bottom, player, false);
        Ok(true)
    }

    fn merchant(self, store: &InventoryStore) -> InventoryResult<Option<CraftMerchant>> {
        Ok(match &self.get(store)?.properties {
            ViewProperties::Merchant(properties) => properties.merchant,
            _ => None,
        })
    }
}

macro_rules! specialized_view {
    ($name:ident, $variant:ident, $properties:ident) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub struct $name(CraftInventoryView);
        impl $name {
            pub fn from_view(
                store: &InventoryStore,
                view: CraftInventoryView,
            ) -> InventoryResult<Self> {
                if matches!(view.get(store)?.properties, ViewProperties::$variant(_)) {
                    Ok(Self(view))
                } else {
                    Err(InventoryError::WrongInventoryType)
                }
            }
            pub fn view(self) -> CraftInventoryView {
                self.0
            }
            pub fn properties(self, store: &InventoryStore) -> InventoryResult<&$properties> {
                match &self.0.get(store)?.properties {
                    ViewProperties::$variant(properties) => Ok(properties),
                    _ => Err(InventoryError::WrongInventoryType),
                }
            }
            pub fn properties_mut(
                self,
                store: &mut InventoryStore,
            ) -> InventoryResult<&mut $properties> {
                match &mut self.0.get_mut(store)?.properties {
                    ViewProperties::$variant(properties) => Ok(properties),
                    _ => Err(InventoryError::WrongInventoryType),
                }
            }
        }
    };
}

specialized_view!(CraftAnvilView, Anvil, AnvilProperties);
specialized_view!(CraftBeaconView, Beacon, BeaconProperties);
specialized_view!(CraftBrewingStandView, Brewing, BrewingProperties);
specialized_view!(CraftCrafterView, Crafter, CrafterProperties);
specialized_view!(CraftEnchantmentView, Enchanting, EnchantmentProperties);
specialized_view!(CraftFurnaceView, Furnace, FurnaceProperties);
specialized_view!(CraftLecternView, Lectern, LecternProperties);
specialized_view!(CraftLoomView, Loom, LoomProperties);
specialized_view!(CraftMerchantView, Merchant, MerchantProperties);
specialized_view!(CraftStonecutterView, Stonecutter, StonecutterProperties);

impl CraftMerchantView {
    pub fn merchant(self, store: &InventoryStore) -> InventoryResult<Option<CraftMerchant>> {
        self.0.merchant(store)
    }

    pub fn update_recipes(self, store: &mut InventoryStore) -> InventoryResult<()> {
        let props = self.properties_mut(store)?;
        props.recipe_revision = props.recipe_revision.wrapping_add(1);
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftMenuType {
    pub key: String,
    pub inventory_type: InventoryType,
}

impl CraftMenuType {
    pub fn for_inventory(store: &InventoryStore, top: CraftInventory) -> InventoryResult<Self> {
        let kind = top.kind(store)?;
        let key = match kind {
            InventoryType::Chest | InventoryType::Barrel | InventoryType::EnderChest => {
                match top.size(store)? {
                    size @ (9 | 18 | 27 | 36 | 45 | 54) => format!("generic_9x{}", size / 9),
                    size => return Err(InventoryError::InvalidSize(size)),
                }
            }
            InventoryType::Crafting => "crafting".into(),
            _ => kind.menu_type().ok_or(InventoryError::NotCreatable)?.into(),
        };
        Ok(Self {
            key,
            inventory_type: kind,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CraftContainer {
    pub id: i32,
    pub view: CraftInventoryView,
}

impl CraftContainer {
    pub fn menu_type(self, store: &InventoryStore) -> InventoryResult<CraftMenuType> {
        CraftMenuType::for_inventory(store, self.view.top(store)?)
    }

    pub fn still_valid(self, store: &InventoryStore) -> InventoryResult<bool> {
        self.view.get(store)?;
        Ok(true)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CraftInventoryCreator;

impl CraftInventoryCreator {
    pub fn create(
        self,
        store: &mut InventoryStore,
        kind: InventoryType,
        title: Option<String>,
    ) -> InventoryResult<CraftInventory> {
        if matches!(
            kind,
            InventoryType::Furnace
                | InventoryType::BlastFurnace
                | InventoryType::Smoker
                | InventoryType::Brewing
                | InventoryType::Lectern
                | InventoryType::Dispenser
                | InventoryType::Dropper
                | InventoryType::Hopper
                | InventoryType::Crafter
        ) {
            CraftBlockInventoryConverter.create(store, kind, None, title)
        } else {
            CraftCustomInventoryConverter.create(store, kind, title)
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CraftCustomInventoryConverter;

impl CraftCustomInventoryConverter {
    pub fn create(
        self,
        store: &mut InventoryStore,
        kind: InventoryType,
        title: Option<String>,
    ) -> InventoryResult<CraftInventory> {
        Ok(store.create_custom(kind, title, None)?.0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CraftBlockInventoryConverter;

impl CraftBlockInventoryConverter {
    pub fn create(
        self,
        store: &mut InventoryStore,
        kind: InventoryType,
        location: Option<Location>,
        title: Option<String>,
    ) -> InventoryResult<CraftInventory> {
        if let Some(location) = location {
            Ok(store.create_block(kind, location)?.inventory)
        } else {
            CraftCustomInventoryConverter.create(store, kind, title)
        }
    }
}

#[derive(Clone, Debug)]
pub struct CraftAbstractInventoryViewBuilder {
    kind: InventoryType,
    title: Option<String>,
}

impl CraftAbstractInventoryViewBuilder {
    pub fn new(kind: InventoryType) -> Self {
        Self { kind, title: None }
    }
    pub fn title(mut self, title: Option<String>) -> Self {
        self.title = title;
        self
    }
    pub fn build(
        &self,
        store: &mut InventoryStore,
        player: u64,
        bottom: CraftInventory,
    ) -> InventoryResult<CraftInventoryView> {
        if bottom.kind(store)? != InventoryType::Player {
            return Err(InventoryError::WrongInventoryType);
        }
        let top = if self.kind == InventoryType::Crafter {
            store.create(self.kind)
        } else {
            CraftInventoryCreator.create(store, self.kind, self.title.clone())?
        };
        self.bind(store, player, top, bottom)
    }
    fn bind(
        &self,
        store: &mut InventoryStore,
        player: u64,
        top: CraftInventory,
        bottom: CraftInventory,
    ) -> InventoryResult<CraftInventoryView> {
        let view = CraftInventoryView::new(store, player, top, bottom, self.title.clone())?;
        view.get_mut(store)?.check_reachable = false;
        Ok(view)
    }
}

pub type CraftStandardInventoryViewBuilder = CraftAbstractInventoryViewBuilder;

#[derive(Clone, Debug)]
pub struct CraftAbstractLocationInventoryViewBuilder {
    base: CraftAbstractInventoryViewBuilder,
    location: Option<Location>,
    check_reachable: bool,
}

impl CraftAbstractLocationInventoryViewBuilder {
    pub fn new(kind: InventoryType) -> Self {
        Self {
            base: CraftAbstractInventoryViewBuilder::new(kind),
            location: None,
            check_reachable: false,
        }
    }
    pub fn title(mut self, title: Option<String>) -> Self {
        self.base = self.base.title(title);
        self
    }
    pub fn location(mut self, location: Location) -> Self {
        self.location = Some(location);
        self
    }
    pub fn check_reachable(mut self, enabled: bool) -> Self {
        self.check_reachable = enabled;
        self
    }
    fn bind(
        &self,
        store: &mut InventoryStore,
        player: u64,
        top: CraftInventory,
        bottom: CraftInventory,
    ) -> InventoryResult<CraftInventoryView> {
        let view = self.base.bind(store, player, top, bottom)?;
        let data = view.get_mut(store)?;
        data.location = self.location;
        data.check_reachable = self.check_reachable;
        Ok(view)
    }
    pub fn build(
        &self,
        store: &mut InventoryStore,
        player: u64,
        bottom: CraftInventory,
    ) -> InventoryResult<CraftInventoryView> {
        if bottom.kind(store)? != InventoryType::Player {
            return Err(InventoryError::WrongInventoryType);
        }
        let top = CraftBlockInventoryConverter.create(
            store,
            self.base.kind,
            self.location,
            self.base.title.clone(),
        )?;
        let top = if self.base.kind == InventoryType::Crafter {
            let result = store.create_result_slot(InventoryType::Crafter);
            CraftResultInventory {
                inputs: top,
                result,
            }
            .handle(store, InventoryType::Crafter)?
        } else {
            top
        };
        self.bind(store, player, top, bottom)
    }
}

pub type CraftAccessLocationInventoryViewBuilder = CraftAbstractLocationInventoryViewBuilder;
pub type CraftBlockEntityInventoryViewBuilder = CraftAbstractLocationInventoryViewBuilder;
pub type CraftEnchantmentInventoryViewBuilder = CraftAbstractLocationInventoryViewBuilder;

#[derive(Clone, Debug)]
pub struct CraftDoubleChestInventoryViewBuilder {
    pub settings: CraftAbstractLocationInventoryViewBuilder,
    pub chest: CraftInventoryDoubleChest,
}

impl CraftDoubleChestInventoryViewBuilder {
    pub fn build(
        &self,
        store: &mut InventoryStore,
        player: u64,
        bottom: CraftInventory,
    ) -> InventoryResult<CraftInventoryView> {
        self.settings.bind(store, player, self.chest.handle, bottom)
    }
}

#[derive(Clone, Debug)]
pub struct CraftMerchantInventoryViewBuilder {
    merchant: CraftMerchant,
    title: Option<String>,
    check_reachable: bool,
}

impl CraftMerchantInventoryViewBuilder {
    pub fn new(merchant: CraftMerchant) -> Self {
        Self {
            merchant,
            title: None,
            check_reachable: false,
        }
    }
    pub fn title(mut self, title: Option<String>) -> Self {
        self.title = title;
        self
    }
    pub fn check_reachable(mut self, enabled: bool) -> Self {
        self.check_reachable = enabled;
        self
    }
    pub fn build(
        &self,
        store: &mut InventoryStore,
        player: u64,
        bottom: CraftInventory,
    ) -> InventoryResult<CraftMerchantView> {
        let title = self
            .title
            .clone()
            .unwrap_or(self.merchant.title(store)?.to_owned());
        if bottom.kind(store)? != InventoryType::Player {
            return Err(InventoryError::WrongInventoryType);
        }
        let top = store.create(InventoryType::Merchant);
        let view = CraftInventoryView::new(store, player, top, bottom, Some(title))?;
        view.get_mut(store)?.check_reachable = self.check_reachable;
        let view = CraftMerchantView::from_view(store, view)?;
        view.properties_mut(store)?.merchant = Some(self.merchant);
        Ok(view)
    }
}

pub struct CraftMenus;

impl CraftMenus {
    pub fn builder(kind: InventoryType) -> CraftAbstractInventoryViewBuilder {
        CraftAbstractInventoryViewBuilder::new(kind)
    }
}
