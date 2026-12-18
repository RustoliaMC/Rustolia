//! SpawnUtil.ON_TOP_OF_COLLIDER_NO_LEAVES. Select only the first
//! suitable floor in each column. The pre-event sees the heart position.
use super::*;

impl Simulation {
    pub(super) fn spawn_protector(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        origin @ [cx, cy, cz]: Pos,
        players: &[Target],
    ) -> io::Result<Option<Mob>> {
        let rules = self.clock.rules();
        if !rules.spawn_mobs
            || !rules.spawn_monsters
            || self.difficulty() == Difficulty::Peaceful
            || !players
                .iter()
                .any(|p| distance2(p.pos, origin.map(f64::from)) < 32. * 32.)
        {
            return Ok(None);
        }
        let border = self.border.at(self.clock.game_time());
        let half = border.size * 0.5;
        for _ in 0..5 {
            let (x, z) = farming::precipitation::with_level_random(|r| {
                Ok((cx + r.next_bounded(33) - 16, cz + r.next_bounded(33) - 16))
            })?;
            let key = cell([x, cy, z]);
            if f64::from(x + 1) <= border.center_x - half
                || f64::from(x) >= border.center_x + half
                || f64::from(z + 1) <= border.center_z - half
                || f64::from(z) >= border.center_z + half
                || !live.owns(key)
            {
                continue;
            }
            let Some(loaded) = chunks.get(&key).filter(|l| writable(self, l)) else {
                continue;
            };
            let data = loaded.chunk.read().unwrap().clone();
            let Some(y) = (cy - 8..=cy + 8).rev().find(|&y| {
                data.block(x, y, z)
                    .and_then(|s| self.registry.chunk_metadata(s))
                    .is_some_and(|m| m.collision.is_empty())
                    && data.block(x, y - 1, z).is_some_and(|s| {
                        !s.name().to_string_lossy().ends_with("_leaves")
                            && self
                                .registry
                                .chunk_metadata(s)
                                .is_some_and(|m| m.full_collision_face(1))
                    })
            }) else {
                continue;
            };
            let point = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
            if !game::allowed(point) {
                continue;
            }
            // The 0.9-wide body lies wholly in this column, including at
            // chunk edges. Fluids prevent spawn only after the pre-event.
            let body = Kind::Creaking.body(point);
            let mut liquid = false;
            if !(y..body.max[1].ceil() as i32).all(|yy| {
                if !self.dimension.build_range().contains(&yy) {
                    return true;
                }
                let Some(meta) = data
                    .block(x, yy, z)
                    .and_then(|s| self.registry.chunk_metadata(s))
                else {
                    return false;
                };
                liquid |= meta.has_fluid;
                meta.collision.iter().all(|shape| {
                    [x, yy, z].into_iter().enumerate().any(|(a, v)| {
                        shape.min[a] + f64::from(v) >= body.max[a]
                            || shape.max[a] + f64::from(v) <= body.min[a]
                    })
                })
            }) {
                continue;
            }
            if let Some(handler) = &self.village_defense_events {
                let Some(owner) = self.owner.upgrade() else {
                    return Ok(None);
                };
                let chunk = chunks[&cell(origin)].chunk.read().unwrap().clone();
                if handler(events::VillageDefenseEvent {
                    pos: origin,
                    creaking: true,
                    warden: false,
                    chunk,
                    owner,
                }) != Some(true)
                {
                    return Ok(None);
                }
            }
            if liquid || self.blocks_building(key, body) {
                continue;
            }
            let mut mob = self.spawn(Kind::Creaking, point, false)?;
            let yaw = farming::precipitation::with_level_random(|r| Ok(r.next_float() * 360.))?;
            mob.pose.rotation[0] = if yaw >= 180. { yaw - 360. } else { yaw };
            mob.brain.head_yaw = mob.pose.rotation[0];
            mob.brain.last_head_yaw = mob.pose.rotation[0];
            mob.brain.body_yaw = mob.pose.rotation[0];
            if !self.approve_creature(&mob, events::CreatureSpawnReason::Default, || data) {
                return Ok(None);
            }
            self.play_ambient(&mut mob);
            mob.creaking_home = Some(origin);
            // Publish the first pose with the correct freeze flag, before
            // the protector has had its first entity tick.
            let eyes = mob.eyes();
            mob.brain.creaking.frozen = players.iter().any(|p| {
                let Some((_, rotation, pumpkin)) = self.players.enderman_view(p.id) else {
                    return false;
                };
                let from = [p.pos[0], p.eye, p.pos[2]];
                let invisible = self
                    .players
                    .state(p.id)
                    .is_some_and(|s| s.flags & 0x20 != 0);
                Mob::is_looked_at(
                    p.vulnerable,
                    invisible,
                    pumpkin,
                    from,
                    crate::targeting::view_vector(rotation),
                    eyes,
                    || {
                        crate::targeting::clear_path(&self.registry, from, eyes, |q @ [x, y, z]| {
                            let key = cell(q);
                            if !live.owns(key) {
                                return None;
                            }
                            let snapshot = chunks.get(&key)?.chunk.read().unwrap();
                            self.registry.block_id(snapshot.block(x, y, z)?)
                        }) == Some(true)
                    },
                )
            });
            mob.brain.creaking.poof = true;
            return Ok(Some(mob));
        }
        Ok(None)
    }
}
