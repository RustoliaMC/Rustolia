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
        let [load, tick] = overrides.values;
        let load = if load > 0 { load } else { view };
        let tick = if tick > 0 { tick } else { simulation };
        self.distances = Some(Arc::new(Distances {
            server: [view, simulation],
            overrides: Mutex::new(overrides),
            settings: Requested::new(load.clamp(2, 32) as i8, -1, tick.clamp(0, 32) as i8),
            // Unfinished copied columns cannot be promoted or generated.
            limit: if self.copied() { VIEW_RADIUS } else { 32 },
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
        let index = usize::from(simulation);
        let mut state = distances.overrides.lock().unwrap();
        if let Some(new) = value {
            state.set(&self.save, index, new)?;
        }
        let current = state.values[index];
        let effective = if current <= 0 {
            distances.server[index]
        } else {
            current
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
        [load, _, radius]: [u8; 3],
        generate: bool,
        budget: &Arc<streaming::Budget>,
    ) -> io::Result<()> {
        if radius > world.simulation_limit() || radius > load || load > 32 {
            return Err(invalid("player simulation radius exceeds world limit"));
        }
        if !world.staged_loading() {
            return self.sync_core(world, radius.min(VIEW_RADIUS));
        }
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
