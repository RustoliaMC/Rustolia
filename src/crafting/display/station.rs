//! RecipeManager includes station recipes in the player's book even though
//! SmithingMenu and StonecutterMenu have their own input and selection paths.
use super::*;

pub(in crate::crafting) enum Station {
    Stonecut(Ingredient, Item),
    Upgrade([Ingredient; 3], Item),
    Trim([Ingredient; 3], u32),
}

impl RecipeBook {
    pub(crate) fn station_displays(&self) -> &[CraftingDisplay] {
        &self.stations.entries
    }

    pub(crate) fn station_display(&self, id: u32) -> Option<&CraftingDisplay> {
        self.stations.lookup(id)
    }

    pub(crate) fn station_displays_for(&self, name: &str) -> &[CraftingDisplay] {
        self.stations.named(name)
    }

    pub(crate) fn station_unlocks(&self) -> &RecipeUnlocks {
        &self.station_unlocks
    }
}

impl Displays {
    pub(in crate::crafting) fn add_station(
        &mut self,
        registry: &RegistrySnapshot,
        name: &str,
        id: u32,
        show_notification: bool,
        recipe: &Station,
        group: Option<u32>,
    ) -> io::Result<()> {
        if self.entries.last().is_some_and(|entry| entry.id >= id) {
            return Err(invalid("duplicate or unordered station display"));
        }
        let (category, station, inputs) = match recipe {
            Station::Stonecut(input, _) => (
                "minecraft:stonecutter",
                "minecraft:stonecutter",
                std::slice::from_ref(input),
            ),
            Station::Upgrade(inputs, _) | Station::Trim(inputs, _) => (
                "minecraft:smithing",
                "minecraft:smithing_table",
                inputs.as_slice(),
            ),
        };
        let mut payload = Payload {
            registry,
            bytes: Vec::new(),
        };
        payload.id("minecraft:recipe_display", category)?;
        for input in inputs {
            if input.0.ids.is_empty() {
                payload.slot("minecraft:empty")?;
            } else {
                payload.input(input)?;
            }
        }
        match recipe {
            Station::Stonecut(_, output) | Station::Upgrade(_, output) => payload.result(output)?,
            // SmithingTrimDemoSlotDisplay repeats the base and material,
            // followed by a holder reference. Zero denotes an inline pattern.
            Station::Trim([_, base, material], pattern) => {
                payload.slot("minecraft:smithing_trim")?;
                payload.input(base)?;
                payload.input(material)?;
                put_varint(&mut payload.bytes, *pattern as usize + 1);
            }
        }
        payload.slot("minecraft:item")?;
        payload.id(ITEMS, station)?;
        let display = std::mem::take(&mut payload.bytes);
        put_varint(&mut payload.bytes, group.map_or(0, |n| n as usize + 1));
        payload.id("minecraft:recipe_book_category", category)?;
        payload.bytes.push(1); // Placement ingredients present.
        let ingredients = inputs.iter().filter(|input| !input.0.ids.is_empty());
        put_varint(&mut payload.bytes, ingredients.clone().count());
        for input in ingredients {
            payload.holders(input);
        }
        let index = self.entries.len();
        self.entries.push(CraftingDisplay {
            id,
            recipe: name.to_owned(),
            show_notification,
            display,
            details: payload.bytes,
        });
        self.ranges.insert(name.to_owned(), index..index + 1);
        Ok(())
    }
}
