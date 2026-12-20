//! Common collision additions for travel and block-imposed motion. A
//! minecart can be pushed, but only a boat has a solid vehicle shape.
use super::*;
use crate::play::world::PistonSweep;

pub(super) struct Hulls<'a> {
    pub groups: &'a HashMap<ChunkPos, Vec<Boat>>,
    pub shapes: &'a [CollisionBox],
}

impl Hulls<'_> {
    pub(super) fn extend(&self, boat: &Boat, sweep: CollisionBox, out: &mut Vec<CollisionBox>) {
        out.extend(self.shapes.iter().copied().filter(|s| s.intersects(&sweep)));
        for other in grid(boat.pose.chunk())
            .filter_map(|key| self.groups.get(&key))
            .flatten()
        {
            if !other.is_cart() && other.id != boat.id && other.body().intersects(&sweep) {
                out.push(other.body());
            }
        }
    }
}

impl Boat {
    // Entity.move with a non-travel mover type. No paddle force, drag, or
    // rail projection until the normal vehicle tick.
    pub(super) fn push_shape(
        &mut self,
        registry: &RegistrySnapshot,
        terrain: &Terrain,
        hulls: &Hulls<'_>,
        delta: [f64; 3],
    ) -> io::Result<CollisionBox> {
        let body = self.body();
        let sweep = body.swept(delta);
        if !loaded(terrain, sweep) {
            return Ok(body);
        }
        let mut shapes = blocks(registry, terrain).obstacles(sweep)?;
        hulls.extend(self, sweep, &mut shapes);
        let shift = crate::physics::collide(body, delta, &shapes);
        let mut next = self.pose;
        for i in 0..3 {
            next.pos[i] += shift[i];
            if (shift[i] - delta[i]).abs() > crate::physics::EPSILON {
                next.motion[i] = 0.;
            }
        }
        if delta[1] != 0. {
            next.grounded = delta[1] < 0. && shift[1] != delta[1];
        }
        if next.validate().is_ok() && terrain.contains_key(&next.chunk()) {
            self.pose = next;
        }
        Ok(self.body())
    }
}

impl Simulation {
    // Nearby solid hulls still block a crossing, but their occupants and
    // physics stay dormant. Snapshot only shapes outside the active groups.
    pub(super) fn vehicle_obstacles(
        &self,
        groups: &HashMap<ChunkPos, Vec<Boat>>,
        terrain: &Terrain,
        shapes: &mut Vec<CollisionBox>,
    ) {
        let keys: HashSet<_> = groups
            .keys()
            .copied()
            .flat_map(grid)
            .filter(|key| terrain.contains_key(key))
            .collect();
        {
            let boats = self.boats.lock().unwrap();
            for key in keys.iter().filter(|key| !groups.contains_key(key)) {
                if let Some(group) = boats.get(key) {
                    shapes.extend(group.iter().filter(|boat| !boat.is_cart()).map(Boat::body));
                }
            }
        }
        if self.dimension != crate::level::BuiltinDimension::End {
            return;
        }
        let state = self.state.lock().unwrap();
        for key in keys {
            if let Some(group) = state.by_chunk.get(&key) {
                shapes.extend(
                    group
                        .iter()
                        .filter(|m| m.kind == Kind::Shulker && m.health > 0.)
                        .map(|m| m.body(m.pose.pos)),
                );
            }
        }
    }

    // Examine the original groups exactly once. In particular, an eastward
    // sweep moving a cart into another active chunk cannot visit it twice.
    fn push_vehicles(
        &self,
        terrain: &Terrain,
        shapes: &[CollisionBox],
        mut apply: impl FnMut(&Boat, &Hulls<'_>) -> Option<EntityPose>,
    ) {
        let mut groups = self.boats.lock().unwrap();
        if groups.is_empty() {
            return;
        }
        let hulls = Hulls {
            groups: &groups,
            shapes,
        };
        let mut moves = Vec::new();
        for key in terrain.keys() {
            let Some(group) = groups.get(key) else {
                continue;
            };
            for (index, boat) in group.iter().enumerate().rev() {
                if let Some(next) = apply(boat, &hulls)
                    && next != boat.pose
                {
                    moves.push((*key, index, next));
                }
            }
        }
        for (key, index, pose) in moves {
            let group = groups.get_mut(&key).unwrap();
            group[index].pose = pose;
            if pose.chunk() != key {
                let boat = group.remove(index);
                if group.is_empty() {
                    groups.remove(&key);
                }
                groups.entry(pose.chunk()).or_default().push(boat);
            }
        }
    }

    pub(in crate::play::world::mobs) fn push_piston_vehicles(
        &self,
        terrain: &Terrain,
        sweep: &PistonSweep,
        shapes: &[CollisionBox],
        budget: &mut HashMap<i32, [f64; 3]>,
    ) {
        self.push_vehicles(terrain, shapes, |boat, hulls| {
            let body = boat.body();
            let mut motion = boat.pose.motion;
            if !sweep.bounce(body, &mut motion) && !sweep.touches(body) {
                return None;
            }
            let mut staged = boat.clone();
            staged.pose.motion = motion;
            sweep
                .displace(
                    body,
                    boat.pose.grounded,
                    budget.entry(boat.id).or_default(),
                    |_, delta| staged.push_shape(&self.registry, terrain, hulls, delta),
                )
                .ok()?;
            Some(staged.pose)
        });
    }

    pub(in crate::play::world::mobs) fn push_shulker_vehicles(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        shapes: &[CollisionBox],
        pushes: &[(ChunkPos, CollisionBox, [f64; 3])],
    ) {
        let terrain = pushes
            .iter()
            .flat_map(|&(key, _, _)| grid(key))
            .filter_map(|key| {
                let loaded = chunks.get(&key)?;
                (live.owns(key) && self.gameplay_editable(loaded))
                    .then(|| (key, loaded.chunk.read().unwrap().clone()))
            })
            .collect();
        let _publication = self.rewards.read().unwrap();
        self.push_vehicles(&terrain, shapes, |boat, hulls| {
            let mut staged = None;
            for &(key, strip, delta) in pushes {
                if terrain.contains_key(&key)
                    && staged
                        .as_ref()
                        .unwrap_or(boat)
                        .body()
                        .intersects_entity(&strip)
                {
                    staged
                        .get_or_insert_with(|| boat.clone())
                        .push_shape(&self.registry, &terrain, hulls, delta)
                        .ok()?;
                }
            }
            staged.map(|b| b.pose)
        });
    }
}
