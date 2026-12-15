use super::*;
use crate::brewing::{Brewing, BrewingStand};
use std::sync::Arc;

pub(super) fn has_potion_contents(item: &Item) -> bool {
    // Items registers PotionContents.EMPTY on these item types even
    // when the concrete stack has no component patch.
    matches!(
        item.id.as_str(),
        "minecraft:potion"
            | "minecraft:splash_potion"
            | "minecraft:lingering_potion"
            | "minecraft:tipped_arrow"
    ) || item.components().get(crate::brewing::CONTENTS).is_some()
}

impl Menu {
    pub fn brewing(id: u8, stand: &BrewingStand, tables: Arc<Brewing>) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("brewing stand needs a positive container ID"));
        }
        Ok(Self {
            id,
            top: stand.slots().to_vec(),
            brewing: Some(tables),
            ..Self::inventory()
        })
    }

    pub fn is_brewing(&self) -> bool {
        self.brewing.is_some()
    }

    pub fn brewing_data_packet(&self, index: u8, value: i32) -> io::Result<Vec<u8>> {
        if !self.is_brewing() || index >= 4 {
            return Err(invalid("invalid brewing data index"));
        }
        let mut bytes = self.close_packet();
        bytes.extend(i16::from(index).to_be_bytes());
        bytes.extend((value as i16).to_be_bytes());
        Ok(bytes)
    }
}
