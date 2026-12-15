//! ShulkerBoxBlockEntity.updateAnimation. Progress is owner-local. The
//! immutable view of each lid is published alongside the closed block's
//! collision shape without changing chunk NBT or its block revision.
use super::*;
use crate::registry::CollisionBox;
use std::sync::RwLock;

pub(super) fn facing(state: &BlockState) -> usize {
    match state
        .property("facing")
        .map(|v| v.to_string_lossy())
        .as_deref()
    {
        Some("down") => 0,
        Some("north") => 2,
        Some("south") => 3,
        Some("west") => 4,
        Some("east") => 5,
        _ => 1,
    }
}

// Shulker.getProgressDeltaAabb is a strip outside the block. The dynamic
// collision shape extends half a block, while the push uses full progress.
fn strip(pos: Pos, direction: usize, from: f32, to: f32) -> CollisionBox {
    let mut min = pos.map(f64::from);
    let mut max = min.map(|n| n + 1.);
    let axis = [1, 1, 2, 2, 0, 0][direction];
    if direction.is_multiple_of(2) {
        max[axis] = min[axis] - f64::from(from);
        min[axis] -= f64::from(to);
    } else {
        min[axis] = max[axis] + f64::from(from);
        max[axis] += f64::from(to);
    }
    CollisionBox { min, max }
}

struct PublishedLid {
    bounds: CollisionBox,
    block: u32,
    count: u8,
}

#[derive(Default)]
pub(super) struct Shapes {
    active: AtomicBool,
    boxes: RwLock<HashMap<Pos, PublishedLid>>,
}

impl Shapes {
    fn publish(&self, pos: Pos, bounds: Option<PublishedLid>) {
        let mut map = self.boxes.write().unwrap();
        if let Some(b) = bounds {
            map.insert(pos, b);
        } else {
            map.remove(&pos);
        }
        self.active.store(!map.is_empty(), Ordering::Release);
    }

    pub(super) fn blocks(&self, pos: Pos, direction: usize) -> bool {
        if !self.active.load(Ordering::Acquire) {
            return false;
        }
        let mut query = strip(pos, direction, 0., 0.5);
        for i in 0..3 {
            query.min[i] += 1e-6;
            query.max[i] -= 1e-6;
        }
        self.boxes
            .read()
            .unwrap()
            .values()
            .any(|b| b.bounds.intersects(&query))
    }
}

impl View {
    // Open count is a block event, not stored in the chunk's block entity
    // tag. Seed only newly visible cells and only if the sent snapshot
    // still contains the same block. Never replay a container sound.
    pub(in crate::play) fn opening_lids(
        &self,
        source: &ChunkData,
        registry: &RegistrySnapshot,
        updates: &mut Vec<Packet>,
    ) {
        let lids = &self.window.effects.shulkers;
        if !lids.active.load(Ordering::Acquire) {
            return;
        }
        for (&pos, lid) in lids.boxes.read().unwrap().iter() {
            let [x, y, z] = pos;
            if lid.count == 0 || source.pos() != ChunkPos::new(x >> 4, z >> 4) {
                continue;
            }
            let Some(state) = source.block(x, y, z) else {
                continue;
            };
            if registry.id("minecraft:block", &state.name().to_string_lossy()) != Some(lid.block) {
                continue;
            }
            let target = Lid {
                trapped: false,
                pos,
                block: lid.block,
                cue: None,
            };
            // triggerEvent starts opening only when the count is one.
            updates.push(target.packet(1));
            if lid.count != 1 {
                updates.push(target.packet(lid.count));
            }
        }
    }

    pub(in crate::play) fn lid_obstacles(
        &self,
        query: CollisionBox,
        shapes: &mut Vec<CollisionBox>,
    ) {
        self.piston_lid_obstacles(query, shapes, 6);
    }

    pub(in crate::play) fn piston_lid_obstacles(
        &self,
        query: CollisionBox,
        shapes: &mut Vec<CollisionBox>,
        skip_movement: usize,
    ) {
        self.window.effects.pistons.obstacles(
            skip_movement,
            |key| self.window.visible.contains_key(&key),
            Some(query),
            shapes,
        );
        let lids = &self.window.effects.shulkers;
        if lids.active.load(Ordering::Acquire) {
            for (&[x, _, z], lid) in lids.boxes.read().unwrap().iter() {
                if lid.bounds.intersects(&query)
                    && self
                        .window
                        .visible
                        .contains_key(&ChunkPos::new(x >> 4, z >> 4))
                {
                    shapes.push(lid.bounds);
                }
            }
        }
    }
}

type Sweep = (CollisionBox, [f64; 3]);

pub(super) struct Animation {
    pos: Pos,
    direction: usize,
    progress: f32,
    shapes: Arc<Shapes>,
    pub(super) notify: bool,
    pub(super) push: Option<Sweep>,
}

impl Animation {
    pub(super) fn new(pos: Pos, state: &BlockState, effects: &Effects) -> Self {
        Self {
            pos,
            direction: facing(state),
            progress: 0.,
            shapes: effects.shulkers.clone(),
            notify: false,
            push: None,
        }
    }

    fn bounds(&self) -> CollisionBox {
        strip(self.pos, self.direction, -1., 0.5 * self.progress)
    }

    pub(super) fn viewers(&self, target: Lid, count: usize) {
        self.shapes.publish(
            self.pos,
            Some(PublishedLid {
                bounds: self.bounds(),
                block: target.block,
                count: count.min(255) as u8,
            }),
        );
    }

    pub(super) fn tick(&mut self, target: Lid, count: usize) -> bool {
        self.notify = false;
        self.push = None;
        let old = self.progress;
        if count != 0 {
            if old == 1. {
                return true;
            }
            self.progress = (old + 0.1).min(1.);
            self.notify = old == 0. || self.progress == 1.;
            let sweep = strip(self.pos, self.direction, old, self.progress);
            let steps = crate::redstone::DIRECTIONS[self.direction];
            let movement =
                std::array::from_fn(|i| f64::from(steps[i]) * (sweep.max[i] - sweep.min[i] + 0.01));
            self.push = Some((sweep, movement));
        } else {
            self.progress = (old - 0.1).max(0.);
            self.notify = old == 1. || self.progress == 0.;
            if self.progress == 0. {
                return false;
            }
        }
        self.viewers(target, count);
        true
    }
}

impl Drop for Animation {
    fn drop(&mut self) {
        self.shapes.publish(self.pos, None);
    }
}

impl Chunks {
    // Keep owner mob movement independent of concurrently published
    // snapshots belonging to unrelated regions.
    pub(in crate::play::world) fn moving_lids(&self) -> (Vec<CollisionBox>, Vec<Sweep>) {
        self.dynamic_shapes(6)
    }
    pub(in crate::play::world) fn piston_lid_obstacles(
        &self,
        skip_movement: usize,
    ) -> Vec<CollisionBox> {
        self.dynamic_shapes(skip_movement).0
    }
    fn dynamic_shapes(&self, skip_movement: usize) -> (Vec<CollisionBox>, Vec<Sweep>) {
        let mut boxes = Vec::new();
        if let Some(first) = self.values().next() {
            first.effects.pistons.obstacles(
                skip_movement,
                |key| self.contains_key(&key),
                None,
                &mut boxes,
            );
        }
        let mut pushes = Vec::new();
        if !self
            .values()
            .next()
            .is_some_and(|loaded| loaded.effects.shulkers.active.load(Ordering::Acquire))
        {
            return (boxes, pushes);
        }
        for loaded in self.values() {
            for lid in loaded.lids.values().filter_map(|c| c.animation.as_ref()) {
                boxes.push(lid.bounds());
                pushes.extend(lid.push);
            }
        }
        (boxes, pushes)
    }
}
