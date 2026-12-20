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
    token: Arc<()>,
    movement: usize,
    moving: Vec<CollisionBox>,
    base: Vec<CollisionBox>,
}

#[derive(Default)]
pub(in crate::play::world) struct PistonShapes {
    active: AtomicBool,
    map: RwLock<HashMap<Pos, Shape>>,
    // Owner-side collision samples share the lifetime of the world.
    pub(in crate::play::world) tridents: farming::pointed::Rays,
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
    token: Arc<()>,
    stored: MovingPiston,
    progress: f32,
    order: i64,
}

impl Drop for Motion {
    fn drop(&mut self) {
        let mut map = self.shapes.map.write().unwrap();
        // A neighbor callback can replace a motion while the old work
        // list is detached. Its destructor must leave the new shape live.
        if map
            .get(&self.pos)
            .is_some_and(|s| Arc::ptr_eq(&s.token, &self.token))
        {
            map.remove(&self.pos);
        }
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
            token: Arc::new(()),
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
                token: self.token.clone(),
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
    pub(in crate::play::world) fn collision_flow(
        &self,
    ) -> Option<Arc<std::sync::OnceLock<liquid::Simulation>>> {
        self.liquid.upgrade()
    }

    pub(in crate::play::world) fn piston_motion(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
        tick: i64,
    ) -> io::Result<()> {
        farming::frogspawn::contacts(sim, chunks, live, ground, self)?;
        sim.trident_contacts(chunks, live, ground, self)?;
        let mut work = Vec::new();
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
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
            if !motion
                .shapes
                .map
                .read()
                .unwrap()
                .get(&pos)
                .is_some_and(|s| Arc::ptr_eq(&s.token, &motion.token))
            {
                continue;
            }
            let current = existing(chunks, pos, &self.registry);
            if current
                .as_ref()
                .is_some_and(|p| !motion.matches(&self.registry, p))
            {
                // A later action has installed its own motion at this cell.
                continue;
            }
            let head = motion.stored.source && motion.stored.extending;
            let mut supported = true;
            if head {
                let dir = motion.stored.facing;
                let base = offset(pos, dir ^ 1);
                // Defer at a seam, including when a write holds the other half.
                if !live.owns(chunk(base))
                    || chunks
                        .get(&chunk(base))
                        .is_none_or(|c| c.writing.strong_count() != 0)
                    || self.read(chunks, base).is_none()
                {
                    local(chunks.get_mut(&key).unwrap()).moving.push(motion);
                    continue;
                }
                supported = self.head_supported(chunks, &motion);
            }
            if current.is_none() {
                let [x, y, z] = pos;
                let loaded = chunks.get_mut(&key).unwrap();
                let mut data = loaded.chunk.read().unwrap().clone();
                let Some(block) = data.block(x, y, z).cloned() else {
                    continue;
                };
                if *block.name() != piston::MOVING {
                    // Validate the orphan against its original shell on a
                    // private snapshot. Preserve the replacing block and
                    // never remove an unrelated or ambiguous tile record.
                    if matches!(data.find_block_entity_id(pos, piston::NORMAL), Ok(Some(_))) {
                        let staged = Arc::make_mut(&mut data);
                        staged
                            .set_block(
                                x,
                                y,
                                z,
                                piston::moving(false, motion.stored.facing, piston::MOVING),
                            )
                            .map_err(io::Error::other)?;
                        if staged
                            .remove_moving_piston(pos, &self.registry)
                            .is_ok_and(|p| motion.matches(&self.registry, &p))
                        {
                            staged
                                .set_block(x, y, z, block.clone())
                                .map_err(io::Error::other)?;
                            loaded.replace(data);
                            self.dirty.mark(key, loaded);
                        }
                    }
                    if head && supported && *block.name() != piston::HEAD {
                        let base = offset(pos, motion.stored.facing ^ 1);
                        drop(motion);
                        self.break_extended_base(chunks, ground, base)?;
                    }
                    continue;
                }
                // An absent record is recoverable from the queued payload.
                // Malformed or duplicate records must remain protected.
                if !matches!(data.find_block_entity_id(pos, piston::NORMAL), Ok(None))
                    || Arc::make_mut(&mut data)
                        .set_moving_piston(pos, &motion.stored, &self.registry)
                        .is_err()
                {
                    continue;
                }
                loaded.replace(data);
                self.dirty.mark(key, loaded);
            }
            if motion.progress >= 1. || !supported || current.is_none() {
                self.finish_piston(chunks, ground, motion, supported)?;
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

    fn head_supported(&self, chunks: &Chunks, motion: &Motion) -> bool {
        let dir = motion.stored.facing;
        let Some(head) = self
            .registry
            .block_id(&motion.stored.state)
            .and_then(|i| self.registry.block_state(i))
        else {
            return false;
        };
        self.read(chunks, offset(motion.pos, dir ^ 1))
            .and_then(|i| self.registry.block_state(i))
            .is_some_and(|base| matching_base(head, base, dir))
    }

    fn finish_piston(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        motion: Motion,
        supported: bool,
    ) -> io::Result<()> {
        let pos = motion.pos;
        let Some(id) = self.registry.block_id(&motion.stored.state) else {
            return Ok(());
        };
        let mut state = self.state(id);
        if state.property("waterlogged").is_some_and(|v| *v == "true") {
            state = state.with_property("waterlogged", "false");
        }
        if !supported {
            state = BlockState::new("minecraft:air");
        }
        let key = chunk(pos);
        let before = self.read(chunks, pos);
        let loaded = chunks.get_mut(&key).unwrap();
        let [x, y, z] = pos;
        let mut snapshot = loaded.chunk.read().unwrap().clone();
        let old = {
            let data = Arc::make_mut(&mut snapshot);
            data.remove_moving_piston(pos, &self.registry)?;
            data.set_block(x, y, z, state.clone())
                .map_err(io::Error::other)?
        };
        loaded.replace(snapshot);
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

impl Loaded {
    // Saved ticks and their live sub-tick orders are parallel arrays.
    pub(in crate::play::world) fn retire_egg_ticks(
        &mut self,
        indices: &[usize],
        power: &Simulation,
    ) {
        for &i in indices.iter().rev() {
            if i < self.circuit.orders.len() {
                self.circuit.orders.remove(i);
            }
        }
        let key = self.chunk.read().unwrap().pos();
        power.dirty.mark(key, self);
    }
}

fn matching_base(
    head: &crate::registry::BlockState,
    base: &crate::registry::BlockState,
    dir: usize,
) -> bool {
    piston::base(&base.name)
        && piston::extended(base)
        && direction(base) == dir
        && piston::matches_head(head, base.name == piston::STICKY, dir)
}

#[test]
fn extension_requires_its_own_extended_base() {
    use crate::registry::BlockState as State;
    let head = State {
        name: piston::HEAD.into(),
        properties: vec![
            ("facing".into(), "east".into()),
            ("type".into(), "sticky".into()),
        ],
    };
    let mut base = State {
        name: piston::STICKY.into(),
        properties: vec![
            ("extended".into(), "true".into()),
            ("facing".into(), "east".into()),
        ],
    };
    assert!(matching_base(&head, &base, 5));
    assert!(!matching_base(&head, &base, 4));
    base.properties[0].1 = "false".into();
    assert!(!matching_base(&head, &base, 5));
    base.properties[0].1 = "true".into();
    base.name = piston::NORMAL.into();
    assert!(!matching_base(&head, &base, 5));
    base.name = "minecraft:air".into();
    assert!(!matching_base(&head, &base, 5));
}

#[test]
fn replacing_motion_keeps_the_new_collision_until_its_own_cleanup() {
    let shapes = Arc::new(PistonShapes::default());
    let pos = [2, 64, 7];
    let install = || {
        let token = Arc::new(());
        shapes.map.write().unwrap().insert(
            pos,
            Shape {
                token: token.clone(),
                movement: 5,
                moving: Vec::new(),
                base: Vec::new(),
            },
        );
        shapes.active.store(true, Ordering::Release);
        Motion {
            pos,
            token,
            shapes: shapes.clone(),
            stored: MovingPiston {
                state: piston::head(false, 5, false),
                facing: 5,
                extending: true,
                source: true,
                progress: 0.,
            },
            progress: 0.,
            order: 0,
        }
    };
    let stale = install();
    let replacement = install();
    drop(stale);
    assert!(shapes.active.load(Ordering::Acquire));
    assert!(shapes.map.read().unwrap().contains_key(&pos));
    drop(replacement);
    assert!(!shapes.active.load(Ordering::Acquire));
    assert!(shapes.map.read().unwrap().is_empty());
}
