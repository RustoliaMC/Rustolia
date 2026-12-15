//! CartographyTableMenu stores a pending operation in the result stack.
//! Only onCraftedBy allocates a new saved map, including for safeClone.
use super::*;
use crate::maps::MapStore;
use crate::player_data::MapPostProcessing;
use std::sync::Arc;

impl Menu {
    pub fn cartography(id: u8, maps: Arc<MapStore>) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("cartography table needs a positive container ID"));
        }
        Ok(Self {
            id,
            top: vec![None; 3],
            cartography: Some(maps),
            ..Self::inventory()
        })
    }

    pub fn is_cartography(&self) -> bool {
        self.cartography.is_some()
    }

    pub(super) fn refresh_cartography(&mut self) -> io::Result<()> {
        self.top[2] = None;
        let [Some(source), Some(material), _] = self.top.as_slice() else {
            return Ok(());
        };
        // The only vanilla extendable map is the filled map. Even copying
        // requires a saved map, but works at maximum scale and when locked.
        let Some(id) = source.map_id() else {
            return Ok(());
        };
        let Some(data) = self.cartography.as_ref().unwrap().get(id)? else {
            return Ok(());
        };
        let mut output = source.clone();
        output.count = 1;
        match material.id.as_str() {
            "minecraft:paper"
                if source.id == "minecraft:filled_map" && !data.locked && data.scale < 4 =>
            {
                output.set_map_post_processing(Some(MapPostProcessing::Scale))?;
            }
            "minecraft:glass_pane" if !data.locked => {
                output.set_map_post_processing(Some(MapPostProcessing::Lock))?;
            }
            "minecraft:map" => output.count = 2,
            _ => return Ok(()),
        }
        self.top[2] = Some(output);
        Ok(())
    }

    pub(super) fn take_cartography(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        registry: &RegistrySnapshot,
        changes: &mut Changes,
    ) -> io::Result<()> {
        if self.drag.take().is_some() {
            return Ok(());
        }
        let button = click.button;
        let repeat = match click.input {
            ContainerInput::Pickup if matches!(button, 0 | 1) => false,
            ContainerInput::QuickMove if matches!(button, 0 | 1) => true,
            ContainerInput::Swap
                if matches!(button, 0..=8 | 40) && inventory[button as usize].is_none() =>
            {
                false
            }
            ContainerInput::Throw if matches!(button, 0 | 1) && self.cursor.is_none() => {
                button == 1
            }
            ContainerInput::Clone if self.cursor.is_none() => false,
            _ => return Ok(()),
        };
        while let Some(mut output) = self.top[2].clone() {
            let max = metadata(registry, &output)?.max_stack_size;
            if let Some(operation) = output.map_post_processing() {
                // A pending operation cannot match an ordinary carried map.
                if click.input == ContainerInput::Pickup && self.cursor.is_some() {
                    break;
                }
                let maps = self.cartography.as_ref().unwrap();
                let source = output
                    .map_id()
                    .ok_or_else(|| invalid("missing source map ID"))?;
                let id = match operation {
                    MapPostProcessing::Scale => maps.scale(source)?,
                    MapPostProcessing::Lock => maps.lock_map(source)?,
                };
                let Some(id) = id else {
                    self.top[2] = None;
                    break;
                };
                output.set_map_post_processing(None)?;
                output.set_map_id(id)?;
                if click.input == ContainerInput::QuickMove {
                    // Java processes the actual result slot before checking
                    // inventory space. Retrying reuses this processed ID.
                    self.top[2] = Some(output.clone());
                }
            }
            if click.input == ContainerInput::Clone {
                output.count = max;
                self.cursor = Some(output);
                break;
            }
            if !self.move_combined_output(output, inventory, click, registry, changes)? {
                break;
            }
            for slot in &mut self.top[..2] {
                let stack = slot.as_mut().expect("complete cartography inputs");
                stack.count -= 1;
                if stack.count == 0 {
                    *slot = None;
                }
            }
            changes.cartography_taken = true;
            self.refresh_cartography()?;
            if !repeat {
                break;
            }
        }
        Ok(())
    }
}
