//! AbstractArrow.onHitEntity waits for the actual damage result. The
//! projectile owner keeps the flight until this player's reply arrives.
use super::*;
use crate::thrown::coating;

impl Player {
    pub(super) fn set_arrow_count(
        &mut self,
        session: &mut Session<'_>,
        mut new: i32,
        reset: bool,
    ) -> io::Result<()> {
        if let Some(provider) = session.controls.cloned() {
            let control = PlayerControl::ArrowCount {
                old: self.life.arrow_count,
                new,
                reset,
            };
            let reply = if reset {
                // Reset runs before PlayerRespawnEvent while the entity is
                // detached. The old view still pins the previous owner.
                let id = session.slot.id;
                let reply = Slot::on_region(&session.world.live, session.view.center, move || {
                    provider(id, control)
                })?;
                for message in &reply.messages {
                    session.message(message)?
                }
                reply
            } else {
                self.life_event(session, control)?
            };
            if reply.cancelled {
                return Ok(());
            }
            if let Some(LifeChange::ArrowCount(count)) = reply.life {
                new = count;
            }
        }
        self.life.arrow_count = new;
        Ok(())
    }

    pub(super) fn tick_arrows(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let count = self.life.arrow_count;
        if count <= 0 {
            return Ok(());
        }
        if self.life.arrow_decay <= 0 {
            self.life.arrow_decay = 20_i32.wrapping_mul(30i32.wrapping_sub(count));
        }
        self.life.arrow_decay = self.life.arrow_decay.wrapping_sub(1);
        if self.life.arrow_decay <= 0 {
            self.set_arrow_count(session, count - 1, false)?
        }
        Ok(())
    }

    pub(super) fn receive_arrow(
        &mut self,
        session: &mut Session<'_>,
        hit: crate::play::ArrowSource,
        reply: world::ArrowReply,
    ) -> io::Result<()> {
        // Resolve both login id and shooter UUID within the recipient's
        // dimension. Never charge another player for a retired shooter's hit.
        let attacker = hit
            .player
            .then(|| {
                session
                    .slot
                    .roster
                    .entities_for(session.world.dimension())
                    .kill_gear(hit.owner, hit.shooter)
            })
            .flatten()
            .map(|(name, _)| name);
        if hit.player {
            let teams = session.time.teams();
            let team = attacker.as_deref().and_then(|name| teams.by_member(name));
            if !players::allowed_by_team(
                session.level_time.rules().pvp,
                team.map(|t| t.friendly_fire),
                team.is_some_and(|t| t.players.contains(&session.slot.name)),
            ) {
                reply.finish(false);
                return Ok(());
            }
        }
        let before = self.life.exposure.fire;
        let trident = hit.ammo.id == "minecraft:trident";
        if hit.burning && !trident {
            let mut seconds = 5.;
            if session.controls.is_some() {
                let event = self.life_event(session, PlayerControl::ArrowCombust(hit.clone()))?;
                if event.cancelled {
                    seconds = 0.;
                } else if let Some(LifeChange::FireballCombust(duration)) = event.life {
                    seconds = duration;
                }
            }
            if seconds.is_finite() && seconds > 0. {
                let ticks = self.ignite_ticks((seconds * 20.).floor() as i32);
                self.life.exposure.fire = before.max(ticks);
            }
        }
        let damage = hit.impact_damage(session.registry, "minecraft:player");
        let damage = if hit.shooter_mob.is_some() {
            strikes::scaled_damage(session.difficulty.0, damage)
        } else {
            damage
        };
        let struck_at = self.pose.pos;
        let hurt = damage.is_finite()
            && damage > 0.
            && self.hurt_from(
                session,
                if trident { "trident" } else { "arrow" },
                damage,
                Some(Impact::Arrow(&hit, attacker.as_deref())),
            )?;
        reply.finish(hurt);
        if !hurt {
            self.life.exposure.fire = before;
            return Ok(());
        }
        if hit.player && hit.owner != session.slot.id && attacker.is_some() {
            session
                .slot
                .roster
                .entities_for(session.world.dimension())
                .arrow_feedback(hit.owner, hit.shooter);
        }
        if trident {
            session
                .world
                .channel_trident_at_player(&hit.ammo, struck_at);
            return Ok(());
        }
        self.set_arrow_count(session, self.life.arrow_count.wrapping_add(1), false)?;
        if !self.dead()
            && let Some(effects) = coating::effects(
                &hit.ammo,
                hit.stray,
                hit.bogged,
                hit.parched,
                session.world.brewing().map(Arc::as_ref),
            )
            && !effects.is_empty()
            && let Some(ammo) = coating::item_id(&hit.ammo)
        {
            // Projectile.getEffectSource falls back to the projectile itself
            // if its owner can no longer be resolved.
            let source = if hit.shooter_mob.is_some() || attacker.is_some() {
                hit.owner
            } else {
                hit.id
            };
            let cause = crate::play::EffectCause::Arrow {
                id: hit.id,
                uuid: hit.uuid,
                pose: hit.pose,
                ticks: hit.ticks,
                owner: hit.owner,
                shooter: hit.shooter,
                shooter_mob: hit.shooter_mob.as_ref().map(|m| (m.pose, m.health)),
                stray: hit.stray,
                bogged: hit.bogged,
                parched: hit.parched,
                player: hit.player,
                ammo,
                potion: hit
                    .ammo
                    .base_potion()
                    .and_then(|name| session.registry.id(crate::brewing::POTIONS, &name)),
                pickup: hit.pickup,
            };
            for (kind, details) in effects {
                if let Some(change) =
                    self.allow_effect(session, kind, Some(details), Some(source), false, cause)?
                    && let Some(event) = change.apply(&mut self.life.effects)?
                {
                    self.effect_events(session, vec![event])?;
                }
            }
        }
        Ok(())
    }
}
