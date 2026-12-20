use super::*;
use crate::properties::{ServerProperties, ServerValues};

// A plugin may change the three settings independently on another owner.
// Like Moonrise's ViewDistanceHolder, sample each holder as a single value.
// The stored view here is the API value (load distance minus one).
pub(in crate::play) struct Requested(AtomicU32);

#[derive(Clone, Copy)]
pub(in crate::play) enum Radius {
    View,
    Send,
    Simulation,
}

impl Requested {
    pub(in crate::play) fn new(view: i8, send: i8, simulation: i8) -> Self {
        Self(AtomicU32::new(u32::from_le_bytes([
            view as u8,
            send as u8,
            simulation as u8,
            0,
        ])))
    }

    pub(in crate::play) fn read(&self) -> [i8; 3] {
        let [v, s, t, _] = self.0.load(Ordering::Relaxed).to_le_bytes();
        [v as i8, s as i8, t as i8]
    }

    pub(in crate::play) fn set(&self, field: Radius, distance: i32, player: bool) -> bool {
        let valid = match (field, player) {
            (Radius::View, true) => distance == -1 || (2..=32).contains(&distance),
            (Radius::View | Radius::Simulation, false) => (2..=32).contains(&distance),
            _ => (-1..=32).contains(&distance),
        };
        if !valid {
            return false;
        }
        let mut current = self.0.load(Ordering::Relaxed);
        loop {
            let mut bytes = current.to_le_bytes();
            bytes[field as usize] = distance as u8;
            match self.0.compare_exchange_weak(
                current,
                u32::from_le_bytes(bytes),
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(new) => current = new,
            }
        }
    }
}

pub(super) struct Distances {
    server: [i32; 2],
    overrides: Mutex<save::canvas::Overrides>,
    settings: Requested,
    limit: u8,
}

impl Distances {
    fn effective(&self, player: [i8; 3], auto_client: Option<i8>) -> [u8; 3] {
        let [level, send, simulation] = self.settings.read();
        let [view, override_send, tick] = player;
        let view = if view < 0 { level } else { view } as u8;
        // Explicit player send wins over automatic sizing. Only without
        // either does the world's send setting replace this player's view.
        let send = if override_send >= 0 {
            override_send as u8
        } else if let Some(client) = auto_client {
            client.max(0) as u8 + 1
        } else if send >= 0 {
            send as u8
        } else {
            view
        };
        let tick = if tick < 0 { simulation } else { tick } as u8;
        [view, send.min(view), tick.min(view).min(self.limit)]
    }
}

impl World {
    // Donor copies can have holes that the loader cannot fill. A Java
    // mount uses the same record protections but owns its terrain.
    pub(super) fn supports_staged_loading(&self) -> bool {
        !self.copied() || self.in_place_java()
    }

    pub(in crate::play) fn configure_distances(
        &mut self,
        properties: Option<&ServerProperties>,
    ) -> io::Result<()> {
        // ServerLevel sets these after the Spigot constructor settings.
        // A nonpositive Canvas.Distance falls back to server.properties.
        let [view, simulation] = properties.map_or(
            [
                ServerValues::DEFAULT_VIEW_DISTANCE,
                ServerValues::DEFAULT_SIMULATION_DISTANCE,
            ],
            |p| [p.view_distance, p.simulation_distance],
        );
        let overrides = save::canvas::Overrides::open(&self.save)?;
        let load = overrides.config.view_distance_or(view);
        let tick = overrides.config.simulation_distance_or(simulation);
        self.distances = Some(Arc::new(Distances {
            server: [view, simulation],
            overrides: Mutex::new(overrides),
            settings: Requested::new(load.clamp(2, 32) as i8, -1, tick.clamp(0, 32) as i8),
            limit: if self.supports_staged_loading() {
                32
            } else {
                VIEW_RADIUS
            },
        }));
        Ok(())
    }

    pub(in crate::play) fn canvas_distance(
        &self,
        simulation: bool,
        value: Option<i32>,
    ) -> io::Result<i32> {
        let distances = self
            .distances
            .as_ref()
            .ok_or_else(|| invalid("distances unavailable"))?;
        let mut state = distances.overrides.lock().unwrap();
        if let Some(new) = value {
            state.set(&self.save, simulation, new)?;
        }
        let effective = if simulation {
            state.config.simulation_distance_or(distances.server[1])
        } else {
            state.config.view_distance_or(distances.server[0])
        };
        if value.is_some() {
            let field = if simulation {
                Radius::Simulation
            } else {
                Radius::View
            };
            distances.settings.set(field, effective.clamp(2, 29), false);
        }
        Ok(effective)
    }

    pub(in crate::play) fn player_distances(
        &self,
        player: [i8; 3],
        auto_client: Option<i8>,
    ) -> [u8; 3] {
        self.distances
            .as_ref()
            .map_or([VIEW_RADIUS; 3], |d| d.effective(player, auto_client))
    }

    pub(in crate::play) fn view_distance(&self) -> u8 {
        self.player_distances([-1; 3], None)[0]
    }

    fn simulation_limit(&self) -> u8 {
        self.distances.as_ref().map_or(VIEW_RADIUS, |d| d.limit)
    }

    pub(in crate::play) fn simulation_distance(&self) -> u8 {
        self.player_distances([-1; 3], None)[2]
    }

    pub(in crate::play) fn watch_player(
        &self,
        slot: &crate::play::roster::Slot,
        center: ChunkPos,
        old: Option<&View>,
    ) -> io::Result<(View, Vec<Arc<ChunkData>>)> {
        let (mut view, chunks) = match old {
            Some(previous) => self.watch_from(center, Some(previous))?,
            None => self.watch(center)?,
        };
        // A proposed respawn may be rejected. Start its outer tickets
        // only when the connection accepts and publishes this view.
        if !self.staged_loading() {
            view.sync_core(self, slot.simulation_distance(self).min(VIEW_RADIUS))?;
        }
        Ok((view, chunks))
    }

    pub(in crate::play) fn spectator_window(
        &self,
        center: ChunkPos,
        previous: &View,
    ) -> io::Result<Option<(View, Vec<Arc<ChunkData>>)>> {
        Ok(self
            .try_window(center, Some(&previous.window), None, false)?
            .map(|window| window.subscribe(self.biome_revision())))
    }
}

impl WorldAccess {
    /// DedicatedServer exposes its raw properties independently of mounted levels.
    pub fn server_distances(&self) -> Option<[i32; 2]> {
        Some(self.distances.as_ref()?.server)
    }

    fn effective_distances(&self) -> [u8; 3] {
        self.distances
            .as_ref()
            .map_or([VIEW_RADIUS; 3], |d| d.effective([-1; 3], None))
    }

    pub fn view_distance(&self) -> u8 {
        self.effective_distances()[0]
    }

    pub fn send_view_distance(&self) -> u8 {
        self.effective_distances()[1]
    }

    pub fn simulation_distance(&self) -> u8 {
        self.effective_distances()[2]
    }

    // These settings outlive individual player windows. They do not
    // replace server.properties values or the persisted Canvas overrides.
    pub fn set_view_distance(&self, distance: i32) -> bool {
        self.distances
            .as_ref()
            .is_some_and(|d| d.settings.set(Radius::View, distance, false))
    }

    pub fn set_send_view_distance(&self, distance: i32) -> bool {
        self.distances
            .as_ref()
            .is_some_and(|d| d.settings.set(Radius::Send, distance, false))
    }

    pub fn set_simulation_distance(&self, distance: i32) -> bool {
        self.distances
            .as_ref()
            .is_some_and(|d| d.settings.set(Radius::Simulation, distance, false))
    }
}

impl View {
    pub(in crate::play) fn sync_simulation(
        &mut self,
        world: &World,
        [load, send, radius]: [u8; 3],
        generate: bool,
        budget: &Arc<streaming::Budget>,
    ) -> io::Result<()> {
        if radius > world.simulation_limit() || radius > load || load > 32 {
            return Err(invalid("player simulation radius exceeds world limit"));
        }
        if !world.staged_loading() {
            return self.sync_core(world, radius.min(VIEW_RADIUS));
        }
        // Keep explicit load and send settings independent in manual mode.
        // Automatic send already includes the client's extra column.
        let load = if budget.auto_distance() {
            send.max(radius).min(load)
        } else {
            load
        };
        // The foreground window already has a level-31 ticket at its
        // center. Every other cell waits for a complete two-column halo.
        if self.expansion.as_ref().is_none_or(|lease| {
            lease.center != self.center
                || lease.radius != radius
                || lease.load != load
                || lease.generate != generate
        }) {
            self.expansion =
                Some(world.expand_simulation(self.center, load, radius, generate, budget)?);
        }
        Ok(())
    }

    fn sync_core(&mut self, world: &World, radius: u8) -> io::Result<()> {
        if !Arc::ptr_eq(&self.window.live, &world.live) || radius > VIEW_RADIUS {
            return Err(invalid("invalid player simulation window"));
        }
        // A standalone preview has no player chunk loader. Its shared
        // level-31 ticket still ticks the window center, as does radius 0.
        let level =
            (world.distances.is_some() && radius > 0).then(|| ENTITY_TICKING_LEVEL - radius);
        if self.simulation.map(|(_, level)| level) == level {
            return Ok(());
        }
        // Install first, so changing the radius does not create a one-tick
        // gap or retire another subscriber's ticket for the same center.
        let next = if let Some(level) = level {
            let id = world.next.fetch_add(1, Ordering::Relaxed);
            if !world
                .live
                .add_ticket(self.center, id, level, 0)
                .map_err(io::Error::other)?
            {
                return Err(invalid("duplicate player simulation ticket"));
            }
            Some((id, level))
        } else {
            None
        };
        if let Some((id, level)) = std::mem::replace(&mut self.simulation, next) {
            world
                .live
                .remove_ticket(self.center, id, level)
                .map_err(io::Error::other)?;
        }
        Ok(())
    }
}

#[test]
fn mounted_distances_persist_canvas_overrides_and_keep_plugin_settings_separate() -> io::Result<()>
{
    let root = tempfile::tempdir()?;
    let properties = ServerProperties::from_bytes(b"view-distance=12\nsimulation-distance=8\n")?;
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.configure_distances(Some(&properties))?;
    let api = world.access();
    assert_eq!([api.view_distance(), api.simulation_distance()], [12, 8]);

    assert_eq!(world.canvas_distance(false, Some(9))?, 9);
    assert_eq!(world.canvas_distance(true, Some(0))?, 8);
    assert_eq!([api.view_distance(), api.simulation_distance()], [9, 8]);
    assert!(api.set_view_distance(6));
    assert!(api.set_simulation_distance(4));
    assert_eq!([api.view_distance(), api.simulation_distance()], [6, 4]);
    assert_eq!(world.canvas_distance(false, None)?, 9);
    assert_eq!(world.canvas_distance(true, None)?, 8);
    executor.shutdown().expect("world executor panicked");
    drop(api);
    drop(world);

    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.configure_distances(Some(&properties))?;
    let api = world.access();
    assert_eq!([api.view_distance(), api.simulation_distance()], [9, 8]);
    assert_eq!(world.canvas_distance(false, Some(-1))?, 12);
    assert_eq!(api.view_distance(), 12);
    let sidecar = crate::level::read_gzip(&root.path().join("rustolia.overworld.distance.dat"))?;
    let Some(crate::nbt::Tag::Compound(fields)) = sidecar.get("Canvas.Distance") else {
        panic!("missing sidecar distance record");
    };
    assert_eq!(fields.get("ViewDistance"), Some(&crate::nbt::Tag::Int(-1)));
    assert_eq!(
        fields.get("SimulationDistance"),
        Some(&crate::nbt::Tag::Int(0))
    );
    executor.shutdown().expect("world executor panicked");
    Ok(())
}

#[test]
fn imported_canvas_distances_use_the_level_dat_codec() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};

    let spawn = [
        ("pos", Tag::IntArray(vec![0, 64, 0])),
        ("yaw", Tag::Float(0)),
        ("pitch", Tag::Float(0)),
    ]
    .into_iter()
    .collect();
    let difficulty = [
        ("difficulty", Tag::String("normal".into())),
        ("hardcore", Tag::Byte(0)),
        ("locked", Tag::Byte(0)),
    ]
    .into_iter()
    .collect();
    let distances = [
        ("ViewDistance", Tag::Short(-1)),
        ("SimulationDistance", Tag::Double(6.75_f64.to_bits())),
    ]
    .into_iter()
    .collect();
    let data = [
        ("spawn", Tag::Compound(spawn)),
        ("game_time", Tag::Long(0)),
        ("game_type", Tag::Int(0)),
        ("initialized", Tag::Byte(1)),
        ("Canvas.Distance", Tag::Compound(distances)),
        ("difficulty_settings", Tag::Compound(difficulty)),
    ]
    .into_iter()
    .collect();
    let root: Compound = [("data", Tag::Compound(data))].into_iter().collect();
    let loaded = crate::level::LevelOverrides::from_nbt("minecraft:overworld", root.clone())?;
    assert_eq!(loaded.view_distance, None);
    assert_eq!(loaded.simulation_distance, Some(6));
    assert_eq!(loaded.as_nbt(), &root);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn only_donor_copies_keep_the_core_simulation_limit() -> io::Result<()> {
    let source = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let copy = target.path().join("copy");
    let _region = super::tests::java_world(source.path());
    crate::level::copy_world(source.path(), &copy)?;

    for mounted in [false, true] {
        let (mut world, executor) = if mounted {
            let mount = crate::level::MountedJava::primary(source.path())?;
            World::open_java(mount, &PlaySettings::default())?
        } else {
            World::open(&copy, TickRate::default())?
        };
        assert!(world.copied());
        assert_eq!(world.in_place_java(), mounted);
        world.configure_distances(None)?;
        let world = Arc::new(world);
        assert!(!world.staged_loading());
        world.bind_simulation();
        let limit = if mounted { 32 } else { VIEW_RADIUS };
        assert_eq!(world.simulation_limit(), limit);
        assert_eq!(world.player_distances([32; 3], None), [32, 32, limit]);
        assert_eq!(world.staged_loading(), mounted);
        executor.shutdown().unwrap();
    }
    Ok(())
}

#[test]
fn automatic_tile_load_follows_client_and_preserves_simulation() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    let properties = ServerProperties::from_bytes(b"view-distance=32\nsimulation-distance=3\n")?;
    world.configure_distances(Some(&properties))?;
    let world = Arc::new(world);
    world.bind_simulation();
    let (mut view, _) = world.watch(ChunkPos::new(0, 0))?;
    let budget = Arc::new(streaming::Budget::new(crate::config::ChunkDelivery {
        auto_distance: true,
        ..Default::default()
    }));
    for (client, expected) in [(11, 12), (1, 3), (32, 32)] {
        let distances = world.player_distances([-1; 3], Some(client));
        view.sync_simulation(&world, distances, false, &budget)?;
        assert_eq!(view.expansion.as_ref().unwrap().load, expected);
    }
    assert!(world.access().set_send_view_distance(6));
    let manual = Arc::new(streaming::Budget::new(crate::config::ChunkDelivery {
        auto_distance: false,
        ..Default::default()
    }));
    view.sync_simulation(
        &world,
        world.player_distances([-1; 3], None),
        false,
        &manual,
    )?;
    assert_eq!(view.expansion.as_ref().unwrap().load, 32);
    drop(view);
    world.stop_simulation()?;
    executor.shutdown().unwrap();
    Ok(())
}
