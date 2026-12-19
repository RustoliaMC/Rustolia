//! The block supplies location and validity. The menu owns a visible
//! prefix of one player's EnderItems, unrelated to the world save.
use super::*;
use crate::menu::EnderRows;

#[derive(Clone, Copy)]
pub(super) struct Screen {
    pub pos: [i32; 3],
    pub revision: u64,
}

pub(super) fn exists(session: &Session<'_>, [x, y, z]: [i32; 3]) -> bool {
    session
        .view
        .chunk(ChunkPos::new(x >> 4, z >> 4))
        .is_some_and(|chunk| {
            chunk.ender_chest(x, y, z).is_ok()
                && (!(session.world.copied() && !session.world.in_place_java())
                    || chunk.accepts_copied_ender([x, y, z], session.registry))
        })
}

fn rows(session: &Session<'_>) -> io::Result<Option<EnderRows>> {
    let config = session.containers;
    if config.ender_chest_six_rows
        && config.ender_chest_permission_rows
        && let Some(provider) = session.permissions.cloned()
    {
        let config = config.clone();
        let id = session.slot.id;
        session.slot.require_location(session.view.center)?;
        return session.slot.on_owner(&session.world.live, move || {
            EnderRows::try_resolve(&config, |key| provider(id, key))
        });
    }
    Ok(Some(EnderRows::resolve(config, |_| false)))
}

impl Player {
    pub(in crate::play::game) fn open_ender_chest(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        let [x, y, z] = pos;
        if !self.in_reach(pos)
            || !exists(session, pos)
            || (!session.world.supports_chests()
                && (!(session.world.copied() && !session.world.in_place_java())
                    || session
                        .world
                        .storage_snapshot(&session.view, pos)?
                        .is_none()))
        {
            return Ok(false);
        }
        if session.view.block([x, y + 1, z]).is_some_and(|state| {
            session
                .registry
                .chunk_metadata(&state)
                .is_none_or(|m| m.redstone_conductor)
        }) {
            return Ok(true); // a blocked lid still consumes the use
        }
        let Some(rows) = rows(session)? else {
            return Ok(true);
        };
        let id = self.menus.next_id;
        if !self.open_native_menu(session, id, pos, "Ender Chest")? {
            return Ok(true);
        }
        let Some(snapshot) = self.ender.open(rows, pos, session.registry) else {
            self.menus.next_id = id;
            self.menus.event_menu = None;
            return Ok(true);
        };
        if self.abilities.mode != GameMode::Spectator {
            let Some(viewer) = session
                .world
                .open_lid((&session.view, session.slot.id), world::OpenLid::Ender(pos))?
            else {
                self.ender.close();
                self.menus.next_id = id;
                self.menus.event_menu = None;
                return Ok(false);
            };
            self.menus.lid = Some(viewer);
            session.flush_effects(true)?;
        }
        let menu = Menu::chest(id, rows.visible, snapshot.slots)?;
        self.menus.ender = Some(Screen {
            pos,
            revision: snapshot.revision,
        });
        self.menus.active = menu;
        session.conn.send(
            menu::OPEN_SCREEN,
            &self.menus.active.open_ender_packet(session.registry)?,
        )?;
        self.sync_contents(session)?;
        self.stats.custom(session, "minecraft:open_enderchest", 1);
        Ok(true)
    }

    pub(super) fn poll_ender(
        &mut self,
        session: &mut Session<'_>,
        screen: Screen,
    ) -> io::Result<()> {
        if self.waiting || !self.within_range(screen.pos, 4.) || !exists(session, screen.pos) {
            return self.close_screen(session, true);
        }
        let Some(current) = self.ender.changed(screen.revision) else {
            return Ok(());
        };
        if current.position != Some(screen.pos)
            || current.slots.len() != self.menus.active.container().len()
        {
            return self.close_screen(session, true);
        }
        self.menus.ender = Some(Screen {
            pos: screen.pos,
            revision: current.revision,
        });
        for (i, stack) in current.slots.into_iter().enumerate() {
            if self.menus.active.set_container_slot(i, stack)? {
                let packet = self
                    .menus
                    .active
                    .slot_sync(i, &self.inventory, session.registry)?;
                session.conn.send(menu::SET_SLOT, &packet)?;
            }
        }
        Ok(())
    }
}
