//! Private workstations with an output in their last top slot.
use super::*;

impl Menu {
    pub(super) fn is_combiner(&self) -> bool {
        self.is_anvil()
            || self.merchant.is_some()
            || self.is_cartography()
            || self.is_grindstone()
            || self.is_smithing()
            || self.is_stonecutter()
            || self.is_loom()
    }

    pub(super) fn is_combined_output(&self, slot: usize) -> bool {
        self.is_combiner() && slot == self.top.len() - 1
    }

    pub(super) fn move_combined_output(
        &mut self,
        output: Item,
        inventory: &mut Inventory,
        click: &Click,
        registry: &RegistrySnapshot,
        changes: &mut Changes,
    ) -> io::Result<bool> {
        let max = metadata(registry, &output)?.max_stack_size;
        let button = click.button;
        match click.input {
            ContainerInput::Pickup if matches!(button, 0 | 1) => {
                let mut cursor = self.cursor.clone();
                let mut remaining = Some(output);
                action::insert(&mut remaining, &mut cursor, max, max);
                if remaining.is_some() {
                    return Ok(false);
                }
                self.cursor = cursor;
            }
            ContainerInput::QuickMove if matches!(button, 0 | 1) => {
                let count = output.count;
                let mut remaining = Some(output);
                let mut next = inventory.clone();
                for empty in [false, true] {
                    for slot in (self.top.len()..self.slot_count()).rev() {
                        let dest = &mut next[self.player_index(slot).unwrap()];
                        if dest.is_none() == empty {
                            action::insert(&mut remaining, dest, max, max);
                        }
                        if remaining.is_none() {
                            break;
                        }
                    }
                }
                if let Some(rest) = remaining {
                    if rest.count == count {
                        return Ok(false);
                    }
                    // CartographyTableMenu.onTake refreshes the result
                    // after even a partial duplicate transfer. Only the
                    // stonecutter explicitly drops the leftover output.
                    if self.is_stonecutter() {
                        changes.dropped.push(rest);
                    } else if !self.is_cartography() {
                        return Ok(false);
                    }
                }
                *inventory = next;
            }
            ContainerInput::Swap
                if matches!(button, 0..=8 | 40) && inventory[button as usize].is_none() =>
            {
                inventory[button as usize] = Some(output);
            }
            ContainerInput::Throw if matches!(button, 0 | 1) && self.cursor.is_none() => {
                changes.dropped.push(output)
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
