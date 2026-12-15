//! SilverfishWakeUpFriendsGoal and SilverfishMergeWithStoneGoal.
use super::*;
use crate::mobs::{Strike, Target};
use crate::protocol::Packet;
use crate::random::RandomSource;

type Pos = [i32; 3];

struct Request {
    id: i32,
    start: EntityPose,
    merge: Option<Pos>,
    wake: bool,
}

#[derive(Default)]
pub(in crate::play::world::mobs) struct Goals(Vec<Request>);

impl Goals {
    pub(in crate::play::world::mobs) fn steer(
        &mut self,
        sim: &Simulation,
        mob: &mut Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        filter: &crate::mobs::TargetFilter<'_>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        // Mob.serverAiStep advances idle goals on alternating full ticks.
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        let mut merge = None;
        let step = mob.steer_with_merge(
            &sim.registry,
            block,
            players,
            None,
            (select && sim.clock.rules().mob_griefing).then_some(&mut merge),
            Some(filter),
        );
        let wake = select && mob.brain.wake_friends == 1;
        if select {
            mob.brain.wake_friends = mob.brain.wake_friends.saturating_sub(1);
        }
        if merge.is_some() || wake {
            self.0.push(Request {
                id: mob.id,
                start: mob.pose,
                merge,
                wake,
            });
        }
        step
    }

    /// Let earlier terrain edits and resident group transfers finish first.
    /// Dispatch callbacks without holding a checkpoint or resident lock.
    pub(in crate::play::world::mobs) fn publish(
        self,
        sim: &Simulation,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        let mut destroyed = Vec::new();
        for request in self.0 {
            let start = request.start;
            let resident = {
                let state = sim.state.lock().unwrap();
                grid(start.chunk()).find_map(|cell| {
                    let group = state.by_chunk.get(&cell)?;
                    group
                        .iter()
                        .find(|m| m.id == request.id && m.health > 0.)
                        .cloned()
                })
            };
            let Some(mob) = resident else {
                continue;
            };
            let cell = mob.pose.chunk();
            if !live.owns(cell) || !chunks.get(&cell).is_some_and(|c| c.editable && !c.copied) {
                continue;
            }
            let grief = sim.clock.rules().mob_griefing;
            let merged = grief
                && mob.brain.prey.is_none()
                && if let Some(at) = request.merge {
                    sim.edit_colony(chunks, live, &mob, at, Change::Merge)?
                        .is_some()
                } else {
                    false
                };
            let mut random = mob.brain.rng();
            if !merged && request.wake {
                let base = start.pos.map(|n| n.floor() as i32);
                let action = if grief {
                    Change::Destroy
                } else {
                    Change::Restore
                };
                for pos in infested_positions(chunks, base) {
                    if let Some(old) = sim.edit_colony(chunks, live, &mob, pos, action)? {
                        if grief {
                            destroyed.push((pos, old));
                        }
                        if random.next_boolean() {
                            break;
                        }
                    }
                }
            }
            if merged {
                let mut payload = mob.id.to_be_bytes().to_vec();
                payload.push(20); // SILVERFISH_MERGE_ANIM
                sim.players
                    .broadcast(mob.pose.pos, 64., Packet { id: 34, payload });
            }
            if merged || request.wake {
                let mut state = sim.state.lock().unwrap();
                let Some(group) = state.by_chunk.get_mut(&cell) else {
                    continue;
                };
                let Some(index) = group.iter().position(|m| m.id == mob.id) else {
                    continue;
                };
                let members = Arc::make_mut(group);
                if merged {
                    members.remove(index);
                    if members.is_empty() {
                        state.by_chunk.remove(&cell);
                    }
                } else {
                    members[index].brain.random = random.state().seed;
                }
            }
        }
        if destroyed.is_empty() {
            return Ok(());
        }
        let circuit = sim.circuit.upgrade();
        for (pos, old) in destroyed {
            if let Some(power) = circuit.as_ref().and_then(|c| c.get()) {
                power.support_loss(chunks, ground, pos, old)?;
            }
            if let Some(flow) = flow {
                flow.notify(chunks, ground, pos)?;
            }
        }
        Ok(())
    }
}

fn offsets(limit: i32) -> impl Iterator<Item = i32> {
    std::iter::once(0).chain((1..=limit).flat_map(|n| [n, -n]))
}

fn infested_positions(chunks: &Chunks, [x, y, z]: Pos) -> Vec<Pos> {
    // Keep one immutable reference per column throughout the candidate
    // scan, then recheck only actual infested blocks on the owner.
    let mut candidates = Vec::new();
    let mut columns = HashMap::new();
    for dx in ((x - 10) >> 4)..=((x + 10) >> 4) {
        for dz in ((z - 10) >> 4)..=((z + 10) >> 4) {
            let key = ChunkPos::new(dx, dz);
            if let Some(loaded) = chunks.get(&key)
                && loaded.editable
                && !loaded.copied
                && loaded.writing.strong_count() == 0
            {
                columns.insert(key, loaded.chunk.read().unwrap().clone());
            }
        }
    }
    for dy in offsets(5) {
        for dx in offsets(10) {
            for dz in offsets(10) {
                let (x, y, z) = (x + dx, y + dy, z + dz);
                let key = ChunkPos::new(x >> 4, z >> 4);
                if columns
                    .get(&key)
                    .and_then(|c| c.block(x, y, z))
                    .and_then(host)
                    .is_some()
                {
                    candidates.push([x, y, z]);
                }
            }
        }
    }
    candidates
}

#[derive(Clone, Copy)]
enum Change {
    Merge,
    Restore,
    Destroy,
}

impl Simulation {
    fn edit_colony(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        mob: &Mob,
        pos @ [x, y, z]: Pos,
        action: Change,
    ) -> io::Result<Option<u32>> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(loaded) = chunks.get_mut(&key) else {
            return Ok(None);
        };
        if !live.owns(key)
            || !loaded.editable
            || loaded.copied
            || loaded.writing.strong_count() != 0
            || !self.dimension.build_range().contains(&y)
        {
            return Ok(None);
        }
        let snapshot = loaded.chunk.read().unwrap().clone();
        let Some(old) = snapshot.block(x, y, z) else {
            return Ok(None);
        };
        let name = match action {
            Change::Merge => HOSTS
                .iter()
                .find_map(|&(base, infested)| (*old.name() == base).then_some(infested)),
            Change::Restore => host(old),
            Change::Destroy => host(old).map(|_| "minecraft:air"),
        };
        let Some(name) = name else { return Ok(None) };
        if !snapshot.bed_space(pos) {
            return Ok(None);
        }
        let mut new = BlockState::new(name);
        if !matches!(action, Change::Destroy)
            && let Some(axis) = old.property("axis")
        {
            new = new.with_property("axis", axis.clone());
        }
        let Some(id) = self.registry.block_id(old) else {
            return Ok(None);
        };
        if self.registry.block_id(&new).is_none() {
            return Ok(None);
        }
        if let Some(listener) = &self.entity_change_block_events {
            let Some(owner) = self.owner.upgrade() else {
                return Ok(None);
            };
            if !listener(EntityChangeBlockEvent {
                source: powder::source(mob),
                default_cancelled: false,
                pos,
                old: old.clone(),
                new: new.clone(),
                chunk: snapshot.clone(),
                owner,
            }) {
                return Ok(None);
            }
        }
        let spawn = if matches!(action, Change::Destroy) {
            self.stage_infestation(pos, old)?
        } else {
            None
        };
        let before = {
            let mut current = loaded.chunk.write().unwrap();
            if !Arc::ptr_eq(&current, &snapshot) || loaded.writing.strong_count() != 0 {
                return Ok(None);
            }
            drop(snapshot);
            Arc::make_mut(&mut current)
                .set_block(x, y, z, new.clone())
                .map_err(io::Error::other)?
        };
        self.dirty.mark(key, loaded);
        if matches!(action, Change::Destroy) {
            loaded.effects.level_event_data(pos, 2001, id);
        }
        loaded.publish(pos, &before, &new);
        if let Some(spawn) = spawn {
            self.release_silverfish(chunks, spawn);
        }
        Ok(Some(id))
    }
}
