use super::*;

impl Player {
    pub(in crate::play::game) fn open_crafter(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        if !self.in_reach(pos)
            || (!session.world.supports_chests() && !session.world.in_place_java())
        {
            return Ok(false);
        }
        let snapshot = if session.world.in_place_java() {
            session.world.mounted_machine_snapshot(&session.view, pos)?
        } else {
            session.world.storage_snapshot(&session.view, pos)?
        };
        let Some(snapshot) = snapshot else {
            return Ok(false);
        };
        let Ok(machine) = snapshot.crafter(pos, session.registry) else {
            return Ok(false);
        };
        let Ok(label) = snapshot.machine_name(pos) else {
            return Ok(false);
        };
        let id = self.menus.next_id;
        let active = Menu::crafter(
            id,
            machine,
            session.world.recipes.as_deref(),
            session.registry,
            session.world.maps.clone(),
        )?;
        if !self.prepare_inventory_open(
            session,
            &active,
            pos,
            label.as_deref().unwrap_or("Crafter"),
            "CRAFTER",
        )? {
            return Ok(true);
        }
        let open = match label {
            Some(name) => active.open_packet(&name, session.registry)?,
            None => active.open_crafter_packet(session.registry)?,
        };
        self.send_open_screen(session, open)?;
        self.menus.active = active;
        self.menus.shared = Some(SharedMenu {
            pos,
            snapshot,
            barrel: None,
            timers: None,
        });
        self.sync_contents(session)?;
        self.crafter_data(session, None)?;
        Ok(true)
    }

    fn crafter_data(&self, session: &mut Session<'_>, old: Option<[bool; 10]>) -> io::Result<()> {
        for (i, value) in self.menus.active.crafter_data().into_iter().enumerate() {
            if old.is_none_or(|before| before[i] != value) {
                let mut packet = self.menus.active.close_packet();
                packet.extend((i as i16).to_be_bytes());
                packet.extend(i16::from(value).to_be_bytes());
                session.conn.send(menu::SET_DATA, &packet)?;
            }
        }
        Ok(())
    }

    pub(super) fn poll_crafter(
        &mut self,
        session: &mut Session<'_>,
        snapshot: Arc<ChunkData>,
    ) -> io::Result<()> {
        let shared = self.menus.shared.as_mut().unwrap();
        let Ok(machine) = snapshot.crafter(shared.pos, session.registry) else {
            return self.close_screen(session, true);
        };
        let before = self.menus.active.crafter_data();
        let changed = self.menus.active.sync_crafter(
            machine,
            session.world.recipes.as_deref(),
            session.registry,
        )?;
        shared.snapshot = snapshot;
        for index in changed {
            let payload = self
                .menus
                .active
                .slot_sync(index, &self.inventory, session.registry)?;
            session.conn.send(menu::SET_SLOT, &payload)?;
        }
        self.crafter_data(session, Some(before))
    }

    pub(in crate::play::game) fn toggle_crafter_slot(
        &mut self,
        session: &mut Session<'_>,
        mut data: &[u8],
    ) -> io::Result<()> {
        let slot = varint(&mut data, 5)? as usize;
        let id = varint(&mut data, 5)?;
        let [enable] = read(&mut data)?;
        end(data)?;
        if slot >= 9
            || self.abilities.mode == GameMode::Spectator
            || id != u32::from(self.menus.active.id())
            || !self.menus.active.is_crafter()
        {
            return Ok(());
        }
        self.poll_menu(session)?;
        let Some(shared) = &self.menus.shared else {
            return Ok(());
        };
        let result = if session.world.in_place_java() {
            session.world.toggle_mounted_crafter(
                &session.view,
                shared.pos,
                shared.snapshot.clone(),
                slot,
                enable != 0,
            )?
        } else {
            session
                .world
                .write_menu_slots(
                    &session.view,
                    shared.pos,
                    shared.snapshot.clone(),
                    self.menus.active.container().to_vec(),
                    world::ContainerEdit::CrafterSlot(slot, enable != 0),
                )?
                .map(|(snapshot, _)| snapshot)
        };
        if let Some(snapshot) = result {
            return self.poll_crafter(session, snapshot);
        }
        self.poll_menu(session)?;
        if self.menus.active.is_crafter() {
            self.crafter_data(session, None)?;
        }
        Ok(())
    }
}
