//! LecternMenu exposes one book and one shared page. No player slots are
//! visible until the connection returns to the personal inventory menu.
use super::*;
use crate::chunk::Lectern;

pub(super) struct Screen {
    pos: [i32; 3],
    snapshot: Arc<ChunkData>,
    pub(super) page: i32,
    hidden: Box<[Option<Item>]>,
}

impl Player {
    pub(in crate::play::game) fn open_lectern(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        if !self.in_reach(pos) {
            return Ok(false);
        }
        let [x, y, z] = pos;
        // Copied worlds require the owner's inline/editable and record checks.
        let Some(snapshot) = session.world.storage_snapshot(&session.view, pos)? else {
            return Ok(false);
        };
        let Ok(mut lectern) = snapshot.lectern(x, y, z, session.registry) else {
            return Ok(false);
        };
        if session.world.copied() && !session.world.in_place_java() {
            // Copied NBT remains untouched when a saved blank opens at -1.
            lectern.set_page(lectern.page);
        }
        let Some(book) = lectern.book else {
            return Ok(false);
        };
        let id = self.menus.next_id;
        let menu = Menu::lectern(id, book)?;
        if !self.prepare_inventory_open(session, &menu, pos, "Lectern", "LECTERN")? {
            return Ok(true);
        }
        self.send_open_screen(session, menu.open_lectern_packet(session.registry)?)?;
        self.menus.lectern = Some(Screen {
            pos,
            snapshot,
            page: lectern.page,
            hidden: self.inventory[..36].into(),
        });
        self.menus.active = menu;
        self.sync_contents(session)?;
        self.stats
            .custom(session, "minecraft:interact_with_lectern", 1);
        Ok(true)
    }

    pub(super) fn sync_lectern_data(
        &mut self,
        session: &mut Session<'_>,
        page: i32,
    ) -> io::Result<()> {
        session.conn.send(
            menu::SET_DATA,
            &self.menus.active.lectern_data_packet(page)?,
        )?;
        // AbstractContainerMenu.sendAllDataToRemote forces the offhand
        // after the initial data slots, using InventoryMenu's own state ID.
        let mut inventory = Menu::inventory_at(self.menus.inventory_state);
        let packet = inventory.slot_sync_blocking(
            45,
            &self.inventory,
            session.registry,
            self.blocking_sword(),
        )?;
        self.menus.inventory_state = inventory.state_id();
        session.conn.send(menu::SET_SLOT, &packet)
    }

    pub(super) fn restore_lectern_inventory(
        &mut self,
        session: &mut Session<'_>,
        screen: Screen,
    ) -> io::Result<()> {
        // Include grants and clears while reading as well as the taken book.
        for slot in 9..=44 {
            let index = self
                .menus
                .active
                .player_index(slot)
                .expect("inventory slot");
            if screen.hidden[index] != self.inventory[index] {
                let packet =
                    self.menus
                        .active
                        .slot_sync(slot, &self.inventory, session.registry)?;
                session.conn.send(menu::SET_SLOT, &packet)?;
            }
        }
        Ok(())
    }

    pub(super) fn poll_lectern(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let screen = self.menus.lectern.as_ref().expect("open lectern");
        if self.waiting || !self.within_range(screen.pos, 4.) {
            return self.close_screen(session, true);
        }
        let Some(snapshot) = session.view.chunk(screen.snapshot.pos()) else {
            return self.close_screen(session, true);
        };
        if Arc::ptr_eq(&snapshot, &screen.snapshot) {
            return Ok(());
        }
        let [x, y, z] = screen.pos;
        let current = if session.world.copied() && !session.world.in_place_java() {
            snapshot.copied_lectern(screen.pos, session.registry)
        } else {
            snapshot.lectern(x, y, z, session.registry).ok()
        };
        let Some(current) = current else {
            return self.close_screen(session, true);
        };
        self.menus.lectern.as_mut().unwrap().snapshot = snapshot;
        self.update_lectern(session, current)
    }

    fn update_lectern(&mut self, session: &mut Session<'_>, current: Lectern) -> io::Result<()> {
        // broadcastChanges visits slot zero before the page data and
        // ServerPlayer closes an invalid menu only after this broadcast.
        let empty = current.book.is_none();
        self.sync_slots(session, vec![current.book])?;
        let screen = self.menus.lectern.as_mut().expect("open lectern");
        if current.page != screen.page {
            screen.page = current.page;
            session.conn.send(
                menu::SET_DATA,
                &self.menus.active.lectern_data_packet(current.page)?,
            )?;
        }
        if empty {
            self.close_screen(session, true)?;
        }
        Ok(())
    }

    pub(super) fn edit_native_lectern_book(
        &mut self,
        session: &mut Session<'_>,
        book: Option<Item>,
    ) -> io::Result<()> {
        use crate::chunk_wire::ChunkIds;

        let screen = self.menus.lectern.as_ref().expect("open lectern");
        let pos @ [x, y, z] = screen.pos;
        let expected = self.menus.active.container()[0].clone();
        let mut lectern = Lectern::default();
        if lectern.set_book(book, session.registry).is_err() {
            return Ok(());
        }
        let fields = lectern.to_nbt(pos, session.registry)?;
        let Some(registry) = session.world.registry.clone() else {
            return Ok(());
        };
        let world = session.world.access();
        session.slot.on_owner(&session.world.live, move || {
            let key = ChunkPos::new(x >> 4, z >> 4);
            let chunk = world.owned_chunk(key)?;
            let state = chunk.block(x, y, z)?;
            if chunk.lectern(x, y, z, &registry).ok()?.book != expected {
                return None;
            }
            let state = state.clone()
                .with_property("powered", "false")
                .with_property("has_book", if lectern.has_book() { "true" } else { "false" });
            let id = registry.block_id(&state)?;
            world.plugin_update_tile_snapshot(pos, id, fields, false, true).ok()
        })?;
        self.poll_lectern(session)
    }

    pub(super) fn lectern_button(
        &mut self,
        session: &mut Session<'_>,
        button: u32,
    ) -> io::Result<()> {
        if !matches!(button, 1..=3 | 100..=0x7fff_ffff)
            || (button == 3
                && ((session.world.copied() && !session.world.in_place_java())
                    || !self.abilities.mode.may_build()))
        {
            return Ok(());
        }
        let screen = self.menus.lectern.as_ref().expect("open lectern");
        let expected = Lectern {
            book: self.menus.active.container()[0].clone(),
            page: screen.page,
        };
        let mut inventory = None;
        let mut overflow = None;
        if button == 3 {
            let Some(book) = expected.book.as_ref() else {
                return self.close_screen(session, true);
            };
            // Keep this proposal private until the owner approves the
            // matching book, atomic removal and any survival overflow drop.
            let mut staged = self.inventory.clone();
            let left = crate::drops::give(book, &mut staged, self.selected, session.registry)?;
            if left != 0 && self.abilities.mode != GameMode::Creative {
                overflow = Some((self.thrower(session), session.controls, left));
            }
            inventory = Some(staged);
        }
        let Some(current) = session.world.lectern_button(
            &session.view,
            screen.pos,
            session.slot,
            &expected,
            button,
            overflow,
        )?
        else {
            return self.poll_lectern(session);
        };
        if let Some(staged) = inventory {
            self.menus.queue_equipment(&self.inventory, &staged);
            self.inventory = staged;
            session.publish(self);
        }
        self.update_lectern(session, current)
    }
}
