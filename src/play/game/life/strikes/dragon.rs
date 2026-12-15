//! A dragon tick can touch both wings and both jaws. Accumulate push and
//! knockback in order and submit the resulting velocity to the tracker once.
use super::*;
use std::cell::Cell;

pub(in crate::play::game::life) struct DragonHit {
    pub source: i32,
    pub origin: [f64; 3],
    velocity: Cell<[f64; 3]>,
}

impl DragonHit {
    fn knockback(&self, player: &mut Player, power: f64) -> [f64; 2] {
        let [x, _, z] = player.pose.pos;
        let direction = [self.origin[0] - x, self.origin[2] - z];
        let toward = if power < 0. {
            direction.map(|v| -v)
        } else {
            direction
        };
        let scale = 1. - f64::from(player.life.armor.knockback_resistance);
        self.velocity.set(radial(
            &mut player.random,
            self.velocity.get(),
            toward,
            player.pose.grounded,
            power.abs() * scale,
        ));
        direction
    }
}

impl Player {
    pub(super) fn tick_dragon_contacts(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        for contact in session.slot.effects.dragon_contacts()? {
            if self.waiting || !self.client_load.ready() || !self.vulnerable() {
                continue;
            }
            let teams = session.time.teams();
            let damage_allowed = teams.by_member(&session.slot.name).is_none_or(|team| {
                team.friendly_fire
                    || !team
                        .players
                        .contains(&crate::play::operators::format_uuid(contact.uuid))
            });
            let prior = self.flight_motion();
            let hit = DragonHit {
                source: contact.source,
                origin: contact.origin,
                velocity: Cell::new(prior),
            };
            let mut sync_velocity = false;
            for index in 0..contact.wings + contact.bites {
                if self.dead() {
                    break;
                }
                let wing = index < contact.wings;
                if wing {
                    // push() is independent of the damage permission,
                    // the phase, and the victim's damage immunity.
                    let old = hit.velocity.get();
                    hit.velocity
                        .set(std::array::from_fn(|i| old[i] + contact.push[i]));
                    if contact.sitting || self.life.age.wrapping_sub(self.life.last_mob_hurt) <= 2 {
                        continue;
                    }
                }
                let damage = scaled_damage(session.difficulty.0, if wing { 5. } else { 10. });
                if damage_allowed && damage > 0. {
                    sync_velocity |= matches!(
                        self.damage_result(
                            session,
                            "mob_attack",
                            damage,
                            Some(Impact::Dragon(&hit))
                        )?,
                        DamageResult::Hurt { fresh: true }
                    );
                }
            }
            // Only markHurt forces a packet to the client itself. Standalone
            // pushes set needsSync and obey the tracker velocity filter.
            if sync_velocity || hit.velocity.get() != prior {
                self.set_flight_motion(hit.velocity.get());
                session.tracked_motion(hit.velocity.get(), sync_velocity)?;
            }
        }
        Ok(())
    }

    pub(in crate::play::game::life) fn blocked_contact(
        &mut self,
        session: &mut Session<'_>,
        contact: Option<Impact<'_>>,
        origin: [f64; 3],
        fresh: bool,
    ) -> io::Result<()> {
        if let Some(Impact::Mob(hit, _)) = contact
            && hit.kind == crate::mobs::Kind::Ravager
        {
            let push = session
                .world
                .block_ravager(&session.view, hit, self.pose.pos)?;
            let mut motion = push.map_or_else(
                || self.flight_motion(),
                |delta| {
                    let prior = self.flight_motion();
                    std::array::from_fn(|i| prior[i] + delta[i])
                },
            );
            if fresh {
                let direction = [origin[0] - self.pose.pos[0], origin[2] - self.pose.pos[2]];
                motion = radial(
                    &mut self.random,
                    motion,
                    direction,
                    self.pose.grounded,
                    f64::from(0.4f32) * (1. - f64::from(self.life.armor.knockback_resistance)),
                );
            }
            if fresh || push.is_some() {
                self.set_flight_motion(motion);
                session.tracked_motion(motion, push.is_some())?;
            }
            return Ok(());
        }
        let Some(Impact::Dragon(hit)) = contact else {
            return self.blocked_impact(session, origin, fresh);
        };
        hit.knockback(self, -0.5);
        if fresh {
            hit.knockback(self, f64::from(0.4f32));
        }
        Ok(())
    }

    pub(in crate::play::game::life) fn dragon_hurt(
        &mut self,
        session: &mut Session<'_>,
        hit: &DragonHit,
    ) -> io::Result<()> {
        let [dx, dz] = hit.knockback(self, f64::from(0.4f32));
        hurt_animation(
            session,
            crate::mobs::aim_degrees(dz, dx) - self.pose.rotation[0],
        )?;
        self.impact_sound(session);
        Ok(())
    }
}
