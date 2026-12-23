use super::*;
use crate::stonecutter::{OptionDisplay, Stonecutters};
use std::sync::Arc;

impl Menu {
    pub fn stonecutter(id: u8, tables: Arc<Stonecutters>) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("stonecutter needs a positive container ID"));
        }
        // The menu starts with DataSlot.shared(new int[1], 0). The first
        // input change resets the selection to -1.
        Ok(Self {
            id,
            top: vec![None; 2],
            stonecutter: Some((tables, 0)),
            ..Self::inventory()
        })
    }

    pub fn is_stonecutter(&self) -> bool {
        self.stonecutter.is_some()
    }

    pub fn stonecutter_options(&self) -> &[OptionDisplay] {
        match (&self.stonecutter, self.top.first()) {
            (Some((tables, _)), Some(Some(item))) => tables.options(item),
            _ => &[],
        }
    }

    pub(crate) fn stonecutter_choice(&self, index: usize) -> Option<&OptionDisplay> {
        let input = self.top.first()?.as_ref()?;
        self.stonecutter_options().get(index).filter(|choice| choice.accepts(input))
    }

    pub fn stonecutter_selection(&self) -> Option<i16> {
        self.stonecutter.as_ref().map(|(_, index)| *index)
    }

    pub fn stonecutter_data_packet(&self) -> io::Result<Vec<u8>> {
        let selection = self
            .stonecutter_selection()
            .ok_or_else(|| invalid("expected stonecutter"))?;
        let mut bytes = self.close_packet();
        bytes.extend(0i16.to_be_bytes());
        bytes.extend(selection.to_be_bytes());
        Ok(bytes)
    }

    /// Ignore repeats and out-of-range button IDs. Recompute the result
    /// from the current input's filtered list, never the global list.
    pub fn select_stonecutter(&mut self, button: u32) -> bool {
        let Some(choice) = self.stonecutter_choice(button as usize) else {
            return false;
        };
        let index = button as i16;
        if self.stonecutter_selection() == Some(index) {
            return false;
        }
        self.top[1] = Some(choice.result.clone());
        self.prepared_from = None;
        self.stonecutter.as_mut().unwrap().1 = index;
        true
    }

    pub(super) fn reset_stonecutter(&mut self) {
        if let Some((_, selection)) = &mut self.stonecutter {
            *selection = -1;
            self.top[1] = None;
        }
    }

    pub(super) fn take_stonecut(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        registry: &RegistrySnapshot,
        changes: &mut Changes,
    ) -> io::Result<()> {
        if self.drag.take().is_some() {
            return Ok(());
        }
        let Some(index) = self
            .stonecutter_selection()
            .and_then(|i| usize::try_from(i).ok())
        else {
            return Ok(());
        };
        let Some(choice) = self.stonecutter_choice(index) else {
            return Ok(());
        };
        let Some(result) = self.verified_result(1, &choice.result) else {
            return Ok(());
        };
        let mut recipe = Some(choice.recipe.clone());
        let repeat = click.input == ContainerInput::QuickMove
            || (click.input == ContainerInput::Throw && click.button == 1);
        // Each complete operation consumes one item. At most one source
        // stack can be processed, even for shift-click or throw-all.
        while self.stonecutter_choice(index).is_some()
            && self.move_combined_output(result.clone(), inventory, click, registry, changes)?
        {
            *changes.crafted_items.entry(result.id.clone()).or_default() += i32::from(result.count);
            if let Some(name) = recipe.take() {
                changes.station_recipe = Some(name);
            }
            let input = self.top[0].as_mut().expect("selected stonecutter input");
            input.count -= 1;
            if input.count == 0 {
                self.top[0] = None;
                break;
            }
            if !repeat {
                break;
            }
        }
        Ok(())
    }
}
