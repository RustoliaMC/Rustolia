//! PistonMovingBlockEntity advances half a block per block-entity tick.
//! The NBT field is the *previous* progress. Live collision uses the current
//! one and the entity push uses the swept leading faces between the two.
use super::*;
use crate::redstone::DIRECTIONS;
use crate::registry::CollisionBox;
use std::sync::RwLock;

#[derive(Clone, Debug)]
pub(in crate::play) struct PistonSweep {
    pub tick: i64,
    pub pos: Pos,
    pub movement: usize,
    pub strips: Vec<CollisionBox>,
    pub slime: bool,
    pub honey: Option<CollisionBox>,
    pub retracting_base: bool,
}

struct Shape {
    movement: usize,
    moving: Vec<CollisionBox>,
    base: Vec<CollisionBox>,
}

#[derive(Default)]
pub(in crate::play::world) struct PistonShapes {
    active: AtomicBool,
    map: RwLock<HashMap<Pos, Shape>>,
}

impl PistonShapes {
    pub(in crate::play::world) fn obstacles(
        &self,
        skip: usize,
        mut seen: impl FnMut(ChunkPos) -> bool,
        query: Option<CollisionBox>,
        out: &mut Vec<CollisionBox>,
    ) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        for (&pos, shape) in self.map.read().unwrap().iter() {
            if !seen(chunk(pos)) {
                continue;
            }
            let intersects = |b: &&CollisionBox| query.is_none_or(|q| b.intersects(&q));
            out.extend(shape.base.iter().filter(intersects).copied());
            if skip != shape.movement {
                out.extend(shape.moving.iter().filter(intersects).copied());
            }
        }
    }
}

pub(super) struct Motion {
    pub pos: Pos,
    shapes: Arc<PistonShapes>,
    stored: MovingPiston,
    progress: f32,
    order: i64,
}

impl Drop for Motion {
    fn drop(&mut self) {
        let mut map = self.shapes.map.write().unwrap();
        map.remove(&self.pos);
        self.shapes.active.store(!map.is_empty(), Ordering::Release);
    }
}

fn boxes(registry: &RegistrySnapshot, state: &BlockState, origin: [f64; 3]) -> Vec<CollisionBox> {
    let Some(boxes) = registry
        .block_id(state)
        .and_then(|id| registry.collision_boxes(id))
    else {
        return Vec::new();
    };
    boxes
        .iter()
        .map(|b| CollisionBox {
            min: std::array::from_fn(|i| origin[i] + b.min[i]),
            max: std::array::from_fn(|i| origin[i] + b.max[i]),
        })
        .collect()
}

impl Motion {
    pub(super) fn new(
        loaded: &Loaded,
        pos: Pos,
        stored: MovingPiston,
        registry: &RegistrySnapshot,
        order: i64,
    ) -> Self {
        let progress = stored.progress;
        let motion = Self {
            pos,
            shapes: loaded.effects.pistons.clone(),
            stored,
            progress,
            order,
        };
        motion.publish(registry);
        motion
    }

    fn movement(&self) -> usize {
        self.stored.facing ^ usize::from(!self.stored.extending)
    }

    fn origin(&self) -> [f64; 3] {
        let dir = DIRECTIONS[self.movement()];
        std::array::from_fn(|i| {
            f64::from(self.pos[i]) + f64::from(self.progress - 1.) * f64::from(dir[i])
        })
    }

    fn publish(&self, registry: &RegistrySnapshot) {
        let data = &self.stored;
        let base = if data.source && !data.extending {
            boxes(
                registry,
                &piston::body(*data.state.name() == piston::STICKY, data.facing, true),
                self.pos.map(f64::from),
            )
        } else {
            Vec::new()
        };
        let moving = if data.source {
            let short = data.extending != (1. - self.progress < 0.25);
            boxes(
                registry,
                &piston::head(false, data.facing, short),
                self.origin(),
            )
        } else {
            boxes(registry, &data.state, self.origin())
        };
        let movement = if self.progress == 1. {
            usize::MAX
        } else {
            self.movement()
        };
        let mut map = self.shapes.map.write().unwrap();
        map.insert(
            self.pos,
            Shape {
                base,
                moving,
                movement,
            },
        );
        self.shapes.active.store(true, Ordering::Release);
    }

    fn sweep(&self, registry: &RegistrySnapshot, tick: i64) -> PistonSweep {
        let data = &self.stored;
        let movement = self.movement();
        let retracting_base = !data.extending && data.source;
        let origin = self.origin();
        let mut strips = if retracting_base {
            boxes(
                registry,
                &piston::head(
                    *data.state.name() == piston::STICKY,
                    data.facing,
                    self.progress > 0.25,
                ),
                origin,
            )
        } else {
            boxes(registry, &data.state, origin)
        };
        let honey = if movement >= 2 && *data.state.name() == "minecraft:honey_block" {
            let top = strips.iter().map(|b| b.max[1]).fold(origin[1], f64::max);
            Some(CollisionBox {
                min: [origin[0], top, origin[2]],
                max: [origin[0] + 1., origin[1] + 1.500001, origin[2] + 1.],
            })
        } else {
            None
        };
        let axis = [1, 1, 2, 2, 0, 0][movement];
        for strip in &mut strips {
            if movement.is_multiple_of(2) {
                strip.max[axis] = strip.min[axis];
                strip.min[axis] -= 0.5;
            } else {
                strip.min[axis] = strip.max[axis];
                strip.max[axis] += 0.5;
            }
        }
        PistonSweep {
            tick,
            pos: self.pos,
            movement,
            strips,
            slime: *data.state.name() == "minecraft:slime_block",
            honey,
            retracting_base,
        }
    }

    fn matches(&self, registry: &RegistrySnapshot, current: &MovingPiston) -> bool {
        let p = &self.stored;
        current.source == p.source
            && current.extending == p.extending
            && current.facing == p.facing
            && current.progress == p.progress
            && registry.block_id(&current.state) == registry.block_id(&p.state)
    }
}

impl Simulation {
    pub(in crate::play::world) fn piston_motion(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
        tick: i64,
    ) -> io::Result<()> {
        let mut work = Vec::new();
        for (&key, loaded) in &mut *chunks {
            if loaded
                .circuit
                .pistons
                .as_ref()
                .is_some_and(|q| !q.moving.is_empty())
                && active(self, loaded, key, live)
            {
                work.append(&mut local(loaded).moving);
            }
        }
        work.sort_unstable_by_key(|m| m.order);
        for mut motion in work {
            let pos = motion.pos;
            let key = chunk(pos);
            if !existing(chunks, pos, &self.registry)
                .is_some_and(|p| motion.matches(&self.registry, &p))
            {
                continue;
            }
            if motion.progress >= 1. {
                // A missing support at the edge of the active view cannot
                // be interpreted as air while restoring a piston head.
                if motion.stored.extending
                    && motion.stored.source
                    && self
                        .read(chunks, offset(pos, motion.stored.facing ^ 1))
                        .is_none()
                {
                    local(chunks.get_mut(&key).unwrap()).moving.push(motion);
                    continue;
                }
                self.finish_piston(chunks, ground, motion)?;
                continue;
            }
            let sweep = motion.sweep(&self.registry, tick);
            if !sweep.strips.is_empty() {
                sim.push_piston(live, chunks, ground, &sweep);
            }
            let loaded = chunks.get_mut(&key).unwrap();
            if motion.stored.progress != motion.progress {
                motion.stored.progress = motion.progress;
                {
                    let mut guard = loaded.chunk.write().unwrap();
                    Arc::make_mut(&mut guard).set_moving_piston(
                        pos,
                        &motion.stored,
                        &self.registry,
                    )?;
                }
                self.dirty.mark(key, loaded);
            }
            motion.progress += 0.5;
            motion.publish(&self.registry);
            local(loaded).moving.push(motion);
        }
        Ok(())
    }

    fn finish_piston(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        motion: Motion,
    ) -> io::Result<()> {
        let pos = motion.pos;
        let Some(id) = self.registry.block_id(&motion.stored.state) else {
            return Ok(());
        };
        let mut state = self.state(id);
        if state.property("waterlogged").is_some_and(|v| *v == "true") {
            state = state.with_property("waterlogged", "false");
        }
        if motion.stored.source && motion.stored.extending {
            let dir = motion.stored.facing;
            let head = self.registry.block_state(id).unwrap();
            let matches = self
                .read(chunks, offset(pos, dir ^ 1))
                .and_then(|i| self.registry.block_state(i))
                .is_some_and(|base| {
                    piston::base(&base.name)
                        && piston::extended(base)
                        && direction(base) == dir
                        && piston::matches_head(head, base.name == piston::STICKY, dir)
                });
            if !matches {
                state = BlockState::new("minecraft:air");
            }
        }
        let key = chunk(pos);
        let before = self.read(chunks, pos);
        let loaded = chunks.get_mut(&key).unwrap();
        let [x, y, z] = pos;
        let old = {
            let mut guard = loaded.chunk.write().unwrap();
            let data = Arc::make_mut(&mut guard);
            data.remove_moving_piston(pos, &self.registry)?;
            data.set_block(x, y, z, state.clone())
                .map_err(io::Error::other)?
        };
        drop(motion);
        loaded.publish(pos, &old, &state);
        self.dirty.mark(key, loaded);
        self.notify(chunks, ground, pos, before)?;
        self.apply(chunks, ground, &[Action::Recheck(pos)], None)?;
        if let Some(flow) = self.liquid.upgrade()
            && let Some(flow) = flow.get()
        {
            flow.notify(chunks, ground, pos)?;
        }
        Ok(())
    }
}
