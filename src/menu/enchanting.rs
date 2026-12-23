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

    pub(crate) fn refresh_offers(&mut self, registry: &RegistrySnapshot) -> io::Result<()> {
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

    pub(crate) fn enchanting_offers(&self) -> Option<&[Offer; 3]> {
        Some(&self.table.as_ref()?.offers)
    }

    pub(crate) fn edit_enchanting_offers(
        &mut self,
        mut offers: [Offer; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if let (Some(table), Some(item)) = (&mut self.table, &self.top[0]) {
            let costs = offers.each_ref().map(|offer| offer.cost);
            if table.offers.each_ref().map(|offer| offer.cost) != costs {
                let generated = table.source.offers_with_costs(
                    item, table.seed, table.bookshelves, registry, Some(costs),
                )?;
                for (offer, generated) in offers.iter_mut().zip(generated) {
                    offer.enchantments = generated.enchantments;
                }
            }
            table.offers = offers;
        }
        Ok(())
    }

    pub fn enchanting_data(&self) -> Option<[i32; 10]> {
        let table = self.table.as_ref()?;
        let mut data = [-1; 10];
        data[3] = table.seed;
        for (i, offer) in table.offers.iter().enumerate() {
            data[i] = offer.cost;
            if let Some(clue) = offer.clue {
                data[4 + i] = clue.id as i32;
                data[7 + i] = clue.level;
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
        self.enchant_with(button, xp, creative, registry, random, |item, offer| {
            Ok(Some((item.clone(), offer.clone())))
        })
    }

    pub(crate) fn enchant_with(
        &mut self,
        button: u32,
        xp: &mut Experience,
        creative: bool,
        registry: &RegistrySnapshot,
        random: &mut impl RandomSource,
        edit: impl FnOnce(&crate::player_data::Item, &Offer)
            -> io::Result<Option<(crate::player_data::Item, Offer)>>,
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
            || (!creative
                && (xp.level < offer.cost.max(price.into())
                    || !self.top[1]
                        .as_ref()
                        .is_some_and(|s| s.id == "minecraft:lapis_lazuli" && s.count >= price)))
        {
            return Ok(false);
        }
        xp.validate()?;
        let Some((input, offer)) = edit(input, offer)? else {
            return Ok(false);
        };
        if offer.enchantments.is_empty() || (!creative && xp.level < offer.cost) {
            return Ok(false);
        }
        let result = offer.apply(&input, registry)?;
        super::metadata(registry, &result)?;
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

#[test]
fn enchanting_edits_control_display_commit_and_affordability() -> io::Result<()> {
    use crate::enchanting::{Clue, Enchantment, VANILLA_ENCHANTING};
    use crate::player_data::Item;
    use crate::random::LegacyRandomSource;

    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let source = Arc::new(Enchanting::load(VANILLA_ENCHANTING, &registry)?);
    let mut xp = Experience { level: 30, seed: 7, ..Default::default() };
    let mut menu = Menu::enchanting(1, source, xp.seed, 15)?;
    menu.top[0] = Some(Item::new("book", 1)?);
    menu.top[1] = Some(Item::new("lapis_lazuli", 3)?);
    menu.refresh_offers(&registry)?;
    let mut offers = menu.enchanting_offers().unwrap().clone();
    let mending = registry.id(crate::enchantments::REGISTRY, "minecraft:mending").unwrap();
    offers[0].cost = 4;
    offers[0].clue = Some(Clue { id: mending, level: 300 });
    offers[1] = Offer::default();
    menu.edit_enchanting_offers(offers, &registry)?;
    let data = menu.enchanting_data().unwrap();
    assert_eq!([data[0], data[1], data[4], data[5], data[7]], [4, 0, mending as i32, -1, 300]);

    let mut random = LegacyRandomSource::new(42);
    let mut expected_random = LegacyRandomSource::new(42);
    let edit = |cost| move |item: &Item, offer: &Offer| {
        assert!(!offer.enchantments.is_empty());
        Ok(Some((item.clone(), Offer {
            cost,
            clue: offer.clue,
            enchantments: vec![Enchantment { id: mending, level: 3 }],
        })))
    };
    let before = xp;
    assert!(!menu.enchant_with(0, &mut xp, false, &registry, &mut random, edit(31))?);
    assert!(!menu.enchant_with(0, &mut xp, false, &registry, &mut random, |_, _| Ok(None))?);
    assert!(!menu.enchant_with(0, &mut xp, false, &registry, &mut random, |item, offer| {
        Ok(Some((item.clone(), Offer { enchantments: Vec::new(), ..offer.clone() })))
    })?);
    assert_eq!(xp, before);
    assert_eq!(menu.top[1].as_ref().unwrap().count, 3);

    assert!(menu.enchant_with(0, &mut xp, false, &registry, &mut random, edit(29))?);
    assert_eq!(xp.level, 29);
    assert_eq!(xp.seed, expected_random.next_int());
    assert_eq!(menu.top[1].as_ref().unwrap().count, 2);
    let book = menu.top[0].as_ref().unwrap();
    assert_eq!(book.id, "minecraft:enchanted_book");
    assert_eq!(book.stored_enchantment("mending"), 3);
    assert!(!menu.enchant(0, &mut xp, false, &registry, &mut random)?);
    Ok(())
}
