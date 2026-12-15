//! LoomMenu keeps the selected index relative to the pattern tag offered
//! by the current template. The template survives every result take.
use super::*;
use crate::loom::Patterns;
use std::sync::Arc;

impl Menu {
    pub fn loom(id: u8, patterns: Arc<Patterns>) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("loom needs a positive container ID"));
        }
        Ok(Self {
            id,
            top: vec![None; 4],
            // DataSlot.standalone starts at zero until slotsChanged runs.
            loom: Some((patterns, 0)),
            ..Self::inventory()
        })
    }

    pub fn is_loom(&self) -> bool {
        self.loom.is_some()
    }

    pub fn loom_selection(&self) -> Option<i16> {
        self.loom.as_ref().map(|(_, index)| *index)
    }

    pub fn loom_data_packet(&self) -> io::Result<Vec<u8>> {
        let selection = self
            .loom_selection()
            .ok_or_else(|| invalid("expected loom"))?;
        let mut bytes = self.close_packet();
        bytes.extend(0i16.to_be_bytes());
        bytes.extend(selection.to_be_bytes());
        Ok(bytes)
    }

    pub fn loom_options(&self) -> &[String] {
        match (&self.loom, self.top.as_slice()) {
            (Some((patterns, _)), [Some(_), Some(_), template, _]) => {
                patterns.options(template.as_ref())
            }
            _ => &[],
        }
    }

    pub(super) fn reset_loom(&mut self) {
        if let Some((_, index)) = &mut self.loom {
            *index = -1;
            self.top[3] = None;
        }
    }

    // Paper accepts repeated button presses. The six-layer check lives in
    // slotsChanged; clickMenuButton calls setupResultSlot directly.
    pub fn select_loom(&mut self, button: u32) -> io::Result<bool> {
        let Some(pattern) = self.loom_options().get(button as usize) else {
            return Ok(false);
        };
        let (Some((patterns, _)), [Some(banner), Some(dye), _, _]) =
            (&self.loom, self.top.as_slice())
        else {
            return Ok(false);
        };
        let index = i16::try_from(button).map_err(|_| invalid("loom button outside data range"))?;
        let result = patterns.result(banner, dye, pattern)?;
        self.top[3] = Some(result);
        self.loom.as_mut().unwrap().1 = index;
        Ok(true)
    }

    pub(super) fn refresh_loom(&mut self, old: &Self) -> io::Result<()> {
        let choice = match self.loom_options() {
            [] => None,
            [_] => Some(0),
            options => old
                .loom_selection()
                .and_then(|index| old.loom_options().get(index as usize))
                .and_then(|previous| options.iter().position(|name| name == previous)),
        };
        if let Some(index) = choice
            && let Some(banner) = &self.top[0]
            && banner.banner_patterns()?.len() < 6
        {
            self.select_loom(index as u32)?;
        } else {
            self.reset_loom();
        }
        Ok(())
    }

    // Repeating quick moves, throw-all and each pass of pick-all can
    // take the same preview again if both inputs still have items.
    pub(super) fn consume_loom(&mut self, changes: &mut Changes) {
        for slot in &mut self.top[..2] {
            let item = slot.as_mut().expect("complete loom inputs");
            item.count -= 1;
            if item.count == 0 {
                *slot = None;
            }
        }
        changes.loom_taken = true;
        if self.top[1].is_none()
            || !self.top[0].as_ref().is_some_and(|banner| {
                banner
                    .banner_patterns()
                    .is_ok_and(|layers| layers.len() < 6)
            })
        {
            self.reset_loom();
        }
    }

    pub(super) fn take_loom(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        registry: &RegistrySnapshot,
        changes: &mut Changes,
    ) -> io::Result<()> {
        if self.drag.take().is_some() {
            return Ok(());
        }
        let repeat = click.input == ContainerInput::QuickMove
            || (click.input == ContainerInput::Throw && click.button == 1);
        while let Some(output) = self.top[3].clone() {
            if !self.move_combined_output(output, inventory, click, registry, changes)? {
                break;
            }
            self.consume_loom(changes);
            if !repeat {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::VANILLA_SNAPSHOT;
    use ContainerInput::{Pickup, PickupAll, QuickMove, Swap, Throw};

    fn click(
        menu: &mut Menu,
        inventory: &mut Inventory,
        registry: &RegistrySnapshot,
        input: ContainerInput,
        slot: i16,
        button: i8,
    ) -> io::Result<Changes> {
        let action = Click::new(menu.id(), menu.state_id().into(), slot, button, input);
        menu.click(inventory, &action, false, registry)
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn loom_restricted_slots_pick_all_and_throw_pay_per_banner() -> io::Result<()> {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
        let mut menu = Menu::loom(14, Arc::new(Patterns::load(&registry)?))?;
        let mut inv: Inventory = std::array::from_fn(|_| None);
        inv[0] = Some(Item::new("stone", 1)?);
        inv[9] = Some(Item::new("white_banner", 5)?);
        inv[10] = Some(Item::new("blue_dye", 5)?);
        click(&mut menu, &mut inv, &registry, Pickup, 4, 0)?;
        for slot in [1, 2, 3] {
            let c = click(&mut menu, &mut inv, &registry, Pickup, slot, 0)?;
            assert!(c.slots.is_empty() && !c.cursor_changed);
        }
        click(&mut menu, &mut inv, &registry, Pickup, 0, 0)?;
        click(&mut menu, &mut inv, &registry, QuickMove, 5, 0)?;
        assert!(menu.select_loom(8)? && menu.select_loom(8)?);
        assert!(!click(&mut menu, &mut inv, &registry, Swap, 3, 0)?.loom_taken);
        assert!(click(&mut menu, &mut inv, &registry, Pickup, 3, 1)?.loom_taken);
        assert!(click(&mut menu, &mut inv, &registry, PickupAll, 4, 0)?.loom_taken);
        assert_eq!(menu.cursor().unwrap().count, 3);
        assert_eq!(menu.top[0].as_ref().unwrap().count, 2);
        assert_eq!(menu.top[1].as_ref().unwrap().count, 2);
        click(&mut menu, &mut inv, &registry, Pickup, 4, 0)?;
        let c = click(&mut menu, &mut inv, &registry, Throw, 3, 1)?;
        assert!(c.loom_taken);
        assert_eq!(c.dropped.len(), 2);
        assert!(menu.top.iter().all(Option::is_none));
        assert_eq!(menu.loom_selection(), Some(-1));
        Ok(())
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn loom_full_inventory_preserves_template_and_close_returns_only_inputs() -> io::Result<()> {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
        let mut menu = Menu::loom(14, Arc::new(Patterns::load(&registry)?))?;
        let mut inv: Inventory = std::array::from_fn(|_| None);
        inv[9] = Some(Item::new("blue_banner", 3)?);
        inv[10] = Some(Item::new("red_dye", 4)?);
        inv[11] = Some(Item::new("flower_banner_pattern", 1)?);
        for slot in 4..7 {
            click(&mut menu, &mut inv, &registry, QuickMove, slot, 0)?;
        }
        let template = menu.top[2].clone();
        let mut banner = menu.top[3].clone().unwrap();
        inv[..36].fill(Some(Item::new("stone", 64)?));
        assert!(!click(&mut menu, &mut inv, &registry, QuickMove, 3, 0)?.loom_taken);
        assert_eq!(menu.top[0].as_ref().unwrap().count, 3);

        // One free spot in a matching stack allows one craft, then stops.
        banner.count = 15;
        inv[8] = Some(banner);
        assert!(click(&mut menu, &mut inv, &registry, QuickMove, 3, 0)?.loom_taken);
        assert_eq!(inv[8].as_ref().unwrap().count, 16);
        assert_eq!(menu.top[2], template);
        assert!(menu.top[3].is_some());
        let drops = menu.close(&mut inv, &registry)?;
        assert_eq!(
            drops,
            [
                Item::new("blue_banner", 2)?,
                Item::new("red_dye", 3)?,
                template.unwrap()
            ]
        );
        assert!(menu.top.iter().all(Option::is_none));
        assert!(menu.close(&mut inv, &registry)?.is_empty());
        Ok(())
    }
}
