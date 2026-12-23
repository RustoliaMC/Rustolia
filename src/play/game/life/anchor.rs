//! The region freezes target geometry and exposure. Deliver damage and
//! run any callbacks on the same connection that owns the player's life.
use super::*;

impl Player {
    pub(in crate::play::game) fn flush_blasts(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        // Direct projectile damage precedes ExplosionPrimeEvent. Vetoing
        // the burst cannot suppress damage from the projectile itself.
        for hit in session.slot.effects.large_fireball_hits()? {
            if !self.waiting && self.client_load.ready() && self.vulnerable() && !self.dead() {
                self.receive_fireball(session, hit)?;
            }
        }
        for (hit, sender) in session.slot.effects.wind_contacts()? {
            if self.waiting || !self.client_load.ready() || !self.vulnerable() {
                continue;
            }
            let source = sender.as_deref().filter(|_| hit.owner != session.slot.id);
            if let Some(name) = source {
                let teams = session.time.teams();
                let team = teams.by_member(name);
                if !players::allowed_by_team(
                    session.level_time.rules().pvp,
                    team.map(|t| t.friendly_fire),
                    team.is_some_and(|t| t.players.contains(&session.slot.name)),
                ) {
                    continue;
                }
            }
            let amount = if hit.shooter_mob.is_some() {
                strikes::scaled_damage(session.difficulty.0, 1.)
            } else {
                1.
            };
            if amount > 0. {
                self.hurt_from(
                    session,
                    "wind_charge",
                    amount,
                    Some(Impact::Wind(&hit, source)),
                )?;
            }
        }
        let mut pushed = None;
        let mut sync = false;
        for blast in session.slot.effects.blasts()? {
            let Some(velocity) = blast.velocity() else {
                continue;
            };
            if self.waiting || self.dead() || !self.client_load.ready() {
                continue;
            }
            if let Some(prior) = blast.prior
                && !session.registry.block_state(prior).is_some_and(|state| {
                    (crate::chunk::Bed::is_bed(&state.name)
                        && state.pairs().any(|(k, v)| k == "part" && v == "head"))
                        || state.name == "minecraft:respawn_anchor"
                            && state.pairs().any(|(name, value)| {
                                name == "charges" && matches!(value, "1" | "2" | "3" | "4")
                            })
                })
            {
                return Err(invalid("invalid respawn explosion snapshot"));
            }
            let amount = strikes::scaled_damage(session.difficulty.0, blast.damage);
            let owner = blast
                .attacker
                .as_deref()
                .filter(|p| p.id != session.slot.id || blast.fireball.is_none());
            let allowed = owner.is_none_or(|player| {
                if blast.plugin.is_some() && player.id == session.slot.id {
                    return true;
                }
                let teams = session.time.teams();
                let team = teams.by_member(&player.name);
                players::allowed_by_team(
                    session.level_time.rules().pvp,
                    team.map(|t| t.friendly_fire),
                    team.is_some_and(|t| t.players.contains(&session.slot.name)),
                )
            });
            // Entity.doTeamsAllowDamage uses a mob's UUID as scoreboard
            // name. Unlike a player attack this remains enabled with PvP off.
            let allowed = allowed
                && blast.creeper.as_deref().is_none_or(|creeper| {
                    let teams = session.time.teams();
                    teams
                        .by_member(&crate::play::operators::format_uuid(creeper.uuid))
                        .is_none_or(|team| {
                            team.friendly_fire || !team.players.contains(&session.slot.name)
                        })
                });
            let damage = if amount > 0. && self.vulnerable() && allowed {
                let (cause, source) = match (blast.crystal, blast.creeper.as_deref()) {
                    // Explosion.getIndirectSourceEntity returns a living
                    // source itself. DamageSources tests both for non-null.
                    (_, Some(creeper)) => ("player_explosion", Impact::Creeper(creeper)),
                    (Some((id, uuid, base)), None) => {
                        let player = owner.map(|p| (p.id, p.uuid, p.name.as_str()));
                        let cause = if player.is_some() {
                            "player_explosion"
                        } else {
                            "explosion"
                        };
                        (
                            cause,
                            Impact::Crystal((id, uuid, blast.center, base), player),
                        )
                    }
                    (None, None) if let Some(hit) = blast.fireball.as_deref() => {
                        let cause = if hit.owner > 0 {
                            "player_explosion"
                        } else {
                            "explosion"
                        };
                        (cause, Impact::Fireball(hit))
                    }
                    (None, None) if blast.tnt.is_some() => {
                        let player = owner.map(|p| (p.id, p.uuid, p.name.as_str()));
                        let cause = if player.is_some() {
                            "player_explosion"
                        } else {
                            "explosion"
                        };
                        (cause, Impact::Tnt(blast.tnt.unwrap(), player))
                    }
                    (None, None) if let Some(source) = blast.plugin => (
                        if source.causing.is_some() { "player_explosion" } else { "explosion" },
                        Impact::PluginBlast(source, blast.center, owner.map(|p| (p.id, p.uuid, p.name.as_str()))),
                    ),
                    (None, None) => (
                        if blast.prior.is_some() {
                            "bad_respawn_point"
                        } else {
                            "explosion"
                        },
                        Impact::BlockBlast(blast.center, blast.prior),
                    ),
                };
                self.damage_result(session, cause, amount, Some(source))?
            } else {
                DamageResult::Ignored
            };
            let event = if matches!(damage, DamageResult::Cancelled)
                || self.abilities.mode == GameMode::Spectator
                || (self.abilities.mode == GameMode::Creative && self.abilities.flying)
            {
                blast.visual
            } else {
                self.attack.impulse.explosion(blast.wind_point);
                let motion = pushed.get_or_insert_with(|| self.flight_motion());
                for (out, delta) in motion.iter_mut().zip(velocity) {
                    *out += delta;
                }
                sync |= matches!(damage, DamageResult::Hurt { fresh: true });
                blast.pushed
            };
            if blast.send_packet {
                session.conn.send(event.id, &event.payload)?;
            }
        }
        if let Some(motion) = pushed {
            // The explode packet carries the additive impulse, whereas
            // entity motion and the next travel step use the full velocity.
            self.set_flight_motion(motion);
            session.tracked_motion(motion, sync)?;
        }
        Ok(())
    }
}
