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

#[test]
fn pickup_all_collects_grindstone_result_and_pays_once() -> io::Result<()> {
    use crate::grindstone::VANILLA_GRINDSTONE;
    use crate::registry::VANILLA_SNAPSHOT;

    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let tables = Arc::new(Grindstones::load(VANILLA_GRINDSTONE, &registry)?);
    let mut menu = Menu::grindstone(1, tables)?;
    let mut inventory = std::array::from_fn(|_| None);
    let mut enchanted = Item::new("enchanted_book", 1)?;
    enchanted.set_stored_enchantment("minecraft:sharpness", 1, &registry)?;
    menu.top[0] = Some(enchanted);
    menu.refresh_grindstone(&registry)?;
    menu.cursor = Some(Item::new("book", 63)?);
    let gather = Click::new(1, 0, 3, 0, ContainerInput::PickupAll);
    let changes = menu.click(&mut inventory, &gather, false, &registry)?;
    assert!(changes.grindstone_taken.is_some());
    assert!(menu.top.iter().all(Option::is_none));
    assert_eq!(menu.cursor, Some(Item::new("book", 64)?));
    let changes = menu.click(&mut inventory, &gather, false, &registry)?;
    assert!(changes.grindstone_taken.is_none());
    Ok(())
}
