//! Server-owned player and container menus for protocol 777.
//! The player inventory stays in PlayerData order. A menu owns its transient
//! slots, carried stack, synchronization state and pending drag. Click
//! predictions can only suppress redundant corrections, never supply items.
mod action;
mod anvil;
mod beacon;
mod brewing;
mod cartography;
pub use anvil::{RENAME_ITEM, decode_rename};
mod combine;
mod craft;
mod crafter;
mod enchanting;
mod event;
pub use event::{AnvilDamageReply, EVENT_PLAYER_SLOT, EventMenuEdits, TradeSelection};
mod grindstone;
mod horse;
mod loom;
mod merchant;
pub(crate) use merchant::{MERCHANT_OFFERS, Merchant, SELECT_TRADE};
mod smithing;
mod stonecutter;
pub use enchanting::ENCHANTMENT;
mod furnace;
pub use furnace::SET_DATA;
mod wire;

pub use wire::{
    CLOSE_SCREEN, CONTAINER_BUTTON_CLICK, CONTAINER_CLICK, CONTAINER_CLOSE, Click, OPEN_SCREEN,
    SET_CONTENT, SET_CURSOR_ITEM, SET_SLOT, decode_button, decode_close, read_patch,
    read_plugin_stacks, supported, supported_with_registry, write_stack,
};
pub(crate) use wire::{write_hand_stack, write_patch, write_stack_filtered};

use crate::config::PurpurContainers;
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::{ItemMetadata, RegistrySnapshot};
use std::io;

pub type Inventory = [Option<Item>; 41];
pub const OUTSIDE: i16 = -999;

/// The custom menu shape is independent of its slot count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginMenuKind {
    Chest(u8),
    Hopper,
    Grid,
    Furnace,
    BlastFurnace,
    Smoker,
    Workbench,
    Brewing,
    Enchanting,
    Anvil,
    Grindstone,
    Loom,
    Stonecutter,
    Cartography,
    Smithing,
    Beacon,
    Merchant,
    Lectern,
    Shulker,
    Crafter,
    Player,
}

impl PluginMenuKind {
    pub fn from_wire(kind: i32, size: usize) -> Option<Self> {
        let layout = match kind {
            0 if (9..=54).contains(&size) && size.is_multiple_of(9) => {
                Self::Chest((size / 9) as u8)
            }
            1 => Self::Hopper,
            2 => Self::Grid,
            3 => Self::Furnace,
            4 => Self::BlastFurnace,
            5 => Self::Smoker,
            6 => Self::Workbench,
            7 => Self::Brewing,
            8 => Self::Enchanting,
            9 => Self::Anvil,
            10 => Self::Grindstone,
            11 => Self::Loom,
            12 => Self::Stonecutter,
            13 => Self::Cartography,
            14 => Self::Smithing,
            15 => Self::Beacon,
            16 => Self::Merchant,
            17 => Self::Lectern,
            18 => Self::Shulker,
            19 => Self::Crafter,
            20 => Self::Player,
            _ => return None,
        };
        (size == layout.slots()).then_some(layout)
    }

    pub fn slots(self) -> usize {
        match self {
            Self::Chest(rows) => usize::from(rows) * 9,
            Self::Hopper | Self::Brewing => 5,
            Self::Grid | Self::Crafter => 9,
            Self::Furnace
            | Self::BlastFurnace
            | Self::Smoker
            | Self::Anvil
            | Self::Grindstone
            | Self::Cartography
            | Self::Merchant => 3,
            Self::Workbench => 10,
            Self::Enchanting | Self::Stonecutter => 2,
            Self::Loom | Self::Smithing => 4,
            Self::Beacon | Self::Lectern => 1,
            Self::Shulker => 27,
            Self::Player => 36,
        }
    }

    fn result_slot(self) -> Option<usize> {
        match self {
            Self::Workbench => Some(0),
            Self::Stonecutter => Some(1),
            Self::Furnace
            | Self::BlastFurnace
            | Self::Smoker
            | Self::Anvil
            | Self::Grindstone
            | Self::Cartography
            | Self::Merchant => Some(2),
            Self::Loom | Self::Smithing => Some(3),
            _ => None,
        }
    }

    pub(crate) fn create(self, id: u8, contents: Vec<Option<Item>>) -> io::Result<Menu> {
        if id == 0 || contents.len() != self.slots() {
            return Err(invalid("invalid custom inventory id or size"));
        }
        match self {
            Self::Chest(rows) => Menu::chest(id, rows, contents),
            Self::Hopper => Menu::hopper(id, contents),
            Self::Grid => Menu::chest(id, 1, contents),
            _ => Ok(Menu {
                id,
                plugin_layout: Some(self),
                // A custom inventory owns its slots, including workbench inputs.
                // Zero rows selects native personal crafting when there is no station.
                rows: 1,
                shulker: self == Self::Shulker,
                lectern: self == Self::Lectern,
                top: contents,
                ..Menu::inventory()
            }),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DragChanges {
    pub right: bool,
    pub slots: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ContainerInput {
    Pickup = 0,
    QuickMove = 1,
    Swap = 2,
    Clone = 3,
    Throw = 4,
    QuickCraft = 5,
    PickupAll = 6,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Player.playSound excludes the player who predicted the click.
    pub bundle_sound: Option<&'static str>,
    /// Ordered slot-zero updates from the crafting grid, including
    /// intermediate results during a repeated shift craft.
    pub crafting_previews: Vec<Option<Item>>,
    /// Paid result takes, keyed by the first resulting preview update.
    pub crafted: Vec<(usize, String)>,
    /// Paid stacks delivered to ItemCraftedEvent after the transaction commits.
    pub paid_crafts: Vec<Item>,
    /// Counts actual paid output, independently of recipe unlock deduplication.
    pub crafted_items: std::collections::BTreeMap<String, i32>,
    /// A click on a result with a current recipe triggers CraftItemEvent
    /// and a full sync even when the transfer does not fit.
    pub craft_event: bool,
    /// Number taken from a furnace result. A nonzero value triggers the
    /// block entity's experience payout after the changes are committed.
    pub furnace_taken: u8,
    /// BrewingStandMenu.PotionSlot.onTake observed potion contents.
    pub brewed_potion: bool,
    /// Paid smithing or stonecutting recipe. Repeated shift takes
    /// share the same input and recipe in a single click.
    pub station_recipe: Option<String>,
    /// Completed anvil result take. The owner may now roll for block wear.
    pub anvil_taken: bool,
    /// At least one loom output was paid for during this click.
    pub loom_taken: bool,
    /// At least one cartography table result was paid for during this click.
    pub cartography_taken: bool,
    /// Each paid MerchantResultSlot take, in click order. A server-side
    /// villager lease must approve the batch before these changes publish.
    pub traded: Vec<usize>,
    /// The owner's experience roll for a completed grindstone result.
    pub grindstone_taken: Option<crate::grindstone::Award>,
    /// Authoritative menu changes, including successful client predictions.
    pub slots: Vec<usize>,
    /// All player inventory changes, including offhand swaps in a chest.
    pub player_slots: Vec<usize>,
    pub cursor_changed: bool,
    pub(crate) drag: Option<DragChanges>,
    pub dropped: Vec<Item>,
    /// Full synchronization is needed after applying a stale-state click.
    pub resync: bool,
    pub ignored: bool,
    /// Menu slots requiring a response after comparing remote stack hashes.
    pub corrections: Vec<usize>,
    pub correct_cursor: bool,
}

/// Canvas's ender chest permissions are considered from six rows down.
/// A player with no matching grant keeps the six-row default when enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnderRows {
    pub visible: u8,
    pub stored: u8,
}

impl EnderRows {
    pub fn resolve(config: &PurpurContainers, mut permitted: impl FnMut(&str) -> bool) -> Self {
        Self::try_resolve(config, |key| Some(permitted(key))).expect("infallible permission lookup")
    }

    /// A failed owner lookup must not be mistaken for the six-row default.
    pub(crate) fn try_resolve(
        config: &PurpurContainers,
        mut permitted: impl FnMut(&str) -> Option<bool>,
    ) -> Option<Self> {
        if !config.ender_chest_six_rows {
            return Some(Self {
                visible: 3,
                stored: 3,
            });
        }
        let mut visible = 6;
        if config.ender_chest_permission_rows {
            for (name, rows) in [
                ("six", 6),
                ("five", 5),
                ("four", 4),
                ("three", 3),
                ("two", 2),
                ("one", 1),
            ] {
                if permitted(&format!("purpur.enderchest.rows.{name}"))? {
                    visible = rows;
                    break;
                }
            }
        }
        Some(Self {
            visible,
            stored: if config.ender_chest_persist_hidden_rows {
                6
            } else {
                visible
            },
        })
    }
}

#[derive(Debug, Clone)]
struct Drag {
    mode: u8,
    slots: Vec<usize>,
}

pub(crate) type PrepareCraft<'a> =
    dyn Fn(&[Option<Item>], Option<String>, Option<&Item>) -> io::Result<Option<Item>> + 'a;

#[derive(Debug, Clone)]
pub struct Menu {
    // Revalidate the original recipe even when a listener replaces its output.
    prepared_from: Option<Box<Item>>,
    id: u8,
    rows: u8,
    hopper: bool,
    plugin_stack_limit: Option<u8>,
    plugin_layout: Option<PluginMenuKind>,
    horse: Option<crate::mobs::Kind>,
    shulker: bool,
    lectern: bool,
    state: u16,
    selected: usize,
    table: Option<Box<enchanting::Table>>,
    beacon: Option<[i16; 3]>,
    crafter: Option<Box<crafter::Screen>>,
    anvil: Option<Box<anvil::Station>>,
    cartography: Option<std::sync::Arc<crate::maps::MapStore>>,
    merchant: Option<Box<merchant::Screen>>,
    grindstone: Option<std::sync::Arc<crate::grindstone::Grindstones>>,
    loom: Option<(std::sync::Arc<crate::loom::Patterns>, i16)>,
    smithing: Option<std::sync::Arc<crate::smithing::Smithing>>,
    stonecutter: Option<(std::sync::Arc<crate::stonecutter::Stonecutters>, i16)>,
    brewing: Option<std::sync::Arc<crate::brewing::Brewing>>,
    furnace: Option<(
        crate::furnace::FurnaceKind,
        std::sync::Arc<crate::furnace::Furnaces>,
    )>,
    maps: Option<std::sync::Arc<crate::maps::MapStore>>,
    // None permits all recipes. Staged transactions share the snapshot
    // of a player's recipe book while limited_crafting is active.
    known_recipes: Option<std::sync::Arc<std::collections::BTreeSet<String>>>,
    recipe_hint: Option<crate::crafting::RecipeHint>,
    // CraftingMenu processes the actual result slot before a quick move.
    // A failed insertion leaves that processed ID available for a retry.
    scaled_map: Option<(i32, i32)>,
    // Inventory and workbench use slot 0 for the result preview.
    // Chest uses the visible N*9 slots. Armor and offhand are player-owned.
    top: Vec<Option<Item>>,
    cursor: Option<Item>,
    drag: Option<Drag>,
}

/// Menu slot to PlayerData slot. Stack order is storage, hotbar, offhand.
/// Armor is displayed head-first and stored feet-first.
pub fn inventory_index(slot: i16) -> Option<usize> {
    Some(match slot {
        5..=8 => 44 - slot as usize,
        9..=35 => slot as usize,
        36..=44 => slot as usize - 36,
        45 => 40,
        _ => return None,
    })
}

pub(crate) fn metadata(registry: &RegistrySnapshot, item: &Item) -> io::Result<ItemMetadata> {
    let meta = item
        .metadata(registry)
        .ok_or_else(|| invalid("unknown inventory item"))?;
    if item.id == "minecraft:air"
        || !meta.enabled
        || !(1..=meta.max_stack_size).contains(&item.count)
        || !supported_with_registry(item, registry)
    {
        return Err(invalid("unsupported item count, components or feature set"));
    }
    Ok(meta)
}

impl Menu {
    pub fn inventory() -> Self {
        Self::inventory_at(0)
    }

    /// Return to an empty personal grid without resetting the connection's
    /// inventory state ID when a different screen closes.
    pub(crate) fn inventory_at(state: u16) -> Self {
        Self {
            id: 0,
            rows: 0,
            hopper: false,
            plugin_stack_limit: None,
            plugin_layout: None,
            horse: None,
            shulker: false,
            lectern: false,
            state: state & 32767,
            selected: 0,
            top: vec![None; 5],
            cursor: None,
            drag: None,
            table: None,
            beacon: None,
            crafter: None,
            anvil: None,
            cartography: None,
            merchant: None,
            grindstone: None,
            loom: None,
            smithing: None,
            stonecutter: None,
            brewing: None,
            furnace: None,
            maps: None,
            known_recipes: None,
            recipe_hint: None,
            scaled_map: None,
            prepared_from: None,
        }
    }

    /// Generic grids, including double chests and one- to six-row barrels.
    /// Pad a shorter supplied inventory without deleting occupied slots.
    pub fn chest(id: u8, rows: u8, mut slots: Vec<Option<Item>>) -> io::Result<Self> {
        let size = usize::from(rows) * 9;
        if id == 0 || !(1..=6).contains(&rows) || slots.len() > size {
            return Err(invalid("invalid chest id, row count or contents"));
        }
        slots.resize(size, None);
        Ok(Self {
            id,
            rows,
            hopper: false,
            plugin_stack_limit: None,
            plugin_layout: None,
            horse: None,
            shulker: false,
            lectern: false,
            state: 0,
            selected: 0,
            top: slots,
            cursor: None,
            drag: None,
            table: None,
            beacon: None,
            crafter: None,
            anvil: None,
            cartography: None,
            merchant: None,
            grindstone: None,
            loom: None,
            smithing: None,
            stonecutter: None,
            brewing: None,
            furnace: None,
            maps: None,
            known_recipes: None,
            recipe_hint: None,
            scaled_map: None,
            prepared_from: None,
        })
    }

    pub fn single_chest(id: u8, six_rows: bool, slots: Vec<Option<Item>>) -> io::Result<Self> {
        Self::chest(id, if six_rows { 6 } else { 3 }, slots)
    }

    /// HopperMenu has five ordinary shared slots. It uses the same player
    /// mapping and quick-move directions as a chest, without a nine-slot row.
    pub fn shulker_box(id: u8, slots: Vec<Option<Item>>) -> io::Result<Self> {
        if slots.iter().flatten().any(Item::is_shulker_box) {
            return Err(invalid("nested shulker box"));
        }
        let mut menu = Self::chest(id, 3, slots)?;
        menu.shulker = true;
        Ok(menu)
    }

    pub fn is_shulker_box(&self) -> bool {
        self.shulker
    }

    pub fn hopper(id: u8, slots: Vec<Option<Item>>) -> io::Result<Self> {
        if id == 0 || slots.len() != 5 {
            return Err(invalid(
                "hopper needs a positive container ID and five slots",
            ));
        }
        Ok(Self {
            id,
            hopper: true,
            top: slots,
            ..Self::inventory()
        })
    }

    pub fn is_hopper(&self) -> bool {
        self.hopper
    }

    /// LecternMenu has a single remote book slot and no player slots.
    /// Only an approved take button may move the book to the player.
    pub fn lectern(id: u8, book: Item) -> io::Result<Self> {
        if id == 0 || (book.writable_book().is_none() && book.written_book().is_none()) {
            return Err(invalid("lectern needs a positive container ID and a book"));
        }
        Ok(Self {
            id,
            lectern: true,
            top: vec![Some(book)],
            ..Self::inventory()
        })
    }

    pub fn is_lectern(&self) -> bool {
        self.lectern
    }

    pub fn id(&self) -> u8 {
        self.id
    }
    pub(crate) fn resume_inventory_at(&mut self, state: u16) {
        debug_assert_eq!(self.id, 0);
        self.state = state & 32767;
    }

    pub fn state_id(&self) -> u16 {
        self.state
    }
    pub fn rows(&self) -> u8 {
        match self.plugin_layout {
            Some(PluginMenuKind::Player) => 4,
            Some(PluginMenuKind::Shulker) => 3,
            Some(_) => 0,
            None => self.rows,
        }
    }
    pub fn slot_count(&self) -> usize {
        if self.id == 0 {
            46
        } else if self.lectern {
            1
        } else if self.has_crafter_result_slot() {
            46
        } else {
            self.top.len() + 36
        }
    }
    fn has_crafter_result_slot(&self) -> bool {
        self.is_crafter() || self.plugin_layout == Some(PluginMenuKind::Crafter)
    }

    pub(crate) fn set_plugin_cursor(&mut self, cursor: Option<Item>) {
        self.cursor = cursor;
    }

    pub(crate) fn set_plugin_stack_limit(&mut self, limit: u8) {
        self.plugin_stack_limit = Some(limit);
    }

    pub(crate) fn reset_drag(&mut self) {
        self.drag = None;
    }

    pub(crate) fn single_drag_click(&self, click: &Click, creative: bool) -> Option<Click> {
        let drag = self.drag.as_ref()?;
        if click.input != ContainerInput::QuickCraft
            || click.button & 3 != 2
            || click.slot >= self.slot_count() as i16
            || click.slot < -1 && click.slot != OUTSIDE
            || drag.slots.len() != 1
            || self.cursor.is_none()
            || drag.mode == 2 && !creative
        {
            return None;
        }
        let mut pickup = click.clone();
        pickup.slot = drag.slots[0] as i16;
        pickup.button = drag.mode as i8;
        pickup.input = ContainerInput::Pickup;
        Some(pickup)
    }

    fn refresh_combiner(
        &mut self,
        old: &Self,
        creative: bool,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if self.merchant.is_some() {
            self.refresh_trade(registry)?;
        }
        self.prepared_from = None;
        self.refresh_anvil(creative, registry)?;
        self.refresh_grindstone(registry)?;
        self.refresh_smithing(registry)?;
        if let Some(selection) = self.stonecutter_selection() {
            if self.top[0].as_ref().map(|i| &i.id) != old.top[0].as_ref().map(|i| &i.id) {
                self.reset_stonecutter();
            } else if selection >= 0 {
                // A count-only change keeps the selection. Prepare from the
                // recipe again, even if the previous preview was cleared.
                self.top[1] = self.stonecutter_options().get(selection as usize)
                    .map(|choice| choice.result.clone());
            }
        }
        Ok(())
    }

    pub(crate) fn replace_station_input(
        &mut self,
        slot: usize,
        item: Option<Item>,
        creative: bool,
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        let input = if self.is_workbench() {
            slot != 0
        } else if self.is_combiner() {
            !self.is_combined_output(slot)
        } else {
            self.is_enchanting()
        };
        if !input || slot >= self.top.len() || self.top[slot] == item {
            return Ok(false);
        }
        if let Some(item) = &item {
            metadata(registry, item)?;
        }
        let old = self.clone();
        self.drag = None;
        self.top[slot] = item;
        if self.is_cartography() {
            self.refresh_cartography()?;
        } else if self.is_loom() {
            self.refresh_loom(&old)?;
        }
        if self.is_combiner() {
            self.refresh_combiner(&old, creative, registry)?;
        } else if self.is_enchanting() {
            self.refresh_offers(registry)?;
        }
        Ok(true)
    }

    pub(crate) fn prepare_output(&mut self, slot: usize, replacement: Option<Item>) {
        self.prepared_from = None;
        if self.top[slot].is_some() && self.top[slot] != replacement {
            self.prepared_from = self.top[slot].take().map(Box::new);
            self.top[slot] = replacement;
        }
    }

    fn verified_result(&self, slot: usize, original: &Item) -> Option<Item> {
        let shown = self.top[slot].as_ref()?;
        (self.prepared_from.as_deref().unwrap_or(shown) == original).then(|| shown.clone())
    }

    pub fn cursor(&self) -> Option<&Item> {
        self.cursor.as_ref()
    }
    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn container(&self) -> &[Option<Item>] {
        if self.is_crafting() { &[] } else { &self.top }
    }
    pub(crate) fn is_craft_click(&self, click: &Click) -> bool {
        self.is_crafting()
            && click.slot == 0
            && click.input != ContainerInput::QuickCraft
            && self.top[0].is_some()
    }

    pub(crate) fn crafting_recipe_name(
        &self,
        book: &crate::crafting::RecipeBook,
    ) -> Option<String> {
        book.recipe_name(self.recipe_hint?)
    }

    pub fn crafting(&self) -> &[Option<Item>] {
        if self.is_crafting() {
            &self.top[1..]
        } else {
            &[]
        }
    }

    pub fn set_selected(&mut self, index: usize) -> io::Result<()> {
        if index >= 9 {
            return Err(invalid("outside hotbar"));
        }
        self.selected = index;
        Ok(())
    }

    /// Receive another viewer's committed container change. Send a slot_sync to
    /// this viewer if the method reports an actual content change.
    pub fn set_container_slot(&mut self, index: usize, value: Option<Item>) -> io::Result<bool> {
        if self.is_crafting()
            || self.is_enchanting()
            || self.is_beacon()
            || self.is_crafter()
            || self.is_combiner()
            || index >= self.top.len()
        {
            return Err(invalid("outside shared container"));
        }
        if let Some(item) = &value {
            Item::new(&item.id, item.count)?;
            if !supported(item)
                || self.is_shulker_box() && self.plugin_layout.is_none() && item.is_shulker_box()
                || self.horse.is_some_and(|kind| {
                    index < 2
                        && (item.count != 1 || !crate::mobs::Horse::equippable(kind, index, item))
                })
            {
                return Err(invalid("unsupported container item"));
            }
        }
        if self.top[index] == value {
            return Ok(false);
        }
        self.top[index] = value;
        Ok(true)
    }

    pub fn player_index(&self, slot: usize) -> Option<usize> {
        if slot >= self.slot_count() || (self.has_crafter_result_slot() && slot == 45) {
            return None;
        }
        if self.id == 0 {
            return inventory_index(slot as i16);
        }
        let relative = slot.checked_sub(self.top.len())?;
        Some(if relative < 27 {
            relative + 9
        } else {
            relative - 27
        })
    }

    pub fn slot<'a>(&'a self, slot: usize, inventory: &'a Inventory) -> Option<&'a Option<Item>> {
        if slot == 45
            && let Some(crafter) = &self.crafter
        {
            return Some(&crafter.result);
        }
        if slot == 45 && self.plugin_layout == Some(PluginMenuKind::Crafter) {
            return Some(&None);
        }
        if let Some(index) = self.player_index(slot) {
            Some(&inventory[index])
        } else {
            self.top.get(slot)
        }
    }

    fn validate(&self, inventory: &Inventory, registry: &RegistrySnapshot) -> io::Result<()> {
        for item in self
            .top
            .iter()
            .chain(inventory)
            .flatten()
            .chain(&self.cursor)
        {
            metadata(registry, item)?;
        }
        Ok(())
    }

    pub fn click(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        creative: bool,
        registry: &RegistrySnapshot,
    ) -> io::Result<Changes> {
        self.click_with_recipes(inventory, click, creative, registry, None)
    }

    pub fn click_with_recipes(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        creative: bool,
        registry: &RegistrySnapshot,
        recipes: Option<&crate::crafting::RecipeBook>,
    ) -> io::Result<Changes> {
        self.click_internal(inventory, click, creative, registry, recipes, None, None)
    }

    pub(crate) fn click_internal(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        creative: bool,
        registry: &RegistrySnapshot,
        recipes: Option<&crate::crafting::RecipeBook>,
        xp: Option<&mut crate::experience::Experience>,
        prepare: Option<&PrepareCraft<'_>>,
    ) -> io::Result<Changes> {
        if self.lectern
            || self.has_crafter_result_slot() && click.slot == 45
            || click.container_id != self.id
            || click.slot >= self.slot_count() as i16
            || (click.slot < -1 && click.slot != OUTSIDE)
        {
            return Ok(Changes {
                ignored: true,
                ..Changes::default()
            });
        }
        self.validate(inventory, registry)?;
        let mut result = Changes {
            resync: click.state_id != i32::from(self.state),
            ..Changes::default()
        };
        let old = self.clone();
        let previous = inventory.clone();
        if self.is_crafting() && recipes.is_none() {
            self.top[0] = None;
            self.recipe_hint = None;
            self.scaled_map = None;
        }
        result.craft_event = self.is_craft_click(click);
        let bundle = self.bundle_click(inventory, click, creative, registry, &mut result)?;
        if !bundle.handled()
            && self.is_crafting()
            && click.slot == 0
            && click.input != ContainerInput::QuickCraft
            && (click.input != ContainerInput::Clone || creative)
        {
            if let Some(book) = recipes {
                self.take_result(inventory, click, book, registry, &mut result, prepare)?;
            }
        } else if !bundle.handled()
            && self.is_combined_output(click.slot as usize)
            && !(click.input == ContainerInput::PickupAll
                && (self.is_loom() || self.is_cartography() || self.is_anvil() || self.is_grindstone()))
            && click.input != ContainerInput::QuickCraft
            && (click.input != ContainerInput::Clone || (self.is_cartography() && creative))
        {
            if self.merchant.is_some() {
                self.take_trade(inventory, click, registry, &mut result)?;
            } else if self.is_cartography() {
                self.take_cartography(inventory, click, registry, &mut result)?;
            } else if self.is_loom() {
                self.take_loom(inventory, click, registry, &mut result)?;
            } else if self.is_stonecutter() {
                self.take_stonecut(inventory, click, registry, &mut result)?;
            } else if self.is_smithing() {
                self.take_smithing(inventory, click, registry, &mut result)?;
            } else if self.is_grindstone() {
                self.take_grindstone(inventory, click, registry, &mut result)?;
            } else if let Some(xp) = xp {
                self.take_repair(inventory, click, creative, registry, xp, &mut result)?;
            }
        } else {
            if !bundle.handled() {
                action::apply(self, inventory, click, creative, registry, xp, &mut result)?;
            }
            if self.is_cartography()
                && (self.top[..2] != old.top[..2]
                    || (old.drag.is_none()
                        && matches!(click.slot, 0 | 1)
                        && click.input == ContainerInput::Pickup
                        && matches!(click.button, 0 | 1)))
            {
                self.refresh_cartography()?;
            }
            if !bundle.in_place()
                && self.is_crafting()
                && let Some(book) = recipes
            {
                self.input_updates(&old, click, book, registry, &mut result, prepare)?;
            }
        }
        if bundle.finish(self, registry, &mut result)?
            && self.is_crafting()
            && let Some(book) = recipes
        {
            // BundleItem.broadcastChangesOnContainerMenu calls slotsChanged
            // even on a refused insertion or an empty extraction.
            self.preview(book, registry)?;
            self.prepare_grid(book, prepare)?;
            result.crafting_previews.push(self.top[0].clone());
        }
        if self.is_loom()
            && (self.top[..3] != old.top[..3]
                || (old.drag.is_none()
                    && matches!(click.slot, 0..=2)
                    && click.input == ContainerInput::Pickup
                    && matches!(click.button, 0 | 1)))
        {
            // AbstractContainerMenu calls Slot.setChanged on an ordinary
            // pickup even when the input rejected the carried item.
            self.refresh_loom(&old)?;
        }
        if self.is_combiner() && self.top[..self.top.len() - 1] != old.top[..old.top.len() - 1] {
            self.refresh_combiner(&old, creative, registry)?;
        }
        if self.is_enchanting() && self.top != old.top {
            self.refresh_offers(registry)?;
        }
        if self.is_crafter() && self.top != old.top {
            self.crafter_result(recipes, registry)?;
        }
        if self.is_furnace() {
            let output = |menu: &Self| menu.top[2].as_ref().map_or(0, |item| item.count);
            result.furnace_taken = output(&old).saturating_sub(output(self));
        }
        if self.is_brewing() {
            // Potion slots hold one item. Transfers out (including safeTake
            // into a bundle) empty the slot. Exchanging a cursor stack with
            // the stack in the slot bypasses onTake, unlike a hotbar swap.
            result.brewed_potion |= (0..3).any(|i| {
                self.top[i].is_none()
                    && old.top[i]
                        .as_ref()
                        .is_some_and(brewing::has_potion_contents)
            });
        }
        if let Some(slot) = self.plugin_layout.and_then(PluginMenuKind::result_slot)
            && let Some(after) = &self.top[slot]
            && !old.top[slot].as_ref().is_some_and(|before| {
                after.count <= before.count
                    && after.id == before.id
                    && after.components() == before.components()
            })
        {
            *self = old;
            self.reset_drag();
            *inventory = previous;
            return Ok(Changes {
                resync: true,
                ..Changes::default()
            });
        }
        result.cursor_changed = self.cursor != old.cursor;
        for i in 0..self.slot_count() {
            if self.slot(i, inventory) != old.slot(i, &previous) {
                result.slots.push(i);
            }
        }
        for i in 0..inventory.len() {
            if inventory[i] != previous[i] {
                result.player_slots.push(i);
            }
        }
        click.compare(self, inventory, registry, &mut result);
        Ok(result)
    }

    /// Place cursor and transient crafting inputs back into a live player's
    /// inventory. Return remaining stacks for the caller's world drop path.
    pub fn close(
        &mut self,
        inventory: &mut Inventory,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Item>> {
        self.close_with_returns(inventory, registry, |_, _| {})
    }

    pub(crate) fn close_with_returns(
        &mut self,
        inventory: &mut Inventory,
        registry: &RegistrySnapshot,
        mut returned: impl FnMut(usize, &Item),
    ) -> io::Result<Vec<Item>> {
        self.validate(inventory, registry)?;
        let drops = action::close(self, inventory, registry, &mut returned);
        self.recipe_hint = None;
        self.scaled_map = None;
        self.refresh_offers(registry)?;
        self.refresh_anvil(false, registry)?;
        Ok(drops)
    }
}
