//! TrialSpawner.tickServer and TrialSpawnerState. Only the owner of the
//! loaded room edits its block entity. Keep absolute deadlines across unloads.
use super::*;
use crate::chunk::trial::{Phase, Trial, reward};
use crate::play::roster::TrialPlayer;
use crate::play::world::farming::precipitation::with_level_random;
use crate::protocol::{Packet, pack_position, put_varint};

mod encounter;

type Pos = [i32; 3];
type Id = [u8; 16];

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}
fn floor(pos: [f64; 3]) -> Pos {
    pos.map(|v| v.floor() as i32)
}
fn center(pos: Pos) -> [f64; 3] {
    pos.map(|v| f64::from(v) + 0.5)
}
fn distance(a: Pos, b: Pos) -> f64 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| (f64::from(a) - f64::from(b)).powi(2))
        .sum()
}

struct Tick<'a> {
    sim: &'a Simulation,
    live: &'a TickWorld,
    ground: &'a ground::Ground,
    players: &'a [TrialPlayer],
    now: i64,
    can_spawn: bool,
}

/// Event listeners run before publication, with the current, unmodified
/// snapshot. Do not hold the world checkpoint or mob locks during a callback.
#[derive(Default)]
struct Effects {
    spawn: Option<Box<Mob>>,
    discard: Vec<(ChunkPos, Id)>,
    drops: Vec<crate::drops::GroundItem>,
    particles: Vec<(Pos, i32, u32)>,
    shutter: Option<&'static str>,
}

impl Simulation {
    pub(super) fn tick_trials(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        mut keys: Vec<ChunkPos>,
    ) -> io::Result<()> {
        let now = self.clock.game_time();
        let rules = self.clock.rules();
        let can_spawn = rules.spawner_blocks_work
            && rules.spawn_mobs
            && self.difficulty() != Difficulty::Peaceful;
        let mut players = None;
        keys.sort_unstable();
        for key in keys {
            let Some(cache) = chunks[&key].spawners.as_ref() else {
                continue;
            };
            for index in 0..cache.trials.len() {
                let Some(before) = chunks[&key]
                    .spawners
                    .as_ref()
                    .and_then(|cache| cache.trials.get(index))
                else {
                    break;
                };
                let scan = pack_position(before.pos).wrapping_add(now) % 20 == 0;
                if !scan && before.mobs.is_empty() && before.players.is_empty() {
                    match before.phase {
                        Phase::Waiting if can_spawn && before.spawn.is_some() => continue,
                        Phase::Cooldown if now < before.end => continue,
                        _ => {}
                    }
                }
                let tick = Tick {
                    sim: self,
                    live,
                    ground,
                    now,
                    can_spawn,
                    players: if scan || before.phase == Phase::Active && now >= before.next {
                        players.get_or_insert_with(|| self.players.trial_all_players())
                    } else {
                        &[]
                    },
                };
                let mut trial = before.clone();
                let mut effects = Effects::default();
                tick.advance(chunks, &mut trial, scan, &mut effects)?;
                if &trial != before {
                    let before = before.clone();
                    tick.commit(chunks, index, &before, trial, effects)?;
                }
            }
        }
        Ok(())
    }
}

impl Simulation {
    /// Encode both client packets before a spawn egg edit is committed,
    /// like `spawner_changed`. Only the block entity changed.
    pub(in crate::play::world) fn trial_retargeted(
        &self,
        state: &crate::chunk::BlockState,
        trial: &Trial,
    ) -> io::Result<impl FnOnce() + Send + 'static + use<>> {
        let id = self
            .registry
            .block_id(state)
            .ok_or_else(|| invalid("missing trial spawner block state"))?;
        let kind = self
            .registry
            .block_entity_id("minecraft:trial_spawner")
            .ok_or_else(|| invalid("missing trial spawner block entity"))?;
        let mut block = pack_position(trial.pos).to_be_bytes().to_vec();
        let mut data = block.clone();
        put_varint(&mut block, id as usize);
        put_varint(&mut data, kind as usize);
        data.extend(
            crate::nbt::write_network(&trial.update_tag())
                .map_err(|_| invalid("invalid trial spawner update"))?,
        );
        let players = self.players.clone();
        let cell = cell(trial.pos);
        Ok(move || {
            players.broadcast_chunk(
                cell,
                [
                    Packet {
                        id: 8,
                        payload: block,
                    },
                    Packet {
                        id: 6,
                        payload: data,
                    },
                ],
            )
        })
    }
}

impl Tick<'_> {
    fn choose(&self, trial: &mut Trial) -> io::Result<()> {
        trial.spawn = Some(with_level_random(|rng| Ok(trial.profile.choose(rng)))?);
        Ok(())
    }

    fn advance(
        &self,
        chunks: &Chunks,
        trial: &mut Trial,
        scan: bool,
        effects: &mut Effects,
    ) -> io::Result<()> {
        let now = self.now;
        // ACTIVE uses the old configuration and additional-player count for
        // this tick even when detection switches to the ominous profile.
        let config = trial
            .profile
            .config(trial.ominous, trial.players.len().saturating_sub(1));
        let tracked = self.tracked(chunks, trial);
        let previous = trial.mobs.len();
        trial.mobs.retain(|id| tracked.contains_key(id));
        if trial.mobs.len() != previous {
            trial.next = now.wrapping_add(config.interval);
        }
        match trial.phase {
            Phase::Inactive => {
                if trial.spawn.is_none() {
                    self.choose(trial)?;
                }
                trial.phase = Phase::Waiting;
            }
            Phase::Waiting | Phase::Active if !self.can_spawn => {
                trial.players.clear();
                trial.total = 0;
                trial.end = 0;
                trial.next = 0;
                trial.phase = Phase::Waiting;
            }
            Phase::Waiting | Phase::Active => {
                if trial.spawn.is_none() {
                    self.choose(trial)?;
                }
                if scan {
                    self.detect(chunks, trial, &tracked, effects);
                }
                if trial.phase == Phase::Waiting {
                    if !trial.players.is_empty() {
                        trial.phase = Phase::Active;
                    }
                    return Ok(());
                }
                if trial.ominous
                    && self.sim.ominous_item(
                        chunks,
                        self.live,
                        trial.pos,
                        trial.range,
                        &trial.players,
                        &trial.mobs,
                        now >= trial.end,
                    )?
                {
                    trial.end = now.wrapping_add(160);
                }
                if trial.total >= config.total {
                    if trial.mobs.is_empty() {
                        trial.end = now.wrapping_add(trial.cooldown);
                        trial.total = 0;
                        trial.next = 0;
                        trial.phase = Phase::WaitingForReward;
                    }
                } else if now >= trial.next
                    && trial.mobs.len() < config.simultaneous as usize
                    && let Some(mob) = self.spawn(chunks, trial)?
                {
                    trial.mobs.push(mob.uuid);
                    trial.total += 1;
                    trial.next = now.wrapping_add(config.interval);
                    self.choose(trial)?;
                    let flame = u32::from(trial.ominous);
                    effects.particles.push((trial.pos, 3011, flame));
                    effects.particles.push((floor(mob.pose.pos), 3012, flame));
                    effects.spawn = Some(Box::new(mob));
                }
            }
            Phase::WaitingForReward => {
                if now as f32 >= trial.end.wrapping_sub(trial.cooldown) as f32 + 40. {
                    effects.shutter = Some("minecraft:block.trial_spawner.open_shutter");
                    trial.phase = Phase::Ejecting;
                }
            }
            Phase::Ejecting => {
                let start = trial.end.wrapping_sub(trial.cooldown);
                if now.wrapping_sub(start) as f32 % 30. == 0. {
                    if trial.players.is_empty() {
                        effects.shutter = Some("minecraft:block.trial_spawner.close_shutter");
                        trial.loot = None;
                        trial.phase = Phase::Cooldown;
                    } else {
                        self.eject(chunks, trial, effects)?;
                        trial.players.remove(0);
                    }
                }
            }
            Phase::Cooldown => {
                if scan && !trial.ominous {
                    self.detect(chunks, trial, &tracked, effects);
                }
                if !trial.players.is_empty() {
                    trial.total = 0;
                    trial.next = 0;
                    trial.phase = Phase::Active;
                } else if now >= trial.end {
                    trial.ominous = false;
                    trial.mobs.clear();
                    trial.spawn = None;
                    trial.total = 0;
                    trial.next = 0;
                    trial.end = 0;
                    trial.phase = Phase::Waiting;
                }
            }
        }
        Ok(())
    }

    fn eject(&self, chunks: &Chunks, trial: &mut Trial, effects: &mut Effects) -> io::Result<()> {
        // Draw once per group but roll the chosen table once per registered
        // player, including absent players and canceled dispense attempts.
        let table = if let Some(table) = trial.loot {
            table
        } else {
            let key = with_level_random(|rng| {
                Ok(if trial.ominous {
                    rng.next_bounded(10) < 3
                } else {
                    rng.next_bounded(2) == 1
                })
            })?;
            let table = reward(trial.ominous, key);
            trial.loot = Some(table);
            table
        };
        let world = self
            .sim
            .gateway_world
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| invalid("trial spawner world unavailable"))?;
        let mut items = world.treasure.trial_spawner(table, &self.sim.registry)?;
        if items.is_empty() {
            return Ok(());
        }
        let pos = trial.pos;
        if let Some(handler) = &self.sim.vault_events {
            let Some(owner) = self.sim.owner.upgrade() else {
                return Ok(());
            };
            let chunk = chunks[&cell(pos)].chunk.read().unwrap().clone();
            let Some(approved) = handler(events::VaultEvent {
                pos,
                player: None,
                action: 1,
                from: 0,
                to: 0,
                loot_table: table,
                items,
                chunk,
                owner,
            }) else {
                return Ok(());
            };
            items = approved;
        }
        let [x, y, z] = pos.map(f64::from);
        let origin = [x + 0.5, y + 1.2 - 0.125, z + 0.5];
        effects.drops = self
            .ground
            .prepare(chunks, ground::Source::Mob(origin), items)?;
        with_level_random(|rng| {
            for drop in &mut effects.drops {
                let _speed = rng.next_double() * 0.1 + 0.2;
                let spread = 0.0172275 * 2.;
                drop.dispensed([
                    rng.triangle(0., spread),
                    rng.triangle(0.2, spread),
                    rng.triangle(0., spread),
                ]);
            }
            Ok(())
        })?;
        effects.particles.push((pos, 3014, 0));
        Ok(())
    }
}

impl Tick<'_> {
    fn commit(
        &self,
        chunks: &mut Chunks,
        index: usize,
        before: &Trial,
        after: Trial,
        effects: Effects,
    ) -> io::Result<()> {
        let pos @ [x, y, z] = before.pos;
        let key = cell(pos);
        let Some(loaded) = chunks.get_mut(&key) else {
            return Ok(());
        };
        if !self.live.owns(key)
            || !self.sim.gameplay_editable(loaded)
            || loaded.writing.strong_count() != 0
        {
            return Ok(());
        }
        let snapshot = loaded.chunk.read().unwrap().clone();
        let Some(old) = snapshot.block(x, y, z) else {
            loaded.spawners = None;
            return Ok(());
        };
        let changed = before.phase != after.phase || before.ominous != after.ominous;
        let block = if changed {
            after.block(old)
        } else {
            old.clone()
        };
        let update = if changed || after.spawn != before.spawn || effects.spawn.is_some() {
            let Some(state) = self.sim.registry.block_id(&block) else {
                return Ok(());
            };
            let Some(kind) = self.sim.registry.block_entity_id("minecraft:trial_spawner") else {
                return Ok(());
            };
            let mut state_packet = pack_position(pos).to_be_bytes().to_vec();
            let mut data = state_packet.clone();
            put_varint(&mut state_packet, state as usize);
            put_varint(&mut data, kind as usize);
            data.extend(
                crate::nbt::write_network(&after.update_tag())
                    .map_err(|_| invalid("invalid trial spawner update"))?,
            );
            Some([
                Packet {
                    id: 8,
                    payload: state_packet,
                },
                Packet {
                    id: 6,
                    payload: data,
                },
            ])
        } else {
            None
        };
        let mut next = (*snapshot).clone();
        if !next.save_trial(before, &after) {
            loaded.spawners = None;
            return Ok(());
        }
        if changed {
            next.set_block(x, y, z, block.clone())
                .map_err(io::Error::other)?;
        }
        {
            let _rewards = self.sim.rewards.read().unwrap();
            let mut current = loaded.chunk.write().unwrap();
            if !Arc::ptr_eq(&current, &snapshot) {
                loaded.spawners = None;
                return Ok(());
            }
            *current = Arc::new(next);
            if let Some(cache) = loaded.spawners.as_mut() {
                cache.trials[index] = after;
            }
            drop(current);
            if !effects.discard.is_empty() || effects.spawn.is_some() {
                let mut state = self.sim.state.lock().unwrap();
                for (cell, id) in effects.discard {
                    if let Some(group) = state.by_chunk.get_mut(&cell) {
                        Arc::make_mut(group).retain(|m| m.uuid != id);
                    }
                }
                if let Some(mob) = effects.spawn {
                    state.insert(*mob);
                }
            }
            if !effects.drops.is_empty() {
                self.ground.publish(effects.drops);
            }
            self.sim.dirty.mark(key, loaded);
        }
        if changed {
            loaded.publish(pos, old, &block);
        }
        if let Some(packets) = update {
            self.sim.players.broadcast_chunk(key, packets);
        }
        if let Some(sound) = effects.shutter {
            self.sim
                .play_sound(sound, crate::protocol::sound::BLOCKS, center(pos), 1., 1.);
        }
        for (at, id, data) in effects.particles {
            if let Some(chunk) = chunks.get(&cell(at)) {
                chunk.effects.level_event_data(at, id, data);
            }
        }
        if changed
            && let Some(circuit) = self.sim.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            power.notify(chunks, self.ground, pos, self.sim.registry.block_id(old))?;
        }
        Ok(())
    }
}
