use super::{Inventory, Menu};
use crate::furnace::{Furnace, Furnaces};
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

pub const SET_DATA: u32 = 19;

impl Menu {
    pub fn furnace(id: u8, furnace: &Furnace, tables: Arc<Furnaces>) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("furnace needs a positive container ID"));
        }
        Ok(Self {
            id,
            top: furnace.slots().to_vec(),
            furnace: Some((furnace.kind(), tables)),
            ..Self::inventory()
        })
    }

    pub fn is_furnace(&self) -> bool {
        self.furnace.is_some()
    }

    pub(crate) fn accepts_cooking_recipe(&self, recipe: &str) -> bool {
        self.furnace
            .as_ref()
            .is_some_and(|(kind, tables)| tables.supports_placement(*kind, recipe))
    }

    /// Stage a furnace recipe-book request. True requests the ghost display.
    /// Only publish these slots after the block owner accepts the revision.
    pub fn place_cooking_recipe(
        &mut self,
        inventory: &mut Inventory,
        recipe: &str,
        use_max: bool,
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        if !self.accepts_cooking_recipe(recipe) {
            return Err(invalid("invalid recipe for cooking menu"));
        }
        self.validate(inventory, registry)?;
        let (kind, tables) = self.furnace.as_ref().expect("validated cooking menu");
        crate::crafting::arrange_cooking(
            &mut self.top,
            inventory,
            self.selected,
            use_max,
            registry,
            tables.stack_sensitive(*kind, recipe),
            |item| {
                tables
                    .recipe(*kind, item)
                    .is_some_and(|value| value.id == recipe)
            },
        )
    }

    /// ClientboundContainerSetDataPacket body. Java truncates both the data
    /// index and value to signed shorts. This does not change the menu state ID.
    pub fn furnace_data_packet(&self, index: u8, value: i32) -> io::Result<Vec<u8>> {
        if !self.is_furnace() || index >= 4 {
            return Err(invalid("invalid furnace data index"));
        }
        let mut bytes = self.close_packet();
        bytes.extend(i16::from(index).to_be_bytes());
        bytes.extend((value as i16).to_be_bytes());
        Ok(bytes)
    }
}
