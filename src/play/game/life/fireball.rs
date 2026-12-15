//! SmallFireball.onHitEntity ignites first. A cancelled combust event does
//! not cancel damage. A blocked or rejected hit restores the previous timer.
use super::*;

impl Player {
    pub(super) fn receive_fireball(
        &mut self,
        session: &mut Session<'_>,
        hit: world::FireballHit,
    ) -> io::Result<()> {
        if hit.wither.is_some() {
            let (cause, damage) = if hit.owner > 0 {
                (
                    "wither_skull",
                    strikes::scaled_damage(session.difficulty.0, 8.),
                )
            } else {
                ("magic", 5.)
            };
            if damage <= 0.
                || !self.hurt_from(session, cause, damage, Some(Impact::Fireball(&hit)))?
            {
                return Ok(());
            }
            if self.dead() {
                session.world.heal_skull_owner(&hit)?;
                return Ok(());
            }
            let source =
                hit.shooter_mob
                    .as_ref()
                    .map_or(crate::play::EffectCause::Unknown, |mob| {
                        crate::play::EffectCause::Attack {
                            uuid: mob.uuid,
                            kind: mob.kind,
                            pose: mob.pose,
                            health: mob.health,
                        }
                    });
            if let Some(effect) = world::FireballHit::wither_effect(session.difficulty.0)
                && let Some(change) = self.allow_effect(
                    session,
                    crate::effects::Kind::Wither,
                    Some(effect),
                    Some(if hit.owner > 0 { hit.owner } else { hit.id }),
                    false,
                    source,
                )?
                && let Some(event) = change.apply(&mut self.life.effects)?
            {
                self.effect_events(session, vec![event])?;
            }
            return Ok(());
        }
        if hit.power.is_some() {
            if let Some(name) = hit
                .player_name
                .as_deref()
                .filter(|_| hit.owner != session.slot.id)
            {
                let teams = session.time.teams();
                let team = teams.by_member(name);
                if !players::allowed_by_team(
                    session.level_time.rules().pvp,
                    team.map(|t| t.friendly_fire),
                    team.is_some_and(|t| t.players.contains(&session.slot.name)),
                ) {
                    return Ok(());
                }
            }
            let damage = if hit.shooter_mob.is_some() {
                strikes::scaled_damage(session.difficulty.0, 6.)
            } else {
                6.
            };
            if damage > 0. {
                let cause = if hit.owner > 0 {
                    "fireball"
                } else {
                    "unattributed_fireball"
                };
                self.hurt_from(session, cause, damage, Some(Impact::Fireball(&hit)))?;
            }
            return Ok(());
        }
        let before = self.life.exposure.fire;
        let mut duration = 5.;
        if session.controls.is_some() {
            let reply = self.life_event(session, PlayerControl::FireballCombust(hit.clone()))?;
            if reply.cancelled {
                duration = 0.;
            } else if let Some(LifeChange::FireballCombust(seconds)) = reply.life {
                duration = seconds;
            }
        }
        if duration.is_finite() && duration > 0. {
            let ticks = self.ignite_ticks((duration * 20.).floor() as i32);
            self.life.exposure.fire = before.max(ticks);
        }
        let (cause, damage) = if hit.shooter_mob.is_some() {
            ("fireball", strikes::scaled_damage(session.difficulty.0, 5.))
        } else {
            ("unattributed_fireball", 5.)
        };
        if damage <= 0. || !self.hurt_from(session, cause, damage, Some(Impact::Fireball(&hit)))? {
            self.life.exposure.fire = before;
        }
        Ok(())
    }

    // LivingEntity.dealDefaultKnockback takes the vector from the incoming
    // projectile rather than the shooter's location.
    pub(super) fn projectile_knockback(
        &mut self,
        session: &mut Session<'_>,
        [dx, _, dz]: [f64; 3],
    ) -> io::Result<()> {
        let [x, y, z] = self.pose.pos;
        self.radial_impact(session, [x - dx, y, z - dz])
    }
}
