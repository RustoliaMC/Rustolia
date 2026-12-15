//! InteractWithDoor records the previous door even when it was already
//! open. The next one is recorded only if the villager opened it.
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::redstone::door;

pub(super) struct Step {
    entity: i32,
    actor: events::HitMob,
    path: Option<[Pos; 2]>,
    use_doors: bool,
    remembered: Vec<Pos>,
}

impl Village {
    pub(in crate::play::world::mobs) fn check_doors(
        &mut self,
        mob: &mut Mob,
        block: &Read<'_>,
        registry: &RegistrySnapshot,
    ) {
        if mob.health <= 0. || mob.villager.ai.sleeping.is_some() || mob.brain.cart.is_some() {
            return;
        }
        let from = mob.pose.pos.map(|n| n.floor() as i32);
        let path = mob.brain.path.last().map(|&to| [from, to]);
        let plan = mob.villager.ai.plan();
        if plan.doors.is_empty()
            && !path.is_some_and(|nodes| {
                nodes.into_iter().any(|[x, y, z]| {
                    block(x, y, z)
                        .and_then(|id| registry.block_state(id))
                        .is_some_and(|state| door::mob_interactable(&state.name))
                })
            })
        {
            return;
        }
        let mut use_doors = true;
        if let Some([_, to]) = path {
            if plan.door_node == Some(to) {
                plan.door_delay = 20;
            } else {
                plan.door_delay = plan.door_delay.saturating_sub(1);
                use_doors = plan.door_delay == 0;
            }
            if use_doors {
                plan.door_node = Some(to)
            }
        }
        self.doors.push(Step {
            entity: mob.id,
            actor: events::HitMob {
                uuid: mob.uuid,
                kind: mob.kind.id(),
                pose: mob.pose,
                health: mob.health,
            },
            path,
            use_doors,
            remembered: plan.doors.clone(),
        });
    }

    pub(in crate::play::world::mobs) fn update_doors(
        &self,
        sim: &Simulation,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        if self.doors.is_empty() {
            return Ok(());
        }
        let Some(queue) = sim.circuit.upgrade() else {
            return Ok(());
        };
        let Some(power) = queue.get() else {
            return Ok(());
        };
        'actor: for step in &self.doors {
            if !step.use_doors || !live.owns(step.actor.pose.chunk()) {
                continue;
            }
            let mut remembered = step.remembered.clone();
            if let Some(nodes) = step.path {
                for (n, p) in nodes.into_iter().enumerate() {
                    let Some(state) = current(sim, chunks, live, p) else {
                        continue;
                    };
                    if door::open(state) {
                        if n == 0 && !remembered.contains(&p) {
                            remembered.push(p)
                        }
                        continue;
                    }
                    // EntityInteractEvent is sent on opening only. Veto
                    // leaves the physical collision box in place.
                    if let Some(listener) = &sim.plate_events {
                        let Some(owner) = sim.owner.upgrade() else {
                            continue 'actor;
                        };
                        let chunk = chunks[&key(p)].chunk.read().unwrap().clone();
                        if !listener(events::PlateEvent {
                            owner,
                            chunk,
                            pos: p,
                            inside: false,
                            entity: events::PlateEntity::Mob(step.entity, step.actor.clone()),
                        }) {
                            break;
                        }
                    }
                    if power.villager_door(chunks, ground, p, true)? && !remembered.contains(&p) {
                        remembered.push(p)
                    }
                }
            }
            let mut keep = Vec::new();
            for p in remembered {
                if step.path.is_some_and(|nodes| nodes.contains(&p))
                    || step.actor.pose.pos.map(|v| v.floor() as i32) == p
                {
                    keep.push(p);
                    continue;
                }
                if distance(step.actor.pose.pos, p) >= 9.
                    || self.doors.iter().any(|other| {
                        other.entity != step.entity
                            && distance(other.actor.pose.pos, p) < 4.
                            && other.path.is_some_and(|nodes| nodes.contains(&p))
                    })
                {
                    continue;
                }
                if current(sim, chunks, live, p).is_some_and(door::open) {
                    power.villager_door(chunks, ground, p, false)?;
                }
            }
            if keep != step.remembered {
                let mut state = sim.state.lock().unwrap();
                if let Some(group) = state.by_chunk.get_mut(&step.actor.pose.chunk())
                    && let Some(mob) = Arc::make_mut(group)
                        .iter_mut()
                        .find(|m| m.id == step.entity && m.uuid == step.actor.uuid)
                {
                    mob.villager.ai.plan().doors = keep;
                }
            }
        }
        Ok(())
    }
}

fn current<'a>(
    sim: &'a Simulation,
    chunks: &Chunks,
    live: &TickWorld,
    p @ [x, y, z]: Pos,
) -> Option<&'a crate::registry::BlockState> {
    let loaded = chunks.get(&key(p))?;
    if !live.owns(key(p)) || !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0
    {
        return None;
    }
    let data = loaded.chunk.read().unwrap();
    let state = sim
        .registry
        .block_state(sim.registry.block_id(data.block(x, y, z)?)?)?;
    (door::mob_interactable(&state.name) && !door::upper(state)).then_some(state)
}
