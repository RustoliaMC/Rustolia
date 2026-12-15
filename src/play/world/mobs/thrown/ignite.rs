//! CampfireBlock and AbstractCandleBlock.onProjectileHit. Keep ignition
//! separate from the fireball's subsequent adjacent flame placement.
use super::*;
use crate::chunk::Campfire;
use crate::play::world::farming::cake;
use crate::play::{FireAction, FireEvent, FireReply};

pub(super) fn can_light(shot: &Thrown, name: &str) -> bool {
    (matches!(shot.kind, ProjectileKind::Arrow(a) if a.fire > 0)
        || matches!(
            shot.kind,
            ProjectileKind::SmallFireball { .. } | ProjectileKind::LargeFireball { .. }
        ))
        && (Campfire::named(name) || name != cake::CAKE && cake::block(name))
}

impl Simulation {
    pub(super) fn light_projectile(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        shot: &Thrown,
        shooter: [u8; 16],
        contact: Contact,
    ) -> io::Result<Option<BlockState>> {
        let Contact::Block(pos @ [x, y, z], _) = contact else {
            return Ok(None);
        };
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(owner) = self.owner.upgrade() else {
            return Ok(None);
        };
        let Some(loaded) = chunks.get(&key).filter(|c| {
            c.editable
                && !c.copied
                && c.writing.strong_count() == 0
                && owner.owns(key)
                && owner.owns(shot.pose.chunk())
        }) else {
            return Ok(None);
        };
        let mut data = loaded.chunk.read().unwrap().clone();
        let Some(old) = data.block(x, y, z).cloned() else {
            return Ok(None);
        };
        let Some(state) = old.expanded_state(&self.registry) else {
            return Ok(None);
        };
        if !can_light(shot, &state.name().to_string_lossy())
            || !state.property("lit").is_some_and(|v| *v == "false")
            || state.property("waterlogged").is_some_and(|v| *v == "true")
        {
            return Ok(None);
        }
        // Only CampfireBlock tests projectile.mayInteract. In particular
        // PROJECTILES_CAN_BREAK_BLOCKS is irrelevant to both palette swaps.
        if Campfire::block(&old) {
            if data.campfire(pos, &self.registry).is_err() {
                return Ok(None);
            }
            if shot.owner != 0 {
                let allowed = if shot.mob_owned() {
                    self.clock.rules().mob_griefing
                } else {
                    self.gateway_world
                        .get()
                        .and_then(Weak::upgrade)
                        .is_some_and(|world| {
                            self.projectile_player_may_interact(&world, shot, shooter, pos)
                        })
                };
                if !allowed {
                    return Ok(None);
                }
            }
        }
        let new = state.with_property("lit", "true");
        let Some(before) = self.registry.block_id(&old) else {
            return Ok(None);
        };
        if self.registry.block_id(&new).is_none() {
            return Ok(None);
        }
        if let Some(handler) = &self.fire_events {
            let Some(impact) = self.projectile_snapshot(chunks, shot, shooter, contact) else {
                return Ok(None);
            };
            if !matches!(
                handler(FireEvent {
                    source: pos,
                    pos,
                    chunks: impact.chunks.clone(),
                    owner,
                    action: FireAction::Projectile(Box::new(impact)),
                }),
                FireReply::Allow
            ) {
                return Ok(None);
            }
        }
        Arc::make_mut(&mut data)
            .set_block(x, y, z, new.clone())
            .map_err(io::Error::other)?;
        let loaded = chunks.get_mut(&key).unwrap();
        loaded.replace(data);
        self.dirty.mark(key, loaded);
        loaded.publish(pos, &old, &new);
        if let Some(circuit) = self.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            power.notify(chunks, ground, pos, Some(before))?;
        }
        Ok(Some(old))
    }
}
