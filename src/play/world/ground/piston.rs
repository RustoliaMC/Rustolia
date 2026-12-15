//! Preserve Moonrise section entry order when piston motion crosses a seam.
use super::*;
use crate::auxiliary::EntityPose;
use crate::drops::motion::Blocks;
use crate::play::world::PistonSweep;
use crate::registry::CollisionBox;

impl Ground {
    pub(in crate::play::world) fn push_piston(
        &self,
        terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
        sweep: &PistonSweep,
        lids: &[CollisionBox],
        budget: &mut HashMap<i32, [f64; 3]>,
    ) {
        let writable = |cell| {
            self.copied
                .as_ref()
                .is_none_or(|storage| storage.writable(cell))
        };
        let mut blocks = Blocks {
            registry: &self.registry,
            block: |x: i32, y: i32, z: i32| {
                let cell = ChunkPos::new(x >> 4, z >> 4);
                if !writable(cell) || !terrain.contains_key(&cell) {
                    return self.registry.default_block_state("minecraft:bedrock");
                }
                self.registry.block_id(terrain[&cell].block(x, y, z)?)
            },
        };
        let mut shifted = |id: i32, body: CollisionBox, old: EntityPose| -> Option<EntityPose> {
            let mut pose = old;
            if !sweep.bounce(body, &mut pose.motion) && !sweep.touches(body) {
                return None;
            }
            sweep
                .displace(
                    body,
                    old.grounded,
                    budget.entry(id).or_default(),
                    |bounds, delta| {
                        let query = bounds.swept(delta);
                        let mut shapes = blocks.obstacles(query)?;
                        shapes.extend(lids.iter().filter(|s| s.intersects(&query)).copied());
                        let shift = crate::physics::collide(bounds, delta, &shapes);
                        for i in 0..3 {
                            pose.pos[i] += shift[i];
                            if shift[i] != delta[i] {
                                pose.motion[i] = 0.;
                            }
                        }
                        if delta[1] != 0. {
                            pose.grounded = delta[1] < 0. && shift[1] != delta[1];
                        }
                        Ok(bounds.translated(shift))
                    },
                )
                .ok()?;
            pose.validate().ok()?;
            (old != pose && terrain.contains_key(&pose.chunk()) && writable(pose.chunk()))
                .then_some(pose)
        };
        let mut state = self.state.lock().unwrap();
        let mut items = Vec::new();
        let mut orbs = Vec::new();
        for &cell in terrain.keys().filter(|&&c| writable(c)) {
            if let Some(list) = state.items.get_mut(&cell) {
                let mut i = 0;
                while i < list.len() {
                    let item = &list[i];
                    if let Some(pose) = shifted(item.id(), item.bounds(), item.tracking_pose().pose)
                    {
                        let moved = slices::moved(item.pos(), pose.pos);
                        let entries = Arc::make_mut(list);
                        entries[i].moved_by_piston(pose);
                        if moved {
                            items.push(entries.remove(i));
                            continue;
                        }
                    }
                    i += 1;
                }
            }
            if let Some(list) = state.orbs.get_mut(&cell) {
                let mut i = 0;
                while i < list.len() {
                    let orb = &list[i];
                    if let Some(pose) = shifted(orb.id(), orb.bounds(), orb.tracking_pose().pose) {
                        let moved = slices::moved(orb.pos(), pose.pos);
                        let entries = Arc::make_mut(list);
                        entries[i].moved_by_piston(pose);
                        if moved {
                            orbs.push(entries.remove(i));
                            continue;
                        }
                    }
                    i += 1;
                }
            }
        }
        // A destination must never be visited twice by the same sweep.
        items.sort_unstable_by_key(GroundItem::id);
        orbs.sort_unstable_by_key(Orb::id);
        for item in items {
            state.add_item(item);
        }
        for orb in orbs {
            state.add_orb(orb);
        }
    }
}
