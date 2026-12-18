//! Allay.mobInteract. The one-item filter belongs in the main hand, independent
//! of its inventory. Removing that filter releases the inventory onto the floor.
use super::*;
mod flight;
mod notes;
use crate::player_data::Item;
use crate::protocol::{Packet, sound};
use crate::random::RandomSource;
pub(super) use flight::Couriers;

impl Simulation {
    /// ServerPlayer.onItemPickup resolves the thrower's current entity.
    /// Never trust a UUID alone or hold the ground lock while looking it up.
    pub(in crate::play::world) fn allay_pickups(
        &self,
        chunks: &Chunks,
        player: [u8; 16],
        throwers: &[[u8; 16]],
    ) {
        let count = {
            let state = self.state.lock().unwrap();
            throwers
                .iter()
                .filter(|&&id| {
                    chunks
                        .keys()
                        .filter_map(|key| state.by_chunk.get(key))
                        .any(|group| group.iter().any(|m| m.kind == Kind::Allay && m.uuid == id))
                })
                .count()
        };
        for _ in 0..count {
            self.players.allay_delivery(player);
        }
    }

    pub(in crate::play::world) fn dance_allays(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        pos: [i32; 3],
        playing: bool,
        radius: i32,
    ) {
        // GameEventDispatcher selects sections with the event radius, then
        // the Allay listener checks its own ten-block radius at eye height.
        let reach = radius.clamp(0, 10);
        let min = pos.map(|v| (v - reach) >> 4);
        let max = pos.map(|v| (v + reach) >> 4);
        let hears = |mob: &Mob| {
            if mob.kind != Kind::Allay || mob.health <= 0. {
                return false;
            }
            let at = mob.eyes().map(|v| v.floor() as i32);
            (0..3).all(|i| (min[i]..=max[i]).contains(&(at[i] >> 4)))
                && (0..3).map(|i| (at[i] - pos[i]).pow(2)).sum::<i32>() <= 100
        };
        for x in min[0]..=max[0] {
            for z in min[2]..=max[2] {
                let key = ChunkPos::new(x, z);
                if !chunks.contains_key(&key) || !live.owns(key) {
                    continue;
                }
                let mut state = self.state.lock().unwrap();
                let Some(group) = state.by_chunk.get_mut(&key) else {
                    continue;
                };
                if !group.iter().any(hears) {
                    continue;
                }
                for mob in Arc::make_mut(group).iter_mut().filter(|m| hears(m)) {
                    if playing {
                        if !mob.allay.dancing && mob.brain.panic <= 0 {
                            mob.allay.jukebox = Some(pos);
                            mob.allay.dancing = true;
                        }
                    } else if mob.allay.jukebox.is_none_or(|source| source == pos) {
                        mob.allay.jukebox = None;
                        mob.allay.dancing = false;
                    }
                }
            }
        }
    }
}

impl World {
    /// None rejects the interaction. A committed interaction either takes
    /// one item from the caller or returns the one-item sample to the caller.
    pub(in crate::play) fn interact_allay(
        &self,
        view: &View,
        slot: &roster::Slot,
        id: i32,
        offhand: bool,
        hand: Option<&Item>,
    ) -> io::Result<Option<Option<Item>>> {
        if self.copied() && !self.in_place_java()
            || self.mobs.get().is_none()
            || self.ground.get().is_none()
            || (offhand && hand.is_none())
        {
            return Ok(None);
        }
        let center = view.center;
        let (player, uuid) = (slot.id, slot.profile_id);
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let mut sample = hand.cloned();
        if let Some(stack) = &mut sample {
            crate::drops::stack_limit(stack, &simulation.get().unwrap().registry)?;
            stack.count = 1;
        }
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some((eye, creative)) = sim.players.chest_viewer(player, uuid) else {
                return claim.respond(None);
            };
            let Some((pos, index, mut mob)) =
                sim.target(chunks, center, id, eye, if creative { 8. } else { 6. })
            else {
                return claim.respond(None);
            };
            if mob.kind != Kind::Allay
                || !sim.gameplay_editable(&chunks[&pos])
                || !live.owns(pos)
                || sim.players.shot_player(player, &live) != Some(uuid)
            {
                return claim.respond(None);
            }
            let duplicate = mob.allay.dancing
                && mob.allay.cooldown == 0
                && sample
                    .as_ref()
                    .is_some_and(|s| s.id == "minecraft:amethyst_shard");
            if !duplicate && mob.allay.held.is_some() == sample.is_some() {
                return claim.respond(None);
            }
            let original = mob.allay.clone();
            let mut drops = Vec::new();
            let mut child = None;
            let (reply, sound) = if duplicate {
                let mut copy = sim.spawn(Kind::Allay, mob.pose.pos, true)?;
                copy.spawn_origin = Some(crate::mobs::SpawnOrigin::Duplication);
                copy.allay.cooldown = 6000;
                mob.allay.cooldown = 6000;
                // duplicateAllay returns the created entity even when
                // addFreshEntity is vetoed. The shard and cooldown still apply.
                if sim.approve_creature(&copy, events::CreatureSpawnReason::Duplication, || {
                    chunks[&pos].chunk.read().unwrap().clone()
                }) {
                    child = Some(copy);
                }
                (None, "minecraft:block.amethyst_block.chime")
            } else if let Some(sample) = sample {
                mob.allay.held = Some(Box::new(sample));
                mob.allay.liked = Some(uuid);
                (None, "minecraft:entity.allay.item_given")
            } else {
                let sample = mob.allay.held.take().unwrap();
                crate::drops::stack_limit(&sample, &sim.registry)?;
                if let Some(cargo) = mob.allay.cargo.take() {
                    let mut origin = mob.eyes();
                    origin[1] -= f64::from(0.3f32);
                    drops = ground.prepare(chunks, ground::Source::Mob(origin), vec![*cargo])?;
                    for item in &mut drops {
                        item.villager_throw(mob.uuid, mob.pose.pos, mob.pose.pos);
                    }
                    drops.retain(|item| sim.carrier_event(chunks, &mob, item, true, 0));
                }
                mob.allay.liked = None;
                (Some(*sample), "minecraft:entity.allay.item_taken")
            };
            let mut committed = false;
            claim.commit(|| {
                let _guard = sim.rewards.read().unwrap();
                let mut state = sim.state.lock().unwrap();
                let Some(current) = state
                    .by_chunk
                    .get_mut(&pos)
                    .and_then(|g| Arc::make_mut(g).get_mut(index))
                    .filter(|m| {
                        m.id == id
                            && m.uuid == mob.uuid
                            && m.health > 0.
                            && m.allay.held == original.held
                            && m.allay.cargo == original.cargo
                            && m.allay.dancing == original.dancing
                            && m.allay.cooldown == original.cooldown
                    })
                else {
                    return Ok(None);
                };
                current.allay = mob.allay;
                if let Some(copy) = child {
                    state.insert(copy);
                }
                ground.publish(drops);
                committed = true;
                Ok(Some(reply))
            })?;
            if committed {
                if duplicate {
                    let mut payload = mob.id.to_be_bytes().to_vec();
                    payload.push(18);
                    sim.players.broadcast(
                        mob.pose.pos,
                        64.,
                        Packet {
                            id: crate::armor::ENTITY_EVENT,
                            payload,
                        },
                    );
                }
                // The interacting player predicts this sound.
                if let Some(id) = sim.registry.id("minecraft:sound_event", sound) {
                    let at = mob.pose.pos;
                    let seed = sim.sound_seed.lock().unwrap().next_long();
                    let packet = Packet {
                        id: sound::SOUND,
                        payload: sound::packet(id, 6, at, 2., 1., seed),
                    };
                    sim.players.broadcast_except(at, 32., packet, Some(player));
                }
            }
            Ok(())
        })
    }
}
