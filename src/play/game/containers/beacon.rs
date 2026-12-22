use super::*;
use crate::chunk::{BEACON, Beacon};
use crate::effects::Kind;

fn current(session: &Session<'_>, pos: [i32; 3]) -> io::Result<Option<(Beacon, Option<String>)>> {
    let [x, y, z] = pos;
    let snapshot = if session.world.in_place_java() {
        session.world.mounted_machine_snapshot(&session.view, pos)?
    } else if session.world.copied() {
        None
    } else {
        session.view.chunk(ChunkPos::new(x >> 4, z >> 4))
    };
    Ok(snapshot.and_then(|data| {
        if *data.block(x, y, z)?.name() != BEACON {
            return None;
        }
        Some((data.beacon_menu(pos).ok()?, data.machine_name(pos).ok()?))
    }))
}

fn choice(data: &mut &[u8]) -> io::Result<Option<u32>> {
    let [present] = read(data)?;
    (present != 0).then(|| varint(data, 5)).transpose()
}

fn selection(
    mut data: &[u8],
    registry: &RegistrySnapshot,
    beacon: Beacon,
) -> io::Result<Option<(Option<Kind>, Option<Kind>)>> {
    let primary = choice(&mut data)?;
    let secondary = choice(&mut data)?;
    end(data)?;
    let effect = |id: Option<u32>| match id {
        None => Some(None),
        Some(id) => registry
            .name("minecraft:mob_effect", id)
            .and_then(Kind::lookup)
            .map(Some),
    };
    let (Some(primary), Some(secondary)) = (effect(primary), effect(secondary)) else {
        return Ok(None);
    };
    Ok(beacon
        .accepts(primary, secondary)
        .then_some((primary, secondary)))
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
        let Some((beacon, label)) = current(session, pos)? else {
            return Ok(false);
        };
        let id = self.menus.next_id;
        let screen = Menu::beacon(id)?;
        if !self.prepare_inventory_open(
            session,
            &screen,
            pos,
            label.as_deref().unwrap_or("Beacon"),
            "BEACON",
        )? {
            return Ok(true);
        }
        let open = match label {
            Some(name) => screen.open_packet(&name, session.registry)?,
            None => screen.open_beacon_packet(session.registry)?,
        };
        self.send_open_screen(session, open)?;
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
            && let Some((beacon, _)) = current(session, pos)?
        {
            return self.send_beacon(session, beacon);
        }
        self.close_screen(session, true)
    }

    fn resync_beacon(&mut self, session: &mut Session<'_>, beacon: Beacon) -> io::Result<()> {
        // A rejected selection may have changed the client's displayed
        // powers even when the server's cached values are unchanged.
        let mut screen = Menu::beacon(self.menus.active.id())?;
        for packet in screen.beacon_data(beacon, session.registry)? {
            session.conn.send(menu::SET_DATA, &packet)?;
        }
        self.sync_contents(session)
    }

    pub(in crate::play::game) fn select_beacon(
        &mut self,
        session: &mut Session<'_>,
        data: &[u8],
    ) -> io::Result<()> {
        if !self.menus.active.is_beacon() {
            return Ok(());
        }
        let Some(pos) = self.menus.station else {
            return self.close_screen(session, true);
        };
        let Some((beacon, _)) =
            current(session, pos)?.filter(|_| !self.waiting && self.within_range(pos, 4.))
        else {
            return self.close_screen(session, true);
        };
        if self.abilities.mode == GameMode::Spectator
            || self.menus.active.beacon_payment().is_none()
        {
            return self.resync_beacon(session, beacon);
        }
        let Some((primary, secondary)) = selection(data, session.registry, beacon)? else {
            return self.resync_beacon(session, beacon);
        };
        let updated =
            session
                .world
                .select_beacon(&session.view, pos, session.slot.id, primary, secondary);
        let (updated, consume) = match updated {
            Ok(Some(result)) => result,
            // The owner's tier may have changed since the view was read.
            Err(error)
                if error.kind() == io::ErrorKind::InvalidData
                    && error.to_string() == "invalid beacon selection" =>
            {
                return self.recover_beacon_selection(session, pos);
            }
            Ok(None) => return self.recover_beacon_selection(session, pos),
            Err(error) => return Err(error),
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

    fn recover_beacon_selection(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<()> {
        if let Some((beacon, _)) = current(session, pos)? {
            self.resync_beacon(session, beacon)
        } else {
            self.close_screen(session, true)
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn mounted_beacon_opens_and_donor_beacon_stays_closed() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let pos @ [x, y, z] = [-5, 64, 8];
    let region = world::farming::java_gameplay_fixture(root.path(), |chunk| {
        chunk
            .set_block(x, y, z, BlockState::new(BEACON))
            .map_err(io::Error::other)?;
        chunk.place_beacon(pos)
    })?;
    let original = std::fs::read(&region)?;
    let copy = target.path().join("copy");
    crate::level::copy_world(root.path(), &copy)?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    for mounted in [false, true] {
        let directory = if mounted { root.path() } else { &copy };
        let (mut world, executor) = if mounted {
            World::open_java(crate::level::MountedJava::primary(directory)?, &settings)?
        } else {
            World::open(directory, settings.rate)?
        };
        world.registry = Some(registry.clone());
        let time = time::Time::start(directory, &registry, &world, None)?;
        let roster = Roster::default();
        let slot = roster
            .reserve(
                &world,
                &Profile {
                    id: [7; 16],
                    name: "BeaconTest".into(),
                    properties: Vec::new(),
                },
            )?
            .unwrap();
        let (view, _) = world.watch(world.spawn().chunk())?;
        let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player {
            pose: world.spawn(),
            waiting: false,
            ..Default::default()
        };
        assert_eq!(player.open_beacon(&mut session, pos)?, mounted);
        assert_eq!(player.menus.active.is_beacon(), mounted);
        drop(session);
        drop(slot);
        executor.shutdown().unwrap();
    }
    assert_eq!(std::fs::read(&region)?, original);
    Ok(())
}
