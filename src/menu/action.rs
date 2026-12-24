pub(super) mod bundle;
#[cfg(test)]
mod cartography;

use super::{
    Changes, Click, ContainerInput, Drag, Inventory, Item, ItemMetadata, Menu, OUTSIDE,
    RegistrySnapshot, metadata,
};
use std::{io, ops::Range};

type Stack = Option<Item>;

fn same(a: &Item, b: &Item) -> bool {
    a.id == b.id && a.components() == b.components()
}

// CartographyTableMenu tests the component alone. An unknown map id can
// sit in the input without producing a result.
pub(super) fn cartography_input(item: &Item) -> Option<usize> {
    if item.map_id().is_some() {
        Some(0)
    } else if matches!(
        item.id.as_str(),
        "minecraft:paper" | "minecraft:map" | "minecraft:glass_pane"
    ) {
        Some(1)
    } else {
        None
    }
}

fn split(stack: &mut Stack, count: u8) -> Stack {
    if count == 0 {
        return None;
    }
    let source = stack.as_mut()?;
    if source.count <= count {
        return stack.take();
    }
    source.count -= count;
    let mut part = source.clone();
    part.count = count;
    Some(part)
}

pub(super) fn insert(source: &mut Stack, target: &mut Stack, count: u8, max: u8) {
    let Some(item) = source.as_ref() else {
        return;
    };
    if let Some(current) = target {
        if same(item, current) {
            let amount = count.min(max.saturating_sub(current.count)).min(item.count);
            current.count += amount;
            if amount == item.count {
                *source = None;
            } else {
                source.as_mut().unwrap().count -= amount;
            }
        }
    } else {
        *target = split(source, count.min(max));
    }
}

fn put_back(
    inventory: &mut Inventory,
    selected: usize,
    mut item: Stack,
    registry: &RegistrySnapshot,
    returned: &mut impl FnMut(usize, &Item),
) -> Stack {
    let max = metadata(registry, item.as_ref()?)
        .expect("validated stack")
        .max_stack_size;
    for i in [selected, 40].into_iter().chain(0..36) {
        if let Some(previous) = &inventory[i] {
            let old = previous.count;
            insert(&mut item, &mut inventory[i], max, max);
            let current = inventory[i].as_ref().expect("merge retains destination");
            if current.count != old {
                returned(i, current);
            }
            item.as_ref()?;
        }
    }
    if let Some(i) = inventory[..36].iter().position(Option::is_none) {
        returned(i, inventory[i].insert(item.take()?));
    }
    item
}

pub(super) fn close(
    menu: &mut Menu,
    inventory: &mut Inventory,
    registry: &RegistrySnapshot,
    returned: &mut impl FnMut(usize, &Item),
) -> Vec<Item> {
    menu.drag = None;
    let mut drops = Vec::new();
    drops.extend(put_back(
        inventory,
        menu.selected,
        menu.cursor.take(),
        registry,
        returned,
    ));
    if menu.is_crafting() || menu.is_enchanting() || menu.is_combiner() || menu.is_beacon() {
        if menu.is_stonecutter() && menu.top[0].is_some() {
            menu.reset_stonecutter();
        }
        if menu.is_loom() {
            menu.reset_loom();
        }
        if menu.is_combiner() {
            *menu.top.last_mut().expect("result slot") = None;
        }
        if menu.is_crafting() {
            menu.top[0] = None;
        }
        for input in &mut menu.top {
            drops.extend(put_back(
                inventory,
                menu.selected,
                input.take(),
                registry,
                returned,
            ));
        }
    }
    drops
}

pub(super) fn apply(
    menu: &mut Menu,
    inventory: &mut Inventory,
    click: &Click,
    creative: bool,
    registry: &RegistrySnapshot,
    xp: Option<&mut crate::experience::Experience>,
    changes: &mut Changes,
) -> io::Result<()> {
    let mut action = Action {
        menu,
        inventory,
        registry,
    };
    if click.input == ContainerInput::QuickCraft {
        action.drag(click, creative, changes);
        return Ok(());
    }
    if action.menu.drag.take().is_some() {
        return Ok(());
    }
    let button = click.button;
    let Ok(slot) = usize::try_from(click.slot) else {
        if click.slot == OUTSIDE
            && matches!(
                click.input,
                ContainerInput::Pickup | ContainerInput::QuickMove
            )
            && matches!(button, 0 | 1)
        {
            changes.dropped.extend(split(
                &mut action.menu.cursor,
                if button == 0 { u8::MAX } else { 1 },
            ));
        }
        return Ok(());
    };
    if !creative && action.bound(slot) && click.input != ContainerInput::PickupAll {
        return Ok(());
    }
    match click.input {
        ContainerInput::Pickup if matches!(button, 0 | 1) => action.pickup(slot, button == 1),
        ContainerInput::QuickMove if matches!(button, 0 | 1) => action.shift(slot),
        ContainerInput::Swap if matches!(button, 0..=8 | 40) => {
            action.swap(slot, button as usize, changes)
        }
        ContainerInput::Clone if creative && action.menu.cursor.is_none() => {
            if let Some(mut copy) = action.get(slot).clone() {
                copy.count = action.meta(&copy).max_stack_size;
                action.menu.cursor = Some(copy);
            }
        }
        ContainerInput::Throw if action.menu.cursor.is_none() => changes.dropped.extend(split(
            action.get_mut(slot),
            if button == 0 { 1 } else { u8::MAX },
        )),
        ContainerInput::PickupAll
            if (action.get(slot).is_none() || (!creative && action.bound(slot))) =>
        {
            action.gather(button != 0, creative, xp, changes)?
        }
        _ => {}
    }
    Ok(())
}

struct Action<'a> {
    menu: &'a mut Menu,
    inventory: &'a mut Inventory,
    registry: &'a RegistrySnapshot,
}

impl Action<'_> {
    fn meta(&self, item: &Item) -> ItemMetadata {
        metadata(self.registry, item).expect("validated stack")
    }
    fn get(&self, slot: usize) -> &Stack {
        self.menu
            .slot(slot, self.inventory)
            .expect("validated slot")
    }
    fn get_mut(&mut self, slot: usize) -> &mut Stack {
        match self.menu.player_index(slot) {
            Some(index) => &mut self.inventory[index],
            None => &mut self.menu.top[slot],
        }
    }

    // The result at slot 0 is reserved for crafting. Armor positions accept
    // a single item whose equippable slot matches that part of the body.
    fn limit(&self, slot: usize, item: &Item, meta: ItemMetadata) -> u8 {
        if let Some(screen) = &self.menu.crafter
            && (slot == 45 || slot < 9 && screen.disabled[slot])
        {
            return 0;
        }
        if self.menu.is_beacon() && slot == 0 {
            return u8::from(super::beacon::payment(item));
        }
        if let Some(kind) = self.menu.horse
            && slot < 2
        {
            return u8::from(crate::mobs::Horse::equippable(kind, slot, item));
        }
        if self.menu.is_shulker_box() && slot < 27 && item.is_shulker_box() {
            return 0;
        }
        if let Some(tables) = &self.menu.brewing {
            match slot {
                0..=2 => return u8::from(tables.is_bottle(item)),
                3 if !tables.is_reagent(item) => return 0,
                4 if !tables.is_fuel(item) => return 0,
                _ => (),
            }
        }
        if self.menu.is_grindstone()
            && slot < 2
            && !crate::grindstone::accepts(item, meta.max_damage != 0)
        {
            return 0;
        }
        if let Some(tables) = &self.menu.smithing
            && slot < 3
            && !tables.may_place(slot, item)
        {
            return 0;
        }
        if let Some((patterns, _)) = &self.menu.loom
            && slot < 3
            && patterns.input_slot(item) != Some(slot)
        {
            return 0;
        }
        if self.menu.is_cartography() && slot < 2 && cartography_input(item) != Some(slot) {
            return 0;
        }
        if self.menu.is_combined_output(slot) {
            return 0;
        }
        if self.menu.is_enchanting() {
            match slot {
                0 => return 1,
                1 if item.id != "minecraft:lapis_lazuli" => return 0,
                _ => (),
            }
        }
        if let Some((kind, tables)) = &self.menu.furnace {
            match slot {
                2 => return 0,
                1 if item.id == "minecraft:bucket" => return 1,
                1 if tables.fuel(*kind, item).is_none() => return 0,
                _ => (),
            }
        }
        if self.menu.is_crafting() && slot == 0 {
            return 0;
        }
        if self.menu.id == 0 && (5..=8).contains(&slot) {
            return u8::from(
                meta.equipment_slot == Some(10 - slot as u8)
                    && item.player_equipment(self.registry).is_some(),
            );
        }
        if slot < self.menu.top.len() {
            return meta
                .max_stack_size
                .min(self.menu.plugin_stack_limit.unwrap_or(u8::MAX));
        }
        meta.max_stack_size
    }

    fn pickup(&mut self, slot: usize, secondary: bool) {
        let Some(item) = self.menu.cursor.as_ref() else {
            let Some(held) = self.get(slot) else {
                return;
            };
            let count = if secondary {
                held.count.div_ceil(2)
            } else {
                held.count
            };
            self.menu.cursor = split(self.get_mut(slot), count);
            return;
        };
        let max = self.limit(slot, item, self.meta(item));
        if max == 0 {
            // Slot.tryRemove refuses a partial transfer into a nonempty
            // cursor if the slot forbids placing its own contents.
            if self.menu.is_furnace()
                && slot == 2
                && let Some(held) = self.get(slot)
                && same(held, item)
                && held.count <= self.meta(item).max_stack_size.saturating_sub(item.count)
            {
                let count = held.count;
                self.get_mut(slot).take();
                self.menu.cursor.as_mut().unwrap().count += count;
            }
            return;
        }
        let amount = if secondary { 1 } else { item.count };
        if self
            .get(slot)
            .as_ref()
            .is_some_and(|current| !same(current, item))
        {
            if item.count <= max {
                let value = self.menu.cursor.take();
                self.menu.cursor = std::mem::replace(self.get_mut(slot), value);
            }
        } else {
            let mut cursor = self.menu.cursor.take();
            insert(&mut cursor, self.get_mut(slot), amount, max);
            self.menu.cursor = cursor;
        }
    }

    fn swap(&mut self, slot: usize, index: usize, changes: &mut Changes) {
        if self.menu.player_index(slot) == Some(index) {
            return;
        }
        let Some(item) = self.inventory[index].as_ref() else {
            self.inventory[index] = self.get_mut(slot).take();
            return;
        };
        let max = self.limit(slot, item, self.meta(item));
        if max == 0 {
            return;
        }
        let source = split(&mut self.inventory[index], max);
        let target = std::mem::replace(self.get_mut(slot), source);
        // A successful swap also invokes onTake when the source replaced
        // the target with an identical bottle.
        if self.menu.is_brewing()
            && slot < 3
            && target
                .as_ref()
                .is_some_and(super::brewing::has_potion_contents)
        {
            changes.brewed_potion = true;
        }
        if self.inventory[index].is_none() {
            self.inventory[index] = target;
        } else {
            changes.dropped.extend(put_back(
                self.inventory,
                self.menu.selected,
                target,
                self.registry,
                &mut |_, _| {},
            ));
        }
    }

    fn destination(&self, slot: usize, meta: ItemMetadata) -> (Range<usize>, bool) {
        if self.menu.is_crafter() {
            return if slot < 9 {
                (9..45, true)
            } else {
                (0..9, false)
            };
        }
        if self.menu.is_beacon() {
            if slot == 0 {
                return (1..37, true);
            }
            let item = self.get(slot).as_ref().unwrap();
            return if self.menu.top[0].is_none() && item.count == 1 && super::beacon::payment(item)
            {
                (0..1, false)
            } else if slot < 28 {
                (28..37, false)
            } else {
                (1..28, false)
            };
        }
        if let Some(kind) = self.menu.horse {
            // AbstractMountInventoryMenu.quickMoveStack prefers armor,
            // then saddle, then accessible chest slots before the hotbar.
            let start = self.menu.top.len();
            if slot < start {
                return (start..start + 36, true);
            }
            let item = self.get(slot).as_ref().unwrap();
            for i in [1, 0] {
                if self.menu.top[i].is_none() && crate::mobs::Horse::equippable(kind, i, item) {
                    return (i..i + 1, false);
                }
            }
            if self.menu.top[2..].iter().any(|stack| {
                stack
                    .as_ref()
                    .is_none_or(|held| same(item, held) && held.count < meta.max_stack_size)
            }) {
                return (2..start, false);
            }
            return if slot < start + 27 {
                (start + 27..start + 36, false)
            } else {
                (start..start + 27, false)
            };
        }
        if let Some(tables) = &self.menu.brewing {
            if slot < 5 {
                return (5..41, true);
            }
            let item = self.get(slot).as_ref().unwrap();
            if tables.is_fuel(item)
                && self
                    .get(4)
                    .as_ref()
                    .is_none_or(|held| same(item, held) && held.count < meta.max_stack_size)
            {
                return (4..5, false);
            }
            if tables.is_reagent(item) {
                return (3..4, false);
            }
            if tables.is_bottle(item) {
                return (0..3, false);
            }
            return if slot < 32 {
                (32..41, false)
            } else {
                (5..32, false)
            };
        }
        if let Some((tables, _)) = &self.menu.stonecutter {
            if slot < 2 {
                return (2..38, slot == 1);
            }
            if !tables.options(self.get(slot).as_ref().unwrap()).is_empty() {
                return (0..1, false);
            }
            return if slot < 29 {
                (29..38, false)
            } else {
                (2..29, false)
            };
        }
        if let Some((patterns, _)) = &self.menu.loom {
            if slot < 4 {
                return (4..40, slot == 3);
            }
            if let Some(dest) = patterns.input_slot(self.get(slot).as_ref().unwrap()) {
                return (dest..dest + 1, false);
            }
            return if slot < 31 {
                (31..40, false)
            } else {
                (4..31, false)
            };
        }
        if let Some(tables) = &self.menu.smithing {
            if slot < 4 {
                return (4..40, slot == 3);
            }
            let item = self.get(slot).as_ref().unwrap();
            if (0..3).any(|i| self.menu.top[i].is_none() && tables.may_place(i, item)) {
                return (0..3, false);
            }
            return if slot < 31 {
                (31..40, false)
            } else {
                (4..31, false)
            };
        }
        if slot >= 3
            && (self.menu.merchant.is_some()
                || self.menu.is_cartography()
                || self.menu.is_grindstone() && self.menu.top[..2].iter().all(Option::is_some))
        {
            // A full or incompatible cartography input fails the transfer.
            // Only unrelated items move between storage and the hotbar.
            if self.menu.is_cartography()
                && let Some(dest) = cartography_input(self.get(slot).as_ref().unwrap())
            {
                return (dest..dest + 1, false);
            }
            return if slot < 30 {
                (30..39, false)
            } else {
                (3..30, false)
            };
        }
        if self.menu.is_combiner() {
            return if slot < 3 {
                (3..39, slot == 2)
            } else {
                (0..2, false)
            };
        }
        if self.menu.is_enchanting() {
            if slot < 2 {
                return (2..38, true);
            }
            if self.get(slot).as_ref().unwrap().id == "minecraft:lapis_lazuli" {
                return (1..2, true);
            }
            return (0..1, false);
        }
        if let Some((kind, tables)) = &self.menu.furnace {
            if slot < 3 {
                return (3..39, slot == 2);
            }
            let item = self.get(slot).as_ref().unwrap();
            if tables.recipe(*kind, item).is_some() {
                return (0..1, false);
            }
            if tables.fuel(*kind, item).is_some() {
                return (1..2, false);
            }
            return if slot < 30 {
                (30..39, false)
            } else {
                (3..30, false)
            };
        }
        if self.menu.is_workbench() {
            if slot < 10 {
                return (10..46, slot == 0);
            }
            let source = self.get(slot).as_ref().unwrap();
            if (1..10).any(|i| {
                self.get(i)
                    .as_ref()
                    .is_none_or(|item| same(item, source) && item.count < meta.max_stack_size)
            }) {
                return (1..10, false);
            }
            return if slot < 37 {
                (37..46, false)
            } else {
                (10..37, false)
            };
        }
        if self.menu.id != 0 {
            let size = self.menu.top.len();
            return if slot < size {
                (size..size + 36, true)
            } else {
                (0..size, false)
            };
        }
        if slot < 9 {
            return (9..45, slot == 0);
        }
        let equip = match meta.equipment_slot {
            Some(ordinal @ 2..=5) => Some(10 - usize::from(ordinal)),
            Some(1) => Some(45),
            _ => None,
        };
        if let Some(i) = equip
            && self.get(i).is_none()
            && self
                .get(slot)
                .as_ref()
                .unwrap()
                .player_equipment(self.registry)
                .is_some()
        {
            return (i..i + 1, false);
        }
        match slot {
            9..=35 => (36..45, false),
            36..=44 => (9..36, false),
            _ => (9..45, false),
        }
    }

    fn shift(&mut self, slot: usize) {
        // AbstractContainerMenu repeats quickMoveStack while the same type
        // remains, e.g. after a single stackable head auto-equips.
        while let Some(item) = self.get(slot) {
            let count = item.count;
            let meta = self.meta(item);
            let (range, reverse) = self.destination(slot, meta);
            let mut stack = self.get_mut(slot).take();
            for empty in [false, true] {
                for index in range.clone() {
                    if stack.is_none() {
                        break;
                    }
                    let dest = if reverse {
                        range.end - 1 - (index - range.start)
                    } else {
                        index
                    };
                    if self.get(dest).is_none() != empty {
                        continue;
                    }
                    let max = self.limit(dest, stack.as_ref().unwrap(), meta);
                    if max > 0 {
                        insert(&mut stack, self.get_mut(dest), max, max);
                    }
                    if empty && max > 0 {
                        break;
                    }
                }
            }
            let unchanged = stack.as_ref().is_some_and(|s| s.count == count);
            *self.get_mut(slot) = stack;
            // BrewingStandMenu returns an empty quick-move result after
            // transferring any fuel. A second click can feed the reagent slot.
            if unchanged || self.menu.is_brewing() && range.start == 4 {
                break;
            }
        }
    }

    fn bound(&self, slot: usize) -> bool {
        (self.menu.id == 0 && (5..=8).contains(&slot) || self.menu.horse.is_some() && slot < 2)
            && self
                .get(slot)
                .as_ref()
                .is_some_and(|item| item.enchantment("binding_curse") != 0)
    }

    fn gather(
        &mut self,
        reverse: bool,
        creative: bool,
        mut xp: Option<&mut crate::experience::Experience>,
        changes: &mut Changes,
    ) -> io::Result<()> {
        if self.menu.merchant.is_some() {
            // MerchantMenu.canTakeItemForPickAll rejects every slot.
            return Ok(());
        }
        let Some(mut cursor) = self.menu.cursor.take() else {
            return Ok(());
        };
        let max = self.meta(&cursor).max_stack_size;
        let size = self.menu.slot_count();
        for include_full in [false, true] {
            for i in 0..size {
                if cursor.count == max {
                    break;
                }
                let slot = if reverse { size - i - 1 } else { i };
                if (self.menu.is_crafting() && slot == 0)
                    || (self.menu.is_crafter() && slot == 45)
                    || (self.menu.is_combined_output(slot)
                        && !(self.menu.is_loom() || self.menu.is_anvil() || self.menu.is_grindstone()))
                    || (!creative && self.bound(slot))
                {
                    continue;
                }
                if let Some(item) = self.get(slot)
                    && same(item, &cursor)
                    && (include_full || item.count != max)
                    && !(self.menu.is_furnace() && slot == 2 && item.count > max - cursor.count)
                {
                    // LoomMenu inherits canTakeItemForPickAll. Each pass
                    // can collect a fresh result and pays for it via onTake.
                    if self.menu.is_loom() && slot == 3 {
                        self.menu.consume_loom(changes);
                        cursor.count += 1;
                        continue;
                    }
                    if self.menu.is_combined_output(slot) {
                        if item.count > max - cursor.count {
                            continue;
                        }
                        // Result slots reject a partial take. Use the normal
                        // pickup callbacks for validation and payment.
                        let click = Click::new(
                            self.menu.id,
                            i32::from(self.menu.state),
                            slot as i16,
                            0,
                            ContainerInput::Pickup,
                        );
                        self.menu.cursor = Some(cursor);
                        let result = if self.menu.is_grindstone() {
                            self.menu.take_grindstone(self.inventory, &click, self.registry, changes)
                        } else if let Some(xp) = xp.as_deref_mut() {
                            self.menu.take_repair(self.inventory, &click, creative, self.registry, xp, changes)
                        } else {
                            Ok(())
                        };
                        result?;
                        cursor = self.menu.cursor.take().expect("result pickup retains cursor");
                        continue;
                    }
                    let taken =
                        split(self.get_mut(slot), max - cursor.count).expect("nonempty stack");
                    cursor.count += taken.count;
                    if self.menu.is_loom() && slot < 2 && self.get(slot).is_none() {
                        // A capped 21-layer banner can match its own output.
                        // Empty inputs invalidate it before reaching slot 3.
                        self.menu.reset_loom();
                    }
                }
            }
        }
        self.menu.cursor = Some(cursor);
        Ok(())
    }

    fn can_drag(&self, slot: usize, item: &Item, meta: ItemMetadata) -> bool {
        self.limit(slot, item, meta) > 0
            && self.get(slot).as_ref().is_none_or(|held| same(held, item))
    }

    fn drag(&mut self, click: &Click, creative: bool, changes: &mut Changes) {
        let previous = self.menu.drag.take();
        if previous
            .as_ref()
            .is_some_and(|drag| drag.mode == 2 && !creative)
        {
            return;
        }
        let Some(item) = self.menu.cursor.as_ref() else {
            return;
        };
        let header = click.button as u8 & 3;
        let mode = (click.button as u8 >> 2) & 3;
        let meta = self.meta(item);
        match (previous, header) {
            (None, 0) if mode < 2 || mode == 2 && creative => {
                self.menu.drag = Some(Drag {
                    mode,
                    slots: Vec::new(),
                });
            }
            (Some(mut drag), 1) => {
                if let Ok(slot) = usize::try_from(click.slot)
                    && (drag.mode == 2 || usize::from(item.count) > drag.slots.len())
                    && self.can_drag(slot, item, meta)
                    && !drag.slots.contains(&slot)
                {
                    drag.slots.push(slot);
                }
                self.menu.drag = Some(drag);
            }
            (Some(drag), 2) if !drag.slots.is_empty() => {
                if drag.slots.len() == 1 {
                    if drag.mode < 2 && (creative || !self.bound(drag.slots[0])) {
                        self.pickup(drag.slots[0], drag.mode == 1);
                    }
                    return;
                }
                let source = item.clone();
                let mut remaining = i32::from(item.count);
                let amount = match drag.mode {
                    0 => item.count / drag.slots.len() as u8,
                    1 => 1,
                    _ => meta.max_stack_size,
                };
                let enough = drag.mode == 2 || usize::from(item.count) >= drag.slots.len();
                let mut slots = Vec::new();
                for slot in drag.slots {
                    if !enough || !self.can_drag(slot, &source, meta) {
                        continue;
                    }
                    let held = self.get(slot).as_ref().map_or(0, |s| s.count);
                    let mut result = source.clone();
                    result.count = (held + amount).min(self.limit(slot, &source, meta));
                    remaining -= i32::from(result.count) - i32::from(held);
                    slots.push(slot);
                    *self.get_mut(slot) = Some(result);
                }
                let mut cursor = source;
                cursor.count = remaining.clamp(0, i32::from(u8::MAX)) as u8;
                self.menu.cursor = (cursor.count != 0).then_some(cursor);
                changes.drag = Some(super::DragChanges {
                    right: drag.mode == 1,
                    slots,
                });
            }
            _ => {}
        }
    }
}

#[test]
fn full_storage_allows_chest_pickup_and_returns_cursor_overflow_on_close() -> std::io::Result<()> {
    let registry = crate::registry::heightmap_registry();
    let stack = Item::new("stone", 3)?;
    let mut menu = Menu::chest(1, 1, vec![Some(stack.clone())])?;
    let mut inventory = std::array::from_fn(|_| None);
    inventory[..36].fill(Some(Item::new("stone", 64)?));
    let before = inventory.clone();

    let click = Click::new(menu.id(), 0, 0, 0, ContainerInput::Pickup);
    let changes = menu.click(&mut inventory, &click, false, &registry)?;
    assert!(changes.cursor_changed);
    assert_eq!(menu.cursor(), Some(&stack));
    assert!(menu.container()[0].is_none());

    assert_eq!(menu.close(&mut inventory, &registry)?, [stack]);
    assert!(menu.cursor().is_none());
    assert_eq!(inventory, before);
    Ok(())
}

#[test]
fn custom_head_slot_accepts_one_and_quick_moves_without_swapping_on_use() -> std::io::Result<()> {
    use crate::item_components_crafting::{
        Identifier,
        equipment::{EquipmentSlot, Equippable, Sound},
        wire::StreamCodec,
    };
    use crate::nbt::Tag;
    let registry = crate::registry::component_test_registry();
    let mut gear = Equippable::new(EquipmentSlot::Head);
    gear.swappable = false;
    gear.equip_sound = Sound::Direct {
        sound_id: Identifier::parse("test:hat").unwrap(),
        range: None,
    };
    gear.shearing_sound = gear.equip_sound.clone();
    let mut item = Item::new("stone", 2)?;
    item.insert_patch_component(Item::EQUIPPABLE, Tag::ByteArray(gear.encode(&registry).unwrap()));
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    inventory[9] = Some(item.clone());
    let mut menu = Menu::inventory();
    let mut action = Action {
        menu: &mut menu,
        inventory: &mut inventory,
        registry: &registry,
    };
    let meta = action.meta(&item);
    assert_eq!(action.limit(5, &item, meta), 1);
    assert_eq!(action.limit(6, &item, meta), 0);
    action.shift(9);
    item.count = 1;
    assert_eq!(action.inventory[39].as_ref(), Some(&item));
    assert_eq!(action.inventory[0].as_ref(), Some(&item));
    assert!(action.inventory[9].is_none());

    let armor = crate::armor::Armor::from_bytes(
        serde_json::json!({
            "format": 2, "protocol": registry.protocol_version(),
            "data_version": registry.data_version(), "base": [0, 0, 0],
            "causes": [], "items": []
        }).to_string().as_bytes(),
        &registry,
    )?;
    armor.stats(action.inventory, &registry)?;
    Ok(())
}
