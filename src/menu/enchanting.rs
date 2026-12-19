use super::{Menu, RegistrySnapshot};
use crate::enchanting::{Enchanting, Offer};
use crate::experience::Experience;
use crate::protocol::invalid;
use crate::random::RandomSource;
use std::io;
use std::sync::Arc;

/// Registry ID of MenuType.ENCHANTMENT in protocol 777.
pub const ENCHANTMENT: u32 = 13;

#[derive(Debug, Clone)]
pub(super) struct Table {
    source: Arc<Enchanting>,
    seed: i32,
    bookshelves: u8,
    offers: [Offer; 3],
}

impl Menu {
    pub fn enchanting(
        id: u8,
        tables: Arc<Enchanting>,
        seed: i32,
        bookshelves: u8,
    ) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("enchanting table needs a positive container ID"));
        }
        Ok(Self {
            id,
            top: vec![None; 2],
            table: Some(Box::new(Table {
                source: tables,
                seed,
                bookshelves,
                offers: std::array::from_fn(|_| Offer::default()),
            })),
            ..Self::inventory()
        })
    }

    pub fn is_enchanting(&self) -> bool {
        self.table.is_some()
    }

    /// Offer generation runs only when a slot changes. Refresh the shelf
    /// count immediately before applying a container click.
    pub fn set_bookshelves(&mut self, n: u8) {
        if let Some(table) = &mut self.table {
            table.bookshelves = n;
        }
    }

    pub(super) fn refresh_offers(&mut self, registry: &RegistrySnapshot) -> io::Result<()> {
        if let Some(table) = &mut self.table {
            table.offers = match &self.top[0] {
                None => std::array::from_fn(|_| Offer::default()),
                Some(item) => table
                    .source
                    .offers(item, table.seed, table.bookshelves, registry)?,
            };
        }
        Ok(())
    }

    pub(crate) fn clear_enchanting_offers(&mut self) {
        if let Some(table) = &mut self.table {
            table.offers = std::array::from_fn(|_| Offer::default());
        }
    }

    pub fn enchanting_data(&self) -> Option<[i32; 10]> {
        let table = self.table.as_ref()?;
        let mut data = [-1; 10];
        data[3] = table.seed;
        for (i, offer) in table.offers.iter().enumerate() {
            data[i] = offer.cost;
            if let Some(clue) = offer.clue {
                data[4 + i] = clue.id as i32;
                data[7 + i] = clue.level.into();
            }
        }
        Some(data)
    }

    pub fn enchanting_data_packet(&self, index: u8, value: i32) -> io::Result<Vec<u8>> {
        if !self.is_enchanting() || index >= 10 {
            return Err(invalid("invalid enchanting data index"));
        }
        let mut bytes = self.close_packet();
        bytes.extend(i16::from(index).to_be_bytes());
        bytes.extend((value as i16).to_be_bytes());
        Ok(bytes)
    }

    /// Commit the offer that was shown. A failed check changes neither the
    /// container, the player's experience, nor the player's random stream.
    pub fn enchant(
        &mut self,
        button: u32,
        xp: &mut Experience,
        creative: bool,
        registry: &RegistrySnapshot,
        random: &mut impl RandomSource,
    ) -> io::Result<bool> {
        let Some(table) = &mut self.table else {
            return Ok(false);
        };
        let Some(offer) = table.offers.get(button as usize) else {
            return Ok(false);
        };
        let Some(input) = self.top[0].as_ref() else {
            return Ok(false);
        };
        let price = button as u8 + 1;
        if xp.seed != table.seed
            || offer.cost <= 0
            || offer.clue.is_none()
            || offer.enchantments.is_empty()
            || (!creative
                && (xp.level < offer.cost.max(price.into())
                    || !self.top[1]
                        .as_ref()
                        .is_some_and(|s| s.id == "minecraft:lapis_lazuli" && s.count >= price)))
        {
            return Ok(false);
        }
        xp.validate()?;
        let result = offer.apply(input, registry)?;
        // Player.onEnchantmentPerformed also runs for creative players.
        // ItemStack.consume skips only the lapis charge in that mode.
        if !creative {
            let lapis = self.top[1].as_mut().unwrap();
            lapis.count -= price;
            if lapis.count == 0 {
                self.top[1] = None;
            }
        }
        xp.give_levels(-i32::from(price));
        xp.seed = random.next_int();
        self.top[0] = Some(result);
        table.seed = xp.seed;
        table.offers = std::array::from_fn(|_| Offer::default());
        Ok(true)
    }
}
