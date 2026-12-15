//! ServerboundPickItemFromBlock / ServerboundPickItemFromEntity.
//! The held-slot notification precedes InventoryMenu.broadcastChanges.
use super::*;
use world::pick::{Request, Selection, Target};

impl Player {
    pub(super) fn pick_item(
        &mut self,
        session: &mut Session<'_>,
        packet: u32,
        mut data: &[u8],
    ) -> io::Result<()> {
        let target = if packet == 36 {
            Target::Block(crate::protocol::unpack_position(i64::from_be_bytes(read(
                &mut data,
            )?)))
        } else {
            Target::Entity(varint(&mut data, 5)? as i32)
        };
        let [flag] = read(&mut data)?;
        end(data)?;
        if self.has_transient_items() || self.menus.active.id() != 0 {
            return Ok(());
        }
        match target {
            Target::Block(pos @ [x, _, z]) => {
                if !self.in_reach(pos)
                    || session.view.chunk(ChunkPos::new(x >> 4, z >> 4)).is_none()
                {
                    return Ok(());
                }
            }
            Target::Entity(id) if id <= 0 => return Ok(()),
            _ => {}
        }
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        let request = Request {
            target,
            eye,
            creative: self.abilities.mode == GameMode::Creative,
            include_data: flag != 0,
            selected: self.selected,
            slots: self.inventory[..36].to_vec(),
            permissions: session.permissions.cloned(),
        };
        if let Some(selection) =
            session
                .world
                .pick_item(session.view.center, session.slot, request)?
        {
            self.select_pick(session, selection)?;
        }
        Ok(())
    }

    fn select_pick(&mut self, session: &mut Session<'_>, choice: Selection) -> io::Result<()> {
        let Selection {
            item,
            source,
            target,
        } = choice;
        if source.is_none() && self.abilities.mode != GameMode::Creative {
            return session.conn.send(107, &[self.selected as u8]);
        }
        let hotbar = source.is_some_and(|slot| slot < 9);
        if (!hotbar || target != self.selected)
            && self
                .life
                .active
                .as_ref()
                .is_some_and(|(active, _)| active.hand() == crate::consumption::Hand::Main)
        {
            self.cancel_use(session)?;
        }
        let mut changed = Vec::with_capacity(2);
        if let Some(slot) = source {
            if !hotbar && self.inventory[slot] != self.inventory[target] {
                self.inventory.swap(slot, target);
                changed.extend([slot, target]);
            }
        } else {
            // Inventory.addAndPickItem keeps the displaced stack in the
            // first free slot when possible, including an empty hotbar cell.
            if self.inventory[target].is_some()
                && let Some(free) = self.inventory[..36].iter().position(Option::is_none)
            {
                self.inventory.swap(free, target);
                changed.push(free);
            }
            if self.inventory[target].as_ref() != Some(&item) {
                self.inventory[target] = Some(item);
                changed.push(target);
            }
        }
        self.selected = target;
        session.conn.send(107, &[target as u8])?;
        for slot in &mut changed {
            if *slot < 9 {
                *slot += 36;
            }
        }
        changed.sort_unstable();
        for slot in changed {
            self.sync_inventory_slot(session, slot, None)?;
        }
        Ok(())
    }
}
