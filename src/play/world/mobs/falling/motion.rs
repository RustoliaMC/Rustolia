//! Piston impulses and portals can leave a falling body crossing chunk
//! edges. Only advance when the whole swept box is on this writable owner.
use super::*;
use crate::registry::CollisionBox;

fn resets(registry: &RegistrySnapshot, block: &BlockState, y: i32, end: f64) -> io::Result<bool> {
    let Some(meta) = registry.chunk_metadata(block) else {
        return Err(invalid("missing falling block metadata"));
    };
    if let Some(("water", height)) = registry.fluid_properties(meta)? {
        return Ok(f64::from(y) + f64::from(height) >= end);
    }
    // ClipContext.Block.FALLDAMAGE_RESETTING.
    Ok(matches!(
        block.name().to_string_lossy().as_str(),
        "minecraft:ladder"
            | "minecraft:vine"
            | "minecraft:scaffolding"
            | "minecraft:weeping_vines"
            | "minecraft:weeping_vines_plant"
            | "minecraft:twisting_vines"
            | "minecraft:twisting_vines_plant"
            | "minecraft:cave_vines"
            | "minecraft:cave_vines_plant"
            | "minecraft:sweet_berry_bush"
            | "minecraft:cobweb"
    ))
}

fn powder_collision(distance: f64) -> CollisionBox {
    // FallingBlockEntity always collides, but the long-fall shape takes precedence.
    let height = if distance > 2.5 {
        f64::from(0.9_f32)
    } else {
        1.
    };
    CollisionBox {
        min: [0.; 3],
        max: [1., height, 1.],
    }
}

impl Falling {
    fn wet_cell(
        &self,
        registry: &RegistrySnapshot,
        from: [f64; 3],
        block: impl Fn([i32; 3]) -> Option<u32>,
    ) -> Option<[i32; 3]> {
        if !farming::gravity::powder(&self.state) {
            return None;
        }
        let water = |id| {
            registry
                .block_metadata(id)
                .and_then(|meta| registry.fluid_state(meta.fluid_state))
                .is_some_and(|fluid| {
                    matches!(
                        fluid.name.as_str(),
                        "minecraft:water" | "minecraft:flowing_water"
                    )
                })
        };
        if self.pose.motion.iter().map(|v| v * v).sum::<f64>() > 1.
            && let Some(Some(hit)) =
                crate::targeting::clip_colliders(registry, from, self.pose.pos, true, &block)
            && water(hit.state)
        {
            return Some(hit.pos);
        }
        let at = self.block_pos();
        water(block(at)?).then_some(at)
    }

    pub(in crate::play) fn body(&self) -> CollisionBox {
        let size = f64::from(0.98f32);
        let r = size / 2.;
        let [x, y, z] = self.pose.pos;
        CollisionBox {
            min: [x - r, y, z - r],
            max: [x + r, y + size, z + r],
        }
    }

    /// None defers at the owner boundary. The inner value identifies the
    /// first wet concrete-powder cell when clipping the movement segment.
    pub(super) fn advance(
        &mut self,
        sim: &Simulation,
        live: &TickWorld,
        chunk: &ChunkData,
        chunks: &Chunks,
        lids: &[CollisionBox],
    ) -> io::Result<Option<Option<[i32; 3]>>> {
        let registry = &*sim.registry;
        let start = self.pose.pos;
        let body = self.body();
        let [x, from, z] = self.block_pos();
        let mut speed = crate::drops::motion::bounded_motion(self.pose.motion);
        if !self.no_gravity {
            speed[1] = (speed[1] - 0.04).max(-crate::drops::motion::MAX_COMPONENT);
        }
        if move_guard::blocked(sim.guard_velocity(), start, speed, |min, max| {
            live.owns_area(min, max)
        }) {
            self.pose.motion = [0.; 3];
            self.ticks = self.ticks.saturating_add(1);
            return Ok(Some(None));
        }
        let sweep = body.swept(speed);
        let first = sweep.min.map(|n| n.floor() as i32 >> 4);
        let last = sweep.max.map(|n| (n.ceil() as i32 - 1) >> 4);
        for cz in first[2]..=last[2] {
            for cx in first[0]..=last[0] {
                let key = ChunkPos::new(cx, cz);
                if key != chunk.pos()
                    && (!live.owns(key)
                        || !chunks.get(&key).is_some_and(|c| {
                            c.editable && !c.copied && c.writing.strong_count() == 0
                        }))
                {
                    return Ok(None);
                }
            }
        }
        let block = |x: i32, y: i32, z: i32| {
            let key = ChunkPos::new(x >> 4, z >> 4);
            if key == chunk.pos() {
                registry.block_id(chunk.block(x, y, z)?)
            } else {
                registry.block_id(chunks.get(&key)?.chunk.read().unwrap().block(x, y, z)?)
            }
        };
        let mut blocks = crate::drops::motion::Blocks { registry, block };
        let mut shapes = blocks.obstacles_with(sweep, |state, _| {
            (state.name == "minecraft:powder_snow").then(|| powder_collision(self.distance))
        })?;
        shapes.extend(
            lids.iter()
                .copied()
                .filter(|shape| shape.intersects(&sweep)),
        );
        let movement = crate::physics::collide(body, speed, &shapes);
        let dy = movement[1];
        self.ticks = self.ticks.saturating_add(1);
        self.precise = movement != speed;
        self.pose.motion = std::array::from_fn(|i| {
            if movement[i] == speed[i] {
                speed[i]
            } else {
                0.
            }
        });
        self.pose.grounded = dy != speed[1] && speed[1] < 0.;
        // Entity.move clips fast drops against water and fall-resetting blocks.
        // FallingBlockEntity.tick does not run LivingEntity travel.
        if self.distance != 0. && dy <= -1. {
            let end = body.min[1] + dy;
            for y in (end.floor() as i32)..=from {
                if let Some(block) = chunk.block(x, y, z)
                    && resets(registry, block, y, end)?
                {
                    self.distance = 0.;
                    break;
                }
            }
        }
        let norm = |v: [f64; 3]| v.into_iter().map(|n| n * n).sum::<f64>();
        if norm(movement) > 1.0e-7 || norm(speed) - norm(movement) < 1.0e-7 {
            self.pose.pos = std::array::from_fn(|i| start[i] + movement[i]);
        }
        self.distance -= f64::from(dy.min(0.) as f32);
        let delta = std::array::from_fn(|i| self.pose.pos[i] - start[i]);
        for column in crate::drops::contact::Column::crossed(&mut blocks, body, delta)? {
            let Some(actor) = self.contact_actor(registry) else {
                continue;
            };
            if farming::bubble::inside(sim, chunks, column, || actor)? {
                column.apply(&mut self.pose.motion);
                if !column.open {
                    self.distance = 0.;
                }
            }
        }
        if blocks.slide_on_honey(self.body(), &mut self.pose)? {
            self.distance = 0.;
        }
        let water = self.wet_cell(registry, start, |[x, y, z]| block(x, y, z));
        Ok(Some(water))
    }

    pub(super) fn reflect(&mut self) {
        self.pose.motion[0] *= 0.7;
        self.pose.motion[1] *= -0.5;
        self.pose.motion[2] *= 0.7;
    }

    pub(super) fn drag(&mut self) {
        for v in &mut self.pose.motion {
            *v *= f64::from(0.98f32);
        }
    }

    pub(super) fn damage(&self, chunk: &ChunkData) -> Option<(f32, f32)> {
        if !self.hurt_entities || self.hurt <= 0. || self.hurt_max <= 0 || self.distance <= 0. {
            return None;
        }
        let [x, _, z] = self.block_pos();
        let y = (self.pose.pos[1] - f64::from(0.2f32)).floor() as i32;
        let mut distance = self.distance;
        if let Some(floor) = chunk.block(x, y, z) {
            let name = floor.name().to_string_lossy();
            if name == "minecraft:powder_snow" {
                return None;
            }
            if name.ends_with("_bed") || name == "minecraft:shelf_mushroom" {
                distance *= 0.5;
            } else if name == farming::pointed::ID
                && floor
                    .property("vertical_direction")
                    .is_none_or(|d| *d == "up")
                && floor.property("thickness").is_none_or(|t| *t == "tip")
            {
                distance += 2.5;
            }
        }
        let blocks = (distance - 1.).ceil() as f32;
        let damage = (blocks * self.hurt).floor().min(self.hurt_max as f32);
        (damage > 0.).then_some((damage, blocks))
    }
}

#[test]
fn falling_block_uses_full_powder_support_until_the_long_fall_threshold() {
    assert_eq!(powder_collision(2.5).max, [1.; 3]);
    assert_eq!(powder_collision(2.50001).max, [1., f64::from(0.9_f32), 1.]);
}
