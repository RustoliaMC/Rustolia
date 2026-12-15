//! Active vindicators can plan through hand-operated doors. Actual motion
//! still collides first. Door changes follow publication and are conditional
//! on the actor and both block halves remaining in this owner.
use super::*;
use crate::protocol::{Packet, pack_position, put_varint};
use crate::redstone::door;

type Pos = [i32; 3];

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

enum Action {
    Open(bool),
    Break(u32),
}
struct Edit {
    id: i32,
    uuid: [u8; 16],
    lower: Pos,
    action: Action,
}
#[derive(Default)]
pub(in crate::play::world::mobs) struct Changes(Vec<Edit>);

impl Changes {
    fn push(&mut self, mob: &Mob, lower: Pos, action: Action) {
        self.0.push(Edit {
            id: mob.id,
            uuid: mob.uuid,
            lower,
            action,
        });
    }

    pub(in crate::play::world::mobs) fn apply(
        self,
        sim: &Simulation,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        for edit in self.0 {
            let key = cell(edit.lower);
            if !live.owns(key)
                || !chunks
                    .get(&key)
                    .is_some_and(|l| l.editable && !l.copied && l.writing.strong_count() == 0)
            {
                continue;
            }
            let actor = {
                let state = sim.state.lock().unwrap();
                grid(key)
                    .filter(|k| live.owns(*k))
                    .filter_map(|k| state.by_chunk.get(&k))
                    .flat_map(|g| g.iter())
                    .find(|m| {
                        m.id == edit.id
                            && m.uuid == edit.uuid
                            && m.health > 0.
                            && m.kind == Kind::Vindicator
                            && m.brain.raid.is_some()
                    })
                    .map(|m| crate::play::HitMob {
                        uuid: m.uuid,
                        kind: m.kind.id(),
                        pose: m.pose,
                        health: m.health,
                    })
            };
            let Some(actor) = actor else { continue };
            match edit.action {
                Action::Open(open) => {
                    if let Some(queue) = sim.circuit.upgrade()
                        && let Some(power) = queue.get()
                    {
                        power.villager_door(chunks, ground, edit.lower, open)?;
                    }
                }
                Action::Break(state) => {
                    let upper = crate::redstone::offset(edit.lower, 1);
                    farming::raid_door::breach(
                        sim,
                        chunks,
                        ground,
                        flow,
                        (edit.id, actor),
                        upper,
                        state,
                    )?;
                }
            }
        }
        Ok(())
    }
}

impl Goals<'_> {
    fn cracks(&self, mob: &Mob, pos: Pos, progress: u8) {
        let mut payload = Vec::with_capacity(14);
        put_varint(&mut payload, mob.id as usize);
        payload.extend(pack_position(pos).to_be_bytes());
        payload.push(progress);
        self.sim
            .players
            .broadcast(pos.map(f64::from), 32., Packet { id: 5, payload });
    }

    fn closed_door(&self, [x, y, z]: Pos) -> Option<u32> {
        let id = (self.block)(x, y, z)?;
        let state = self.sim.registry.block_state(id)?;
        (door::mob_interactable(&state.name) && door::upper(state) && !door::open(state))
            .then_some(id)
    }

    pub(super) fn raid_door(&mut self, mob: &mut Mob, chunks: &Chunks) -> bool {
        let active = mob
            .brain
            .raid
            .and_then(|r| self.sim.raid_destination(r))
            .is_some_and(|(_, lost)| !lost)
            && mob.brain.mob_mount.is_none()
            && mob.brain.cart.is_none();
        let Some(mut goal) = mob.brain.march.take() else {
            return false;
        };
        if select(mob)
            && let Some(pos) = goal.close_door.take()
        {
            self.doors.push(mob, pos, Action::Open(false));
        }
        let can_break = active
            && self.sim.clock.rules().mob_griefing
            && matches!(self.sim.difficulty(), Difficulty::Normal | Difficulty::Hard);
        if let Some(b) = &goal.breach
            && (!can_break
                || self.closed_door(b.upper) != Some(b.state)
                || distance(mob.pose.pos, b.upper.map(|v| f64::from(v) + 0.5)) >= 4.)
        {
            self.cracks(mob, b.upper, 255);
            goal.breach = None;
        }
        if active
            && goal.breach.is_none()
            && select(mob)
            && goal.horizontal_collision
            && !mob.brain.path.is_empty()
        {
            let [x, _, z] = mob.pose.pos;
            let feet = mob.pose.pos.map(|n| n.floor() as i32);
            let door = mob
                .brain
                .path
                .iter()
                .rev()
                .take(2)
                .copied()
                .chain([feet])
                .find_map(|lower| {
                    if (x - f64::from(lower[0])).powi(2) + (z - f64::from(lower[2])).powi(2) > 2.25
                    {
                        return None;
                    }
                    let upper = crate::redstone::offset(lower, 1);
                    Some((lower, upper, self.closed_door(upper)?))
                });
            if let Some((lower, upper, state)) = door {
                let mut random = mob.brain.rng();
                // VindicatorBreakDoorGoal.reducedTickDelay(10).
                if can_break && random.next_bounded(5) == 0 {
                    goal.breach = Some(crate::mobs::DoorBreach {
                        upper,
                        state,
                        elapsed: 0,
                        swing: 0,
                    });
                    mob.brain.no_action_time = 0;
                } else {
                    self.doors.push(mob, lower, Action::Open(true));
                    goal.close_door = Some(lower);
                }
                mob.brain.random = random.state().seed;
            }
        }
        let breaking = goal.breach.is_some();
        if let Some(b) = &mut goal.breach {
            let mut random = mob.brain.rng();
            b.swing = b.swing.saturating_sub(1);
            if random.next_bounded(20) == 0
                && let Some(loaded) = chunks.get(&cell(b.upper))
            {
                loaded.effects.level_event(b.upper, 1019);
                if b.swing == 0 {
                    let mut payload = Vec::with_capacity(6);
                    put_varint(&mut payload, mob.id as usize);
                    payload.push(0);
                    self.sim
                        .players
                        .broadcast(mob.pose.pos, 32., Packet { id: 2, payload });
                    b.swing = 6;
                }
            }
            mob.brain.random = random.state().seed;
            // BreakDoorGoal.getDoorBreakTime returns max(240, 6).
            b.elapsed += 1;
            if b.elapsed == 1 || b.elapsed % 24 == 0 {
                self.cracks(mob, b.upper, (b.elapsed / 24) as u8);
            }
            if b.elapsed == 240 {
                self.doors.push(
                    mob,
                    crate::redstone::offset(b.upper, 0),
                    Action::Break(b.state),
                );
                b.elapsed = 0;
            }
        }
        mob.brain.march = Some(goal);
        breaking
    }
}
