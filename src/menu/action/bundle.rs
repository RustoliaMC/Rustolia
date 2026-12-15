//! BundleItem overrides ordinary primary and secondary clicks before the
//! cursor transfer logic. Preserve the normal result-slot payment path.
use super::*;
use crate::protocol::invalid;
use std::io;

const INSERT: &str = "minecraft:item.bundle.insert";
const FAIL: &str = "minecraft:item.bundle.insert_fail";
const REMOVE: &str = "minecraft:item.bundle.remove_one";

pub(in crate::menu) enum BundleClick {
    Pass,
    Carried,
    InSlot,
    TakeResult(Item),
}

impl BundleClick {
    pub(in crate::menu) fn handled(&self) -> bool {
        matches!(self, Self::Carried | Self::InSlot)
    }

    pub(in crate::menu) fn in_place(&self) -> bool {
        matches!(self, Self::InSlot)
    }

    pub(in crate::menu) fn finish(
        self,
        menu: &mut Menu,
        registry: &RegistrySnapshot,
        changes: &mut Changes,
    ) -> io::Result<bool> {
        match self {
            Self::Pass => return Ok(false),
            Self::TakeResult(mut bundle) => {
                // Slot.safeTake may refuse e.g. an unaffordable anvil result.
                // Only the paid, post-processed stack can enter the bundle.
                if let Some(output) = menu.cursor.take() {
                    if bundle.bundle_room(&output, registry) < output.count {
                        return Err(invalid("unexpected bundled result"));
                    }
                    add(&mut bundle, output, registry)?;
                    changes.bundle_sound = Some(INSERT);
                }
                menu.cursor = Some(bundle);
            }
            _ => {}
        }
        Ok(true)
    }
}

fn entries(stack: &Item) -> io::Result<Vec<Item>> {
    stack
        .bundle_contents()
        .ok_or_else(|| invalid("invalid bundle"))
}

fn add(bundle: &mut Item, mut incoming: Item, registry: &RegistrySnapshot) -> io::Result<()> {
    let mut contents = entries(bundle)?;
    let max = metadata(registry, &incoming)?.max_stack_size;
    if max > 1
        && let Some(i) = contents.iter().position(|item| same(item, &incoming))
    {
        incoming.count += contents.remove(i).count;
    }
    contents.insert(0, incoming);
    bundle.set_bundle_contents(&contents, false)
}

impl Menu {
    pub fn select_bundle(&mut self, inventory: &mut Inventory, slot: i32, index: i32) {
        let Ok(slot) = usize::try_from(slot) else {
            return;
        };
        let entry = match self.player_index(slot) {
            Some(i) => inventory.get_mut(i),
            None => self.top.get_mut(slot),
        };
        if let Some(Some(item)) = entry {
            item.toggle_bundle_selection(index);
        }
    }

    pub(in crate::menu) fn bundle_click(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        creative: bool,
        registry: &RegistrySnapshot,
        changes: &mut Changes,
    ) -> io::Result<BundleClick> {
        if click.input != ContainerInput::Pickup
            || !matches!(click.button, 0 | 1)
            || click.slot < 0
            || self.drag.is_some()
        {
            return Ok(BundleClick::Pass);
        }
        let mut action = Action {
            menu: self,
            inventory,
            registry,
        };
        let slot = click.slot as usize;
        if action.menu.cursor.as_ref().is_some_and(Item::is_bundle) {
            if click.button == 0 && action.get(slot).is_some() {
                return action.insert_into_carried_bundle(slot, creative, changes);
            }
            if click.button == 1 && action.get(slot).is_none() {
                return action.remove_from_carried_bundle(slot, changes);
            }
        }
        if action.get(slot).as_ref().is_some_and(Item::is_bundle) {
            return action.in_slot_bundle(slot, click.button == 1, creative, changes);
        }
        Ok(BundleClick::Pass)
    }
}

impl Action<'_> {
    fn insert_into_carried_bundle(
        &mut self,
        slot: usize,
        creative: bool,
        changes: &mut Changes,
    ) -> io::Result<BundleClick> {
        let stack = self.get(slot).as_ref().expect("filled slot");
        let bundle = self.menu.cursor.as_ref().expect("carried bundle");
        let room = bundle.bundle_room(stack, self.registry);
        // Slot.tryRemove rejects partial withdrawals from output slots.
        changes.bundle_sound = Some(FAIL);
        if room == 0
            || (!creative && self.bound(slot))
            || (room < stack.count && self.limit(slot, stack, self.meta(stack)) == 0)
        {
            return Ok(BundleClick::Carried);
        }
        if (self.menu.is_crafting() && slot == 0) || self.menu.is_combined_output(slot) {
            return Ok(BundleClick::TakeResult(self.menu.cursor.take().unwrap()));
        }
        let incoming = split(self.get_mut(slot), room).expect("nonempty transfer");
        add(self.menu.cursor.as_mut().unwrap(), incoming, self.registry)?;
        changes.bundle_sound = Some(INSERT);
        Ok(BundleClick::Carried)
    }

    fn remove_from_carried_bundle(
        &mut self,
        slot: usize,
        changes: &mut Changes,
    ) -> io::Result<BundleClick> {
        if let Some(item) = self.menu.cursor.as_mut().unwrap().remove_from_bundle()? {
            let max = self.limit(slot, &item, self.meta(&item));
            let mut stack = Some(item);
            *self.get_mut(slot) = split(&mut stack, max);
            if let Some(rest) = stack {
                add(self.menu.cursor.as_mut().unwrap(), rest, self.registry)?;
            } else {
                changes.bundle_sound = Some(REMOVE);
            }
        }
        Ok(BundleClick::Carried)
    }

    fn in_slot_bundle(
        &mut self,
        slot: usize,
        secondary: bool,
        creative: bool,
        changes: &mut Changes,
    ) -> io::Result<BundleClick> {
        let stack = self.get(slot).as_ref().unwrap();
        if secondary != self.menu.cursor.is_none() {
            // An ordinary pickup or swap clears the scroll selection.
            self.get_mut(slot)
                .as_mut()
                .unwrap()
                .toggle_bundle_selection(-1);
            return Ok(BundleClick::Pass);
        }
        let allow =
            (creative || !self.bound(slot)) && self.limit(slot, stack, self.meta(stack)) > 0;
        if let Some(other) = &self.menu.cursor {
            let room = stack.bundle_room(other, self.registry);
            if allow && room > 0 {
                let incoming = split(&mut self.menu.cursor, room).expect("nonempty transfer");
                let registry = self.registry;
                add(self.get_mut(slot).as_mut().unwrap(), incoming, registry)?;
                changes.bundle_sound = Some(INSERT);
            } else {
                changes.bundle_sound = Some(FAIL);
            }
        } else if allow
            && let Some(item) = self.get_mut(slot).as_mut().unwrap().remove_from_bundle()?
        {
            self.menu.cursor = Some(item);
            changes.bundle_sound = Some(REMOVE);
        }
        Ok(BundleClick::InSlot)
    }
}
