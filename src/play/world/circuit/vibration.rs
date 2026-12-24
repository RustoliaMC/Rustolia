//! VibrationSystem listeners are attached to the owner of the receiving
//! block. Source callbacks and obstruction tests never load neighboring chunks.
use super::*;
use crate::play::{GameEvent, PlateEntity};
type Point = [f64; 3];
type Uuid = [u8; 16];
const CALIBRATED: &str = "minecraft:calibrated_sculk_sensor";
const NORMAL: &str = "minecraft:sculk_sensor";
mod contacts;
mod entities;
pub(super) use entities::EntityEvents;
mod listener;
mod pulse;
pub(in crate::play::world) use contacts::Movement;
pub(super) use listener::Station;
use listener::Vibration;
pub(in crate::play::world) use listener::{new_sensor, remove_sensor};
pub(in crate::play::world) use pulse::vibration_neighbors_ready;

pub(in crate::play::world) fn bounce(
    chunks: &mut Chunks,
    sim: &mobs::Simulation,
    surface @ [x, y, z]: Pos,
    origin: Point,
    actor: PlateEntity,
) {
    if let Some(loaded) = chunks.get(&chunk(surface))
        && loaded
            .chunk
            .read()
            .unwrap()
            .block(x, y, z)
            .is_some_and(|state| *state.name() == "minecraft:shelf_mushroom")
    {
        sim.play_sound(
            "minecraft:block.shelf_mushroom.bounce",
            crate::protocol::sound::BLOCKS,
            center(surface),
            1.,
            1.,
        );
    }
    if let Some(circuit) = sim.circuit.upgrade()
        && let Some(power) = circuit.get()
    {
        power.contact_event_at(chunks, sim, origin, "minecraft:bounce", Some(&actor));
    }
}

impl World {
    // Emit on the region that owns the player's position. An item use can
    // finish immediately after a teleport, before the view center moves.
    pub(in crate::play) fn player_game_event(
        &self,
        player: i32,
        origin: [f64; 3],
        event: &'static str,
    ) -> io::Result<()> {
        self.player_game_event_on(player, origin, event, None)
    }

    pub(in crate::play) fn player_landing_game_event(
        &self,
        player: i32,
        origin: [f64; 3],
        support: Pos,
    ) -> io::Result<()> {
        self.player_game_event_on(player, origin, "minecraft:hit_ground", Some(support))
    }

    fn player_game_event_on(
        &self,
        player: i32,
        origin: Point,
        event: &'static str,
        support: Option<Pos>,
    ) -> io::Result<()> {
        if self.circuit.get().is_none() {
            return Ok(());
        }
        let key = chunk(block(origin));
        let circuits = self.circuit.clone();
        self.call(key, move |chunks| {
            if chunks.contains_key(&key)
                && let Some(power) = circuits.get()
            {
                power.game_event_on(chunks, origin, event, Some(player), support);
            }
        })
    }
}

const RESONANCE: [&str; 15] = [
    "minecraft:resonate_1",
    "minecraft:resonate_2",
    "minecraft:resonate_3",
    "minecraft:resonate_4",
    "minecraft:resonate_5",
    "minecraft:resonate_6",
    "minecraft:resonate_7",
    "minecraft:resonate_8",
    "minecraft:resonate_9",
    "minecraft:resonate_10",
    "minecraft:resonate_11",
    "minecraft:resonate_12",
    "minecraft:resonate_13",
    "minecraft:resonate_14",
    "minecraft:resonate_15",
];

const EVENTS: &[(&str, u8)] = &[
    ("minecraft:step", 1),
    ("minecraft:swim", 1),
    ("minecraft:flap", 1),
    ("minecraft:projectile_land", 2),
    ("minecraft:hit_ground", 2),
    ("minecraft:splash", 2),
    ("minecraft:bounce", 2),
    ("minecraft:item_interact_finish", 3),
    ("minecraft:projectile_shoot", 3),
    ("minecraft:instrument_play", 3),
    ("minecraft:entity_action", 4),
    ("minecraft:elytra_glide", 4),
    ("minecraft:unequip", 4),
    ("minecraft:entity_dismount", 5),
    ("minecraft:equip", 5),
    ("minecraft:entity_interact", 6),
    ("minecraft:shear", 6),
    ("minecraft:entity_mount", 6),
    ("minecraft:entity_damage", 7),
    ("minecraft:drink", 8),
    ("minecraft:eat", 8),
    ("minecraft:container_close", 9),
    ("minecraft:block_close", 9),
    ("minecraft:block_deactivate", 9),
    ("minecraft:block_detach", 9),
    ("minecraft:container_open", 10),
    ("minecraft:block_open", 10),
    ("minecraft:block_activate", 10),
    ("minecraft:block_attach", 10),
    ("minecraft:prime_fuse", 10),
    ("minecraft:note_block_play", 10),
    ("minecraft:block_change", 11),
    ("minecraft:block_destroy", 12),
    ("minecraft:fluid_pickup", 12),
    ("minecraft:block_place", 13),
    ("minecraft:fluid_place", 13),
    ("minecraft:entity_place", 14),
    ("minecraft:lightning_strike", 14),
    ("minecraft:teleport", 14),
    ("minecraft:entity_die", 15),
    ("minecraft:explode", 15),
    (RESONANCE[0], 1),
    (RESONANCE[1], 2),
    (RESONANCE[2], 3),
    (RESONANCE[3], 4),
    (RESONANCE[4], 5),
    (RESONANCE[5], 6),
    (RESONANCE[6], 7),
    (RESONANCE[7], 8),
    (RESONANCE[8], 9),
    (RESONANCE[9], 10),
    (RESONANCE[10], 11),
    (RESONANCE[11], 12),
    (RESONANCE[12], 13),
    (RESONANCE[13], 14),
    (RESONANCE[14], 15),
];

pub(in crate::play::world) fn frequency(event: &str) -> u8 {
    EVENTS
        .iter()
        .find_map(|&(name, f)| (name == event).then_some(f))
        .unwrap_or(0)
}

pub(in crate::play::world) fn sensor(state: &BlockState) -> bool {
    *state.name() == NORMAL || *state.name() == CALIBRATED
}
fn dampens(state: &BlockState) -> bool {
    let n = state.name().to_string_lossy();
    n.ends_with("_wool")
        || n.ends_with("_wool_slab")
        || n.ends_with("_wool_stairs")
        || n.ends_with("_carpet") && !n.ends_with("moss_carpet")
}
fn center(pos: Pos) -> Point {
    pos.map(|x| f64::from(x) + 0.5)
}
fn block(origin: Point) -> Pos {
    origin.map(|v| v.floor() as i32)
}
fn distance(a: Point, b: Point) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() as f32
}

/// One clear ray suffices. Only full wool occludes the path. Wool carpet,
/// stairs and slabs can dampen their own event, but do not block other rays.
pub(in crate::play::world) fn occluded(chunks: &Chunks, from: Pos, to: Pos) -> bool {
    let end = center(to);
    (0..6).all(|face| {
        let mut start = center(from);
        start[[1, 2, 0][face / 2]] += if face & 1 == 0 {
            -f64::from(1e-5f32)
        } else {
            f64::from(1e-5f32)
        };
        !crate::targeting::clear_cells(start, end, |p @ [x, y, z]| {
            chunks.get(&chunk(p)).is_some_and(|c| {
                c.chunk
                    .read()
                    .unwrap()
                    .block(x, y, z)
                    .is_some_and(|s| !s.name().to_string_lossy().ends_with("_wool"))
            })
        })
    })
}

#[derive(Clone, Default)]
struct Source {
    entity: Option<PlateEntity>,
    id: Option<Uuid>,
    owner: Option<Uuid>,
    player: Option<i32>,
    sneak: bool,
    dampened: bool,
}
impl Source {
    fn player(sim: &mobs::Simulation, live: &TickWorld, id: i32) -> Option<Self> {
        let uuid = sim.players.shot_player(id, live)?;
        let sneak = sim.players.vibration_player(id)?;
        Some(Self {
            entity: Some(PlateEntity::Player(id)),
            player: Some(id),
            id: Some(uuid),
            sneak,
            ..Self::default()
        })
    }
}

impl WorldAccess {
    pub fn plugin_emit_game_event(
        &self,
        pos: [i32; 3],
        key: &str,
        player: Option<i32>,
        entity: Option<i32>,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};
        let name = EVENTS.iter().find(|(name, _)| *name == key).map(|(name, _)| *name)
            .or_else(|| ["minecraft:item_interact_start", "minecraft:shriek", "minecraft:jukebox_play",
                "minecraft:jukebox_stop_play", "minecraft:sculk_sensor_tendrils_clicking"]
                .into_iter().find(|name| *name == key))
            .ok_or(Unavailable)?;
        let pose = EntityPose { pos: pos.map(|value| f64::from(value) + 0.5), ..Default::default() };
        let store = self.plugin_spawn_store(pose)?;
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let circuit = self.circuit.upgrade().ok_or(Unavailable)?;
        let circuit = circuit.get().ok_or(Unavailable)?;
        let source = if let Some(id) = player {
            Source::player(sim, &self.live, id).ok_or(WrongOwner)?
        } else if let Some(id) = entity {
            let entity = self.plugin_entities(id).into_iter().next().ok_or(Unavailable)?;
            if !self.live.owns(entity.pose.chunk()) {
                return Err(WrongOwner);
            }
            Source {
                id: Some(entity.uuid),
                entity: Some(PlateEntity::Mob(id, crate::play::HitMob {
                    uuid: entity.uuid, pose: entity.pose, kind: entity.kind,
                    health: entity.health.unwrap_or(0.),
                })),
                ..Source::default()
            }
        } else {
            Source::default()
        };
        let mut chunks = store.try_lock().map_err(|_| Unavailable)?;
        Self::validate_plugin_spawn_column(&chunks, pose.chunk())?;
        circuit.emit(&mut chunks, sim, pose.pos, name, source);
        Ok(true)
    }
}

impl Simulation {
    fn sensor_writable(&self, loaded: &Loaded) -> bool {
        self.allows_chunk(loaded) && loaded.editable && loaded.writing.strong_count() == 0
    }

    pub(super) fn lid_event(
        &self,
        chunks: &mut Chunks,
        pos: Pos,
        event: &'static str,
        actor: Option<i32>,
    ) {
        let (Some(mobs), Some(live)) = (self.mobs.upgrade(), self.owner.upgrade()) else {
            return;
        };
        let Some(sim) = mobs.get() else { return };
        // A disconnected user releases a lid even if their entity has
        // already left the world before this region processes the close.
        let source = actor
            .and_then(|id| Source::player(sim, &live, id))
            .unwrap_or_default();
        self.emit(chunks, sim, center(pos), event, source);
    }

    pub(in crate::play::world) fn lightning_event(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        bolt: crate::play::LightningSource,
    ) {
        self.emit(
            chunks,
            sim,
            bolt.2.pos,
            "minecraft:lightning_strike",
            Source {
                id: Some(bolt.1),
                ..Source::default()
            },
        );
    }

    pub(in crate::play::world) fn contact_event(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        pos: Pos,
        event: &'static str,
        actor: Option<&PlateEntity>,
    ) {
        self.contact_event_at(chunks, sim, center(pos), event, actor);
    }

    pub(in crate::play::world) fn contact_event_at(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        origin: Point,
        event: &'static str,
        actor: Option<&PlateEntity>,
    ) {
        let id = match actor {
            Some(PlateEntity::Player(player)) => {
                self.game_event(chunks, origin, event, Some(*player));
                return;
            }
            Some(PlateEntity::Vehicle(v)) => Some(v.uuid),
            Some(PlateEntity::Stand(stand)) => match stand.as_ref() {
                crate::play::PickTarget::Stand { uuid, .. } => Some(*uuid),
                _ => None,
            },
            Some(PlateEntity::Primed(tnt, _)) => Some(tnt.uuid),
            Some(PlateEntity::Falling { uuid, .. }) => Some(*uuid),
            Some(PlateEntity::Arrow(arrow)) => {
                let owner = (arrow.shooter != [0; 16]).then_some(arrow.shooter);
                let player = owner.and_then(|uuid| {
                    let live = self.owner.upgrade()?;
                    sim.players
                        .current_id(uuid)
                        .filter(|id| sim.players.shot_player(*id, &live) == Some(uuid))
                });
                self.emit(
                    chunks,
                    sim,
                    origin,
                    event,
                    Source {
                        entity: actor.cloned(),
                        id: Some(arrow.uuid),
                        owner,
                        player,
                        ..Source::default()
                    },
                );
                return;
            }
            Some(PlateEntity::Mob(_, mob)) => Some(mob.uuid),
            Some(PlateEntity::Item(item)) => Some(item.uuid()),
            Some(PlateEntity::Orb(orb)) => Some(orb.uuid()),
            None => None,
        };
        self.emit(
            chunks,
            sim,
            origin,
            event,
            Source {
                id,
                entity: actor.cloned(),
                ..Source::default()
            },
        );
    }

    pub(in crate::play::world) fn mob_destroy_event(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        pos: Pos,
        state: &BlockState,
        entity: i32,
        actor: crate::play::HitMob,
    ) {
        self.emit(
            chunks,
            sim,
            center(pos),
            "minecraft:block_destroy",
            Source {
                id: Some(actor.uuid),
                entity: Some(PlateEntity::Mob(entity, actor)),
                dampened: dampens(state),
                ..Source::default()
            },
        );
    }

    pub(super) fn piston_break_event(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        pos: Pos,
        state: &BlockState,
    ) {
        self.emit(
            chunks,
            sim,
            center(pos),
            "minecraft:block_destroy",
            Source {
                dampened: dampens(state),
                ..Source::default()
            },
        );
    }

    pub(in crate::play::world) fn game_event(
        &self,
        chunks: &mut Chunks,
        origin: Point,
        event: &'static str,
        player: Option<i32>,
    ) {
        self.game_event_on(chunks, origin, event, player, None);
    }

    fn game_event_on(
        &self,
        chunks: &mut Chunks,
        origin: Point,
        event: &'static str,
        player: Option<i32>,
        support: Option<Pos>,
    ) {
        let (Some(mobs), Some(live)) = (self.mobs.upgrade(), self.owner.upgrade()) else {
            return;
        };
        let Some(sim) = mobs.get() else { return };
        let mut source = match player {
            None => Source::default(),
            Some(id) => {
                let Some(source) = Source::player(sim, &live, id) else {
                    return;
                };
                source
            }
        };
        if let Some(pos) = support {
            source.dampened = chunks.get(&chunk(pos)).is_some_and(|loaded| {
                loaded
                    .chunk
                    .read()
                    .unwrap()
                    .block(pos[0], pos[1], pos[2])
                    .is_some_and(dampens)
            });
        }
        self.emit(chunks, sim, origin, event, source)
    }

    pub(in crate::play::world) fn villager_compost(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        pos: Pos,
        id: i32,
        villager: events::HitMob,
    ) {
        self.emit(
            chunks,
            sim,
            center(pos),
            "minecraft:block_change",
            Source {
                id: Some(villager.uuid),
                entity: Some(PlateEntity::Mob(id, villager)),
                ..Source::default()
            },
        );
    }

    pub(in crate::play::world) fn block_change(
        &self,
        chunks: &mut Chunks,
        pos: Pos,
        player: Option<Uuid>,
        state: &BlockState,
    ) {
        if let Some(uuid) = player {
            self.block_event(chunks, pos, "minecraft:block_change", uuid, state);
        } else if let Some(mobs) = self.mobs.upgrade()
            && let Some(sim) = mobs.get()
        {
            self.emit(
                chunks,
                sim,
                center(pos),
                "minecraft:block_change",
                Source {
                    dampened: dampens(state),
                    ..Source::default()
                },
            );
        }
    }

    pub(in crate::play::world) fn block_event(
        &self,
        chunks: &mut Chunks,
        pos: Pos,
        event: &'static str,
        uuid: Uuid,
        state: &BlockState,
    ) {
        let (Some(mobs), Some(live)) = (self.mobs.upgrade(), self.owner.upgrade()) else {
            return;
        };
        let Some(sim) = mobs.get() else { return };
        let Some(mut source) = sim
            .players
            .current_id(uuid)
            .and_then(|id| Source::player(sim, &live, id))
        else {
            return;
        };
        source.dampened = dampens(state);
        self.emit(chunks, sim, center(pos), event, source);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    pub(in crate::play::world) fn projectile_event(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        origin: Point,
        projectile: Uuid,
        owner: Uuid,
        launch: bool,
        hit: Option<Pos>,
    ) {
        let Some(live) = self.owner.upgrade() else {
            return;
        };
        let player = sim
            .players
            .current_id(owner)
            .filter(|id| sim.players.shot_player(*id, &live) == Some(owner));
        if launch {
            let source = if let Some(id) = player {
                let Some(source) = Source::player(sim, &live, id) else {
                    return;
                };
                source
            } else {
                Source {
                    id: Some(owner),
                    ..Source::default()
                }
            };
            self.emit(chunks, sim, origin, "minecraft:projectile_shoot", source);
        } else {
            let dampened = hit.is_some_and(|p @ [x, y, z]| {
                chunks
                    .get(&chunk(p))
                    .is_some_and(|l| l.chunk.read().unwrap().block(x, y, z).is_some_and(dampens))
            });
            self.emit(
                chunks,
                sim,
                origin,
                "minecraft:projectile_land",
                Source {
                    id: Some(projectile),
                    owner: Some(owner),
                    player,
                    dampened,
                    ..Source::default()
                },
            );
        }
    }

    fn listens(&self, chunks: &Chunks, pos: Pos, name: &str, f: u8) -> bool {
        let Some(state) = self
            .read(chunks, pos)
            .and_then(|id| self.registry.block_state(id))
        else {
            return false;
        };
        if state.name != name
            || !state
                .pairs()
                .any(|(k, v)| k == "sculk_sensor_phase" && v == "inactive")
        {
            return false;
        }
        if name == CALIBRATED {
            let read = |at| self.read(chunks, at);
            let preview = self.preview(chunks);
            return self
                .signals(&read, &preview)
                .calibration(pos, state)
                .is_some_and(|input| input == 0 || input == f);
        }
        true
    }

    fn propose(
        &self,
        chunks: &mut Chunks,
        key: ChunkPos,
        index: usize,
        now: i64,
        event: Vibration,
    ) {
        let Some(loaded) = chunks.get_mut(&key) else {
            return;
        };
        let Some(s) = loaded
            .circuit
            .sensors
            .as_deref_mut()
            .and_then(|s| s.get_mut(index))
        else {
            return;
        };
        if s.propose(now, event) {
            let result = s.save(Arc::make_mut(&mut loaded.chunk.write().unwrap()));
            if let Err(err) = result {
                eprintln!("Cannot record vibration at {:?}: {err}", s.pos);
                if let Some(live) = self.owner.upgrade() {
                    live.request_stop();
                }
                return;
            }
            self.dirty.mark(key, loaded);
        }
    }

    pub(in crate::play::world) fn jukebox_event(
        &self,
        chunks: &Chunks,
        pos: Pos,
        event: &'static str,
    ) -> Option<i32> {
        let mobs = self.mobs.upgrade()?;
        self.generic(
            chunks,
            mobs.get()?,
            &self.owner.upgrade()?,
            center(pos),
            event,
            &Source::default(),
        )
    }

    fn generic(
        &self,
        chunks: &Chunks,
        sim: &mobs::Simulation,
        live: &Arc<TickWorld>,
        origin: Point,
        event: &'static str,
        source: &Source,
    ) -> Option<i32> {
        let pos = block(origin);
        if !live.owns(chunk(pos)) {
            return None;
        }
        let loaded = chunks.get(&chunk(pos))?;
        let radius = match event {
            "minecraft:shriek" => 32,
            "minecraft:jukebox_play" | "minecraft:jukebox_stop_play" => 10,
            _ => 16,
        };
        let Some(hook) = &sim.game_events else {
            return Some(radius);
        };
        let snapshot = loaded.chunk.read().unwrap().clone();
        let changed = hook(GameEvent {
            origin,
            pos,
            name: event,
            source: source.entity.clone(),
            listener: false,
            cancelled: false,
            radius,
            owner: live.clone(),
            chunk: snapshot,
        })?;
        (changed >= 0).then_some(changed.min(64))
    }

    fn emit(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        origin: Point,
        event: &'static str,
        source: Source,
    ) {
        let from = block(origin);
        let Some(live) = self.owner.upgrade() else {
            return;
        };
        let Some(radius) = self.generic(chunks, sim, &live, origin, event, &source) else {
            return;
        };
        if self.debug.games_enabled()
            && let Some(id) = self.registry.id("minecraft:game_event", event)
        {
            self.debug.game(from, origin, id);
        }
        if event == crate::redstone::music::PLAY
            && let Some(loaded) = chunks.get_mut(&chunk(from))
        {
            self.queue_tone(
                loaded,
                Tone {
                    order: self.next_tick_order.fetch_add(1, Ordering::Relaxed),
                    pos: from,
                    tick: sim.clock.game_time(),
                    player: source.player,
                    source: source.id,
                    radius,
                },
            );
        }
        let sneak = source.sneak
            && matches!(
                event,
                "minecraft:step"
                    | "minecraft:hit_ground"
                    | "minecraft:swim"
                    | "minecraft:projectile_shoot"
                    | "minecraft:item_interact_start"
                    | "minecraft:item_interact_finish"
            );
        if !sneak && !source.dampened && event != "minecraft:flap" {
            sim.warden_vibration(chunks, origin, event, source.player);
        }
        let f = frequency(event);
        if f == 0 || (source.dampened && !sneak) {
            return;
        }
        let min = from.map(|v| (v - radius) >> 4);
        let max = from.map(|v| (v + radius) >> 4);
        let now = sim.clock.game_time();
        for x in min[0]..=max[0] {
            for z in min[2]..=max[2] {
                let key = ChunkPos::new(x, z);
                let Some(l) = chunks.get_mut(&key).filter(|l| self.sensor_writable(l)) else {
                    continue;
                };
                if !live.owns(key) {
                    continue;
                }
                l.index_sensors(self.in_place_java);
                let count = l.circuit.sensors.as_deref().map_or(0, |s| s.len());
                for i in 0..count {
                    let s = &chunks[&key].circuit.sensors.as_deref().unwrap()[i];
                    let pos = s.pos;
                    if s.current.is_some()
                        || !(min[1]..=max[1]).contains(&(pos[1] >> 4))
                        || (0..3)
                            .map(|axis| (pos[axis] - from[axis]).pow(2))
                            .sum::<i32>()
                            > s.range * s.range
                    {
                        continue;
                    }
                    if sneak {
                        if let Some(uuid) = source.id {
                            sim.players.avoided_vibration(uuid);
                        }
                        continue;
                    }
                    let cancelled = (pos == from
                        && matches!(event, "minecraft:block_place" | "minecraft:block_destroy"))
                        || !self.listens(chunks, pos, s.name, f);
                    if let Some(hook) = &sim.game_events {
                        let snapshot = chunks[&key].chunk.read().unwrap().clone();
                        if hook(GameEvent {
                            origin,
                            pos,
                            name: event,
                            source: source.entity.clone(),
                            listener: true,
                            cancelled,
                            radius,
                            owner: live.clone(),
                            chunk: snapshot,
                        })
                        .is_none()
                        {
                            continue;
                        }
                    } else if cancelled {
                        continue;
                    }
                    if occluded(chunks, from, pos) {
                        continue;
                    }
                    self.propose(
                        chunks,
                        key,
                        i,
                        now,
                        Vibration {
                            event,
                            distance: distance(center(pos), origin),
                            origin,
                            source: source.id,
                            projectile_owner: source.owner,
                        },
                    );
                }
            }
        }
    }
}

#[test]
fn rebound_and_shearing_keep_their_distinct_sensor_frequencies() {
    assert_eq!(frequency("minecraft:bounce"), 2);
    assert_eq!(frequency("minecraft:shear"), 6);
}
