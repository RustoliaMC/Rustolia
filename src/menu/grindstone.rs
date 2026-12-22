use super::*;
use crate::grindstone::Grindstones;
use std::sync::Arc;

impl Menu {
    pub fn grindstone(id: u8, tables: Arc<Grindstones>) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("grindstone needs a positive container ID"));
        }
        Ok(Self {
            id,
            top: vec![None; 3],
            grindstone: Some(tables),
            ..Self::inventory()
        })
    }
    pub fn is_grindstone(&self) -> bool {
        self.grindstone.is_some()
    }

    pub(super) fn refresh_grindstone(&mut self, registry: &RegistrySnapshot) -> io::Result<()> {
        if let Some(tables) = &self.grindstone {
            self.top[2] = tables
                .resolve(self.top[0].as_ref(), self.top[1].as_ref(), registry)?
                .map(|o| o.result);
        }
        Ok(())
    }

    pub(super) fn take_grindstone(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        registry: &RegistrySnapshot,
        changes: &mut Changes,
    ) -> io::Result<()> {
        if self.drag.take().is_some() {
            return Ok(());
        }
        let Some(tables) = &self.grindstone else {
            return Ok(());
        };
        let Some(offer) = tables.resolve(self.top[0].as_ref(), self.top[1].as_ref(), registry)?
        else {
            return Ok(());
        };
        let Some(output) = self.verified_result(2, &offer.result) else {
            return Ok(());
        };
        if !self.move_combined_output(output, inventory, click, registry, changes)? {
            return Ok(());
        }
        self.top.fill(None);
        changes.grindstone_taken = Some(offer.experience);
        Ok(())
    }
}
