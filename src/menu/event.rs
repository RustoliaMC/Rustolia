//! Edits to the menu and player inventory observed by an event listener.
use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventMenuEdits {
    pub slots: Vec<(usize, Option<Item>)>,
    pub cursor: Option<Option<Item>>,
    pub title: Option<String>,
}

#[derive(Clone)]
pub struct TradeSelection {
    pub requested: i32,
    pub previous: i32,
    pub active: Option<usize>,
    pub top: [Option<Item>; 3],
    pub inventory: Box<Inventory>,
    pub cursor: Option<Item>,
    pub selected: usize,
    pub offers: std::sync::Arc<[crate::trading::Offer]>,
}

pub const EVENT_PLAYER_SLOT: usize = 100;

impl EventMenuEdits {
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty() && self.cursor.is_none() && self.title.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnvilDamageReply {
    pub damage: Option<u8>,
    pub menu: EventMenuEdits,
    pub repair_items: Option<i32>,
    pub cost: Option<i32>,
    pub maximum_cost: Option<i32>,
    pub bypass_levels: Option<bool>,
}

impl Menu {
    pub(crate) fn event_has_crafter_result(&self) -> bool {
        self.has_crafter_result_slot()
    }

    pub(crate) fn event_top(&self, inventory: &Inventory) -> Vec<Option<Item>> {
        let mut top = self.top.clone();
        if self.has_crafter_result_slot() {
            top.push(self.slot(45, inventory).cloned().flatten());
        }
        top
    }

    pub(crate) fn event_title_packet(
        &self,
        kind: &str,
        title: &str,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<u8>> {
        let text = crate::nbt::Tag::String(title.into());
        if let Some(layout) = self.plugin_layout {
            self.open_type_for_plugin(layout, text, registry)
        } else if matches!(kind, "DISPENSER" | "DROPPER") {
            self.open_dispenser_packet(kind == "DROPPER", Some(title), registry)
        } else {
            self.open_with_title(text, registry)
        }
    }

    pub(crate) fn apply_event_edits(
        &mut self,
        inventory: &mut Inventory,
        edits: EventMenuEdits,
        creative: bool,
        recipes: Option<&crate::crafting::RecipeBook>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let old = self.clone();
        let mut output = Vec::new();
        let mut inputs = false;
        for (slot, stack) in edits.slots {
            if let Some(index) = slot.checked_sub(EVENT_PLAYER_SLOT) {
                *inventory.get_mut(index).ok_or_else(|| invalid("event player inventory slot"))? = stack;
                continue;
            }
            if slot >= self.slot_count() {
                return Err(invalid("event inventory slot outside menu"));
            }
            if let Some(index) = self.player_index(slot) {
                inventory[index] = stack;
            } else if self.is_combined_output(slot) || self.is_crafting() && slot == 0
                || self.has_crafter_result_slot() && slot == 45
            {
                output.push((slot, stack));
            } else if let Some(item) = self.top.get_mut(slot) {
                inputs |= *item != stack;
                *item = stack;
            } else {
                return Err(invalid("event inventory slot outside container"));
            }
        }
        if let Some(cursor) = edits.cursor {
            self.cursor = cursor;
        }
        self.validate(inventory, registry)?;
        if inputs {
            self.drag = None;
            self.refresh_combiner(&old, creative, registry)?;
            if self.is_crafting() && let Some(recipes) = recipes {
                self.preview(recipes, registry)?;
            }
            if self.is_crafter() {
                self.crafter_result(recipes, registry)?;
            }
            if self.is_cartography() {
                self.refresh_cartography()?;
            } else if self.is_loom() {
                self.refresh_loom(&old)?;
            } else if self.is_enchanting() {
                self.refresh_offers(registry)?;
            }
        }
        for (slot, stack) in output {
            if slot == 45 && let Some(crafter) = &mut self.crafter {
                crafter.result = stack;
            } else if slot < self.top.len() {
                self.top[slot] = stack;
                self.prepared_from = None;
            }
        }
        self.validate(inventory, registry)
    }
}

#[test]
fn event_menu_edits_apply_to_top_slots_storage_equipment_and_cursor() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let mut menu = Menu::hopper(2, vec![None; 5])?;
    let mut inventory = std::array::from_fn(|_| None);
    let stack = |count| Item::new("stone", count).map(Some);
    inventory[40] = stack(1)?;
    menu.apply_event_edits(
        &mut inventory,
        EventMenuEdits {
            slots: vec![(4, stack(2)?), (5, stack(3)?), (EVENT_PLAYER_SLOT + 40, None)],
            cursor: Some(stack(4)?),
            title: None,
        },
        false,
        None,
        &registry,
    )?;
    assert_eq!(menu.container()[4], stack(2)?);
    assert_eq!(inventory[9], stack(3)?);
    assert!(inventory[40].is_none());
    assert_eq!(menu.cursor().unwrap().count, 4);
    Ok(())
}
