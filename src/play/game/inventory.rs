use super::*;
use crate::menu::inventory_index as menu_index;
use crate::menu::read_patch;
use crate::menu::write_hand_stack;
use crate::play::roster::Equipment;

mod equip;
mod wear;

impl Player {
    pub(super) fn creative_slot(
        &mut self,
        mut data: &[u8],
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let Some(slot) = menu_index(i16::from_be_bytes(read(&mut data)?)) else {
            return Ok(());
        };
        if self.has_transient_items() {
            return self.send_slot(session.conn, session.registry, slot);
        }
        let count = varint(&mut data, 5)?;
        if count == 0 {
            end(data)?;
            self.inventory[slot] = None;
            return Ok(());
        }
        let id = varint(&mut data, 5)?;
        let meta = session
            .registry
            .item_metadata(id)
            .ok_or_else(|| invalid("unknown creative item"))?;
        let name = session.registry.name("minecraft:item", id).unwrap();
        // The delimited patch can replace the prototype stack size.
        // read_patch validates the effective limit after decoding.
        if !meta.enabled || count > 99 || name == "minecraft:air" {
            // Leave the authoritative stack intact and undo the client's prediction.
            return self.send_slot(session.conn, session.registry, slot);
        }
        let mut stack = Item::new(name, count as u8)?;
        if !read_patch(data, session.registry, &mut stack)? {
            return self.send_slot(session.conn, session.registry, slot);
        }
        if (36..=39).contains(&slot)
            && let Some(tables) = session.armor
        {
            let mut proposal = self.inventory.clone();
            proposal[slot] = Some(stack.clone());
            if tables.stats(&proposal, session.registry).is_err() {
                return self.send_slot(session.conn, session.registry, slot);
            }
        }
        self.inventory[slot] = Some(stack);
        Ok(())
    }

    pub(super) fn equipment(&self) -> Equipment {
        [self.selected, 40, 36, 37, 38, 39].map(|i| self.inventory[i].clone())
    }

    pub(super) fn send_slot(
        &self,
        conn: &mut Socket,
        registry: &RegistrySnapshot,
        slot: usize,
    ) -> io::Result<()> {
        self.send_slot_value(conn, registry, slot, self.inventory[slot].as_ref())
    }

    pub(super) fn send_slot_value(
        &self,
        conn: &mut Socket,
        registry: &RegistrySnapshot,
        slot: usize,
        value: Option<&Item>,
    ) -> io::Result<()> {
        let mut payload = vec![slot as u8];
        write_hand_stack(
            &mut payload,
            registry,
            value,
            self.blocking_sword() == Some(slot),
        )?;
        conn.send(110, &payload)
    }

    pub(super) fn send_inventory(
        &self,
        conn: &mut Socket,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        for (index, slot) in self.inventory.iter().enumerate() {
            if slot.is_some() {
                self.send_slot(conn, registry, index)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_and_player_slots_have_separate_ordering() {
        let mut indices = (5..=45).map(|i| menu_index(i).unwrap()).collect::<Vec<_>>();
        assert_eq!(&indices[..4], &[39, 38, 37, 36]);
        assert_eq!(&indices[31..], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 40]);
        indices.sort_unstable();
        assert_eq!(indices, (0..=40).collect::<Vec<_>>());
        for i in [-1, 0, 1, 4, 46, i16::MAX] {
            assert!(menu_index(i).is_none());
        }
    }
}
