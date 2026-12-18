//! Inventory views, raw-slot routing, and menu builders.
use super::*;
use std::collections::BTreeMap;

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

#[derive(Clone, Debug, PartialEq)]
pub enum SlotWrite {
    Stored,
    Outside(Option<ItemStack>),
}

macro_rules! properties {
    ($($name:ident = $kind:ident, $index:literal;)*) => {
        #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
        pub enum ViewProperty { $($name),* }
        impl ViewProperty {
            pub const fn id(self) -> i32 { match self { $(Self::$name => $index),* } }
            pub const fn inventory_type(self) -> InventoryType { match self { $(Self::$name => InventoryType::$kind),* } }
        }
    };
}

properties! {
    BrewTime = Brewing, 0; FuelTime = Brewing, 1;
    BurnTime = Furnace, 0; TicksForCurrentFuel = Furnace, 1; CookTime = Furnace, 2; TicksForCurrentSmelting = Furnace, 3;
    EnchantButton1 = Enchanting, 0; EnchantButton2 = Enchanting, 1; EnchantButton3 = Enchanting, 2;
    EnchantXpSeed = Enchanting, 3; EnchantId1 = Enchanting, 4; EnchantId2 = Enchanting, 5; EnchantId3 = Enchanting, 6;
    EnchantLevel1 = Enchanting, 7; EnchantLevel2 = Enchanting, 8; EnchantLevel3 = Enchanting, 9;
    Levels = Beacon, 0; PrimaryEffect = Beacon, 1; SecondaryEffect = Beacon, 2;
    RepairCost = Anvil, 0; BookPage = Lectern, 0;
}

#[derive(Clone, Debug, PartialEq)]
pub struct InventoryView<T = Inventory> {
    top: T,
    bottom: Inventory,
    player: Key,
    cursor: Option<ItemStack>,
    original_title: String,
    title: String,
    creative: bool,
    open: bool,
    pub check_reachable: bool,
    properties: BTreeMap<ViewProperty, i32>,
}

impl<T: AsRef<Inventory> + AsMut<Inventory>> InventoryView<T> {
    pub fn new(top: T, bottom: Inventory, player: Key, title: impl Into<String>) -> Self {
        let title = title.into();
        Self {
            top,
            bottom,
            player,
            cursor: None,
            original_title: title.clone(),
            title,
            creative: false,
            open: false,
            check_reachable: false,
            properties: BTreeMap::new(),
        }
    }
    pub fn top(&self) -> &T {
        &self.top
    }
    pub fn top_mut(&mut self) -> &mut T {
        &mut self.top
    }
    pub fn bottom(&self) -> &Inventory {
        &self.bottom
    }
    pub fn bottom_mut(&mut self) -> &mut Inventory {
        &mut self.bottom
    }
    pub fn player(&self) -> &Key {
        &self.player
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn original_title(&self) -> &str {
        &self.original_title
    }
    pub fn set_title(&mut self, title: impl Into<String>) -> InventoryResult<()> {
        if !self.top.as_ref().kind().is_creatable() {
            return Err(InventoryError::WrongInventoryType);
        }
        self.title = title.into();
        Ok(())
    }
    pub fn set_creative(&mut self, creative: bool) {
        self.creative = creative;
    }
    pub fn kind(&self) -> InventoryType {
        let kind = self.top.as_ref().kind();
        if self.creative && kind == InventoryType::Crafting {
            InventoryType::Creative
        } else {
            kind
        }
    }
    pub fn open(&mut self) {
        self.open = true;
        self.top.as_mut().add_viewer(self.player.clone());
        self.bottom.add_viewer(self.player.clone());
    }
    pub fn close(&mut self) {
        self.open = false;
        self.top.as_mut().remove_viewer(&self.player);
        self.bottom.remove_viewer(&self.player);
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn cursor(&self) -> Option<&ItemStack> {
        self.cursor.as_ref()
    }
    pub fn set_cursor(&mut self, cursor: Option<ItemStack>) {
        self.cursor = cursor.filter(|stack| !stack.is_empty());
    }
    pub fn count_slots(&self) -> usize {
        self.top.as_ref().size() + self.bottom.size()
    }

    pub fn convert_slot(&self, raw: i32) -> i32 {
        let top_size = self.top.as_ref().size() as i32;
        let kind = self.kind();
        if kind == InventoryType::Crafter {
            return match raw {
                45 => 9,
                36.. => raw - 36,
                _ => raw,
            };
        }
        if raw < top_size {
            return raw;
        }
        let mut slot = raw - top_size;
        if matches!(kind, InventoryType::Crafting | InventoryType::Creative) {
            match slot {
                0..=3 => return 39 - slot,
                40.. => return slot,
                _ => slot -= 4,
            }
        }
        if slot >= 27 { slot - 27 } else { slot + 9 }
    }

    pub fn route(&self, raw: i32) -> InventoryResult<SlotRoute> {
        if matches!(raw, OUTSIDE_SLOT | -1) {
            return Ok(SlotRoute::Outside);
        }
        let raw_index = usize::try_from(raw).map_err(|_| InventoryError::InvalidSlot(raw))?;
        if raw_index >= self.count_slots() {
            return Err(InventoryError::InvalidSlot(raw));
        }
        let local = usize::try_from(self.convert_slot(raw))
            .map_err(|_| InventoryError::InvalidSlot(raw))?;
        let size = self.top.as_ref().size();
        let in_top = if self.kind() == InventoryType::Crafter {
            raw_index < size.saturating_sub(1) || raw == 45
        } else {
            raw_index < size
        };
        Ok(if in_top {
            SlotRoute::Top(local)
        } else {
            SlotRoute::Bottom(local)
        })
    }

    pub fn inventory(&self, raw: i32) -> InventoryResult<Option<&Inventory>> {
        Ok(match self.route(raw)? {
            SlotRoute::Top(_) => Some(self.top.as_ref()),
            SlotRoute::Bottom(_) => Some(&self.bottom),
            SlotRoute::Outside => None,
        })
    }
    pub fn item(&self, raw: i32) -> InventoryResult<Option<&ItemStack>> {
        Ok(match self.route(raw)? {
            SlotRoute::Top(slot) => self.top.as_ref().item(slot),
            SlotRoute::Bottom(slot) => self.bottom.item(slot),
            SlotRoute::Outside => None,
        })
    }
    pub fn set_item(&mut self, raw: i32, item: Option<ItemStack>) -> InventoryResult<SlotWrite> {
        match self.route(raw)? {
            SlotRoute::Top(slot) => self.top.as_mut().set_item(slot, item)?,
            SlotRoute::Bottom(slot) => self.bottom.set_item(slot, item)?,
            SlotRoute::Outside => return Ok(SlotWrite::Outside(item)),
        }
        Ok(SlotWrite::Stored)
    }

    /// Paper classifies all signed slot numbers, including negative outside slots.
    pub fn slot_type(&self, raw: i32) -> SlotType {
        use InventoryType::*;
        use SlotType::{Armor, Container, Fuel, Outside, Quickbar, Result};
        if raw < 0 {
            return Outside;
        }
        let kind = self.kind();
        if (raw as usize) < self.top.as_ref().size() {
            return match (kind, raw) {
                (BlastFurnace | Furnace | Smoker, 2)
                | (Workbench | InventoryType::Crafting, 0)
                | (Anvil | Cartography | Grindstone | Merchant, 2)
                | (Stonecutter, 1)
                | (Loom | Smithing | SmithingNew, 3) => Result,
                (BlastFurnace | Furnace | Smoker, 1) | (Brewing, 3) => Fuel,
                (
                    BlastFurnace
                    | Furnace
                    | Smoker
                    | Brewing
                    | Enchanting
                    | Workbench
                    | InventoryType::Crafting
                    | Beacon
                    | Anvil
                    | Cartography
                    | Grindstone
                    | Merchant
                    | Stonecutter
                    | Loom
                    | Smithing
                    | SmithingNew,
                    _,
                ) => SlotType::Crafting,
                _ => Container,
            };
        }
        match kind {
            InventoryType::Crafting if raw < 9 => Armor,
            InventoryType::Crafting if raw > 35 => Quickbar,
            Crafter if raw == 45 => Result,
            Crafter if raw > 35 => Quickbar,
            InventoryType::Crafting | Crafter => Container,
            _ if raw as i64 >= self.count_slots() as i64 - 14 => Quickbar,
            _ => Container,
        }
    }

    pub fn set_property(&mut self, property: ViewProperty, value: i32) -> bool {
        if property.inventory_type() != self.kind() {
            return false;
        }
        self.properties.insert(property, value);
        true
    }
    pub fn property(&self, property: ViewProperty) -> Option<i32> {
        self.properties.get(&property).copied()
    }
}

impl InventoryType {
    pub const fn is_creatable(self) -> bool {
        !matches!(
            self,
            Self::Crafting
                | Self::Creative
                | Self::Merchant
                | Self::Composter
                | Self::ChiseledBookshelf
                | Self::Shelf
                | Self::Jukebox
                | Self::DecoratedPot
                | Self::Mount
        )
    }
}

macro_rules! typed_views {
    ($($name:ident($top:ident, $state:ident)),+ $(,)?) => {$(
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            pub inventory: InventoryView<$top>,
            pub state: $state,
        }
        impl $name {
            pub fn new(inventory: InventoryView<$top>, state: $state) -> Self { Self { inventory, state } }
            pub fn top(&self) -> &$top { self.inventory.top() }
        }
    )+};
}

typed_views! {
    AnvilView(AnvilInventory, AnvilState), BeaconView(BeaconInventory, BeaconState),
    BrewingStandView(BrewerInventory, BrewingState), CrafterView(CrafterInventory, CrafterState),
    EnchantmentView(EnchantingInventory, EnchantmentState), FurnaceView(FurnaceInventory, FurnaceState),
    LecternView(LecternInventory, LecternState), LoomView(LoomInventory, LoomState),
    MerchantView(MerchantInventory, MerchantState), StonecutterView(StonecutterInventory, StonecutterState),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnvilState {
    pub rename_text: Option<String>,
    pub repair_item_count_cost: i32,
    pub repair_cost: i32,
    pub maximum_repair_cost: i32,
    pub bypass_enchantment_level_restriction: bool,
}
impl Default for AnvilState {
    fn default() -> Self {
        Self {
            rename_text: None,
            repair_item_count_cost: 0,
            repair_cost: 0,
            maximum_repair_cost: 40,
            bypass_enchantment_level_restriction: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BeaconState {
    pub tier: i32,
    pub primary_effect: Option<Key>,
    pub secondary_effect: Option<Key>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BrewingState {
    fuel_level: i32,
    brewing_ticks: i32,
    recipe_brew_time: i32,
}

impl Default for BrewingState {
    fn default() -> Self {
        Self {
            fuel_level: 0,
            brewing_ticks: 0,
            recipe_brew_time: 400,
        }
    }
}
impl BrewingState {
    pub fn fuel_level(&self) -> i32 {
        self.fuel_level
    }
    pub fn brewing_ticks(&self) -> i32 {
        self.brewing_ticks
    }
    pub fn recipe_brew_time(&self) -> i32 {
        self.recipe_brew_time
    }
    pub fn set_fuel_level(&mut self, value: i32) -> InventoryResult<()> {
        self.fuel_level = positive(value, "fuel level")?;
        Ok(())
    }
    pub fn set_brewing_ticks(&mut self, value: i32) -> InventoryResult<()> {
        self.brewing_ticks = positive(value, "brewing ticks")?;
        Ok(())
    }
    pub fn set_recipe_brew_time(&mut self, value: i32) -> InventoryResult<()> {
        self.recipe_brew_time = positive(value, "recipe brew time")?;
        Ok(())
    }
}
fn positive(value: i32, field: &'static str) -> InventoryResult<i32> {
    if value > 0 {
        Ok(value)
    } else {
        Err(InventoryError::InvalidValue(field))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CrafterState {
    disabled: [bool; 9],
    pub powered: bool,
}
impl CrafterState {
    pub fn is_slot_disabled(&self, slot: usize) -> bool {
        self.disabled.get(slot).copied().unwrap_or(false)
    }
    pub fn set_slot_disabled(&mut self, slot: usize, disabled: bool) -> InventoryResult<()> {
        *self.disabled.get_mut(slot).ok_or_else(|| {
            InventoryError::InvalidSlot(i32::try_from(slot).unwrap_or(i32::MAX))
        })? = disabled;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnchantmentOffer {
    pub enchantment: Key,
    pub level: i32,
    pub cost: i32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnchantmentState {
    pub seed: i32,
    offers: [Option<EnchantmentOffer>; 3],
}
impl EnchantmentState {
    pub fn offers(&self) -> &[Option<EnchantmentOffer>; 3] {
        &self.offers
    }
    pub fn set_offers(&mut self, offers: Vec<Option<EnchantmentOffer>>) -> InventoryResult<()> {
        self.offers = offers
            .try_into()
            .map_err(|_| InventoryError::InvalidValue("enchantment offer count"))?;
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FurnaceState {
    pub cook_progress: i32,
    pub cook_duration: i32,
    pub burn_progress: i32,
    pub burn_duration: i32,
}
impl FurnaceState {
    pub fn cook_time(&self) -> f32 {
        if self.cook_progress == 0 || self.cook_duration == 0 {
            return 0.0;
        }
        (self.cook_progress as f32 / self.cook_duration as f32).clamp(0.0, 1.0)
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
    pub fn set_cook_time(&mut self, progress: i32, duration: i32) {
        self.cook_progress = progress;
        self.cook_duration = duration;
    }
    pub fn set_burn_time(&mut self, progress: i32, duration: i32) {
        self.burn_progress = progress;
        self.burn_duration = duration;
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LecternState {
    page: i32,
}
impl LecternState {
    pub fn page(&self) -> i32 {
        self.page
    }
    pub fn set_page(&mut self, page: i32) -> InventoryResult<()> {
        if page < 0 {
            return Err(InventoryError::InvalidValue("lectern page"));
        }
        self.page = page;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoomState {
    pub selectable_patterns: Vec<Key>,
    pub selected_pattern_index: i32,
}
impl Default for LoomState {
    fn default() -> Self {
        Self {
            selectable_patterns: Vec::new(),
            selected_pattern_index: -1,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StonecutterState {
    pub recipes: Vec<StonecuttingRecipe>,
    pub selected_recipe_index: i32,
}
impl Default for StonecutterState {
    fn default() -> Self {
        Self {
            recipes: Vec::new(),
            selected_recipe_index: -1,
        }
    }
}
impl StonecutterState {
    pub fn recipe_amount(&self) -> usize {
        self.recipes.len()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MerchantState {
    pub merchant: Merchant,
    visible_recipes: Vec<MerchantRecipe>,
}
impl MerchantView {
    pub fn merchant(&self) -> &Merchant {
        &self.state.merchant
    }
    pub fn visible_recipes(&self) -> &[MerchantRecipe] {
        &self.state.visible_recipes
    }
    pub fn update_recipes(&mut self) -> bool {
        if !self.inventory.is_open() {
            return false;
        }
        self.state.visible_recipes = self.state.merchant.recipes().to_vec();
        true
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuBuilderKind {
    Standard,
    Location,
    Merchant,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewKind {
    Standard,
    Anvil,
    Beacon,
    BrewingStand,
    Crafter,
    Enchantment,
    Furnace,
    Lectern,
    Loom,
    Merchant,
    Stonecutter,
}

macro_rules! menu_types {
    ($($variant:ident = $key:literal, $inventory:ident, $size:literal, $view:ident, $builder:ident;)*) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub enum MenuType { $($variant),* }
        impl MenuType {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];
            pub const fn key(self) -> &'static str { match self { $(Self::$variant => concat!("minecraft:", $key)),* } }
            pub const fn inventory_type(self) -> InventoryType { match self { $(Self::$variant => InventoryType::$inventory),* } }
            pub const fn top_size(self) -> usize { match self { $(Self::$variant => $size),* } }
            pub const fn view_kind(self) -> ViewKind { match self { $(Self::$variant => ViewKind::$view),* } }
            pub const fn builder_kind(self) -> MenuBuilderKind { match self { $(Self::$variant => MenuBuilderKind::$builder),* } }
        }
    };
}

menu_types! {
    Generic9x1 = "generic_9x1", Chest, 9, Standard, Standard;
    Generic9x2 = "generic_9x2", Chest, 18, Standard, Standard;
    Generic9x3 = "generic_9x3", Chest, 27, Standard, Location;
    Generic9x4 = "generic_9x4", Chest, 36, Standard, Standard;
    Generic9x5 = "generic_9x5", Chest, 45, Standard, Standard;
    Generic9x6 = "generic_9x6", Chest, 54, Standard, Location;
    Generic3x3 = "generic_3x3", Dispenser, 9, Standard, Location;
    Crafter3x3 = "crafter_3x3", Crafter, 10, Crafter, Location;
    Anvil = "anvil", Anvil, 3, Anvil, Location;
    Beacon = "beacon", Beacon, 1, Beacon, Location;
    BlastFurnace = "blast_furnace", BlastFurnace, 3, Furnace, Location;
    BrewingStand = "brewing_stand", Brewing, 5, BrewingStand, Location;
    Crafting = "crafting", Workbench, 10, Standard, Location;
    Enchantment = "enchantment", Enchanting, 2, Enchantment, Location;
    Furnace = "furnace", Furnace, 3, Furnace, Location;
    Grindstone = "grindstone", Grindstone, 3, Standard, Location;
    Hopper = "hopper", Hopper, 5, Standard, Location;
    Lectern = "lectern", Lectern, 1, Lectern, Location;
    Loom = "loom", Loom, 4, Loom, Location;
    Merchant = "merchant", Merchant, 3, Merchant, Merchant;
    ShulkerBox = "shulker_box", ShulkerBox, 27, Standard, Location;
    Smithing = "smithing", Smithing, 4, Standard, Location;
    Smoker = "smoker", Smoker, 3, Furnace, Location;
    CartographyTable = "cartography_table", Cartography, 3, Standard, Location;
    Stonecutter = "stonecutter", Stonecutter, 2, Stonecutter, Location;
}

impl MenuType {
    pub fn by_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|menu| menu.key() == key)
    }
    pub fn typed(self, kind: ViewKind) -> InventoryResult<Self> {
        if kind == ViewKind::Standard || self.view_kind() == kind {
            Ok(self)
        } else {
            Err(InventoryError::WrongInventoryType)
        }
    }
    pub fn builder(self) -> MenuBuilder {
        match self.builder_kind() {
            MenuBuilderKind::Standard => MenuBuilder::Standard(InventoryViewBuilder::new(self)),
            MenuBuilderKind::Location => MenuBuilder::Location(LocationInventoryViewBuilder {
                inner: InventoryViewBuilder::new(self),
                location: None,
                check_reachable: false,
            }),
            MenuBuilderKind::Merchant => MenuBuilder::Merchant(MerchantInventoryViewBuilder {
                inner: InventoryViewBuilder::new(self),
                merchant: None,
                check_reachable: false,
            }),
        }
    }
    pub fn create(
        self,
        player: Key,
        bottom: Inventory,
        title: Option<String>,
    ) -> InventoryResult<MenuView> {
        self.builder().title(title).build(player, bottom)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuView {
    Standard(InventoryView),
    Anvil(AnvilView),
    Beacon(BeaconView),
    BrewingStand(BrewingStandView),
    Crafter(CrafterView),
    Enchantment(EnchantmentView),
    Furnace(FurnaceView),
    Lectern(LecternView),
    Loom(LoomView),
    Merchant(MerchantView),
    Stonecutter(StonecutterView),
}

#[derive(Clone, Debug, PartialEq)]
pub struct InventoryViewBuilder {
    menu: MenuType,
    title: Option<String>,
}
impl InventoryViewBuilder {
    fn new(menu: MenuType) -> Self {
        Self { menu, title: None }
    }
    pub fn title(&mut self, title: Option<String>) -> &mut Self {
        self.title = title;
        self
    }
    pub fn build(&self, player: Key, bottom: Inventory) -> InventoryResult<MenuView> {
        self.build_with(player, bottom, None, false, None)
    }
    fn build_with(
        &self,
        player: Key,
        bottom: Inventory,
        location: Option<Location>,
        reachable: bool,
        merchant: Option<Merchant>,
    ) -> InventoryResult<MenuView> {
        let kind = self.menu.inventory_type();
        let size = self.menu.top_size();
        let mut top = Inventory::with_size(kind, size, size)?;
        top.location = location;
        let title = self
            .title
            .clone()
            .unwrap_or_else(|| kind.default_title().to_owned());
        macro_rules! view {
            ($top:expr) => {{
                let mut view = InventoryView::new($top, bottom, player, title);
                view.check_reachable = reachable;
                view
            }};
        }
        macro_rules! typed {
            ($variant:ident, $view:ident) => {
                MenuView::$variant($view::new(view!(top.try_into()?), Default::default()))
            };
        }
        Ok(match self.menu.view_kind() {
            ViewKind::Standard => MenuView::Standard(view!(top)),
            ViewKind::Anvil => typed!(Anvil, AnvilView),
            ViewKind::Beacon => typed!(Beacon, BeaconView),
            ViewKind::BrewingStand => typed!(BrewingStand, BrewingStandView),
            ViewKind::Crafter => typed!(Crafter, CrafterView),
            ViewKind::Enchantment => typed!(Enchantment, EnchantmentView),
            ViewKind::Furnace => typed!(Furnace, FurnaceView),
            ViewKind::Lectern => typed!(Lectern, LecternView),
            ViewKind::Loom => typed!(Loom, LoomView),
            ViewKind::Stonecutter => typed!(Stonecutter, StonecutterView),
            ViewKind::Merchant => MenuView::Merchant(MerchantView::new(
                view!(top.try_into()?),
                MerchantState {
                    merchant: merchant.unwrap_or_default(),
                    ..MerchantState::default()
                },
            )),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LocationInventoryViewBuilder {
    inner: InventoryViewBuilder,
    location: Option<Location>,
    check_reachable: bool,
}
impl LocationInventoryViewBuilder {
    pub fn title(&mut self, title: Option<String>) -> &mut Self {
        self.inner.title(title);
        self
    }
    pub fn location(&mut self, location: Location) -> &mut Self {
        self.location = Some(location);
        self
    }
    pub fn check_reachable(&mut self, value: bool) -> &mut Self {
        self.check_reachable = value;
        self
    }
    pub fn build(&self, player: Key, bottom: Inventory) -> InventoryResult<MenuView> {
        self.inner.build_with(
            player,
            bottom,
            self.location.clone(),
            self.check_reachable,
            None,
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MerchantInventoryViewBuilder {
    inner: InventoryViewBuilder,
    merchant: Option<Merchant>,
    check_reachable: bool,
}
impl MerchantInventoryViewBuilder {
    pub fn title(&mut self, title: Option<String>) -> &mut Self {
        self.inner.title(title);
        self
    }
    pub fn merchant(&mut self, merchant: Merchant) -> &mut Self {
        self.merchant = Some(merchant);
        self
    }
    pub fn check_reachable(&mut self, value: bool) -> &mut Self {
        self.check_reachable = value;
        self
    }
    pub fn build(&self, player: Key, bottom: Inventory) -> InventoryResult<MenuView> {
        self.inner.build_with(
            player,
            bottom,
            None,
            self.check_reachable,
            self.merchant.clone(),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuBuilder {
    Standard(InventoryViewBuilder),
    Location(LocationInventoryViewBuilder),
    Merchant(MerchantInventoryViewBuilder),
}
impl MenuBuilder {
    pub fn title(&mut self, title: Option<String>) -> &mut Self {
        match self {
            Self::Standard(builder) => {
                builder.title(title);
            }
            Self::Location(builder) => {
                builder.title(title);
            }
            Self::Merchant(builder) => {
                builder.title(title);
            }
        }
        self
    }
    pub fn build(&self, player: Key, bottom: Inventory) -> InventoryResult<MenuView> {
        match self {
            Self::Standard(builder) => builder.build(player, bottom),
            Self::Location(builder) => builder.build(player, bottom),
            Self::Merchant(builder) => builder.build(player, bottom),
        }
    }
}
