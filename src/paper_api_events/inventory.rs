//! Inventory result and crafting events.
use super::*;

payload! { PrepareInventoryResultEvent {
    view: Handle, inventory: Handle, result: Option<ItemStack> => set_result,
} }
payload! { PrepareResultEvent: (base: PrepareInventoryResultEvent) {} }
payload! { PrepareGrindstoneEvent: (base: PrepareResultEvent) {} }
payload! { ItemCraftedEvent { player: Handle, crafted_item: ItemStack } }

/// Snapshot of the inventory-click coordinates and classification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InventoryClick {
    pub raw_slot: i32,
    pub slot: i32,
    pub slot_type: String,
    pub click_type: String,
    pub action: String,
    pub hotbar_button: Option<u8>,
    pub clicked_inventory: Option<Handle>,
}

payload! { InventoryClickEvent {
    view: Handle, inventory: Handle, player: Handle, click: InventoryClick,
    cursor: Option<ItemStack> => set_cursor, current_item: Option<ItemStack> => set_current_item,
} }
