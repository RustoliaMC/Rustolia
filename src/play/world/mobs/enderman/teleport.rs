//! LivingEntity.randomTeleport in the Enderman's owning region. Canvas
//! deliberately does not allow a plugin to redirect this teleport.
use super::*;
use crate::registry::{BlockMetadata, CollisionBox};

fn forbidden(name: &str) -> bool {
    matches!(
        name,
        "minecraft:fire"
            | "minecraft:soul_fire"
            | "minecraft:lava_cauldron"
            | "minecraft:campfire"
            | "minecraft:soul_campfire"
            | "minecraft:cactus"
            | "minecraft:magma_block"
            | "minecraft:sweet_berry_bush"
            | "minecraft:wither_rose"
            | "minecraft:pointed_dripstone"
            | "minecraft:powder_snow"
            | "minecraft:bedrock"
    )
}

impl Simulation {
    /// Reuse the no-load collision check including boats and closed shulkers.
    /// Wolves require a walkable floor at the sampled height, not a search
    /// down the column, and cannot land on leaves.
    pub(in crate::play::world::mobs) fn wolf_landing(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        block: &ReadBlock<'_>,
        mob: &Mob,
        to: [f64; 3],
    ) -> bool {
        if !game::allowed(to) {
            return false;
        }
        let [x, y, z] = to.map(|n| n.floor() as i32);
        let center = ChunkPos::new(x >> 4, z >> 4);
        if live
            .chunk_state(center)
            .is_none_or(|s| s.status != FullChunkStatus::EntityTicking)
        {
            return false;
        }
        let border = self.border.at(self.clock.game_time());
        if (to[0] - border.center_x)
            .abs()
            .max((to[2] - border.center_z).abs())
            >= border.size * 0.5
        {
            return false;
        }
        let view = Look {
            sim: self,
            chunks,
            live,
            block,
        };
        let Some((name, meta)) = view.state([x, y - 1, z]) else {
            return false;
        };
        meta.sturdy_faces & 2 != 0
            && !meta.has_fluid
            && (mob.kind == Kind::Parrot || !name.ends_with("_leaves"))
            && !matches!(
                name,
                "minecraft:magma_block"
                    | "minecraft:cactus"
                    | "minecraft:campfire"
                    | "minecraft:soul_campfire"
            )
            && view.clear(mob.body(to), center).is_some()
    }
}

impl Look<'_> {
    pub(super) fn escape_allowed(&self, mob: &Mob, reason: &'static str) -> bool {
        let Some(handler) = &self.sim.enderman_escape_events else {
            return true;
        };
        let (Some(owner), Some(loaded)) =
            (self.sim.owner.upgrade(), self.chunks.get(&mob.pose.chunk()))
        else {
            return false;
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        handler(crate::play::EndermanEscapeEvent {
            id: mob.id,
            uuid: mob.uuid,
            pose: mob.pose,
            health: mob.health,
            reason,
            chunk,
            owner,
        })
    }

    fn state(&self, [x, y, z]: [i32; 3]) -> Option<(&str, &BlockMetadata)> {
        let id = (self.block)(x, y, z)?;
        Some((
            &self.sim.registry.block_state(id)?.name,
            self.sim.registry.block_metadata(id)?,
        ))
    }

    fn clear(&self, body: CollisionBox, center: ChunkPos) -> Option<()> {
        let min = body.min.map(|v| v.floor() as i32);
        let max = body.max.map(|v| v.ceil() as i32);
        let range = self.sim.dimension.build_range();
        // Include protruding collision shapes, but test the invalid block
        // tag and contained fluids only in the actual destination body.
        for x in min[0] - 1..=max[0] {
            for z in min[2] - 1..=max[2] {
                let pos = ChunkPos::new(x >> 4, z >> 4);
                let loaded = self.chunks.get(&pos)?;
                if loaded.copied || !loaded.editable || !self.live.owns(pos) {
                    return None;
                }
                for y in (min[1] - 1).max(range.start)..=(max[1].min(range.end - 1)) {
                    let at = [x, y, z];
                    let (name, meta) = self.state(at)?;
                    if meta.is_air {
                        continue;
                    }
                    if meta.dynamic_shape
                        || meta
                            .collision
                            .iter()
                            .any(|b| b.translated(at.map(f64::from)).intersects(&body))
                    {
                        return None;
                    }
                    if (0..3).all(|i| (min[i]..max[i]).contains(&at[i]))
                        && (meta.has_fluid || forbidden(name))
                    {
                        return None;
                    }
                }
            }
        }
        {
            let state = self.sim.state.lock().unwrap();
            if grid(center)
                .filter_map(|key| state.by_chunk.get(&key))
                .any(|group| {
                    group.iter().any(|other| {
                        other.kind == Kind::Shulker
                            && other.health > 0.
                            && other.body(other.pose.pos).intersects_entity(&body)
                    })
                })
            {
                return None;
            }
        }
        let boats = self.sim.boats.lock().unwrap();
        if grid(center).filter_map(|key| boats.get(&key)).any(|group| {
            group
                .iter()
                .any(|boat| boat.body().intersects_entity(&body))
        }) {
            return None;
        }
        Some(())
    }

    fn landing(&self, mob: &Mob, [mut x, mut y, mut z]: [f64; 3]) -> Option<[f64; 3]> {
        let border = self.sim.border.at(self.sim.clock.game_time());
        let half = border.size * 0.5;
        let clamp = |v: f64, center: f64| {
            v.max((center - half).max(-29999984.))
                .min((center + half).min(29999984.) - f64::from(1e-5f32))
        };
        x = clamp(x, border.center_x);
        z = clamp(z, border.center_z);
        let bx = x.floor() as i32;
        let bz = z.floor() as i32;
        let center = ChunkPos::new(bx >> 4, bz >> 4);
        if !self.live.owns(center) || self.chunks.get(&center)?.copied {
            return None;
        }
        let range = self.sim.dimension.build_range();
        // Walk down from the cell below the candidate. Keep the original
        // fractional Y, even when the search started above build height.
        while y.floor() > f64::from(range.start) {
            let by = y.floor() as i32 - 1;
            if by < range.end {
                let (name, meta) = self.state([bx, by, bz])?;
                if meta.blocks_motion {
                    if forbidden(name)
                        || (meta.has_fluid
                            && matches!(
                                self.sim
                                    .registry
                                    .fluid_state(meta.fluid_state)?
                                    .name
                                    .as_str(),
                                "minecraft:water" | "minecraft:flowing_water"
                            ))
                    {
                        return None;
                    }
                    let dest = [x, y, z];
                    self.clear(mob.body(dest), center)?;
                    return Some(dest);
                }
            }
            y -= 1.;
        }
        None
    }

    pub(super) fn teleport(&self, mob: &mut Mob, toward: Option<Target>) -> bool {
        let origin @ [x, y, z] = mob.pose.pos;
        let mut rng = mob.brain.rng();
        let candidate = if let Some(p) = toward {
            let dir = [
                x - p.pos[0],
                y + mob.dimensions()[1] * 0.5 - p.eye,
                z - p.pos[2],
            ];
            let n = distance_sq(dir, [0.; 3]).sqrt();
            let [dx, dy, dz] = if n < 1e-5 {
                [0.; 3]
            } else {
                dir.map(|v| v / n)
            };
            [
                x + (rng.next_double() - 0.5) * 8. - dx * 16.,
                y + f64::from(rng.next_bounded(16) - 8) - dy * 16.,
                z + (rng.next_double() - 0.5) * 8. - dz * 16.,
            ]
        } else {
            [
                x + (rng.next_double() - 0.5) * 64.,
                y + f64::from(rng.next_bounded(64) - 32),
                z + (rng.next_double() - 0.5) * 64.,
            ]
        };
        mob.brain.random = rng.state().seed;
        let Some(dest) = self.landing(mob, candidate) else {
            return false;
        };
        if let Some(loaded) = self.chunks.get(&mob.pose.chunk()) {
            let old = origin.map(|v| v.floor() as i32);
            let new = dest.map(|v| v.floor() as i32);
            let data = (0..3).fold(0, |n, i| {
                (n << 8) | ((new[i] - old[i]).clamp(-127, 127) + 127) as u32
            });
            loaded.effects.level_event_data(old, 2018, data);
        }
        self.sim.mob_event(mob, "minecraft:teleport");
        mob.pose.pos = dest;
        mob.brain.path.clear();
        mob.brain.target = None;
        mob.brain.enderman.teleports = mob.brain.enderman.teleports.wrapping_add(1);
        for pos in [origin, dest] {
            self.sim
                .play_sound("minecraft:entity.enderman.teleport", 5, pos, 1., 1.);
        }
        true
    }
}
