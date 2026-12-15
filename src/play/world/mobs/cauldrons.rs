//! LayeredCauldronBlock extinguishing runs on the block owner. Each entity
//! sees the level left by the previous entity in its owner's pass.
use super::super::liquid;
use super::{BlockState, ChunkData, ChunkPos, Chunks, Mob, Simulation};
use crate::chunk_wire::ChunkIds;
use crate::fluids::containers::{Reason, cauldron_contact, lowered_cauldron};
use crate::play::events::{CauldronEvent, CauldronSource};
use crate::protocol::invalid;
use crate::registry::CollisionBox;
use std::collections::HashMap;
use std::io;
use std::sync::Arc;

struct Edit {
    pos: [i32; 3],
    old: BlockState,
    new: BlockState,
    revision: u64,
}

impl Edit {
    fn apply(&mut self, data: &mut Arc<ChunkData>) -> io::Result<()> {
        let [x, y, z] = self.pos;
        if data.block(x, y, z) != Some(&self.old) {
            return Err(invalid("cauldron changed during mob tick"));
        }
        Arc::make_mut(data)
            .set_block(x, y, z, self.new.clone())
            .map_err(io::Error::other)?;
        self.revision = data.block_revision();
        Ok(())
    }
}

struct Layers {
    base: Arc<ChunkData>,
    current: Arc<ChunkData>,
    edits: Vec<Edit>,
}

#[derive(Default)]
pub(in crate::play::world) struct Batch {
    staged: HashMap<ChunkPos, Layers>,
    changes: Vec<[i32; 3]>,
}

impl Batch {
    pub(super) fn extinguish(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        mob: &Mob,
        pos: [i32; 3],
        bounds: CollisionBox,
    ) -> io::Result<bool> {
        self.lower(sim, chunks, pos, bounds, || CauldronSource::Mob {
            id: mob.id,
            uuid: mob.uuid,
            kind: mob.kind.id(),
            pos: mob.pose.pos,
        })
    }

    pub(in crate::play::world) fn current(&self, key: ChunkPos) -> Option<&Arc<ChunkData>> {
        self.staged.get(&key).map(|layers| &layers.current)
    }

    pub(in crate::play::world) fn lower(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        pos @ [x, y, z]: [i32; 3],
        bounds: CollisionBox,
        source: impl FnOnce() -> CauldronSource,
    ) -> io::Result<bool> {
        // Entity.mayInteract is true for these mobs. Paper also checks
        // MOB_GRIEFING before calling the level change listener.
        if !sim.clock.rules().mob_griefing {
            return Ok(false);
        }
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(loaded) = chunks.get(&key) else {
            return Ok(false);
        };
        if !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0 {
            return Ok(false);
        }
        let layers = self.staged.entry(key).or_insert_with(|| {
            let base = loaded.chunk.read().unwrap().clone();
            Layers {
                current: base.clone(),
                base,
                edits: Vec::new(),
            }
        });
        let Some(old) = layers.current.block(x, y, z) else {
            return Ok(false);
        };
        let Some(level @ 1..=3) = sim
            .registry
            .block_id(old)
            .and_then(|id| cauldron_contact(&sim.registry, id, pos, bounds))
        else {
            return Ok(false);
        };
        let mut new = lowered_cauldron(level);
        if let Some(handler) = &sim.cauldron_events {
            let Some(owner) = sim.owner.upgrade() else {
                return Ok(false);
            };
            let event = CauldronEvent {
                source: source(),
                pos,
                old: old.clone(),
                new,
                chunk: layers.current.clone(),
                owner,
            };
            let Some(approved) = handler(event, Reason::Extinguish)
                .and_then(|state| liquid::approved_cauldron(&sim.registry, old, &state))
            else {
                return Ok(false);
            };
            new = approved;
        }
        // An approved listener can keep the original level. Paper still
        // extinguishes the mob when the event succeeds.
        if new != *old {
            let mut edit = Edit {
                pos,
                old: old.clone(),
                new,
                revision: 0,
            };
            edit.apply(&mut layers.current)?;
            layers.edits.push(edit);
        }
        self.changes.push(pos);
        Ok(true)
    }

    pub(in crate::play::world) fn publish(
        mut self,
        sim: &Simulation,
        chunks: &mut Chunks,
    ) -> io::Result<()> {
        // Grazing and trampling can edit other cells in these same chunks.
        // Replay only the approved cauldron edits over such newer snapshots.
        self.staged.retain(|_, layers| !layers.edits.is_empty());
        for (key, layers) in &mut self.staged {
            let live = chunks[key].chunk.read().unwrap().clone();
            if !Arc::ptr_eq(&live, &layers.base) {
                layers.current = live;
                for edit in &mut layers.edits {
                    edit.apply(&mut layers.current)?;
                }
            }
        }
        for (key, layers) in self.staged {
            let loaded = chunks.get_mut(&key).unwrap();
            loaded.replace(layers.current);
            sim.dirty.mark(key, loaded);
            for edit in layers.edits {
                loaded.broadcast_at(edit.pos, &edit.old, &edit.new, false, edit.revision);
                loaded.container_shape_changed(edit.pos);
                loaded.container_changed(edit.pos);
            }
        }
        if let Some(circuits) = sim.circuit.upgrade()
            && let Some(power) = circuits.get()
        {
            for pos in self.changes {
                power.game_event(
                    chunks,
                    pos.map(|n| n as f64 + 0.5),
                    "minecraft:block_change",
                    None,
                );
            }
        }
        Ok(())
    }
}
