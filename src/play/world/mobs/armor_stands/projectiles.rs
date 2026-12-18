//! Stand contacts share the region's projectile sweep and checkpoint.
//! ArmorStand.hurtServer has its own direct-break path for arrow, trident,
//! fireball and wind charge damage; these don't use LivingEntity health.
use super::use_stand::{Actor, Change};
use super::*;

impl Simulation {
    pub(in crate::play::world::mobs) fn stand_targets(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        center: ChunkPos,
    ) -> Vec<(i32, CollisionBox)> {
        let all = self.stands.lock().unwrap();
        if all.is_empty() {
            return Vec::new();
        }
        grid(center)
            .filter_map(|key| all.get(&key))
            .flatten()
            .filter(|stand| {
                let key = stand.pose.chunk();
                !stand.appearance.marker()
                    && live.owns(key)
                    && chunks
                        .get(&key)
                        .is_some_and(|c| self.gameplay_editable(c) && c.writing.strong_count() == 0)
            })
            .map(|s| (s.id, s.body()))
            .collect()
    }

    /// None means that this id isn't a stand. An unsuccessful hit must
    /// still let AbstractArrow bounce or a thrown trident begin its return.
    pub(in crate::play::world::mobs) fn hit_stand(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        id: i32,
        cause: StandCause<'_>,
    ) -> io::Result<Option<bool>> {
        let (center, damage, player, mob, breaks) = match cause {
            StandCause::Arrow(hit) => (
                hit.pose.chunk(),
                hit.damage,
                (hit.player && hit.owner > 0).then_some(hit.owner),
                hit.shooter_mob.is_some(),
                true,
            ),
            StandCause::Fireball(hit) => (
                hit.pose.chunk(),
                if hit.wither.is_some() {
                    if hit.owner > 0 { 8. } else { 5. }
                } else if hit.power.is_some() {
                    6.
                } else {
                    5.
                },
                hit.player().then_some(hit.owner),
                hit.shooter_mob.is_some(),
                // UNATTRIBUTED_FIREBALL is not in ALWAYS_KILLS_ARMOR_STANDS.
                hit.owner > 0 && hit.wither.is_none(),
            ),
            StandCause::Wind(hit) => (
                hit.pose.chunk(),
                1.,
                (hit.owner > 0 && hit.shooter_mob.is_none()).then_some(hit.owner),
                hit.shooter_mob.is_some(),
                true,
            ),
            _ => return Ok(None),
        };
        let Some(stand) = self.stand(center, id) else {
            return Ok(None);
        };
        let key = stand.pose.chunk();
        if stand.appearance.marker()
            || mob && !self.clock.rules().mob_griefing
            || !live.owns(key)
            || chunks
                .get(&key)
                .is_none_or(|c| !self.gameplay_editable(c) || c.writing.strong_count() != 0)
        {
            return Ok(Some(false));
        }
        let mode = player.and_then(|id| self.players.state(id)).map(|p| p.mode);
        let creative = mode == Some(crate::properties::GameMode::Creative);
        if stand.invulnerable && !creative {
            return Ok(Some(false));
        }
        let actor = Actor::environment(cause);
        if !stand.event(chunks, self, &actor, Change::Damage(damage)) || !breaks {
            return Ok(Some(false));
        }
        if mode.is_some_and(|mode| !mode.may_build()) {
            return Ok(Some(false));
        }
        let mut items = Vec::new();
        if !creative {
            items.push(stand.stack()?);
            items.extend(stand.equipment_drops());
        }
        if !stand.silent {
            self.play_sound(
                "minecraft:entity.armor_stand.break",
                6,
                stand.pose.pos,
                1.,
                1.,
            );
        }
        let remove = stand.event(chunks, self, &actor, Change::Death(damage, &items));
        stand.breaking(self);
        if !remove {
            return Ok(Some(true));
        }
        let mut drops = Vec::new();
        if self.clock.rules().block_drops {
            for (slot, item) in items.into_iter().enumerate() {
                let mut pos = stand.pose.pos.map(|v| v.floor() as i32);
                if slot != 0 {
                    pos[1] += 1;
                }
                drops.extend(ground.prepare(chunks, ground::Source::Block(pos), vec![item])?);
            }
        }
        // tick_shots owns the rewards guard for the entire flight update.
        let mut all = self.stands.lock().unwrap();
        let Some(group) = all.get_mut(&key) else {
            return Ok(Some(false));
        };
        let Some(index) = group
            .iter()
            .position(|s| s.id == id && s.uuid == stand.uuid)
        else {
            return Ok(Some(false));
        };
        group.remove(index);
        if group.is_empty() {
            all.remove(&key);
        }
        drop(all);
        if !drops.is_empty() {
            ground.publish(drops);
        }
        Ok(Some(true))
    }
}
