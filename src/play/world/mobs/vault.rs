//! VaultBlockEntity.Server. Timers, rewards and the selected item move
//! together in one holder revision. Only the shared view reaches the wire.
use super::*;
use crate::chunk::vault::{ID, MAX_ITEMS, MAX_REWARDED, Phase, Vault};
use crate::nbt::write_network;
use crate::play::roster::TrialPlayer;
use crate::play::world::farming::precipitation::with_level_random;
use crate::player_data::Item;
use crate::protocol::{Packet, invalid, pack_position, put_varint};
use crate::random::RandomSource;

type Pos = [i32; 3];

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

fn available(sim: &Simulation, loaded: &Loaded) -> bool {
    sim.gameplay_editable(loaded) && loaded.writing.strong_count() == 0
}

/// A single owner invocation. Build listener proposals before taking any
/// locks needed to publish ground items or settle the player's hand.
struct Step<'a> {
    sim: &'a Simulation,
    treasure: &'a treasure::Treasure,
    base: Arc<ChunkData>,
    players: &'a [TrialPlayer],
    now: i64,
    vault: Vault,
}

impl Step<'_> {
    fn event(
        &self,
        action: u8,
        player: Option<i32>,
        to: Phase,
        items: Vec<Item>,
    ) -> Option<Vec<Item>> {
        let items = if let Some(handler) = &self.sim.vault_events {
            handler(crate::play::VaultEvent {
                pos: self.vault.pos,
                player,
                action,
                from: self.vault.phase as u8,
                to: to as u8,
                loot_table: self.vault.loot_table.clone(),
                items,
                owner: self.sim.owner.upgrade()?,
                chunk: self.base.clone(),
            })?
        } else {
            items
        };
        if items.len() > MAX_ITEMS
            || (action == 2 && items.len() > 1)
            || items.iter().any(|item| {
                item.map_post_processing().is_some()
                    || crate::drops::stack_limit(item, &self.sim.registry).is_err()
            })
        {
            return None;
        }
        Some(items)
    }

    // PlayerDetector.INCLUDING_CREATIVE_PLAYERS uses block positions and
    // no line-of-sight check. Preserve iteration order on equal sets.
    fn connect(&mut self, radius: f64) -> Phase {
        let vault = &mut self.vault;
        let mut connected = Vec::new();
        for player in self.players {
            let distance = player
                .pos
                .into_iter()
                .zip(vault.pos)
                .map(|(v, b)| (v.floor() - f64::from(b)).powi(2))
                .sum::<f64>();
            if distance < radius * radius && !vault.rewarded.contains(&player.uuid) {
                connected.push(player.uuid);
            }
        }
        let previous = &mut vault.shared.connected;
        if previous.len() != connected.len()
            || !connected.iter().all(|uuid| previous.contains(uuid))
        {
            *previous = connected;
        }
        if previous.is_empty() {
            Phase::Inactive
        } else {
            Phase::Active
        }
    }

    fn cycle(&mut self) -> io::Result<()> {
        let stack = with_level_random(|rng| {
            self.treasure.vault_display(
                &self.sim.registry,
                self.vault.display_table.as_deref().unwrap_or(&self.vault.loot_table),
                self.vault.pos,
                rng,
            )
        })?;
        if let Some(mut items) = self.event(2, None, self.vault.phase, stack.into_iter().collect()) {
            self.vault.shared.display = items.pop();
        }
        Ok(())
    }

    /// The reward is popped only in the staged copy. A paused ground
    /// store leaves both the display and the saved ejection time intact.
    fn tick(&mut self, live: &TickWorld) -> io::Result<Option<Item>> {
        let from = self.vault.phase;
        if from == Phase::Active && self.now % 20 == 0 {
            self.cycle()?;
        }
        if self.now < self.vault.resumes {
            return Ok(None);
        }
        self.vault.resumes = self.now.wrapping_add(20);
        let to = match from {
            Phase::Inactive => self.connect(4.),
            Phase::Active => self.connect(4.5),
            Phase::Unlocking => Phase::Ejecting,
            Phase::Ejecting => {
                if let Some(item) = self.vault.pending.pop() {
                    self.vault.shared.display = self.vault.pending.last().cloned();
                    return Ok(Some(item));
                }
                self.vault.total = 0;
                self.connect(4.5)
            }
        };
        if to != from {
            let player = if to == Phase::Active {
                self.vault
                    .shared
                    .connected
                    .first()
                    .and_then(|id| self.players.iter().find(|p| p.uuid == *id))
                    .filter(|p| live.owns(cell(p.pos.map(|v| v.floor() as i32))))
                    .map(|p| p.id)
            } else {
                None
            };
            if self.event(0, player, to, vec![]).is_some() {
                self.vault.phase = to;
                match to {
                    Phase::Inactive => self.vault.shared.display = None,
                    Phase::Active if self.vault.shared.display.is_none() => self.cycle()?,
                    _ => {}
                }
            }
        }
        Ok(None)
    }

    fn unlock(&mut self, player: i32, uuid: [u8; 16]) -> io::Result<bool> {
        let rewards = self
            .treasure
            .configured_rewards(&self.sim.registry, &self.vault.loot_table, self.vault.pos)?;
        if rewards.is_empty() {
            return Ok(false);
        }
        // The pinned server consumes the key even on a dispense veto.
        // A state veto suppresses only the transition and its effects.
        if let Some(items) = self.event(1, Some(player), self.vault.phase, rewards) {
            self.vault.total = items.len() as i32;
            self.vault.shared.display = items.last().cloned();
            self.vault.pending = items;
            self.vault.resumes = self.now.wrapping_add(14);
            if self
                .event(0, Some(player), Phase::Unlocking, vec![])
                .is_some()
            {
                self.vault.phase = Phase::Unlocking;
            }
            self.vault.rewarded.push(uuid);
            if self.vault.rewarded.len() > MAX_REWARDED {
                self.vault.rewarded.remove(0);
            }
            self.connect(4.5);
        }
        Ok(true)
    }

    fn update(&self, old: &Vault) -> io::Result<Option<Update>> {
        let new = &self.vault;
        if old == new {
            return Ok(None);
        }
        let mut snapshot = (*self.base).clone();
        snapshot.set_vault(new)?;
        let [x, y, z] = new.pos;
        let packets = if old.shared != new.shared {
            let kind = self
                .sim
                .registry
                .block_entity_id(ID)
                .ok_or_else(|| invalid("missing vault block entity"))?;
            let state = self
                .sim
                .registry
                .block_id(snapshot.block(x, y, z).unwrap())
                .ok_or_else(|| invalid("missing vault state"))?;
            let mut block = pack_position(new.pos).to_be_bytes().to_vec();
            let mut data = block.clone();
            put_varint(&mut block, state as usize);
            put_varint(&mut data, kind as usize);
            data.extend(
                write_network(&new.shared.update()).map_err(|_| invalid("invalid vault tag"))?,
            );
            Some([
                Packet {
                    id: 8,
                    payload: block,
                },
                Packet {
                    id: 6,
                    payload: data,
                },
            ])
        } else {
            None
        };
        Ok(Some(Update {
            snapshot: Arc::new(snapshot),
            packets,
        }))
    }

    fn current(&self, loaded: &Loaded) -> bool {
        available(self.sim, loaded) && Arc::ptr_eq(&loaded.chunk.read().unwrap(), &self.base)
    }

    fn commit(&self, loaded: &mut Loaded, update: &Update) {
        let pos @ [x, y, z] = self.vault.pos;
        let next = &update.snapshot;
        let old = self.base.block(x, y, z).unwrap();
        let new = next.block(x, y, z).unwrap();
        if old != new {
            loaded.replace(next.clone());
            loaded.publish(pos, old, new);
        } else {
            *loaded.chunk.write().unwrap() = next.clone();
        }
        self.sim.dirty.mark(cell(pos), loaded);
    }

    fn feedback(&self, loaded: &Loaded, old: &Vault, update: Update) {
        let pos = self.vault.pos;
        let to = self.vault.phase;
        if let Some(packets) = update.packets {
            self.sim.players.broadcast_chunk(cell(pos), packets);
        }
        if old.phase != to {
            if old.phase == Phase::Ejecting {
                sound(self.sim, pos, "minecraft:block.vault.close_shutter", 1.);
            }
            match to {
                Phase::Inactive | Phase::Active => {
                    let id = if to == Phase::Active { 3015 } else { 3016 };
                    loaded
                        .effects
                        .level_event_data(pos, id, u32::from(self.vault.ominous));
                }
                Phase::Unlocking => sound(self.sim, pos, "minecraft:block.vault.insert_item", 1.),
                Phase::Ejecting => sound(self.sim, pos, "minecraft:block.vault.open_shutter", 1.),
            }
        } else if old.phase == Phase::Ejecting && old.pending.len() > self.vault.pending.len() {
            let progress = if old.total == 1 {
                1.
            } else {
                1. - (old.pending.len() as f32 - 1.) / (old.total as f32 - 1.)
            };
            loaded.effects.level_event_data(pos, 3017, 0);
            sound(
                self.sim,
                pos,
                "minecraft:block.vault.eject_item",
                0.8 + 0.4 * progress,
            );
        }
    }
}

struct Update {
    snapshot: Arc<ChunkData>,
    packets: Option<[Packet; 2]>,
}

fn sound(sim: &Simulation, pos: Pos, name: &str, pitch: f32) {
    sim.play_sound(
        name,
        crate::protocol::sound::BLOCKS,
        pos.map(|v| f64::from(v) + 0.5),
        1.,
        pitch,
    );
}

impl Simulation {
    pub(in crate::play::world) fn tick_vaults(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        if !self.vaults_enabled {
            return Ok(());
        }
        let now = self.clock.game_time();
        let mut due = Vec::new();
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
            if !available(self, loaded) {
                continue;
            }
            loaded.tick_entities.refresh(&loaded.chunk);
            if !loaded.tick_entities.vaults.is_empty()
                && live.tick_readiness(key).is_some_and(|s| {
                    matches!(
                        s.status,
                        FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                    )
                })
            {
                due.extend(
                    loaded
                        .chunk
                        .read()
                        .unwrap()
                        .due_vaults(now, &loaded.tick_entities.vaults),
                );
            }
        }
        if due.is_empty() {
            return Ok(());
        }
        let players = self.players.trial_all_players();
        due.sort_by_key(|vault| cell(vault.pos));
        for old in due {
            let key = cell(old.pos);
            if !live.owns(key)
                || old
                    .pending
                    .iter()
                    .any(|item| crate::drops::stack_limit(item, &self.registry).is_err())
            {
                continue;
            }
            let base = chunks[&key].chunk.read().unwrap().clone();
            let mut step = Step {
                sim: self,
                treasure: &self.treasure,
                base,
                players: &players,
                now,
                vault: old.clone(),
            };
            let drop = step.tick(live)?;
            let Some(update) = step.update(&old)? else {
                continue;
            };
            let batch = if let Some(stack) = drop {
                // DefaultDispenseItemBehavior.spawnItem, accuracy two,
                // facing UP. The unused power draw still advances level RNG.
                let [x, y, z] = old.pos.map(f64::from);
                let start = [x + 0.5, y + 1.2 - 0.125, z + 0.5];
                let mut drops = ground.prepare(chunks, ground::Source::Mob(start), vec![stack])?;
                let velocity = with_level_random(|random| {
                    let _ = random.next_double();
                    Ok([
                        random.triangle(0., 0.034455),
                        random.triangle(0.2, 0.034455),
                        random.triangle(0., 0.034455),
                    ])
                })?;
                drops[0].dispensed(velocity);
                Some(drops)
            } else {
                None
            };
            let Some(loaded) = chunks.get_mut(&key).filter(|v| step.current(v)) else {
                continue;
            };
            {
                let _checkpoint = self.rewards.read().unwrap();
                if let Some(batch) = batch
                    && !ground.dispense(batch)
                {
                    continue;
                }
                step.commit(loaded, &update);
            }
            step.feedback(loaded, &old, update);
        }
        Ok(())
    }
}

impl World {
    /// None rejects stale or unauthorized interactions. Some reports a
    /// server-consumed interaction and whether the original key was spent.
    pub(in crate::play) fn vault_key(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos: Pos,
        expected: &BlockState,
        item: &Item,
    ) -> io::Result<Option<u8>> {
        let center = view.center;
        let key = cell(pos);
        if self.copied() && !self.in_place_java()
            || self.enchanting.is_none()
            || self.mobs.get().is_none()
            || self.ground.get().is_none()
            || !Arc::ptr_eq(&self.live, &view.window.live)
            || !visible(center, key)
        {
            return Ok(None);
        }
        let protection = self.spawn_protection.clone();
        let (player, uuid) = (slot.id, slot.profile_id);
        let item = item.clone();
        let expected = expected.clone();
        let live = self.live.clone();
        let simulation = self.mobs.clone();
        let treasure = self.treasure.clone();
        self.ground_call(view, Some(slot), move |_, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some(loaded) = chunks.get_mut(&key) else {
                return claim.respond(None);
            };
            if !live.owns(key)
                || !available(sim, loaded)
                || protection.is_some_and(|p| p.applies(pos, uuid))
                || sim
                    .players
                    .block_user(player, Some(center), pos, 1.)
                    .is_none()
            {
                return claim.respond(None);
            }
            let base = loaded.chunk.read().unwrap().clone();
            let [x, y, z] = pos;
            if base.block(x, y, z) != Some(&expected) {
                return claim.respond(None);
            }
            let Ok(old) = base.vault(pos) else {
                return claim.respond(None);
            };
            if old.phase != Phase::Active {
                return claim.respond(None);
            }
            let now = sim.clock.game_time();
            let failure =
                if !old.accepts(&item) {
                    Some("minecraft:block.vault.insert_item_fail")
                } else if old.rewarded.contains(&uuid) {
                    Some("minecraft:block.vault.reject_rewarded_player")
                } else {
                    None
                };
            if let Some(name) = failure {
                let last = loaded.vault_failures.get(&pos).copied().unwrap_or(0);
                claim.respond(Some(0))?;
                if now >= last.saturating_add(15) {
                    loaded.vault_failures.insert(pos, now);
                    sound(sim, pos, name, 1.);
                }
                return Ok(());
            }
            let players = sim.players.trial_all_players();
            let mut step = Step {
                sim,
                treasure: &treasure,
                base,
                players: &players,
                now,
                vault: old.clone(),
            };
            let used = step.unlock(player, uuid)?;
            let update = step.update(&old)?;
            if !step.current(loaded) {
                return claim.respond(None);
            }
            claim.commit(|| {
                if let Some(update) = &update {
                    step.commit(loaded, update);
                }
                Ok(Some(if used { old.required.count } else { 0 }))
            })?;
            if let Some(update) = update {
                step.feedback(loaded, &old, update);
            }
            Ok(())
        })
    }
}
