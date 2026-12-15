//! LiquidBlock schedules the source above soul sand or magma as a *block*
//! tick. Its water flow tick has a separate lifetime in the fluid queue.
use super::*;
use crate::random::RandomSource;

pub(in crate::play) const COLUMN: &str = "minecraft:bubble_column";
pub(super) const WATER: &str = "minecraft:water";

fn base(state: &BlockState) -> Option<bool> {
    if *state.name() == "minecraft:soul_sand" {
        Some(false)
    } else if *state.name() == "minecraft:magma_block" {
        Some(true)
    } else {
        None
    }
}

fn drag(state: &BlockState) -> Option<bool> {
    base(state).or_else(|| {
        (*state.name() == COLUMN)
            .then(|| state.property("drag").is_none_or(|value| *value == "true"))
    })
}

pub(super) fn source(state: &BlockState) -> bool {
    *state.name() == WATER && state.property("level").is_none_or(|level| *level == "0")
}

// A column and its base always share a chunk. Keep ordinary ocean water
// out of the support queue's section filter.
pub(super) fn target(state: &BlockState) -> bool {
    *state.name() == COLUMN || base(state).is_some()
}

pub(super) fn recheck(
    chunk: &ChunkData,
    [x, y, z]: Pos,
    state: &BlockState,
    sides: u8,
) -> Option<(&'static str, u8)> {
    if source(state) {
        return chunk.block(x, y - 1, z).and_then(base).map(|_| (WATER, 20));
    }
    if *state.name() == COLUMN
        && (sides & 1 != 0
            || chunk.block(x, y - 1, z).and_then(drag).is_none()
            || (sides & 2 != 0 && chunk.block(x, y + 1, z).is_some_and(source)))
    {
        return Some((COLUMN, 5));
    }
    None
}

pub(super) fn tick(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    if *state.name() != COLUMN && !source(state) {
        return Ok(());
    }
    let current = patch.block(offset(pos, 0)).as_ref().and_then(drag);
    let next = match current {
        Some(down) => {
            BlockState::new(COLUMN).with_property("drag", if down { "true" } else { "false" })
        }
        None => BlockState::new(WATER).with_property("level", "0"),
    };
    // BubbleColumnBlock.updateColumn always examines the cell above the
    // first cell, even if the first already has the expected drag. From
    // there it stops on an unchanged write, flowing water, or obstruction.
    let mut at = pos;
    let mut old = state.clone();
    loop {
        if *old.name() != COLUMN && !source(&old) {
            break;
        }
        if drag(&old) == current {
            if at != pos {
                break;
            }
        } else if !patch.set(at, next.clone())? {
            break;
        }
        at = offset(at, 1);
        let Some(above) = patch.block(at) else { break };
        old = above;
    }
    Ok(())
}

/// Entity.sendBubbleColumnParticles uses the level random stream. The
/// boat's separate surface reaction only emits a local splash and a
/// game event and must not send these server particles.
pub(in crate::play::world) fn particles(sim: &mobs::Simulation, [x, y, z]: Pos) -> io::Result<()> {
    if sim
        .reload
        .get(sim.visuals.particles.disable_bubble_column_particles, |s| {
            s.visuals.particles.disable_bubble_column_particles
        })
    {
        return Ok(());
    }
    let ids = ["minecraft:splash", "minecraft:bubble"]
        .map(|name| sim.registry.id("minecraft:particle_type", name));
    precipitation::with_level_random(|random| {
        for _ in 0..2 {
            for (id, motion) in ids
                .into_iter()
                .zip([[0., 0., 0., 1., 1., 1.], [0., 0.01, 0., 0.2, 0.2, 0.2]])
            {
                let at = [
                    f64::from(x) + random.next_double(),
                    f64::from(y + 1),
                    f64::from(z) + random.next_double(),
                ];
                if let Some(id) = id {
                    particle(&sim.players, id, at, motion, 1);
                }
            }
        }
        Ok(())
    })
}

/// The same owner-local EntityInsideBlockEvent bridge is used for plates,
/// columns and rails. Only materialize a potentially large entity snapshot
/// when a listener is installed.
pub(in crate::play::world) fn inside(
    sim: &mobs::Simulation,
    chunks: &Chunks,
    column: crate::drops::contact::Column,
    actor: impl FnOnce() -> crate::play::PlateEntity,
) -> io::Result<bool> {
    let key = cell(column.pos);
    if let Some(hook) = &sim.plate_events {
        let Some(owner) = sim.owner.upgrade().filter(|owner| owner.owns(key)) else {
            return Ok(false);
        };
        let Some(loaded) = chunks.get(&key) else {
            return Ok(false);
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        if !hook(crate::play::PlateEvent {
            owner,
            chunk,
            pos: column.pos,
            entity: actor(),
            inside: true,
        }) {
            return Ok(false);
        }
    }
    if !column.precise {
        return Ok(false);
    }
    if column.open {
        particles(sim, column.pos)?;
    }
    Ok(true)
}

impl World {
    /// Player motion is client-authoritative. Do not add a second impulse
    /// to the checked position. Re-read the column before dispatching the
    /// event and the server's surface particles on its owner.
    pub(in crate::play) fn player_columns(
        &self,
        view: &View,
        slot: &roster::Slot,
        mut cells: Vec<Pos>,
        flying: bool,
    ) -> io::Result<()> {
        if cells.is_empty() || self.mobs.get().is_none() {
            return Ok(());
        }
        let center = view.center;
        let simulation = self.mobs.clone();
        let actor = slot.entity_handle();
        let id = slot.id;
        cells.sort_unstable_by_key(|&[x, y, z]| (z, y, x));
        self.call(center, move |chunks| {
            let Some(sim) = simulation.get() else {
                return Ok(());
            };
            let Some(owner) = sim.owner.upgrade() else {
                return Ok(());
            };
            if actor.attached_chunk() != Some(center) || !owner.owns(center) {
                return Ok(());
            }
            for pos @ [x, y, z] in cells {
                let key = cell(pos);
                let Some(loaded) = chunks.get(&key).filter(|_| owner.owns(key)) else {
                    continue;
                };
                let data = loaded.chunk.read().unwrap().clone();
                let Some(state) = data.block(x, y, z).filter(|s| *s.name() == COLUMN) else {
                    continue;
                };
                let open = !flying
                    && data
                        .block(x, y + 1, z)
                        .and_then(|s| sim.registry.chunk_metadata(s))
                        .is_none_or(|m| m.collision.is_empty() && !m.has_fluid);
                let column = crate::drops::contact::Column {
                    pos,
                    open,
                    down: state.property("drag").is_none_or(|v| *v == "true"),
                    // Player contacts come from the current hitbox.
                    precise: true,
                };
                inside(sim, chunks, column, || crate::play::PlateEntity::Player(id))?;
            }
            Ok(())
        })?
    }
}
