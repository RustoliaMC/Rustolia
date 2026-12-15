//! Bukkit inventory event payloads.

use super::{
    Block, Cancellable, Component, Event, EventKind, EventPayload, EventResult, Handle,
    InventoryView, ItemStack, PayloadError,
};
use std::collections::{BTreeMap, BTreeSet};

java_enum!(SlotType {
    Result => "RESULT",
    Crafting => "CRAFTING",
    Armor => "ARMOR",
    Container => "CONTAINER",
    Quickbar => "QUICKBAR",
    Outside => "OUTSIDE",
    Fuel => "FUEL",
});

java_enum!(InventoryType {
    Chest => "CHEST",
    Dispenser => "DISPENSER",
    Dropper => "DROPPER",
    Furnace => "FURNACE",
    Workbench => "WORKBENCH",
    Crafting => "CRAFTING",
    Enchanting => "ENCHANTING",
    Brewing => "BREWING",
    Player => "PLAYER",
    Creative => "CREATIVE",
    Merchant => "MERCHANT",
    EnderChest => "ENDER_CHEST",
    Anvil => "ANVIL",
    Smithing => "SMITHING",
    Beacon => "BEACON",
    Hopper => "HOPPER",
    ShulkerBox => "SHULKER_BOX",
    Barrel => "BARREL",
    BlastFurnace => "BLAST_FURNACE",
    Lectern => "LECTERN",
    Smoker => "SMOKER",
    Loom => "LOOM",
    Cartography => "CARTOGRAPHY",
    Grindstone => "GRINDSTONE",
    Stonecutter => "STONECUTTER",
    Composter => "COMPOSTER",
    ChiseledBookshelf => "CHISELED_BOOKSHELF",
    Shelf => "SHELF",
    Jukebox => "JUKEBOX",
    DecoratedPot => "DECORATED_POT",
    Crafter => "CRAFTER",
    SmithingNew => "SMITHING_NEW",
});

java_enum!(CloseReason {
    Unknown => "UNKNOWN",
    Teleport => "TELEPORT",
    CantUse => "CANT_USE",
    Unloaded => "UNLOADED",
    OpenNew => "OPEN_NEW",
    Player => "PLAYER",
    Disconnect => "DISCONNECT",
    Death => "DEATH",
    Plugin => "PLUGIN",
});

java_enum!(InventoryAction {
    Nothing => "NOTHING",
    PickupAll => "PICKUP_ALL",
    PickupSome => "PICKUP_SOME",
    PickupHalf => "PICKUP_HALF",
    PickupOne => "PICKUP_ONE",
    PlaceAll => "PLACE_ALL",
    PlaceSome => "PLACE_SOME",
    PlaceOne => "PLACE_ONE",
    SwapWithCursor => "SWAP_WITH_CURSOR",
    DropAllCursor => "DROP_ALL_CURSOR",
    DropOneCursor => "DROP_ONE_CURSOR",
    DropAllSlot => "DROP_ALL_SLOT",
    DropOneSlot => "DROP_ONE_SLOT",
    MoveToOtherInventory => "MOVE_TO_OTHER_INVENTORY",
    HotbarMoveAndReadd => "HOTBAR_MOVE_AND_READD",
    HotbarSwap => "HOTBAR_SWAP",
    CloneStack => "CLONE_STACK",
    CollectToCursor => "COLLECT_TO_CURSOR",
    Unknown => "UNKNOWN",
    PickupFromBundle => "PICKUP_FROM_BUNDLE",
    PickupAllIntoBundle => "PICKUP_ALL_INTO_BUNDLE",
    PickupSomeIntoBundle => "PICKUP_SOME_INTO_BUNDLE",
    PlaceFromBundle => "PLACE_FROM_BUNDLE",
    PlaceAllIntoBundle => "PLACE_ALL_INTO_BUNDLE",
    PlaceSomeIntoBundle => "PLACE_SOME_INTO_BUNDLE",
});

java_enum!(DragType {
    Single => "SINGLE",
    Even => "EVEN",
});

java_enum!(ClickType {
    Left => "LEFT",
    ShiftLeft => "SHIFT_LEFT",
    Right => "RIGHT",
    ShiftRight => "SHIFT_RIGHT",
    WindowBorderLeft => "WINDOW_BORDER_LEFT",
    WindowBorderRight => "WINDOW_BORDER_RIGHT",
    Middle => "MIDDLE",
    NumberKey => "NUMBER_KEY",
    DoubleClick => "DOUBLE_CLICK",
    Drop => "DROP",
    ControlDrop => "CONTROL_DROP",
    Creative => "CREATIVE",
    SwapOffhand => "SWAP_OFFHAND",
    Unknown => "UNKNOWN",
});

event!(BrewEvent: super::block::BlockEvent, async = base, cancel = yes(flag), {
    contents: Handle,
    results: Vec<ItemStack>,
    fuel_level: i32,
    cancelled: bool,
});
impl BrewEvent {
    pub fn new(brewer: Block, contents: Handle, results: Vec<ItemStack>, fuel_level: i32) -> Self {
        Self {
            base: super::block::BlockEvent::new(brewer),
            contents,
            results,
            fuel_level,
            cancelled: false,
        }
    }
    pub fn contents(&self) -> Handle {
        self.contents
    }
    pub fn results(&self) -> &[ItemStack] {
        &self.results
    }
    pub fn results_mut(&mut self) -> &mut Vec<ItemStack> {
        &mut self.results
    }
    pub fn fuel_level(&self) -> i32 {
        self.fuel_level
    }
}

event!(BrewingStandFuelEvent: super::block::BlockEvent, async = base, cancel = yes(flag), {
    fuel: ItemStack,
    fuel_power: i32,
    consuming: bool,
    cancelled: bool,
});
impl BrewingStandFuelEvent {
    pub fn new(brewing_stand: Block, fuel: ItemStack, fuel_power: i32) -> Self {
        Self {
            base: super::block::BlockEvent::new(brewing_stand),
            fuel,
            fuel_power,
            consuming: true,
            cancelled: false,
        }
    }
    pub fn fuel(&self) -> &ItemStack {
        &self.fuel
    }
    pub fn fuel_power(&self) -> i32 {
        self.fuel_power
    }
    pub fn set_fuel_power(&mut self, value: i32) {
        self.fuel_power = value;
    }
    pub fn is_consuming(&self) -> bool {
        self.consuming
    }
    pub fn set_consuming(&mut self, value: bool) {
        self.consuming = value;
    }
}

event!(CraftItemEvent: InventoryClickEvent, async = base, cancel = yes(base), {
    recipe: Handle,
});
impl CraftItemEvent {
    pub fn with_hotbar_button(
        recipe: Handle,
        view: InventoryView,
        kind: SlotType,
        slot: i32,
        click: ClickType,
        action: InventoryAction,
        key: i32,
    ) -> Self {
        Self {
            base: InventoryClickEvent::with_hotbar_button(view, kind, slot, click, action, key),
            recipe,
        }
    }
    pub fn recipe(&self) -> Handle {
        self.recipe
    }
    pub fn new(
        recipe: Handle,
        view: InventoryView,
        slot_type: SlotType,
        raw_slot: i32,
        click: ClickType,
        action: InventoryAction,
    ) -> Self {
        Self::with_hotbar_button(recipe, view, slot_type, raw_slot, click, action, -1)
    }
}

event!(FurnaceBurnEvent: super::block::BlockEvent, async = base, cancel = yes(flag), {
    fuel: ItemStack,
    burn_time: i32,
    burning: bool,
    consume_fuel: bool,
    cancelled: bool,
});
impl FurnaceBurnEvent {
    pub fn new(furnace: Block, fuel: ItemStack, burn_time: i32) -> Self {
        Self {
            base: super::block::BlockEvent::new(furnace),
            fuel,
            burn_time,
            burning: true,
            consume_fuel: true,
            cancelled: false,
        }
    }
    pub fn fuel(&self) -> &ItemStack {
        &self.fuel
    }
    pub fn burn_time(&self) -> i32 {
        self.burn_time
    }
    pub fn is_burning(&self) -> bool {
        self.burning
    }
    pub fn set_burning(&mut self, value: bool) {
        self.burning = value;
    }
    pub fn will_consume_fuel(&self) -> bool {
        self.consume_fuel
    }
    pub fn set_consume_fuel(&mut self, value: bool) {
        self.consume_fuel = value;
    }
    pub fn set_burn_time(&mut self, burn_time: i32) {
        self.burn_time = burn_time.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
    }
}

event!(FurnaceExtractEvent: super::block::BlockExpEvent, async = base, cancel = none, {
    player: Handle,
    item_stack: ItemStack,
    item_amount: i32,
});
impl FurnaceExtractEvent {
    pub fn new(
        player: Handle,
        block: Block,
        item_stack: ItemStack,
        item_amount: i32,
        exp: i32,
    ) -> Self {
        Self {
            base: super::block::BlockExpEvent::new(block, exp),
            player,
            item_stack,
            item_amount,
        }
    }
    pub fn player(&self) -> Handle {
        self.player
    }
    pub fn item_stack(&self) -> &ItemStack {
        &self.item_stack
    }
    pub fn item_amount(&self) -> i32 {
        self.item_amount
    }
    pub fn item_type(&self) -> &str {
        &self.item_stack.material
    }
}

event!(FurnaceSmeltEvent: super::block::BlockCookEvent, async = base, cancel = yes(base), {
});
impl FurnaceSmeltEvent {
    pub fn with_recipe(
        furnace: Block,
        source: ItemStack,
        result: ItemStack,
        recipe: Option<Handle>,
    ) -> Self {
        Self {
            base: super::block::BlockCookEvent::with_recipe(furnace, source, result, recipe),
        }
    }
    pub fn new(furnace: Block, source: ItemStack, result: ItemStack) -> Self {
        Self::with_recipe(furnace, source, result, None)
    }
}

event!(FurnaceStartSmeltEvent: super::block::InventoryBlockStartEvent, async = base, cancel = none, {
    recipe: Handle,
    total_cook_time: i32,
});
impl FurnaceStartSmeltEvent {
    pub fn new(furnace: Block, source: ItemStack, recipe: Handle, cooking_time: i32) -> Self {
        Self {
            base: super::block::InventoryBlockStartEvent::new(furnace, source),
            recipe,
            total_cook_time: cooking_time,
        }
    }
    pub fn recipe(&self) -> Handle {
        self.recipe
    }
    pub fn total_cook_time(&self) -> i32 {
        self.total_cook_time
    }
    pub fn set_total_cook_time(&mut self, value: i32) {
        self.total_cook_time = value;
    }
}

event!(InventoryClickEvent: InventoryInteractEvent, async = base, cancel = yes(base), {
    click: ClickType,
    action: InventoryAction,
    slot_type: SlotType,
    which_slot: i32,
    raw_slot: i32,
    current: Option<ItemStack>,
    hotbar_key: i32,
    creative_cursor: Option<Option<ItemStack>>,
});
impl InventoryClickEvent {
    pub fn slot_type(&self) -> SlotType {
        self.slot_type
    }
    pub fn slot(&self) -> i32 {
        self.which_slot
    }
    pub fn raw_slot(&self) -> i32 {
        self.raw_slot
    }
    pub fn hotbar_button(&self) -> i32 {
        self.hotbar_key
    }
    pub fn action(&self) -> InventoryAction {
        self.action
    }
    pub fn click(&self) -> ClickType {
        self.click
    }
    pub fn new(
        view: InventoryView,
        slot_type: SlotType,
        raw_slot: i32,
        click: ClickType,
        action: InventoryAction,
    ) -> Self {
        Self::with_hotbar_button(view, slot_type, raw_slot, click, action, -1)
    }

    pub fn with_hotbar_button(
        view: InventoryView,
        slot_type: SlotType,
        raw_slot: i32,
        click: ClickType,
        action: InventoryAction,
        hotbar_key: i32,
    ) -> Self {
        let which_slot = view.convert_slot(raw_slot);
        Self {
            base: InventoryInteractEvent::new(view),
            slot_type,
            raw_slot,
            which_slot,
            click,
            action,
            hotbar_key,
            current: None,
            creative_cursor: None,
        }
    }

    pub fn cursor(&self) -> Option<&ItemStack> {
        match &self.creative_cursor {
            Some(cursor) => cursor.as_ref(),
            None => self.transaction.cursor.as_ref(),
        }
    }
    pub fn set_cursor(&mut self, cursor: Option<ItemStack>) {
        match &mut self.creative_cursor {
            Some(creative_cursor) => *creative_cursor = cursor,
            None => self.transaction.cursor = cursor,
        }
    }

    pub fn current_item(&self) -> Option<&ItemStack> {
        if self.slot_type == SlotType::Outside {
            self.current.as_ref()
        } else {
            self.view().item_at(self.raw_slot)
        }
    }
    pub fn set_current_item(&mut self, item: Option<ItemStack>) -> Result<(), PayloadError> {
        if self.slot_type == SlotType::Outside {
            self.current = item;
            return Ok(());
        }
        let raw_slot = self.raw_slot;
        self.transaction.set_item(raw_slot, item)
    }

    pub fn clicked_inventory(&self) -> Option<Handle> {
        self.view().inventory_at(self.raw_slot)
    }
    pub fn is_right_click(&self) -> bool {
        self.click.is_right_click()
    }
    pub fn is_left_click(&self) -> bool {
        self.click.is_left_click()
    }
    pub fn is_shift_click(&self) -> bool {
        self.click.is_shift_click()
    }
}

event!(InventoryCloseEvent: InventoryEvent, async = base, cancel = none, {
    reason: CloseReason,
});
impl InventoryCloseEvent {
    pub fn with_reason(transaction: InventoryView, reason: CloseReason) -> Self {
        Self {
            base: InventoryEvent::new(transaction),
            reason,
        }
    }
    pub fn reason(&self) -> CloseReason {
        self.reason
    }
    pub fn player(&self) -> Handle {
        self.view().player
    }
    pub fn new(view: InventoryView) -> Self {
        Self::with_reason(view, CloseReason::Unknown)
    }
}

event!(InventoryCreativeEvent: InventoryClickEvent, async = base, cancel = yes(base), {
});
impl InventoryCreativeEvent {
    pub fn new(
        view: InventoryView,
        slot_type: SlotType,
        raw_slot: i32,
        item: Option<ItemStack>,
    ) -> Self {
        let mut base = InventoryClickEvent::new(
            view,
            slot_type,
            raw_slot,
            ClickType::Creative,
            InventoryAction::PlaceAll,
        );
        base.creative_cursor = Some(item);
        Self { base }
    }
}

event!(InventoryDragEvent: InventoryInteractEvent, async = base, cancel = yes(base), {
    kind: DragType,
    added_items: BTreeMap<i32, ItemStack>,
    container_slots: BTreeSet<i32>,
    old_cursor: ItemStack,
    new_cursor: Option<ItemStack>,
});
impl InventoryDragEvent {
    pub fn cursor(&self) -> Option<&ItemStack> {
        self.new_cursor.as_ref()
    }
    pub fn set_cursor(&mut self, value: Option<ItemStack>) {
        self.new_cursor = value;
    }
    pub fn old_cursor(&self) -> &ItemStack {
        &self.old_cursor
    }
    pub fn new(
        view: InventoryView,
        new_cursor: Option<ItemStack>,
        old_cursor: ItemStack,
        right: bool,
        slots: BTreeMap<i32, ItemStack>,
    ) -> Self {
        let container_slots = slots.keys().map(|&slot| view.convert_slot(slot)).collect();
        Self {
            base: InventoryInteractEvent::new(view),
            kind: if right {
                DragType::Single
            } else {
                DragType::Even
            },
            added_items: slots,
            container_slots,
            old_cursor,
            new_cursor,
        }
    }

    pub fn drag_type(&self) -> DragType {
        self.kind
    }
    pub fn new_items(&self) -> &BTreeMap<i32, ItemStack> {
        &self.added_items
    }
    pub fn raw_slots(&self) -> impl ExactSizeIterator<Item = i32> + '_ {
        self.added_items.keys().copied()
    }
    pub fn inventory_slots(&self) -> &BTreeSet<i32> {
        &self.container_slots
    }
}

event!(InventoryEvent, async = sync, cancel = none, {
    transaction: InventoryView,
});
impl InventoryEvent {
    pub fn new(transaction: InventoryView) -> Self {
        Self { transaction }
    }
    pub fn view(&self) -> &InventoryView {
        &self.transaction
    }
    pub fn inventory(&self) -> Handle {
        self.transaction.top
    }
    pub fn viewers(&self) -> &[Handle] {
        &self.transaction.viewers
    }
}

event!(InventoryInteractEvent: InventoryEvent, async = base, cancel = yes(result), {
    result: EventResult,
});
impl InventoryInteractEvent {
    pub(crate) fn new(transaction: InventoryView) -> Self {
        Self {
            base: InventoryEvent::new(transaction),
            result: EventResult::Default,
        }
    }
    pub fn set_result(&mut self, value: EventResult) {
        self.result = value;
    }
    pub fn result(&self) -> EventResult {
        self.result
    }
    pub fn who_clicked(&self) -> Handle {
        self.view().player
    }
}

event!(InventoryMoveItemEvent, async = sync, cancel = yes(flag), {
    source_inventory: Handle,
    destination_inventory: Handle,
    item_stack: ItemStack,
    did_source_initiate: bool,
    cancelled: bool,
});
impl InventoryMoveItemEvent {
    pub fn new(
        source_inventory: Handle,
        item_stack: ItemStack,
        destination_inventory: Handle,
        did_source_initiate: bool,
    ) -> Self {
        Self {
            source_inventory,
            destination_inventory,
            item_stack,
            did_source_initiate,
            cancelled: false,
        }
    }
    pub fn source(&self) -> Handle {
        self.source_inventory
    }
    pub fn item(&self) -> &ItemStack {
        &self.item_stack
    }
    pub fn destination(&self) -> Handle {
        self.destination_inventory
    }
    pub fn set_item(&mut self, item: ItemStack) {
        self.item_stack = item;
    }
    pub fn initiator(&self) -> Handle {
        if self.did_source_initiate {
            self.source_inventory
        } else {
            self.destination_inventory
        }
    }
}

event!(InventoryOpenEvent: InventoryEvent, async = base, cancel = yes(flag), {
    title_override: Option<Component>,
    cancelled: bool,
});
impl InventoryOpenEvent {
    pub fn new(transaction: InventoryView) -> Self {
        Self {
            base: InventoryEvent::new(transaction),
            title_override: None,
            cancelled: false,
        }
    }
    pub fn title_override(&self) -> Option<&Component> {
        self.title_override.as_ref()
    }
    pub fn set_title_override(&mut self, value: Option<Component>) {
        self.title_override = value;
    }
    pub fn player(&self) -> Handle {
        self.view().player
    }
}

event!(LegacyPrepareGrindstoneEvent: PrepareResultEvent, async = base, cancel = none, {
});
impl LegacyPrepareGrindstoneEvent {
    pub fn new(inventory: InventoryView, result: Option<ItemStack>) -> Self {
        Self {
            base: PrepareResultEvent::new(inventory, result),
        }
    }
}

event!(PrepareAnvilEvent: PrepareResultEvent, async = base, cancel = none, {
});
impl PrepareAnvilEvent {
    pub fn new(inventory: InventoryView, result: Option<ItemStack>) -> Self {
        Self {
            base: PrepareResultEvent::new(inventory, result),
        }
    }
}

event!(PrepareGrindstoneEvent: LegacyPrepareGrindstoneEvent, async = base, cancel = none, {
});
impl PrepareGrindstoneEvent {
    pub fn new(inventory: InventoryView, result: Option<ItemStack>) -> Self {
        Self {
            base: LegacyPrepareGrindstoneEvent::new(inventory, result),
        }
    }
}

event!(PrepareInventoryResultEvent: InventoryEvent, async = base, cancel = none, {
    result: Option<ItemStack>,
});
impl PrepareInventoryResultEvent {
    pub fn new(inventory: InventoryView, result: Option<ItemStack>) -> Self {
        Self {
            base: InventoryEvent::new(inventory),
            result,
        }
    }
    pub fn result(&self) -> Option<&ItemStack> {
        self.result.as_ref()
    }
    pub fn set_result(&mut self, value: Option<ItemStack>) {
        self.result = value;
    }
}

event!(PrepareItemCraftEvent: InventoryEvent, async = base, cancel = none, {
    repair: bool,
    matrix: Handle,
    recipe: Option<Handle>,
});
impl PrepareItemCraftEvent {
    pub fn new(
        matrix: Handle,
        view: InventoryView,
        is_repair: bool,
        recipe: Option<Handle>,
    ) -> Self {
        Self {
            base: InventoryEvent::new(view),
            repair: is_repair,
            matrix,
            recipe,
        }
    }
    pub fn inventory(&self) -> Handle {
        self.matrix
    }
    pub fn is_repair(&self) -> bool {
        self.repair
    }
    pub fn recipe(&self) -> Option<Handle> {
        self.recipe
    }
}

event!(PrepareResultEvent: PrepareInventoryResultEvent, async = base, cancel = none, {
});
impl PrepareResultEvent {
    pub fn new(inventory: InventoryView, result: Option<ItemStack>) -> Self {
        Self {
            base: PrepareInventoryResultEvent::new(inventory, result),
        }
    }
}

event!(PrepareSmithingEvent: PrepareResultEvent, async = base, cancel = none, {
});
impl PrepareSmithingEvent {
    pub fn new(inventory: InventoryView, result: Option<ItemStack>) -> Self {
        Self {
            base: PrepareResultEvent::new(inventory, result),
        }
    }
}

event!(SmithItemEvent: InventoryClickEvent, async = base, cancel = yes(base), {
});
impl SmithItemEvent {
    pub fn with_hotbar_button(
        view: InventoryView,
        kind: SlotType,
        slot: i32,
        click: ClickType,
        action: InventoryAction,
        key: i32,
    ) -> Self {
        Self {
            base: InventoryClickEvent::with_hotbar_button(view, kind, slot, click, action, key),
        }
    }
    pub fn new(
        view: InventoryView,
        slot_type: SlotType,
        raw_slot: i32,
        click: ClickType,
        action: InventoryAction,
    ) -> Self {
        Self::with_hotbar_button(view, slot_type, raw_slot, click, action, -1)
    }
}

impl ClickType {
    pub fn is_keyboard_click(self) -> bool {
        matches!(
            self,
            Self::NumberKey | Self::Drop | Self::ControlDrop | Self::SwapOffhand
        )
    }
    pub fn is_mouse_click(self) -> bool {
        matches!(
            self,
            Self::DoubleClick
                | Self::Left
                | Self::Right
                | Self::Middle
                | Self::WindowBorderLeft
                | Self::ShiftLeft
                | Self::ShiftRight
                | Self::WindowBorderRight
        )
    }
    pub fn is_creative_action(self) -> bool {
        matches!(self, Self::Middle | Self::Creative)
    }
    pub fn is_right_click(self) -> bool {
        matches!(self, Self::Right | Self::ShiftRight)
    }
    pub fn is_left_click(self) -> bool {
        matches!(
            self,
            Self::Left | Self::ShiftLeft | Self::DoubleClick | Self::Creative
        )
    }
    pub fn is_shift_click(self) -> bool {
        matches!(self, Self::ShiftLeft | Self::ShiftRight)
    }
}

impl InventoryType {
    pub const fn metadata(self) -> InventoryTypeMetadata {
        let (default_size, title, menu_type, creatable) = match self {
            Self::Chest => (27, "Chest", Some("GENERIC_9X3"), true),
            Self::Dispenser => (9, "Dispenser", Some("GENERIC_3X3"), true),
            Self::Dropper => (9, "Dropper", Some("GENERIC_3X3"), true),
            Self::Furnace => (3, "Furnace", Some("FURNACE"), true),
            Self::Workbench => (10, "Crafting", Some("CRAFTING"), true),
            Self::Crafting => (5, "Crafting", None, false),
            Self::Enchanting => (2, "Enchanting", Some("ENCHANTMENT"), true),
            Self::Brewing => (5, "Brewing", Some("BREWING_STAND"), true),
            Self::Player => (43, "Player", Some("GENERIC_9X4"), true),
            Self::Creative => (9, "Creative", None, false),
            Self::Merchant => (3, "Villager", Some("MERCHANT"), false),
            Self::EnderChest => (27, "Ender Chest", Some("GENERIC_9X3"), true),
            Self::Anvil => (3, "Repairing", Some("ANVIL"), true),
            Self::Smithing => (4, "Upgrade Gear", Some("SMITHING"), true),
            Self::Beacon => (1, "container.beacon", Some("BEACON"), true),
            Self::Hopper => (5, "Item Hopper", Some("HOPPER"), true),
            Self::ShulkerBox => (27, "Shulker Box", Some("SHULKER_BOX"), true),
            Self::Barrel => (27, "Barrel", Some("GENERIC_9X3"), true),
            Self::BlastFurnace => (3, "Blast Furnace", Some("BLAST_FURNACE"), true),
            Self::Lectern => (1, "Lectern", Some("LECTERN"), true),
            Self::Smoker => (3, "Smoker", Some("SMOKER"), true),
            Self::Loom => (4, "Loom", Some("LOOM"), true),
            Self::Cartography => (3, "Cartography Table", Some("CARTOGRAPHY_TABLE"), true),
            Self::Grindstone => (3, "Repair & Disenchant", Some("GRINDSTONE"), true),
            Self::Stonecutter => (2, "Stonecutter", Some("STONECUTTER"), true),
            Self::Composter => (1, "Composter", None, false),
            Self::ChiseledBookshelf => (6, "Chiseled Bookshelf", None, false),
            Self::Shelf => (3, "Shelf", None, false),
            Self::Jukebox => (1, "Jukebox", None, false),
            Self::DecoratedPot => (1, "Decorated Pot", None, false),
            Self::Crafter => (9, "Crafter", Some("CRAFTER_3X3"), true),
            Self::SmithingNew => (4, "Upgrade Gear", Some("SMITHING"), true),
        };
        InventoryTypeMetadata {
            default_size,
            title,
            menu_type,
            creatable,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InventoryTypeMetadata {
    pub default_size: i32,
    pub title: &'static str,
    /// Java MenuType constant supplied by the pinned API.
    pub menu_type: Option<&'static str>,
    pub creatable: bool,
}

/// Canvas default-size overrides scoped to the owning server.
#[derive(Default)]
pub struct InventorySizes {
    overrides: BTreeMap<InventoryType, i32>,
}

impl InventorySizes {
    pub fn default_size(&self, inventory: InventoryType) -> i32 {
        self.overrides
            .get(&inventory)
            .copied()
            .unwrap_or(inventory.metadata().default_size)
    }

    pub fn set_default_size(&mut self, inventory: InventoryType, size: i32) {
        self.overrides.insert(inventory, size);
    }
}
