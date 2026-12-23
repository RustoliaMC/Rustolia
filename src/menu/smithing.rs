use super::*;
use crate::smithing::Smithing;
use std::sync::Arc;

impl Menu {
    pub fn smithing(id: u8, tables: Arc<Smithing>) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("smithing needs a positive container ID"));
        }
        Ok(Self {
            id,
            top: vec![None; 4],
            smithing: Some(tables),
            ..Self::inventory()
        })
    }

    pub fn is_smithing(&self) -> bool {
        self.smithing.is_some()
    }

    pub(crate) fn edit_smith_result(&mut self, result: Option<Item>) {
        if self.prepared_from.is_none() {
            self.prepare_output(3, result);
        } else {
            self.top[3] = result;
        }
    }

    pub fn smithing_error(&self) -> bool {
        self.is_smithing() && self.top[..3].iter().all(Option::is_some) && self.top[3].is_none()
    }

    pub fn smithing_error_packet(&self) -> io::Result<Vec<u8>> {
        if !self.is_smithing() {
            return Err(invalid("expected smithing menu"));
        }
        let mut bytes = self.close_packet();
        bytes.extend(0i16.to_be_bytes());
        bytes.extend(i16::from(self.smithing_error()).to_be_bytes());
        Ok(bytes)
    }

    fn smithing_offer(&self, registry: &RegistrySnapshot) -> io::Result<Option<(&str, Item)>> {
        match (&self.smithing, self.top.as_slice()) {
            (Some(tables), [template, Some(base), addition, _]) => {
                tables.resolve_named(template.as_ref(), base, addition.as_ref(), registry)
            }
            _ => Ok(None),
        }
    }

    pub(super) fn refresh_smithing(&mut self, registry: &RegistrySnapshot) -> io::Result<()> {
        if self.is_smithing() {
            self.top[3] = self.smithing_offer(registry)?.map(|(_, output)| output);
        }
        Ok(())
    }

    pub(super) fn take_smithing(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        registry: &RegistrySnapshot,
        changes: &mut Changes,
    ) -> io::Result<()> {
        if self.drag.take().is_some() {
            return Ok(());
        }
        if let Some((name, result)) = self
            .smithing_offer(registry)?
            .map(|(name, result)| (name.to_owned(), result))
            && let Some(result) = self.verified_result(3, &result)
            && self.move_combined_output(result.clone(), inventory, click, registry, changes)?
        {
            *changes.crafted_items.entry(result.id).or_default() += i32::from(result.count);
            changes.station_recipe = Some(name);
            // All vanilla bases are unstackable. Templates and additions
            // can have leftovers even after a shift-click on the result.
            for stack in &mut self.top[..3] {
                if let Some(item) = stack {
                    item.count -= 1;
                    if item.count == 0 {
                        *stack = None;
                    }
                }
            }
        }
        Ok(())
    }
}
