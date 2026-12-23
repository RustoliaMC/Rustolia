//! Collision and displacement by an opening sentry. Unlike a shulker
//! box, a living shulker moves the target by exactly the growth of the lid.
use super::*;
use crate::registry::CollisionBox;

impl World {
    pub(in crate::play) fn shulker_obstacles(
        &self,
        center: ChunkPos,
        query: CollisionBox,
        obstacles: &mut Vec<CollisionBox>,
    ) {
        self.shulker_obstacles_except(center, query, None, obstacles);
    }

    pub(in crate::play) fn shulker_obstacles_except(
        &self,
        center: ChunkPos,
        query: CollisionBox,
        vehicle: Option<i32>,
        obstacles: &mut Vec<CollisionBox>,
    ) {
        let Some(sim) = self.mobs.get() else { return };
        let state = sim.state.lock().unwrap();
        for group in grid(center).filter_map(|key| state.by_chunk.get(&key)) {
            for mob in group.iter().filter(|m| {
                Some(m.id) != vehicle
                    && m.health > 0.
                    && (m.kind == Kind::Shulker
                        || m.kind == Kind::HappyGhast && !m.baby() && m.brain.ghast.still > 0)
            }) {
                let body = mob.body(mob.pose.pos);
                if body.intersects(&query) {
                    obstacles.push(body);
                }
            }
        }
    }
}

#[derive(Default)]
pub(in crate::play::world::mobs) struct Lids {
    shapes: HashMap<i32, usize>,
    opening: Vec<(ChunkPos, CollisionBox, [f64; 3])>,
}

impl Lids {
    pub(in crate::play::world::mobs) fn collect(
        &mut self,
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
        boxes: &mut Vec<CollisionBox>,
    ) {
        for (_, group) in groups {
            for mob in group.iter().filter(|m| {
                m.health > 0.
                    && (m.kind == Kind::Shulker
                        || m.kind == Kind::HappyGhast && !m.baby() && m.brain.ghast.still > 0)
            }) {
                self.shapes.insert(mob.id, boxes.len());
                boxes.push(mob.body(mob.pose.pos));
            }
        }
    }

    pub(in crate::play::world::mobs) fn animate(
        &mut self,
        mob: &mut Mob,
        boxes: &mut [CollisionBox],
    ) {
        let target = f32::from(mob.brain.peek) * 0.01;
        let from = mob.physical_peek();
        let amount = &mut mob.brain.peek_amount;
        if *amount < target {
            *amount = (*amount + 0.05).min(target);
        } else if *amount > target {
            *amount = (*amount - 0.05).max(target);
        }
        let mut strip = mob.body(mob.pose.pos);
        if let Some(&index) = self.shapes.get(&mob.id) {
            boxes[index] = strip;
        }
        let scale = mob.body_scale();
        let push = (mob.physical_peek() - from) * scale;
        if push <= 0. {
            return;
        }
        // Shulker.getProgressDeltaAabb spans just the swept strip on
        // the face opposite the support. Closing never pulls an entity.
        let dir = usize::from(mob.brain.shulker_face ^ 1);
        let axis = [1, 1, 2, 2, 0, 0][dir];
        let pos = mob.pose.pos;
        let base = mob.base_body(pos);
        let edge = f64::from(from) * f64::from(scale);
        if dir.is_multiple_of(2) {
            strip.max[axis] = base.min[axis] - edge;
        } else {
            strip.min[axis] = base.max[axis] + edge;
        }
        let delta = crate::redstone::DIRECTIONS[dir].map(|d| f64::from(push) * f64::from(d));
        self.opening.push((mob.pose.chunk(), strip, delta));
    }

    // Apply each staged sweep once to the same owner's living residents
    // before publishing the new groups, regardless of their tick order.
    pub(in crate::play::world::mobs) fn push_mobs(
        &self,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        boxes: &[CollisionBox],
        live: &TickWorld,
    ) -> io::Result<()> {
        if self.opening.is_empty() {
            return Ok(());
        }
        let mut transfers = Vec::new();
        for (&key, group) in next.iter_mut() {
            let mut index = 0;
            while index < group.len() {
                let mob = &mut group[index];
                if mob.kind != Kind::Shulker && mob.health > 0. {
                    for &(_, strip, delta) in &self.opening {
                        if !mob.body(mob.pose.pos).intersects_entity(&strip) {
                            continue;
                        }
                        let old = mob.pose;
                        mob.push_lid(registry, block, delta, boxes)?;
                        let [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
                        if !live.owns(mob.pose.chunk()) || block(x, y, z).is_none() {
                            mob.pose = old;
                        }
                    }
                }
                if mob.pose.chunk() != key {
                    transfers.push(group.remove(index));
                } else {
                    index += 1;
                }
            }
        }
        for mob in transfers {
            next.entry(mob.pose.chunk()).or_default().push(mob);
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn push_vehicles(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        boxes: &[CollisionBox],
    ) {
        if !self.opening.is_empty() {
            sim.push_shulker_vehicles(chunks, live, boxes, &self.opening);
        }
    }

    pub(in crate::play::world::mobs) fn push_players(
        self,
        players: &PlayerEntities,
        live: &TickWorld,
    ) {
        for (source, strip, delta) in self.opening {
            players.shulker_push(live, source, strip, delta);
        }
    }
}
