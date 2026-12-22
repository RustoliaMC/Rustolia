//! PistonBaseBlock events run after random ticks. Resolve against the
//! current owner, then stage every moved block and its moving block entity
//! before publishing. A seam or an outstanding writer delays the whole event.
use super::*;
use crate::chunk::MovingPiston;
use crate::redstone::{
    direction, offset,
    piston::{self, Obstacle, Plan, Resolver},
};
mod breakage;
mod motion;
mod movement;
use motion::Motion;
pub(in crate::play::world) use motion::PistonShapes;
pub(in crate::play) use motion::PistonSweep;

#[derive(Clone, Copy)]
struct Event {
    order: i64,
    pos: Pos,
    id: u32,
    action: u8,
}

// RegionizedWorldData has one insertion-ordered set for block events.
// A note's key is just its position (paramA and paramB are both zero);
// its sound uses whichever instrument and pitch are present at dispatch.
#[derive(Clone, Copy)]
enum Queued {
    Piston(Event),
    Note { order: i64, pos: Pos },
}

#[derive(Default)]
pub(super) struct State {
    pending: Vec<Queued>,
    moving: Vec<Motion>,
    pub(super) tones: Vec<Tone>,
}

fn local(loaded: &mut Loaded) -> &mut State {
    loaded.circuit.pistons.get_or_insert_with(Default::default)
}

fn active(sim: &Simulation, loaded: &Loaded, key: ChunkPos, live: &TickWorld) -> bool {
    loaded.editable
        && sim.allows_chunk(loaded)
        && loaded.writing.strong_count() == 0
        && live.owns(key)
        && live.tick_readiness(key).is_some_and(|s| {
            matches!(
                s.status,
                FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
            )
        })
}

pub(super) fn restore(loaded: &mut Loaded, registry: &RegistrySnapshot) {
    let incoming = loaded.chunk.read().unwrap().moving_pistons(registry);
    for (pos, p) in incoming {
        let order = local(loaded).moving.len() as i64;
        moving(loaded, pos, p, registry, order);
    }
}

fn moving(loaded: &mut Loaded, pos: Pos, p: MovingPiston, registry: &RegistrySnapshot, order: i64) {
    let motion = Motion::new(loaded, pos, p, registry, order);
    local(loaded).moving.push(motion);
}

fn existing(chunks: &Chunks, pos: Pos, registry: &RegistrySnapshot) -> Option<MovingPiston> {
    chunks
        .get(&chunk(pos))?
        .chunk
        .read()
        .unwrap()
        .moving_piston(pos, registry)
        .ok()
}

struct Context<'a> {
    sim: &'a mobs::Simulation,
    live: &'a TickWorld,
    ground: &'a ground::Ground,
}

impl Simulation {
    pub(super) fn queue_tone(&self, loaded: &mut Loaded, tone: Tone) {
        let tones = &mut local(loaded).tones;
        if !tones
            .iter()
            .any(|n| n.pos == tone.pos && n.tick == tone.tick)
        {
            tones.push(tone);
        }
    }

    pub(super) fn queue_note(&self, loaded: &mut Loaded, pos: Pos) {
        let pending = &mut local(loaded).pending;
        if !pending
            .iter()
            .any(|e| matches!(e, Queued::Note { pos: p, .. } if *p == pos))
        {
            pending.push(Queued::Note {
                order: self.next_tick_order.fetch_add(1, Ordering::Relaxed),
                pos,
            });
        }
    }

    pub(super) fn queue_piston(&self, chunks: &mut Chunks, pos: Pos, id: u32) {
        if self.read(chunks, pos) != Some(id) {
            return;
        }
        let state = self.registry.block_state(id).unwrap();
        let dir = direction(state);
        let action = if !piston::extended(state) {
            // A blocked extension must not remain queued for a later,
            // unrelated update that removes the obstruction.
            if let Some(holder) = self.mobs.upgrade()
                && let Some(sim) = holder.get()
            {
                let resolver = Resolver {
                    registry: &self.registry,
                    read: &|at| self.read(chunks, at),
                    border: sim.border.at(sim.clock.game_time()),
                    border_limit: sim.border.limit,
                    height: sim.dimension.build_range(),
                    base: pos,
                    facing: dir,
                    extending: true,
                };
                if matches!(resolver.resolve(), Err(Obstacle::Blocked)) {
                    return;
                }
            }
            0
        } else {
            let two = offset(offset(pos, dir), dir);
            if existing(chunks, two, &self.registry).is_some_and(|p| p.extending && p.facing == dir)
            {
                2
            } else {
                1
            }
        };
        let pending = &mut local(chunks.get_mut(&chunk(pos)).unwrap()).pending;
        if !pending.iter().any(
            |e| matches!(e, Queued::Piston(e) if e.pos == pos && e.id == id && e.action == action),
        ) {
            pending.push(Queued::Piston(Event {
                order: self.next_tick_order.fetch_add(1, Ordering::Relaxed),
                pos,
                id,
                action,
            }));
        }
    }

    pub(in crate::play::world) fn piston_events(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let ctx = Context { sim, live, ground };
        let mut work = Vec::new();
        let mut later = Vec::new();
        // Additional block events generated by dispatch go behind the
        // currently executing batch, not ahead of another chunk's event.
        let mut budget = 1024usize;
        while budget != 0 {
            for &key in chunks.ticking_keys().iter() {
                let Some(loaded) = chunks.visible.get_mut(&key) else {
                    continue;
                };
                if loaded
                    .circuit
                    .pistons
                    .as_ref()
                    .is_some_and(|s| !s.pending.is_empty())
                    && active(self, loaded, key, live)
                {
                    work.append(&mut local(loaded).pending);
                }
            }
            if work.is_empty() {
                break;
            }
            work.sort_unstable_by_key(|e| match e {
                Queued::Piston(e) => e.order,
                Queued::Note { order, .. } => *order,
            });
            for event in work.drain(..) {
                let defer = budget == 0
                    || match event {
                        Queued::Piston(e) => self.fire_piston(chunks, &ctx, e)?,
                        Queued::Note { pos, .. } => {
                            self.play_note(chunks, sim, pos)?;
                            false
                        }
                    };
                if defer {
                    later.push(event);
                }
                budget = budget.saturating_sub(1);
            }
        }
        for event in later {
            let pos = match event {
                Queued::Piston(e) => e.pos,
                Queued::Note { pos, .. } => pos,
            };
            let pending = &mut local(chunks.get_mut(&chunk(pos)).unwrap()).pending;
            if !pending.iter().any(|e| match (*e, event) {
                (Queued::Piston(a), Queued::Piston(b)) => {
                    a.pos == b.pos && a.id == b.id && a.action == b.action
                }
                (Queued::Note { pos: a, .. }, Queued::Note { pos: b, .. }) => a == b,
                _ => false,
            }) {
                pending.push(event);
            }
        }
        Ok(())
    }

    // true means the event could not yet be decided by this owner.
    fn fire_piston(
        &self,
        chunks: &mut Chunks,
        ctx: &Context<'_>,
        event: Event,
    ) -> io::Result<bool> {
        let Event {
            pos, id, action, ..
        } = event;
        if self.read(chunks, pos) != Some(id) {
            return Ok(false);
        }
        let state = self.registry.block_state(id).unwrap();
        let facing = direction(state);
        let front = offset(pos, facing);
        let two = offset(front, facing);
        let sticky = state.name == piston::STICKY;
        let extending = action == 0;
        let read = |p| self.read(chunks, p);
        let Some(power) = piston::signal(&self.signals(&read, &self.preview(chunks)), pos, facing)
        else {
            return Ok(true);
        };
        if power != extending {
            return Ok(false);
        }
        let resolver = Resolver {
            registry: &self.registry,
            read: &read,
            border: ctx.sim.border.at(ctx.sim.clock.game_time()),
            border_limit: ctx.sim.border.limit,
            height: ctx.sim.dimension.build_range(),
            base: pos,
            facing,
            extending,
        };
        if !resolver.inside(front) || !resolver.inside(pos) {
            return Ok(false);
        }
        let mut call = extending || !sticky;
        let mut finish = None;
        let mut plan = Plan::default();
        let mut resolve = extending;
        if !extending {
            let Some(head) = read(front) else {
                return Ok(true);
            };
            let arm = self.registry.block_state(head).unwrap();
            if !piston::matches_head(arm, sticky, facing)
                && !self.registry.block_metadata(head).unwrap().is_air
                && !(arm.name == piston::MOVING
                    && existing(chunks, front, &self.registry)
                        .is_some_and(|p| p.extending && p.source && p.facing == facing))
            {
                return Ok(false);
            }
            if sticky && resolver.inside(two) {
                let Some(target) = read(two) else {
                    return Ok(true);
                };
                if self.registry.block_state(target).unwrap().name == piston::MOVING
                    && let Some(p) = existing(chunks, two, &self.registry)
                    && p.extending
                    && p.facing == facing
                    && !p.source
                {
                    finish = Some(p.state);
                } else if action == 1 {
                    if self.registry.block_metadata(target).unwrap().is_air {
                        call = true;
                    } else {
                        resolve = true;
                    }
                }
            }
        }
        if resolve {
            match resolver.resolve() {
                Ok(result) => {
                    plan = result;
                    call = true;
                }
                Err(Obstacle::Unavailable) => return Ok(true),
                Err(Obstacle::Blocked) if extending => return Ok(false),
                Err(Obstacle::Blocked) => {}
            }
        }
        let direction = facing ^ usize::from(!extending && !plan.moved.is_empty());
        let partners = match breakage::partners(self, chunks, &plan) {
            Ok(partners) => partners,
            Err(Obstacle::Blocked) => return Ok(false),
            Err(Obstacle::Unavailable) => return Ok(true),
        };
        let mut originals = HashMap::new();
        let cells = [pos, front]
            .into_iter()
            .chain(finish.as_ref().map(|_| two))
            .chain(plan.broken.iter().copied())
            .chain(partners.iter().map(|(p, _)| *p))
            .chain(plan.moved.iter().flat_map(|&p| [p, offset(p, direction)]));
        for p in cells {
            if !resolver.inside(p) {
                return Ok(false);
            }
            let key = chunk(p);
            let Some(loaded) = chunks.get(&key) else {
                return Ok(true);
            };
            if !loaded.editable || !self.allows_chunk(loaded) {
                return Ok(false);
            }
            if !ctx.live.owns(key) || loaded.writing.strong_count() != 0 {
                return Ok(true);
            }
            originals
                .entry(key)
                .or_insert_with(|| loaded.chunk.read().unwrap().clone());
        }
        if call && let Some(callback) = &ctx.sim.piston_events {
            let Some(owner) = ctx.sim.owner.upgrade() else {
                return Ok(false);
            };
            let blocks = plan.moved.iter().chain(&plan.broken).copied().collect();
            if !callback(crate::play::PistonEvent {
                owner,
                pos,
                chunks: originals.clone(),
                extending,
                direction,
                blocks,
            }) {
                return Ok(false);
            }
        }
        let operation = movement::Move {
            event,
            facing,
            sticky,
            finish,
            plan,
            partners,
        };
        operation.commit(self, chunks, ctx, originals)?;
        Ok(false)
    }
}
