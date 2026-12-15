use super::*;
use crate::chunk::Beacon;
use crate::effects::Kind;

fn current(session: &Session<'_>, pos: [i32; 3]) -> Option<Beacon> {
    if session.world.copied() {
        return None;
    }
    let data = session
        .view
        .chunk(ChunkPos::new(pos[0] >> 4, pos[2] >> 4))?;
    data.beacon_menu(pos).ok()
}

fn choice(data: &mut &[u8], registry: &RegistrySnapshot) -> io::Result<Option<Kind>> {
    let [present] = read(data)?;
    if present == 0 {
        return Ok(None);
    }
    let id = varint(data, 5)?;
    registry
        .name("minecraft:mob_effect", id)
        .and_then(Kind::lookup)
        .map(Some)
        .ok_or_else(|| invalid("unknown beacon effect"))
}

impl Player {
    pub(in crate::play::game) fn open_beacon(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        if !self.in_reach(pos) || self.abilities.mode == GameMode::Spectator {
            return Ok(false);
        }
        let Some(beacon) = current(session, pos) else {
            return Ok(false);
        };
        let Some(label) = session
            .view
            .chunk(ChunkPos::new(pos[0] >> 4, pos[2] >> 4))
            .and_then(|data| data.machine_name(pos).ok())
        else {
            return Ok(false);
        };
        self.close_screen(session, true)?;
        let id = self.menus.next_id;
        self.menus.next_id = 1 + id % 100;
        let screen = Menu::beacon(id)?;
        let open = match label {
            Some(name) => screen.open_packet(&name, session.registry)?,
            None => screen.open_beacon_packet(session.registry)?,
        };
        session.conn.send(menu::OPEN_SCREEN, &open)?;
        self.menus.active = screen;
        self.menus.station = Some(pos);
        self.sync_contents(session)?;
        self.send_beacon(session, beacon)?;
        self.stats
            .custom(session, "minecraft:interact_with_beacon", 1);
        Ok(true)
    }

    fn send_beacon(&mut self, session: &mut Session<'_>, beacon: Beacon) -> io::Result<()> {
        for packet in self.menus.active.beacon_data(beacon, session.registry)? {
            session.conn.send(menu::SET_DATA, &packet)?;
        }
        Ok(())
    }

    pub(super) fn poll_beacon(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<()> {
        if !self.waiting
            && self.within_range(pos, 4.)
            && let Some(beacon) = current(session, pos)
        {
            return self.send_beacon(session, beacon);
        }
        self.close_screen(session, true)
    }

    pub(in crate::play::game) fn select_beacon(
        &mut self,
        session: &mut Session<'_>,
        mut data: &[u8],
    ) -> io::Result<()> {
        let primary = choice(&mut data, session.registry)?;
        let secondary = choice(&mut data, session.registry)?;
        end(data)?;
        if !self.menus.active.is_beacon() {
            return Ok(());
        }
        let Some(pos) = self.menus.station else {
            return Ok(());
        };
        self.poll_beacon(session, pos)?;
        if !self.menus.active.is_beacon() || self.abilities.mode == GameMode::Spectator {
            return Ok(());
        }
        if self.menus.active.beacon_payment().is_none() {
            return Err(invalid("beacon requires payment"));
        }
        let Some((updated, consume)) =
            session
                .world
                .select_beacon(&session.view, pos, session.slot.id, primary, secondary)?
        else {
            return self.sync_contents(session);
        };
        if consume {
            self.menus.active.take_beacon_payment();
            let packet = self
                .menus
                .active
                .slot_sync(0, &self.inventory, session.registry)?;
            session.conn.send(menu::SET_SLOT, &packet)?;
        }
        self.send_beacon(session, updated)
    }
}
