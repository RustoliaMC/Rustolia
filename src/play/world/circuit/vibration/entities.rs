//! A hit or teleport can commit while the owner still holds a group or
//! reward lock. Capture the entity at the source and dispatch on the
//! owning region before selecting vibrations, outside those locks.
use super::*;
use crate::mobs::Mob;
use crate::play::HitMob;
use farming::blast::BlastSource;

struct Sound {
    order: i64,
    name: &'static str,
    id: i32,
    mob: HitMob,
}

#[derive(Default)]
pub(in crate::play::world::circuit) struct EntityEvents {
    pending: AtomicBool,
    queue: Mutex<HashMap<ChunkPos, Vec<Sound>>>,
}

impl mobs::Simulation {
    pub(in crate::play::world) fn mob_event(&self, mob: &Mob, name: &'static str) {
        let Some(circuits) = self.circuit.upgrade() else {
            return;
        };
        let Some(power) = circuits.get() else { return };
        let queue = &power.entity_events;
        let mut events = queue.queue.lock().unwrap();
        let entries = events.entry(mob.pose.chunk()).or_default();
        entries.push(Sound {
            order: power.next_tick_order.fetch_add(1, Ordering::Relaxed),
            name,
            id: mob.id,
            mob: HitMob {
                uuid: mob.uuid,
                pose: mob.pose,
                health: mob.health,
                kind: mob.kind.id(),
            },
        });
        queue.pending.store(true, Ordering::Release);
    }
}

impl Simulation {
    pub(super) fn drain_entity_events(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
    ) {
        let queue = &self.entity_events;
        if !queue.pending.load(Ordering::Acquire) {
            return;
        }
        let mut events = Vec::new();
        {
            let mut pending = queue.queue.lock().unwrap();
            pending.retain(|&pos, local| {
                if !live.owns(pos) {
                    return true;
                }
                if chunks.contains_key(&pos) {
                    events.append(local);
                }
                false
            });
            queue.pending.store(!pending.is_empty(), Ordering::Release);
        }
        events.sort_unstable_by_key(|e| e.order);
        for Sound { name, id, mob, .. } in events {
            self.emit(
                chunks,
                sim,
                mob.pose.pos,
                name,
                Source {
                    id: Some(mob.uuid),
                    entity: Some(PlateEntity::Mob(id, mob)),
                    ..Source::default()
                },
            );
        }
    }

    pub(in crate::play::world) fn blast_event(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        origin: Point,
        source: BlastSource,
    ) {
        let actor = match source {
            BlastSource::Creeper {
                entity,
                uuid,
                pose,
                health,
                ..
            } => Source {
                entity: Some(PlateEntity::Mob(
                    entity,
                    HitMob {
                        uuid,
                        pose,
                        health,
                        kind: "minecraft:creeper",
                    },
                )),
                id: Some(uuid),
                ..Source::default()
            },
            BlastSource::Crystal { uuid, .. } => Source {
                id: Some(uuid),
                ..Source::default()
            },
            BlastSource::Fireball { shot, .. } => Source {
                id: Some(shot.uuid),
                ..Source::default()
            },
            BlastSource::Tnt { source, .. } => Source {
                id: Some(source.uuid),
                ..Source::default()
            },
            BlastSource::Plugin { source: Some(actor), .. } => Source {
                id: Some(actor.uuid),
                ..Source::default()
            },
            BlastSource::Block { .. } | BlastSource::Pillar | BlastSource::Plugin { source: None, .. } => {
                Source::default()
            }
        };
        self.emit(chunks, sim, origin, "minecraft:explode", actor);
    }
}
