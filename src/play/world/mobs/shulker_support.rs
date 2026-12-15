//! Shulker.canStayAt and teleportSomewhere. A missing owner snapshot defers
//! attachment repair rather than treating an unloaded neighbour as air.
use super::*;
use crate::random::RandomSource;
use crate::redstone::offset;
use crate::registry::BlockMetadata;

type Cell = [i32; 3];

fn key([x, _, z]: Cell) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

impl Simulation {
    fn shulker_cell(
        &self,
        chunks: &Chunks,
        pos @ [x, y, z]: Cell,
    ) -> Option<(&str, &BlockMetadata)> {
        let loaded = chunks.get(&key(pos))?;
        if !loaded.editable || loaded.copied {
            return None;
        }
        let chunk = loaded.chunk.read().unwrap();
        let id = self.registry.block_id(chunk.block(x, y, z)?)?;
        Some((
            &self.registry.block_state(id)?.name,
            self.registry.block_metadata(id)?,
        ))
    }

    fn can_stay(&self, mob: &Mob, chunks: &Chunks, pos: Cell, face: u8) -> Option<bool> {
        let face = usize::from(face);
        let (state, at) = self.shulker_cell(chunks, pos)?;
        if !at.is_air
            && !(state == "minecraft:moving_piston"
                && pos == mob.pose.pos.map(|v| v.floor() as i32))
        {
            return Some(false);
        }
        let range = self.dimension.build_range();
        let support = offset(pos, face);
        if !range.contains(&support[1]) {
            return Some(false);
        }
        let (_, below) = self.shulker_cell(chunks, support)?;
        if below.dynamic_shape {
            return None;
        }
        if !below.full_collision_face(face ^ 1) {
            return Some(false);
        }

        let mut feet = pos.map(f64::from);
        feet[0] += 0.5;
        feet[2] += 0.5;
        let extension = crate::redstone::DIRECTIONS[face ^ 1]
            .map(|d| f64::from(d) * f64::from(mob.body_scale()));
        let mut body = mob.base_body(feet).swept(extension);
        body.min = body.min.map(|v| v + 1e-6);
        body.max = body.max.map(|v| v - 1e-6);
        // BlockCollisions includes shapes from outside the swept volume
        // when they can protrude into it (for example a fence below the lid).
        let lo = body.min.map(|v| v.floor() as i32);
        let hi = body.max.map(|v| v.floor() as i32);
        for z in lo[2] - 1..=hi[2] + 1 {
            for x in lo[0] - 1..=hi[0] + 1 {
                for y in lo[1] - 1..=hi[1] + 1 {
                    let p = [x, y, z];
                    let edges = (0..3).filter(|&i| p[i] < lo[i] || p[i] > hi[i]).count();
                    if edges > 1 || !range.contains(&y) {
                        continue;
                    }
                    let (_, meta) = self.shulker_cell(chunks, p)?;
                    if edges == 1 && !meta.large_collision {
                        continue;
                    }
                    if meta.dynamic_shape {
                        return None;
                    }
                    if meta
                        .collision
                        .iter()
                        .any(|b| b.translated(p.map(f64::from)).intersects(&body))
                    {
                        return Some(false);
                    }
                }
            }
        }
        // Shulkers and boats are hard entity collisions. Ordinary players
        // and other pushable living entities do not obstruct opening.
        {
            let state = self.state.lock().unwrap();
            if grid(key(pos))
                .filter_map(|p| state.by_chunk.get(&p))
                .any(|group| {
                    group.iter().any(|other| {
                        other.kind == Kind::Shulker
                            && other.id != mob.id
                            && other.health > 0.
                            && other.body(other.pose.pos).intersects_entity(&body)
                    })
                })
            {
                return Some(false);
            }
        }
        let boats = self.boats.lock().unwrap();
        Some(!grid(key(pos)).filter_map(|p| boats.get(&p)).any(|group| {
            group
                .iter()
                .any(|boat| boat.body().intersects_entity(&body))
        }))
    }

    pub(super) fn can_peek(&self, mob: &Mob, chunks: &Chunks) -> bool {
        self.can_stay(
            mob,
            chunks,
            mob.pose.pos.map(|v| v.floor() as i32),
            mob.brain.shulker_face,
        ) == Some(true)
    }

    fn attach(&self, mob: &Mob, chunks: &Chunks, pos: Cell) -> Option<Option<u8>> {
        for face in 0..6 {
            if self.can_stay(mob, chunks, pos, face)? {
                return Some(Some(face));
            }
        }
        Some(None)
    }

    pub(super) fn shulker_attachment(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        if std::mem::take(&mut mob.brain.shulker_teleport) {
            self.teleport_shulker(mob, chunks, live);
        }
        let pos = mob.pose.pos.map(|v| v.floor() as i32);
        if self.can_stay(mob, chunks, pos, mob.brain.shulker_face) == Some(false) {
            match self.attach(mob, chunks, pos) {
                Some(Some(face)) => mob.brain.shulker_face = face,
                Some(None) => {
                    self.teleport_shulker(mob, chunks, live);
                }
                None => {}
            }
        }
        Ok(())
    }

    pub(super) fn teleport_shulker(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        live: &TickWorld,
    ) -> bool {
        if mob.health <= 0. {
            return false;
        }
        let old = mob.pose.pos.map(|v| v.floor() as i32);
        let border = self.border.at(self.clock.game_time());
        let half = border.size * 0.5;
        let range = self.dimension.build_range();
        let eligible = |p: Cell| {
            let [x, y, z] = p;
            y > range.start
                && y < range.end
                && (border.center_x - half..border.center_x + half).contains(&f64::from(x))
                && (border.center_z - half..border.center_z + half).contains(&f64::from(z))
                && live.owns(key(p))
                && self
                    .shulker_cell(chunks, p)
                    .is_some_and(|(_, meta)| meta.is_air)
        };
        let mut random = mob.brain.rng();
        for _ in 0..5 {
            let mut target = old.map(|v| v + random.next_int_inclusive(-8, 8));
            mob.brain.random = random.state().seed;
            if !eligible(target) {
                continue;
            }
            let Some(Some(face)) = self.attach(mob, chunks, target) else {
                continue;
            };
            // SHULKER_DOES_NOT_TELEPORT_TO is checked after selecting the
            // first valid face. Bedrock still permits ordinary attachment.
            if self
                .shulker_cell(chunks, offset(target, face.into()))
                .is_none_or(|(name, _)| name == "minecraft:bedrock")
            {
                continue;
            }
            if let Some(listener) = &self.entity_teleport_events {
                let Some(owner) = self.owner.upgrade() else {
                    return false;
                };
                let snapshots = grid(key(old))
                    .filter_map(|p| {
                        let loaded = chunks.get(&p)?;
                        (loaded.editable && live.owns(p))
                            .then(|| (p, loaded.chunk.read().unwrap().clone()))
                    })
                    .collect();
                let Some(to) = listener(crate::play::EntityTeleportEvent {
                    id: mob.id,
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                    to: target.map(f64::from),
                    chunks: snapshots,
                    owner,
                }) else {
                    return false;
                };
                if !to.iter().all(|v| v.is_finite()) {
                    return false;
                }
                let dest = to.map(|v| v.floor() as i32);
                if dest != target {
                    if (0..3).any(|i| dest[i].abs_diff(old[i]) > 127)
                        || !eligible(dest)
                        || self.can_stay(mob, chunks, dest, face) != Some(true)
                    {
                        return false;
                    }
                    target = dest;
                }
            }
            self.mob_event(mob, "minecraft:teleport");
            self.play_sound("minecraft:entity.shulker.teleport", 5, mob.pose.pos, 1., 1.);
            let [x, y, z] = target.map(f64::from);
            mob.pose.pos = [x + 0.5, y, z + 0.5];
            mob.pose.motion = [0.; 3];
            mob.brain.shulker_face = face;
            mob.brain.peek = 0;
            mob.brain.prey = None;
            mob.brain.attack_delay = 0;
            mob.brain.unseen_ticks = 0;
            if let Some(loaded) = chunks.get(&key(old)) {
                let data =
                    (0..3).fold(0, |n, i| (n << 8) | ((target[i] - old[i] + 8) as u32 & 255));
                loaded.effects.level_event_data(old, 2016, data);
            }
            return true;
        }
        false
    }
}
