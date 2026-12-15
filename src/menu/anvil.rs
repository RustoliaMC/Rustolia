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
    repair_items: i32,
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
                repair_items: 0,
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
            station.tables.resolve(
                input,
                self.top[1].as_ref(),
                station.name.as_deref(),
                creative,
                registry,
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
            let result = self.repair(creative, registry)?;
            self.top[2] = result.result;
            self.anvil.as_mut().unwrap().cost = result.cost;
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
        self.click_internal(inventory, click, creative, registry, None, Some(xp))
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
        if offer.result != self.top[2] || Some(offer.cost) != self.anvil_cost() {
            self.refresh_anvil(creative, registry)?;
            return Ok(());
        }
        let Some(output) = offer.result else {
            return Ok(());
        };
        if !creative && xp.level < offer.cost {
            return Ok(());
        }
        if !self.move_combined_output(output, inventory, click, registry, changes)? {
            return Ok(());
        }
        if !creative {
            xp.give_levels(-offer.cost);
        }
        let station = self.anvil.as_mut().unwrap();
        station.repair_items = 0;
        if let Some(other) = self.top[1].as_mut() {
            other.count -= offer.consumed;
            // AnvilMenu writes the remainder first. The intermediate
            // createResult recomputes material cost against that stack
            // before removing the original input for AnvilDamagedEvent.
            station.repair_items = i32::from(other.count.min(offer.consumed));
            if other.count == 0 {
                self.top[1] = None;
            }
        }
        self.top[0] = None;
        changes.anvil_taken = true;
        Ok(())
    }
}
