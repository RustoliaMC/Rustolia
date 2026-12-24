//! Player contact and sensor vibrations converge at tryShriek. The 90-tick
//! response uses the normal saved block-tick queue, so it pauses on unload.
use super::*;
use crate::drops::motion::Blocks;
use crate::random::RandomSource;
use crate::registry::CollisionBox;

type Pos = [i32; 3];
const ID: &str = "minecraft:sculk_shrieker";
fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}
fn center(p: Pos) -> [f64; 3] {
    p.map(|n| f64::from(n) + 0.5)
}

fn spawn_space(
    registry: &RegistrySnapshot,
    block: impl FnMut(i32, i32, i32) -> Option<u32>,
    [x, y, z]: Pos,
    obstructed: impl FnOnce(CollisionBox) -> bool,
) -> io::Result<bool> {
    let point = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
    let body = Kind::Warden.body(point);
    let mut terrain = Blocks { registry, block };
    // The Warden's width fits in this column, but its height spans three cells.
    for by in y..body.max[1].ceil() as i32 {
        if terrain
            .at([x, by, z])?
            .is_none_or(|(_, meta)| meta.has_fluid)
        {
            return Ok(false);
        }
    }
    Ok(terrain.obstacles(body)?.is_empty() && !obstructed(body))
}

fn available(sim: &Simulation, l: &Loaded) -> bool {
    sim.gameplay_editable(l) && l.writing.strong_count() == 0
}
fn active(c: &ChunkData, [x, y, z]: Pos, expected: bool) -> bool {
    c.block(x, y, z).is_some_and(|s| {
        *s.name() == ID
            && s.property("shrieking")
                .is_some_and(|v| (*v == "true") == expected)
    })
}

impl World {
    pub(in crate::play) fn step_shrieker(
        &self,
        view: &View,
        actor: &roster::Slot,
        pos: Pos,
    ) -> io::Result<()> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || self.mobs.get().is_none()
        {
            return Ok(());
        }
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let id = actor.id;
        self.ground_call(view, Some(actor), move |_, chunks, claim| {
            let sim = simulation.get().unwrap();
            if let Some(chunk) = chunks
                .get(&cell(pos))
                .filter(|c| available(sim, c) && live.owns(cell(pos)))
                .map(|c| c.chunk.read().unwrap().clone())
                && active(&chunk, pos, false)
                && sim.plate_events.as_ref().is_none_or(|callback| {
                    callback(events::PlateEvent {
                        chunk,
                        owner: live.clone(),
                        pos,
                        inside: false,
                        entity: events::PlateEntity::Player(id),
                    })
                })
            {
                sim.try_shriek(chunks, &live, pos, id)?;
            }
            claim.respond(())
        })
    }
}

impl Simulation {
    // Listen only to sculk_sensor_tendrils_clicking, at most eight blocks
    // away. Keep the identity over the travel delay and through chunk saves.
    pub(in crate::play::world) fn sensor_click(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        source: Pos,
        player: i32,
    ) -> io::Result<()> {
        let Some(uuid) = self.players.shot_player(player, live) else {
            return Ok(());
        };
        let [x, _, z] = source;
        for cx in (x - 8) >> 4..=(x + 8) >> 4 {
            for cz in (z - 8) >> 4..=(z + 8) >> 4 {
                let key = ChunkPos::new(cx, cz);
                let Some(loaded) = chunks
                    .get(&key)
                    .filter(|l| available(self, l) && live.owns(key))
                else {
                    continue;
                };
                let base = loaded.chunk.read().unwrap().clone();
                for pos in base.shriekers(false) {
                    if cell(pos) != key || !active(&base, pos, false) {
                        continue;
                    }
                    let d2 = (0..3)
                        .map(|i| (f64::from(pos[i]) - f64::from(source[i])).powi(2))
                        .sum::<f64>();
                    if d2 > 64. || circuit::occluded(chunks, source, pos) {
                        continue;
                    }
                    let loaded = chunks.get_mut(&key).unwrap();
                    let queued = Arc::make_mut(&mut *loaded.chunk.write().unwrap()).queue_shriek(
                        pos,
                        source,
                        d2.sqrt() as f32,
                        uuid,
                        self.clock.game_time(),
                    )?;
                    if queued {
                        let list = loaded
                            .circuit
                            .shriekers
                            .get_or_insert_with(|| base.shriekers(true));
                        if !list.contains(&pos) {
                            list.push(pos)
                        }
                        self.dirty.mark(key, loaded);
                    }
                }
            }
        }
        Ok(())
    }

    pub(in crate::play::world) fn tick_shriekers(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        keys: &[ChunkPos],
    ) -> io::Result<()> {
        let mut arrivals = Vec::new();
        let tick = self.clock.game_time();
        for &key in keys {
            let Some(loaded) = chunks.get_mut(&key).filter(|l| available(self, l)) else {
                continue;
            };
            if loaded.circuit.shriekers.is_none() {
                loaded.circuit.shriekers = Some(loaded.chunk.read().unwrap().shriekers(true));
            }
            if loaded.circuit.shriekers.as_ref().unwrap().is_empty() {
                continue;
            }
            let ready = circuit::vibration_neighbors_ready(chunks, live, key);
            let loaded = chunks.get_mut(&key).unwrap();
            let list = loaded.circuit.shriekers.as_mut().unwrap();
            let mut copy = loaded.chunk.write().unwrap();
            let data = Arc::make_mut(&mut *copy);
            list.retain(|&pos| {
                if !active(data, pos, false) {
                    return false;
                }
                match data.advance_shriek(pos, tick, ready) {
                    Ok(Some(None)) => true,
                    Ok(Some(Some(uuid))) => {
                        arrivals.push((pos, uuid));
                        false
                    }
                    _ => false,
                }
            });
            drop(copy);
            self.dirty.mark(key, loaded);
        }
        for (pos, uuid) in arrivals {
            if let Some(player) = self.players.current_id(uuid) {
                self.try_shriek(chunks, live, pos, player)?
            }
        }
        Ok(())
    }

    fn can_respond(&self, chunk: &ChunkData, [x, y, z]: Pos) -> bool {
        self.difficulty() != Difficulty::Peaceful
            && self.clock.rules().spawn_wardens
            && chunk
                .block(x, y, z)
                .and_then(|b| b.property("can_summon"))
                .is_some_and(|s| *s == "true")
    }

    fn try_shriek(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        pos: Pos,
        player: i32,
    ) -> io::Result<()> {
        let key = cell(pos);
        let Some(power) = self.circuit.upgrade() else {
            return Ok(());
        };
        let Some(power) = power.get() else {
            return Ok(());
        };
        let Some(loaded) = chunks
            .get_mut(&key)
            .filter(|l| available(self, l) && live.owns(key))
        else {
            return Ok(());
        };
        let base = loaded.chunk.read().unwrap().clone();
        if !active(&base, pos, false) || base.warning(pos).is_err() {
            return Ok(());
        }
        let point = center(pos);
        let warning = if self.can_respond(&base, pos) {
            let bounds = crate::registry::CollisionBox {
                min: point.map(|n| n - 24.),
                max: point.map(|n| n + 24.),
            };
            if self
                .mob_snapshot(key)
                .iter()
                .flat_map(|g| g.iter())
                .any(|m| {
                    m.kind == Kind::Warden
                        && m.health > 0.
                        && bounds.intersects_entity(&m.body(m.pose.pos))
                })
            {
                return Ok(());
            }
            let Some(level) = self.players.warn_warden(pos, player) else {
                return Ok(());
            };
            level
        } else {
            0
        };
        let mut updated = (*base).clone();
        updated.set_shrieking(pos, Some(warning))?;
        let [x, y, z] = pos;
        let updated = Arc::new(updated);
        loaded.replace(updated.clone());
        loaded.publish(
            pos,
            base.block(x, y, z).unwrap(),
            updated.block(x, y, z).unwrap(),
        );
        loaded.schedule_block(pos, ID, 90, 0, power)?;
        loaded.effects.level_event_data(pos, 3007, 0);
        self.dirty.mark(key, loaded);
        power.game_event(chunks, point, "minecraft:shriek", Some(player));
        Ok(())
    }

    pub(in crate::play::world) fn finish_shriek(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        pos: Pos,
    ) -> io::Result<()> {
        let key = cell(pos);
        let Some(loaded) = chunks
            .get_mut(&key)
            .filter(|l| available(self, l) && live.owns(key))
        else {
            return Ok(());
        };
        let base = loaded.chunk.read().unwrap().clone();
        if !active(&base, pos, true) {
            return Ok(());
        }
        let Ok(level) = base.warning(pos) else {
            return Ok(());
        };
        let mut updated = (*base).clone();
        updated.set_shrieking(pos, None)?;
        let [x, y, z] = pos;
        let updated = Arc::new(updated);
        loaded.replace(updated.clone());
        loaded.publish(
            pos,
            base.block(x, y, z).unwrap(),
            updated.block(x, y, z).unwrap(),
        );
        self.dirty.mark(key, loaded);
        if self.can_respond(&base, pos) {
            self.shrieker_response(chunks, live, pos, level)?;
        }
        Ok(())
    }

    pub(in crate::play::world) fn shrieker_response(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        pos: Pos,
        level: i32,
    ) -> io::Result<()> {
        if level <= 0
            || self.difficulty() == Difficulty::Peaceful
            || !self.clock.rules().spawn_wardens
        {
            return Ok(());
        }
        if level < 4 || !self.spawn_warden(chunks, live, pos)? {
            let sound = match level {
                1 => "minecraft:entity.warden.nearby_close",
                2 => "minecraft:entity.warden.nearby_closer",
                3 => "minecraft:entity.warden.nearby_closest",
                _ => "minecraft:entity.warden.listening_angry",
            };
            let origin = farming::precipitation::with_level_random(|r| {
                Ok(pos.map(|v| f64::from(v + r.next_bounded(21) - 10)))
            })?;
            self.play_sound(sound, 5, origin, 5., 1.);
        }
        self.players
            .darkness(live, center(pos), 40., None, &self.clock);
        Ok(())
    }

    fn spawn_warden(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        origin @ [cx, cy, cz]: Pos,
    ) -> io::Result<bool> {
        let border = self.border.at(self.clock.game_time());
        let half = border.size * 0.5;
        for _ in 0..20 {
            let (x, z) = farming::precipitation::with_level_random(|r| {
                Ok((cx + r.next_bounded(11) - 5, cz + r.next_bounded(11) - 5))
            })?;
            let key = cell([x, cy, z]);
            if f64::from(x + 1) <= border.center_x - half
                || f64::from(x) >= border.center_x + half
                || f64::from(z + 1) <= border.center_z - half
                || f64::from(z) >= border.center_z + half
            {
                continue;
            }
            let Some(loaded) = chunks
                .get(&key)
                .filter(|l| available(self, l) && live.owns(key))
            else {
                continue;
            };
            let base = loaded.chunk.read().unwrap().clone();
            let meta = |y| {
                self.registry
                    .block_metadata(self.registry.block_id(base.block(x, y, z)?)?)
            };
            let Some(y) = (cy - 6..=cy + 6).rev().find(|&y| {
                meta(y).is_some_and(|s| s.collision.is_empty())
                    && meta(y - 1).is_some_and(|s| s.sturdy_faces & 2 != 0)
            }) else {
                continue;
            };
            let point = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
            if !game::allowed(point)
                || !spawn_space(
                    &self.registry,
                    |bx, by, bz| {
                        let at = cell([bx, by, bz]);
                        if at == key {
                            self.registry.block_id(base.block(bx, by, bz)?)
                        } else {
                            let chunk = chunks.get(&at)?.chunk.read().unwrap();
                            self.registry.block_id(chunk.block(bx, by, bz)?)
                        }
                    },
                    [x, y, z],
                    |body| self.blocks_building(key, body),
                )?
            {
                continue;
            }
            if let Some(handler) = &self.village_defense_events {
                let Some(owner) = self.owner.upgrade() else {
                    return Ok(false);
                };
                let chunk = chunks[&cell(origin)].chunk.read().unwrap().clone();
                if handler(events::VillageDefenseEvent {
                    creaking: false,
                    warden: true,
                    pos: origin,
                    chunk,
                    owner,
                }) != Some(true)
                {
                    return Ok(false);
                }
            }
            let mut mob = self.spawn(Kind::Warden, point, false)?;
            mob.pose.rotation[0] =
                farming::precipitation::with_level_random(|r| Ok(r.next_float() * 360.))?;
            mob.warden.as_mut().unwrap().emerge();
            mob.spawn_origin = Some(crate::mobs::SpawnOrigin::Natural);
            if !self.approve_creature(&mob, events::CreatureSpawnReason::Natural, || base.clone()) {
                return Ok(false);
            }
            self.state.lock().unwrap().insert(mob);
            self.play_sound("minecraft:entity.warden.emerge", 5, point, 5., 1.);
            return Ok(true);
        }
        Ok(false)
    }
}

#[test]
fn warden_spawn_space_checks_the_full_body() -> io::Result<()> {
    let mut registry = crate::registry::terrain_registry(&["minecraft:stone", "minecraft:water"]);
    let air = registry.default_block_state("minecraft:air").unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let water = registry.default_block_state("minecraft:water").unwrap();
    registry.test_block_shape(air, &[]);
    registry.test_block_shape(water, &[]);
    registry.test_block_shape(
        stone,
        &[CollisionBox {
            min: [0.; 3],
            max: [1.; 3],
        }],
    );
    registry.test_water_source(water);
    let pos = [15, 64, 0];
    let fits = |replacement: Option<(Pos, u32)>, entity: Option<CollisionBox>| {
        spawn_space(
            &registry,
            |x, y, z| {
                Some(
                    replacement
                        .filter(|&(p, _)| p == [x, y, z])
                        .map_or(air, |(_, id)| id),
                )
            },
            pos,
            |body| entity.is_some_and(|other| body.intersects_entity(&other)),
        )
    };
    assert!(!fits(Some(([15, 66, 0], stone)), None)?);
    assert!(!fits(Some(([15, 65, 0], water)), None)?);
    assert!(!fits(None, Some(Kind::Warden.body([15.5, 66., 0.5])))?);
    assert!(fits(Some(([15, 63, 0], stone)), None)?);
    assert!(fits(Some(([15, 67, 0], stone)), None)?);
    Ok(())
}
