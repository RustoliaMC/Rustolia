//! ShulkerBullet.onHitEntity adds the effect only when hurtServer succeeds.
//! The flight owner has already resolved the line of contact.
use super::*;

impl Player {
    pub(super) fn tick_ranged_contacts(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        for hit in session.slot.effects.ranged_hits()? {
            if self.waiting || !self.client_load.ready() || !self.vulnerable() || self.dead() {
                continue;
            }
            let hit = match hit {
                roster::RangedHit::Reeled(_, owner) => {
                    self.reeled(session, owner)?;
                    continue;
                }
                roster::RangedHit::Bullet(hit) => hit,
                roster::RangedHit::Arrow(hit, reply) => {
                    self.receive_arrow(session, hit, reply)?;
                    continue;
                }
                roster::RangedHit::Lightning(bolt) => {
                    self.receive_lightning(session, bolt)?;
                    continue;
                }
                roster::RangedHit::Fireball(hit) => {
                    self.receive_fireball(session, hit)?;
                    continue;
                }
            };
            let damage = if hit.owner.is_some() {
                scaled_damage(session.difficulty.0, 4.)
            } else {
                4.
            };
            if damage <= 0.
                || !self.hurt_from(
                    session,
                    "mob_projectile",
                    damage,
                    Some(Impact::Bullet(&hit)),
                )?
            {
                continue;
            }
            if !self.dead() {
                let (source, cause) = match hit.owner {
                    Some((id, uuid, pose, health)) => (
                        id,
                        crate::play::EffectCause::Attack {
                            uuid,
                            kind: "minecraft:shulker",
                            pose,
                            health,
                        },
                    ),
                    None => (hit.id, crate::play::EffectCause::Unknown),
                };
                if let Some(change) = self.allow_effect(
                    session,
                    crate::effects::Kind::Levitation,
                    Some(world::BulletHit::levitation()),
                    Some(source),
                    false,
                    cause,
                )? && let Some(event) = change.apply(&mut self.life.effects)?
                {
                    self.effect_events(session, vec![event])?;
                }
            }
            session.world.bullet_struck_player(hit.pose.pos);
        }
        Ok(())
    }
}
