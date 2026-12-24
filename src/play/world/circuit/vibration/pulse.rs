//! Owner-local vibration travel, redstone pulses and cooldowns.
use super::*;
use crate::protocol::{Packet, pack_position, put_varint};
use crate::random::RandomSource;

fn ticking(live: &TickWorld, key: ChunkPos) -> bool {
    live.owns(key)
        && live.tick_readiness(key).is_some_and(|s| {
            matches!(
                s.status,
                FullChunkStatus::EntityTicking | FullChunkStatus::BlockTicking
            )
        })
}

pub(in crate::play::world) fn vibration_neighbors_ready(
    chunks: &Chunks,
    live: &TickWorld,
    key: ChunkPos,
) -> bool {
    (-1..=1).all(|x| {
        (-1..=1).all(|z| {
            let near = ChunkPos::new(key.x + x, key.z + z);
            chunks.contains_key(&near) && ticking(live, near)
        })
    })
}

fn phase(state: &BlockState, value: &str) -> bool {
    state
        .property("sculk_sensor_phase")
        .is_some_and(|phase| *phase == value)
}

fn wet(state: &BlockState) -> bool {
    state
        .property("waterlogged")
        .is_some_and(|water| *water == "true")
}

impl Simulation {
    pub(in crate::play::world) fn tick_sensors(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        self.drain_entity_events(chunks, live, sim);
        let mut listeners = Vec::new();
        let mut tones = Vec::new();
        chunks.visit_pending(|loaded| {
            if let Some(state) = loaded.circuit.pistons.as_mut() {
                tones.append(&mut state.tones);
            }
        });
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
            if !self.sensor_writable(loaded) {
                continue;
            }
            loaded.index_sensors(self.in_place_java);
            if loaded
                .circuit
                .sensors
                .as_ref()
                .is_some_and(|s| !s.is_empty())
                && ticking(live, key)
            {
                listeners.push(key);
            }
        }
        tones.sort_unstable_by_key(|tone| tone.order);
        for tone in tones {
            sim.allays_hear(chunks, live, tone);
        }
        let sensor_count = listeners.len();
        let actors = sim.vibration_actors(chunks, &mut listeners);
        self.contacts(chunks, live, sim, &listeners, &actors);
        listeners.truncate(sensor_count);
        let now = sim.clock.game_time();
        for key in listeners {
            if !chunks[&key]
                .circuit
                .sensors
                .as_deref()
                .is_some_and(|all| all.iter().any(Station::busy))
            {
                continue;
            }
            // Do not force-load a neighboring chunk when the wave arrives.
            let ready = vibration_neighbors_ready(chunks, live, key);
            let mut arrivals = Vec::new();
            let loaded = chunks.get_mut(&key).unwrap();
            let mut changed = false;
            for s in loaded.circuit.sensors.as_deref_mut().unwrap() {
                let selected = s.current.is_none();
                s.select(now);
                let Some(value) = s.current.as_deref().copied() else {
                    continue;
                };
                if s.particle {
                    s.particle = false;
                    sim.vibration_particle(
                        value.origin,
                        value.distance,
                        center(s.pos),
                        None,
                        s.remaining,
                    );
                }
                let advance = s.remaining > 0;
                if advance {
                    s.remaining -= 1;
                }
                let receive = s.remaining == 0 && ready;
                if receive {
                    s.current = None;
                    let [x, y, z] = s.pos;
                    let active = loaded
                        .chunk
                        .read()
                        .unwrap()
                        .block(x, y, z)
                        .is_some_and(|state| {
                            *state.name() == s.name
                                && state
                                    .property("sculk_sensor_phase")
                                    .is_none_or(|p| *p == "inactive")
                        });
                    if active {
                        s.frequency = frequency(value.event);
                        arrivals.push((s.pos, s.name, s.range, value));
                    }
                }
                if selected || advance || receive {
                    changed = true;
                    s.save(Arc::make_mut(&mut loaded.chunk.write().unwrap()))?;
                }
            }
            if changed {
                self.dirty.mark(key, loaded);
            }
            for (pos, name, range, vibration) in arrivals {
                self.receive(chunks, ground, sim, live, pos, name, range, vibration)?;
            }
        }
        Ok(())
    }

    fn click(&self, chunks: &Chunks, pos: Pos, sound: &str) -> io::Result<()> {
        if let Some(id) = self.registry.id("minecraft:sound_event", sound) {
            let pitch =
                farming::precipitation::with_level_random(|r| Ok(0.8 + r.next_float() * 0.2))?;
            chunks[&chunk(pos)]
                .effects
                .block_sound(pos, id, 1., pitch, None);
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    fn sensor_state(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        old: u32,
        next: BlockState,
        delay: Option<u8>,
        notify: bool,
    ) -> io::Result<()> {
        let id = self
            .registry
            .block_id(&next)
            .ok_or_else(|| invalid("invalid sculk transition"))?;
        if id == old {
            return Ok(());
        }
        let key = chunk(pos);
        self.write(chunks.get_mut(&key).unwrap(), pos, id)?;
        self.notify(chunks, ground, pos, Some(old))?;
        if let Some(wait) = delay {
            chunks.get_mut(&key).unwrap().schedule(
                pos,
                &next.name().to_string_lossy(),
                wait,
                0,
                self,
            )?;
        }
        if notify {
            self.apply(chunks, ground, &[Action::SensorNotify(pos)], None)?;
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    fn receive(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        sim: &mobs::Simulation,
        live: &TickWorld,
        pos: Pos,
        name: &str,
        range: i32,
        event: Vibration,
    ) -> io::Result<()> {
        let Some(id) = self.read(chunks, pos) else {
            return Ok(());
        };
        let state = self.state(id);
        if *state.name() != name || !phase(&state, "inactive") {
            return Ok(());
        }
        let d = distance(block(event.origin).map(f64::from), pos.map(f64::from));
        let target = (15 - (15. / f64::from(range) * f64::from(d)).floor() as i32).max(1) as u8;
        let current = state
            .property("power")
            .and_then(|p| p.to_string_lossy().parse().ok())
            .unwrap_or(0);
        let power = self.dispatch(chunks, &Batch::default(), pos, current, target);
        if !(1..=15).contains(&power) {
            return Ok(());
        }
        let dry = !wet(&state);
        let next = state
            .with_property("sculk_sensor_phase", "active")
            .with_property("power", power.to_string().as_str());
        self.sensor_state(
            chunks,
            ground,
            pos,
            id,
            next,
            Some(if name == CALIBRATED { 10 } else { 30 }),
            true,
        )?;
        let player = event.projectile_owner.or(event.source).and_then(|uuid| {
            sim.players
                .current_id(uuid)
                .filter(|&id| sim.players.shot_player(id, live) == Some(uuid))
        });
        let f = usize::from(frequency(event.event));
        for face in 0..6 {
            let at = crate::redstone::offset(pos, face);
            if self
                .read(chunks, at)
                .and_then(|id| self.registry.block_state(id))
                .is_some_and(|s| s.name == "minecraft:amethyst_block")
            {
                self.game_event(chunks, center(at), RESONANCE[f - 1], player);
                if let Some(id) = self.registry.id(
                    "minecraft:sound_event",
                    "minecraft:block.amethyst_block.resonate",
                ) {
                    let tones = [0, 0, 2, 4, 6, 7, 9, 10, 12, 14, 15, 18, 19, 21, 22, 24];
                    let pitch = 2f64.powf(f64::from(tones[f] - 12) / 12.) as f32;
                    chunks[&chunk(at)]
                        .effects
                        .block_sound(at, id, 1., pitch, None);
                }
            }
        }
        self.game_event(
            chunks,
            center(pos),
            "minecraft:sculk_sensor_tendrils_clicking",
            player,
        );
        if let Some(player) = player {
            sim.sensor_click(chunks, live, pos, player)?;
        }
        if dry {
            self.click(chunks, pos, "minecraft:block.sculk_sensor.clicking")?;
        }
        Ok(())
    }

    pub(in crate::play::world::circuit) fn sculk_tick(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        id: u32,
    ) -> io::Result<()> {
        if !self.sensor_writable(&chunks[&chunk(pos)]) {
            return Ok(());
        }
        let state = self.state(id);
        if *state.name() == "minecraft:sculk_catalyst" {
            self.sensor_state(
                chunks,
                ground,
                pos,
                id,
                state.with_property("bloom", "false"),
                None,
                false,
            )?;
        } else if phase(&state, "active") {
            let power = state
                .property("power")
                .and_then(|v| v.to_string_lossy().parse().ok())
                .unwrap_or(0);
            let requested = self.dispatch(chunks, &Batch::default(), pos, power, 0);
            if requested > 0 {
                if requested <= 15 {
                    self.sensor_state(
                        chunks,
                        ground,
                        pos,
                        id,
                        state.with_property("power", requested.to_string().as_str()),
                        None,
                        false,
                    )?;
                }
            } else {
                let next = state
                    .with_property("sculk_sensor_phase", "cooldown")
                    .with_property("power", "0");
                self.sensor_state(chunks, ground, pos, id, next, Some(10), true)?;
            }
        } else if phase(&state, "cooldown") {
            let dry = !wet(&state);
            self.sensor_state(
                chunks,
                ground,
                pos,
                id,
                state.with_property("sculk_sensor_phase", "inactive"),
                None,
                false,
            )?;
            if dry {
                self.click(chunks, pos, "minecraft:block.sculk_sensor.clicking_stop")?;
            }
        }
        Ok(())
    }
}

impl mobs::Simulation {
    pub(in crate::play::world) fn vibration_particle(
        &self,
        origin: Point,
        distance: f32,
        target: Point,
        entity: Option<(i32, f32)>,
        remaining: i32,
    ) {
        let Some(id) = self
            .registry
            .id("minecraft:particle_type", "minecraft:vibration")
        else {
            return;
        };
        let duration = distance.floor();
        let mut at = origin;
        if duration > 0. && (remaining as f32) < duration {
            let t = 1. - f64::from(remaining) / f64::from(duration);
            for i in 0..3 {
                at[i] += (target[i] - at[i]) * t;
            }
        }
        let mut payload = Vec::with_capacity(64);
        put_varint(&mut payload, id as usize);
        if let Some((id, offset)) = entity {
            put_varint(&mut payload, 1); // EntityPositionSource
            put_varint(&mut payload, id as usize);
            payload.extend(offset.to_be_bytes());
        } else {
            put_varint(&mut payload, 0); // BlockPositionSource
            payload.extend(pack_position(block(target)).to_be_bytes());
        }
        put_varint(&mut payload, remaining as usize);
        payload.extend([0, 0]);
        for coord in at {
            payload.extend(coord.to_be_bytes());
        }
        payload.extend([0; 24]);
        put_varint(&mut payload, 1);
        payload.push(0);
        self.players.broadcast(
            at,
            32.,
            Packet {
                id: PlayerEntities::LEVEL_PARTICLES,
                payload,
            },
        );
    }
}
