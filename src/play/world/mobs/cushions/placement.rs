//! CushionItem clips cauldrons, hoppers and composters to their actual
//! collision shapes. The support test uses the bounds of the outline.
use super::*;
use crate::targeting::Targeting;

const SLICE: f64 = 1. / 64.;

fn covered(boxes: &[CollisionBox], slice: CollisionBox) -> bool {
    // Shapes.join(ONLY_FIRST) leaves some volume exactly when at least one
    // cell delineated by all collider planes is exposed. Walk x and y edges
    // and merge z intervals, stopping at the first uncovered strip.
    let mut x = slice.min[0];
    while x < slice.max[0] {
        let mut y = slice.min[1];
        let mut next_x = slice.max[0];
        for b in boxes {
            for edge in [b.min[0], b.max[0]] {
                if edge > x {
                    next_x = next_x.min(edge)
                }
            }
        }
        while y < slice.max[1] {
            let mut next_y = slice.max[1];
            let strip = boxes.iter().filter(|b| b.min[0] <= x && b.max[0] >= next_x);
            for b in strip.clone() {
                for edge in [b.min[1], b.max[1]] {
                    if edge > y {
                        next_y = next_y.min(edge)
                    }
                }
            }
            let mut z = slice.min[2];
            while z < slice.max[2] {
                let far = strip
                    .clone()
                    .filter(|b| b.min[1] <= y && b.max[1] >= next_y && b.min[2] <= z)
                    .map(|b| b.max[2])
                    .fold(z, f64::max);
                if far <= z {
                    return false;
                }
                z = far;
            }
            y = next_y;
        }
        x = next_x;
    }
    true
}

impl CushionPlacement {
    fn position(&self, sim: &Simulation, snapshot: &ChunkData) -> Option<[f64; 3]> {
        let [x, y, z] = self.clicked;
        let state = snapshot.block(x, y, z)?;
        let mut face = self.face;
        let mut point =
            std::array::from_fn::<_, 3, _>(|i| f64::from(self.clicked[i]) + self.hit[i]);
        if !self.yaw.is_finite()
            || self
                .hit
                .iter()
                .any(|v| !v.is_finite() || !(-0.501..=1.501).contains(v))
        {
            return None;
        }
        if matches!(
            state.name().to_string_lossy().as_str(),
            "minecraft:cauldron"
                | "minecraft:lava_cauldron"
                | "minecraft:water_cauldron"
                | "minecraft:powder_snow_cauldron"
                | "minecraft:hopper"
                | "minecraft:composter"
        ) {
            let ray = std::array::from_fn::<_, 3, _>(|i| point[i] - self.eye[i]);
            let length = ray.iter().map(|v| v * v).sum::<f64>().sqrt();
            let id = sim.registry.block_id(state)?;
            if length > 1e-7
                && let Some(hit) = Targeting::collision_ray(
                    self.eye,
                    std::array::from_fn(|i| point[i] + ray[i] * (0.001 / length)),
                    self.clicked,
                    id,
                    &sim.registry.block_metadata(id)?.collision,
                )
            {
                face = hit.face as u8;
                point = hit.location;
            }
        }
        (face == 1).then_some([f64::from(x) + 0.5, point[1], f64::from(z) + 0.5])
    }
}

impl Cushion {
    /// None means the required snapshot is unavailable. Zero denotes a
    /// supported cushion. Other values are the corresponding break causes.
    fn inspect(&self, sim: &Simulation, snapshot: &ChunkData, placing: bool) -> Option<u8> {
        let [x, y, z] = self.at();
        let bounds = self.body();
        let mut anchor = bounds;
        anchor.min[1] -= SLICE;
        anchor.max[1] = bounds.min[1];
        let mut slice = bounds;
        slice.max[1] = slice.min[1] + SLICE;
        let mut boxes = Vec::new();
        let mut supported = false;
        let mut suffocating = true;
        let mut fire = false;
        let min = (anchor.min[1] - 0.125).floor() as i32;
        let max = bounds.max[1].next_down().floor() as i32;
        for by in min..=max {
            if !sim.dimension.build_range().contains(&by) {
                if by >= y {
                    suffocating = false
                }
                continue;
            }
            let state = snapshot.block(x, by, z)?;
            let id = sim.registry.block_id(state)?;
            let meta = sim.registry.block_metadata(id)?;
            let pos = [x, by, z];
            if by >= y {
                suffocating &= meta.suffocating;
                fire |= *state.name() == "minecraft:fire"
                    || *state.name() == "minecraft:soul_fire"
                    || (!placing && by == y && *state.name() == "minecraft:lava");
            }
            if by <= y {
                supported |= match &sim.targeting {
                    Some(targeting) => targeting
                        .outline_bounds(pos, id)
                        .is_some_and(|b| b.intersects(&anchor)),
                    None => meta
                        .collision
                        .iter()
                        .any(|b| b.translated(pos.map(f64::from)).intersects(&anchor)),
                };
            }
            if placing {
                boxes.extend(
                    meta.collision
                        .iter()
                        .map(|b| b.translated(pos.map(f64::from)))
                        .filter(|b| b.intersects(&slice)),
                );
            }
        }
        if !placing && fire {
            return Some(6);
        }
        if !supported || suffocating || (placing && covered(&boxes, slice)) {
            return Some(if sim.registry.is_air(snapshot.block(x, y, z)?) {
                4
            } else {
                5
            });
        }
        Some(if fire { 6 } else { 0 })
    }

    fn overlap(&self, seat: &Self) -> bool {
        self.body().intersects(&seat.body())
    }
}

impl World {
    pub(in crate::play) fn place_cushion(
        &self,
        view: &View,
        actor: &roster::Slot,
        placement: CushionPlacement,
    ) -> io::Result<bool> {
        if (self.copied() && !self.in_place_java()) || Cushion::color(&placement.stack.id).is_none()
        {
            return Ok(false);
        }
        let simulation = self.mobs.clone();
        let Some(sim) = simulation.get() else {
            return Ok(false);
        };
        crate::menu::metadata(&sim.registry, &placement.stack)?;
        let border = self.border_at(sim.clock.game_time());
        let [x, _, z] = placement.clicked;
        let center = view.center;
        let at = ChunkPos::new(x >> 4, z >> 4);
        if !visible(center, at)
            || (f64::from(x) + 0.5 - border.center_x).abs() >= border.size * 0.5
            || (f64::from(z) + 0.5 - border.center_z).abs() >= border.size * 0.5
        {
            return Ok(false);
        }
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        let owner = self.live.clone();
        let protect = self.spawn_protection.clone();
        let (actor_id, profile) = (actor.id, actor.profile_id);
        self.ground_call(view, Some(actor), move |ground, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(false);
            };
            let Some(loaded) = chunks.get(&at).filter(|c| {
                owner.owns(at) && sim.gameplay_editable(c) && c.writing.strong_count() == 0
            }) else {
                return claim.respond(false);
            };
            let snapshot = loaded.chunk.read().unwrap().clone();
            let Some(pos) = placement.position(sim, &snapshot) else {
                return claim.respond(false);
            };
            let yaw = ((f64::from(placement.yaw) / 90. + 0.5).floor() as i32 & 3) * 90;
            let mut stack = Item::new(&placement.stack.id, 1)?;
            stack.set_custom_name(placement.stack.custom_name().as_deref())?;
            let id = sim.allocate()?;
            let c = Cushion {
                id,
                uuid,
                stack,
                pose: EntityPose {
                    pos,
                    rotation: [yaw as f32, 0.],
                    ..Default::default()
                },
                rider: Weak::new(),
                checks: None,
            };
            let Some(status @ (0 | 6)) = c.inspect(sim, &snapshot, true) else {
                return claim.respond(false);
            };
            if !sim.dimension.build_range().contains(&c.at()[1])
                || protect.is_some_and(|p| {
                    p.applies(placement.clicked, profile) || p.applies(c.at(), profile)
                })
                || sim
                    .players
                    .block_user(actor_id, Some(center), placement.clicked, 1.)
                    .is_none()
                || sim
                    .cushions
                    .lock()
                    .unwrap()
                    .values()
                    .any(|old| c.overlap(old))
                || !c.event(sim, chunks, 0, actor_id, true, Some(&placement))
            {
                return claim.respond(false);
            }
            claim.commit(|| {
                let _commit = sim.rewards.read().unwrap();
                sim.cushions.lock().unwrap().insert(c.id, c.clone());
                Ok(true)
            })?;
            if status == 6 && c.event(sim, chunks, 6, -1, true, None) {
                let drops = c.drops(sim, chunks, ground, false)?;
                if c.remove(sim, ground, drops) {
                    c.removed(sim, chunks, 6, -1)
                }
            }
            sim.play_sound("minecraft:entity.cushion.place", 4, pos, 0.75, 0.8);
            c.vibrate(sim, chunks, "minecraft:entity_place", Some(actor_id));
            Ok(())
        })
    }
}

impl Simulation {
    pub(in crate::play::world) fn tick_cushions(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        if self.cushions.lock().unwrap().is_empty() {
            return Ok(());
        }
        let active = decorations::active_chunks(self, chunks, live);
        let candidates = self
            .cushions
            .lock()
            .unwrap()
            .values_mut()
            .filter_map(|c| {
                if !active.contains(&c.pose.chunk()) {
                    return None;
                }
                if !self.hanging_check(c.id, &mut c.checks) {
                    return None;
                }
                Some(c.clone())
            })
            .collect::<Vec<_>>();
        for c in candidates {
            let snapshot = chunks[&c.pose.chunk()].chunk.read().unwrap().clone();
            let Some(cause @ (4..=6)) = c.inspect(self, &snapshot, false) else {
                continue;
            };
            if c.event(self, chunks, cause, -1, true, None) {
                let drops = c.drops(self, chunks, ground, false)?;
                if c.remove(self, ground, drops) {
                    c.removed(self, chunks, cause, -1)
                }
            }
        }
        Ok(())
    }
}
