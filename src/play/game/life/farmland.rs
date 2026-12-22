use super::*;
use crate::play::world::farming::{dirt_lift, trample};

impl Player {
    pub(super) fn landing_farmland(
        &self,
        session: &Session<'_>,
        old: Pose,
        distance: f64,
    ) -> Option<([i32; 3], BlockState)> {
        if !self.pose.grounded
            || distance <= 0.5
            || (session.world.copied() && !session.world.in_place_java())
        {
            return None;
        }
        let body = self.geometry().body(self.pose.pos);
        if !trample::large_enough(body) {
            return None;
        }
        let [x, y, z] = self.pose.pos;
        // The supporting block can differ from the column under the
        // player's center, especially on the 15/16-high farmland shape.
        let y = (y - f64::from(0.2f32)).floor() as i32;
        let block = |x, y, z| {
            let chunk = session.view.chunk(ChunkPos::new(x >> 4, z >> 4))?;
            session.registry.block_id(chunk.block(x, y, z)?)
        };
        let [sx, _, sz] = trample::support(session.registry, body, self.pose.pos, old.pos, &block)
            .unwrap_or([x.floor() as i32, y, z.floor() as i32]);
        let pos = [sx, y, sz];
        let state = session.view.block(pos)?;
        (*state.name() == "minecraft:farmland").then_some((pos, state))
    }

    pub(super) fn trample(
        &mut self,
        session: &mut Session<'_>,
        (pos, state): ([i32; 3], BlockState),
        distance: f64,
    ) -> io::Result<()> {
        // Players use the spawn protection rule independently of mobGriefing.
        if session.spawn_protected(pos)
            || !trample::roll(distance)
            || !session
                .world
                .trample(&session.view, session.slot, pos, state)?
        {
            return Ok(());
        }
        // The landing pose may still be local to this connection.
        if !self.dead()
            && let Some(top) = dirt_lift(pos, self.geometry().body(self.pose.pos))
        {
            self.push_up(session, top)?;
        }
        Ok(())
    }

    pub(super) fn block_lifts(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        // The owner saw an earlier player pose. Recheck contact before
        // opening any new teleport.
        let mut top = self.pose.pos[1];
        for lift in session
            .slot
            .block_lifts
            .try_iter()
            .take(roster::BLOCK_LIFT_CAPACITY)
        {
            if self.waiting
                || self.dead()
                || !self.client_load.ready()
                || self.confirmed.is_none()
                || self.abilities.mode == GameMode::Spectator
                || (session.world.copied() && !session.world.in_place_java())
            {
                continue;
            }
            let current = self.geometry().body(self.pose.pos);
            match lift {
                roster::BlockLift::Published { pos, layers } => {
                    let Some(state) = session.view.block(pos) else {
                        continue;
                    };
                    if *state.name() == "minecraft:snow"
                        && matches!(state.property("layers").map(|v| v.as_utf16()), Some(&[n]) if n == 48 + u16::from(layers))
                        && let Some(height) = roster::snow_top(pos, layers, current)
                    {
                        top = top.max(height);
                    }
                }
                roster::BlockLift::Dirt { pos } => {
                    if session
                        .view
                        .block(pos)
                        .is_some_and(|state| *state.name() == "minecraft:dirt")
                        && let Some(height) = dirt_lift(pos, current)
                    {
                        top = top.max(height);
                    }
                }
                roster::BlockLift::BeforeForm {
                    body,
                    top: height,
                    revision,
                } => {
                    // A cancelled proposal leaves no block to recheck.
                    // Retain its lift only for the same uninterrupted pose.
                    if current == body && session.slot.current_lift_contact(revision) {
                        top = top.max(height);
                    }
                }
            }
        }
        // Coalesce overlapping columns before opening one teleport ACK.
        if top > self.pose.pos[1] {
            self.push_up(session, top)?;
        }
        Ok(())
    }

    fn push_up(&mut self, session: &mut Session<'_>, height: f64) -> io::Result<()> {
        // Block.pushEntitiesUp calls ServerPlayer.teleportRelative.
        // Relative.ALL preserves yaw, pitch and the current velocity.
        let [x, y, z] = self.pose.pos;
        self.begin_teleport([x, height, z]);
        let mut packet = Vec::new();
        put_varint(&mut packet, self.teleport as usize);
        for value in [0., height - y, 0., 0., 0., 0.] {
            packet.extend(value.to_be_bytes());
        }
        packet.extend([0; 8]);
        packet.extend(0x1ffu32.to_be_bytes());
        session.conn.send(73, &packet)?;
        session.refresh(self)
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn live_snow_and_dirt_lifts_recheck_the_surface_and_send_one_relative_teleport() -> io::Result<()> {
    use std::io::Cursor;

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap())?;
    world.registry = Some(registry.clone());
    let roster = Roster::default();
    let actors = roster.entities();
    let profile = Profile {
        name: "Frost".into(),
        id: [4; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let (view, _) = world.watch(CENTER)?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let settings = PlaySettings::default();
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let at = Pose {
        pos: [40.5, 64., 40.5],
        rotation: [72., -4.],
        grounded: true,
    };
    let mut player = Player {
        pose: at,
        confirmed: Some(at),
        waiting: false,
        ..Default::default()
    };
    player.client_load.confirm();
    session.refresh(&player)?;
    slot.set_mob_active(true);
    let deadline = Instant::now() + Duration::from_secs(5);
    while actors.mob_targets().is_empty() {
        assert!(Instant::now() < deadline, "missing published player pose");
        std::thread::sleep(Duration::from_millis(5));
    }
    let pos = [40, 64, 40];
    let snow = |n: &str| BlockState::new("minecraft:snow").with_property("layers", n);
    assert!(world.set_block(&session.view, pos, snow("2"))?);
    actors.raise_snow_before_form(pos, 3);
    player.pose.pos[0] += 0.125;
    session.refresh(&player)?;
    player.pose = at;
    session.refresh(&player)?;
    player.block_lifts(&mut session)?;
    assert!(!player.waiting, "old lift survived leaving and returning");
    actors.raise_snow(pos, 2);
    assert!(world.set_block(&session.view, pos, snow("3"))?);
    player.block_lifts(&mut session)?;
    assert!(!player.waiting, "superseded layer");
    actors.raise_snow(pos, 3);
    slot.set_mob_active(false);
    actors.raise_snow(pos, 3);
    assert!(slot.block_lifts.try_recv().is_err(), "inactive player");
    slot.set_mob_active(true);
    actors.raise_snow(pos, 3);
    player.pose.pos[0] += 1.;
    player.block_lifts(&mut session)?;
    assert!(!player.waiting, "player already moved");
    player.pose = at;
    actors.raise_snow(pos, 3);
    actors.raise_snow(pos, 3);
    player.block_lifts(&mut session)?;
    assert!(player.waiting);
    assert_eq!(player.pose.pos, [40.5, 64.25, 40.5]);
    assert_eq!(player.confirmed, Some(at));
    let transport::Transport::Memory(stream) = session.conn.stream() else {
        unreachable!()
    };
    let mut wire = Connection::new(Cursor::new(stream.get_ref().clone()));
    let packet = wire.receive()?;
    assert_eq!(packet.id, 73);
    let mut expected = vec![2]; // teleport ID
    for value in [0_f64, 0.25, 0., 0., 0., 0.] {
        expected.extend(value.to_be_bytes());
    }
    expected.extend([0; 8]);
    expected.extend(0x1ffu32.to_be_bytes());
    assert_eq!(packet.payload, expected);
    assert_eq!(wire.stream().position(), stream.get_ref().len() as u64);

    let acknowledge = |player: &mut Player, session: &mut Session<'_>| -> io::Result<()> {
        let mut payload = Vec::new();
        put_varint(&mut payload, player.teleport as usize);
        for value in player.pose.pos {
            payload.extend(value.to_be_bytes());
        }
        for value in at.rotation {
            payload.extend(value.to_be_bytes());
        }
        player.handle(Packet { id: 0, payload }, session)?;
        assert!(!player.waiting);
        player.confirmed = Some(player.pose);
        session.refresh(player)
    };
    acknowledge(&mut player, &mut session)?;
    assert_eq!(player.pose.rotation, at.rotation);
    assert_eq!(player.pose.pos, [40.5, 64.25, 40.5]);

    // A veto leaves level 3 in place. A later edit replaces the proposed
    // level 5 with level 2. Both pushes use the original proposed height.
    for (layers, height) in [(4, 64.375), (5, 64.5)] {
        if layers == 5 {
            assert!(world.set_block(&session.view, pos, snow("4"))?);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while !actors
            .mob_targets()
            .iter()
            .any(|target| target.pos == player.pose.pos)
        {
            assert!(Instant::now() < deadline, "lift never reached owner");
            std::thread::sleep(Duration::from_millis(5));
        }
        actors.raise_snow_before_form(pos, layers);
        actors.raise_snow_before_form(pos, layers);
        if layers == 5 {
            assert!(world.set_block(&session.view, pos, snow("2"))?);
        }
        player.block_lifts(&mut session)?;
        assert!(player.waiting);
        assert_eq!(player.teleport, u32::from(layers - 1));
        assert_eq!(player.pose.pos[1], height);
        acknowledge(&mut player, &mut session)?;
    }

    player.pose.pos[1] = 64.9375;
    session.refresh(&player)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !actors
        .mob_targets()
        .iter()
        .any(|t| t.pos == player.pose.pos)
    {
        assert!(
            Instant::now() < deadline,
            "missing player pose before dirt lift"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(world.set_block(&session.view, pos, BlockState::new("minecraft:dirt"))?);
    actors.raise_dirt(pos);
    player.block_lifts(&mut session)?;
    assert!(player.waiting);
    assert_eq!(player.pose.pos[1], 65.);
    acknowledge(&mut player, &mut session)?;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn player_farmland_vetoes_run_in_order_after_fall_damage() -> io::Result<()> {
    use crate::play::{EntityChangeSource, PlateEntity};
    use std::sync::Mutex;

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let time = time::Time::start(root.path(), &registry, &world, None)?;
    world.time = Some(time.clone());
    let roster = Roster::default();
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Farmer".into(),
                id: [9; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let id = slot.id;
    let events = Arc::new(Mutex::new(Vec::new()));
    let physical = events.clone();
    let change = events.clone();
    let settings = PlaySettings {
        plate_events: Some(Arc::new(move |event| {
            assert!(matches!(event.entity, PlateEntity::Player(player) if player == id));
            assert!(!event.inside);
            physical.lock().unwrap().push("physical");
            event.pos[0] != 40
        })),
        entity_change_block_events: Some(Arc::new(move |event| {
            assert!(matches!(event.source, EntityChangeSource::Player(uuid) if uuid == [9; 16]));
            assert_eq!(*event.old.name(), "minecraft:farmland");
            assert_eq!(*event.new.name(), "minecraft:dirt");
            change.lock().unwrap().push("change");
            event.pos[0] != 42
        })),
        ..Default::default()
    };
    world.install_mobs(
        root.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let (view, _) = world.watch(CENTER)?;
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    for (x, expected, callbacks) in [
        (40, "minecraft:farmland", &["physical"][..]),
        (42, "minecraft:farmland", &["physical", "change"][..]),
        (44, "minecraft:dirt", &["physical", "change"][..]),
    ] {
        let pos = [x, 70, 40];
        let soil = BlockState::new("minecraft:farmland").with_property("moisture", "0");
        assert!(world.set_block(&session.view, pos, soil)?);
        let landed = Pose {
            pos: [f64::from(x) + 0.5, 70.9375, 40.5],
            grounded: true,
            ..Default::default()
        };
        let mut player = Player {
            abilities: PlayerAbilities::new(GameMode::Survival),
            pose: landed,
            waiting: false,
            ..Default::default()
        };
        player.client_load.confirm();
        let mut from = landed;
        from.pos[1] += 6.;
        from.grounded = false;
        player.fall(&mut session, from)?;
        assert_eq!(player.life.state.health, 17.);
        assert_eq!(std::mem::take(&mut *events.lock().unwrap()), callbacks);
        assert_eq!(*session.view.block(pos).unwrap().name(), expected);
    }
    executor.shutdown().unwrap();
    Ok(())
}
