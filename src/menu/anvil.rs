use super::*;
use crate::anvil::{Anvils, DENIED, Repair, filter_name};
use crate::experience::Experience;
use std::sync::Arc;

pub const RENAME_ITEM: u32 = 49;

pub fn decode_rename(mut bytes: &[u8]) -> io::Result<&str> {
    let name = crate::protocol::read_string(&mut bytes, 32767)?;
    if bytes.is_empty() {
        Ok(name)
    } else {
        Err(invalid("extra rename data"))
    }
}

#[derive(Debug, Clone)]
pub(super) struct Station {
    tables: Arc<Anvils>,
    name: Option<String>,
    cost: i32,
    original_cost: i32,
    repair_items: i32,
    repair_override: Option<i32>,
    maximum_cost: i32,
    bypass_levels: bool,
}

impl Menu {
    pub fn anvil(id: u8, tables: Arc<Anvils>) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("anvil needs a positive container ID"));
        }
        Ok(Self {
            id,
            top: vec![None; 3],
            anvil: Some(Box::new(Station {
                tables,
                name: None,
                cost: 0,
                original_cost: 0,
                repair_items: 0,
                repair_override: None,
                maximum_cost: crate::anvil::MAX_REPAIR_COST,
                bypass_levels: false,
            })),
            ..Self::inventory()
        })
    }
    pub fn is_anvil(&self) -> bool {
        self.anvil.is_some()
    }
    pub fn anvil_cost(&self) -> Option<i32> {
        self.anvil.as_ref().map(|a| a.cost)
    }

    pub(crate) fn anvil_use(&self) -> crate::anvil::AnvilUse {
        let anvil = self.anvil.as_ref().expect("active anvil");
        crate::anvil::AnvilUse {
            slots: std::array::from_fn(|i| self.top[i].clone()),
            name: anvil.name.clone(),
            repair_items: anvil.repair_items,
            cost: anvil.cost,
            maximum_cost: anvil.maximum_cost,
            bypass_levels: anvil.bypass_levels,
        }
    }

    pub(crate) fn prepare_anvil_cost(&mut self, cost: i32) {
        if let Some(station) = &mut self.anvil {
            station.cost = cost.max(DENIED);
        }
    }

    pub fn anvil_cost_packet(&self) -> io::Result<Vec<u8>> {
        let cost = self
            .anvil_cost()
            .ok_or_else(|| invalid("expected anvil menu"))?;
        let mut bytes = self.close_packet();
        bytes.extend(0i16.to_be_bytes());
        bytes.extend((cost as i16).to_be_bytes());
        Ok(bytes)
    }

    fn repair(&self, creative: bool, registry: &RegistrySnapshot) -> io::Result<Repair> {
        let station = self
            .anvil
            .as_ref()
            .ok_or_else(|| invalid("expected anvil menu"))?;
        if let Some(input) = self.top[0].as_ref() {
            station.tables.resolve_with_limits(
                input,
                self.top[1].as_ref(),
                station.name.as_deref(),
                creative,
                registry,
                (station.maximum_cost, station.bypass_levels),
            )
        } else {
            Ok(Repair {
                result: None,
                cost: DENIED,
                consumed: 0,
            })
        }
    }

    pub(super) fn refresh_anvil(
        &mut self,
        creative: bool,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if self.is_anvil() {
            self.prepared_from = None;
            let result = self.repair(creative, registry)?;
            self.top[2] = result.result;
            let station = self.anvil.as_mut().unwrap();
            station.original_cost = result.cost;
            station.cost = result.cost;
            station.repair_override = None;
        }
        Ok(())
    }

    pub(crate) fn apply_anvil_event(
        &mut self,
        inventory: &mut Inventory,
        reply: AnvilDamageReply,
        creative: bool,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let station = self.anvil.as_mut().expect("active anvil");
        if let Some(maximum) = reply.maximum_cost {
            station.maximum_cost = maximum;
        }
        if let Some(bypass) = reply.bypass_levels {
            station.bypass_levels = bypass;
        }
        if reply.maximum_cost.is_some() || reply.bypass_levels.is_some() {
            self.refresh_anvil(creative, registry)?;
        }
        self.apply_event_edits(inventory, reply.menu, creative, None, registry)?;
        let station = self.anvil.as_mut().unwrap();
        if let Some(cost) = reply.cost {
            station.cost = cost;
        }
        if let Some(amount) = reply.repair_items {
            station.repair_items = amount;
            station.repair_override = Some(amount);
        }
        Ok(())
    }

    pub fn rename(
        &mut self,
        raw: &str,
        creative: bool,
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        let Some(station) = &mut self.anvil else {
            return Ok(false);
        };
        let Some(name) = filter_name(raw) else {
            return Ok(false);
        };
        if station.name.as_ref() == Some(&name) {
            return Ok(false);
        }
        station.name = Some(name);
        self.refresh_anvil(creative, registry)?;
        Ok(true)
    }

    /// A regular click may move inputs. A result take additionally requires
    /// the player's current experience so stale level checks cannot pay out.
    pub fn click_anvil(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        creative: bool,
        registry: &RegistrySnapshot,
        xp: &mut Experience,
    ) -> io::Result<Changes> {
        if !self.is_anvil() {
            return Err(invalid("expected anvil menu"));
        }
        xp.validate()?;
        self.click_internal(inventory, click, creative, registry, None, Some(xp), None)
    }

    pub(super) fn take_repair(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        creative: bool,
        registry: &RegistrySnapshot,
        xp: &mut Experience,
        changes: &mut Changes,
    ) -> io::Result<()> {
        if self.drag.take().is_some() {
            return Ok(());
        }
        let offer = self.repair(creative, registry)?;
        if offer.cost != self.anvil.as_ref().unwrap().original_cost {
            self.refresh_anvil(creative, registry)?;
            return Ok(());
        }
        let Some(output) = offer.result.as_ref().and_then(|item| self.verified_result(2, item)) else {
            return Ok(());
        };
        let cost = self.anvil_cost().unwrap();
        if cost < 0 || !creative && xp.level < cost {
            return Ok(());
        }
        if !self.move_combined_output(output, inventory, click, registry, changes)? {
            return Ok(());
        }
        if !creative {
            xp.give_levels(-cost);
        }
        let station = self.anvil.as_mut().unwrap();
        station.repair_items = 0;
        if let Some(other) = self.top[1].as_mut() {
            let used = station.repair_override.take().map_or(offer.consumed, |count| {
                u8::try_from(count).unwrap_or(u8::MAX).min(other.count)
            });
            other.count -= used;
            // AnvilMenu writes the remainder first. The intermediate
            // createResult recomputes material cost against that stack
            // before removing the original input for AnvilDamagedEvent.
            station.repair_items = i32::from(other.count.min(used));
            if other.count == 0 {
                self.top[1] = None;
            }
        }
        self.top[0] = None;
        changes.anvil_taken = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        anvil::VANILLA_ANVIL,
        datapack::{DataPackOverlay, tests::write_pack},
        registry::VANILLA_SNAPSHOT,
    };
    use serde_json::json;

    #[test]
    fn pickup_all_checks_anvil_level_cost_and_marks_the_take() -> io::Result<()> {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
        let tables = Arc::new(Anvils::load(VANILLA_ANVIL, &registry)?);
        let mut menu = Menu::anvil(3, tables)?;
        menu.top[0] = Some(Item::new("stone", 1)?);
        assert!(menu.rename("Marker", false, &registry)?);
        let output = menu.top[2].clone().unwrap();
        menu.cursor = Some(output.clone());
        let mut inventory = std::array::from_fn(|_| None);
        let mut xp = Experience::default();
        let click = Click::new(3, 0, 3, 0, ContainerInput::PickupAll);
        assert!(!menu.click_anvil(&mut inventory, &click, false, &registry, &mut xp)?.anvil_taken);
        assert!(menu.top[0].is_some());
        let cost = menu.anvil_cost().unwrap();
        xp.level = cost;
        assert!(menu.click_anvil(&mut inventory, &click, false, &registry, &mut xp)?.anvil_taken);
        assert_eq!(xp.level, 0);
        assert!(menu.top.iter().all(Option::is_none));
        assert_eq!(menu.cursor.as_ref().unwrap().count, 2);
        Ok(())
    }

    #[test]
    fn datapack_enchantments_merge_and_charge_at_the_anvil() -> io::Result<()> {
        let base = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
        let tables = Arc::new(Anvils::load(VANILLA_ANVIL, &base)?);
        let world = tempfile::tempdir()?;
        let edge = json!({
            "description": {"text": "Edge"},
            "supported_items": "#example:blades",
            "exclusive_set": "#example:edge_conflicts",
            "weight": 1,
            "max_level": 3,
            "min_cost": {"base": 1, "per_level_above_first": 0},
            "max_cost": {"base": 20, "per_level_above_first": 0},
            "anvil_cost": 7,
            "slots": ["mainhand"]
        });
        write_pack(
            world.path(),
            "edge",
            None,
            &[
                ("example/enchantment/edge.json", &edge.to_string()),
                (
                    "example/tags/item/blades.json",
                    r#"{"values":["minecraft:diamond_sword"]}"#,
                ),
                (
                    "example/tags/enchantment/edge_conflicts.json",
                    r#"{"values":["minecraft:sharpness"]}"#,
                ),
            ],
        )?;
        let pack = DataPackOverlay::discover(world.path(), &[], &[])?;
        pack.ensure_atomic()?;
        let registry = base.with_datapacks(&pack.overlay)?;
        Anvils::load(VANILLA_ANVIL, &registry)?;

        let mut book = Item::new("enchanted_book", 1)?;
        book.set_stored_enchantment("example:edge", 2, &registry)?;
        let sword = Item::new("diamond_sword", 1)?;
        let merge =
            |left: &Item, right: &Item| tables.resolve(left, Some(right), None, false, &registry);
        let book_upgrade = merge(&book, &book)?;
        assert_eq!((book_upgrade.cost, book_upgrade.consumed), (9, 1));
        let mut max_book = book_upgrade.result.unwrap();
        assert_eq!(max_book.stored_enchantment("example:edge"), 3);
        assert_eq!(
            merge(&max_book, &max_book)?
                .result
                .unwrap()
                .stored_enchantment("example:edge"),
            3,
        );
        assert_eq!(merge(&Item::new("iron_sword", 1)?, &book)?.cost, DENIED);

        let mut menu = Menu::anvil(23, tables.clone())?;
        let mut inventory = std::array::from_fn(|_| None);
        inventory[0] = Some(sword.clone());
        inventory[1] = Some(book.clone());
        for slot in [30, 31] {
            let click = Click::new(23, 0, slot, 0, ContainerInput::QuickMove);
            menu.click(&mut inventory, &click, false, &registry)?;
        }
        assert_eq!(menu.anvil_cost(), Some(6));
        let take = Click::new(23, -1, 2, 0, ContainerInput::QuickMove);
        let mut xp = Experience {
            level: 5,
            ..Experience::default()
        };
        assert!(
            !menu
                .click_anvil(&mut inventory, &take, false, &registry, &mut xp)?
                .anvil_taken
        );
        xp.level = 10;
        assert!(
            menu.click_anvil(&mut inventory, &take, false, &registry, &mut xp)?
                .anvil_taken
        );
        assert_eq!(xp.level, 4);
        assert!(menu.container().iter().all(Option::is_none));
        let mut enchanted = inventory.iter().flatten().next().unwrap().clone();
        assert_eq!(enchanted.enchantment("example:edge"), 2);

        let item_upgrade = merge(&enchanted, &enchanted)?;
        assert_eq!(item_upgrade.cost, 23);
        assert_eq!(item_upgrade.result.unwrap().enchantment("example:edge"), 3);
        max_book.set_stored_enchantment("example:edge", 20, &registry)?;
        assert_eq!(
            merge(&sword, &max_book)?
                .result
                .unwrap()
                .enchantment("example:edge"),
            3
        );

        let mut sharpness = Item::new("enchanted_book", 1)?;
        sharpness.set_stored_enchantment("sharpness", 1, &registry)?;
        assert_eq!(merge(&enchanted, &sharpness)?.cost, DENIED);
        enchanted.set_enchantment("example:edge", 0, &registry)?;
        enchanted.set_enchantment("sharpness", 1, &registry)?;
        assert_eq!(merge(&enchanted, &book)?.cost, DENIED);
        Ok(())
    }
}
