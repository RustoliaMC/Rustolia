//! Direct player hits use the target connection's current body and equipment.
//! A receipt goes back to the attacking login before its next inventory edit.
use super::*;
use crate::play::roster::combat::{CAPACITY, Request};
mod plugin;

pub(super) fn team_relation(
    session: &Session<'_>,
    attacker: i32,
    name: Option<&str>,
) -> (Option<bool>, bool) {
    let Some(name) = name else {
        return (None, false);
    };
    let target = &session.slot.name;
    if let Some(relation) = session
        .slot
        .roster
        .entities()
        .plugin_team_relation(attacker, target)
    {
        return relation;
    }
    let teams = session.time.teams();
    let team = teams.by_member(name);
    (
        team.map(|t| t.friendly_fire),
        team.is_some_and(|t| t.players.contains(target)),
    )
}

pub(in crate::play::game) fn allowed_by_team(
    pvp: bool,
    friendly: Option<bool>,
    teammate: bool,
) -> bool {
    pvp && (friendly != Some(false) || !teammate)
}

impl Player {
    pub(in crate::play::game) fn tick_player_hits(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        self.apply_plugin_living(session)?;
        let slot = session.slot;
        for request in slot.incoming_hits.try_iter().take(CAPACITY) {
            let outcome = self.receive_hit(session, &request)?;
            request.finish(outcome);
            if self.dead() || self.waiting {
                slot.set_mob_active(false);
                break;
            }
        }
        Ok(())
    }

    fn receive_hit(
        &mut self,
        session: &mut Session<'_>,
        request: &Request,
    ) -> io::Result<Option<world::HitOutcome>> {
        let hit = &request.hit;
        if self.waiting
            || self.dead()
            || !self.client_load.ready()
            || self.abilities.mode == GameMode::Spectator
        {
            return Ok(None);
        }
        let body = self.geometry().body(self.pose.pos);
        let weapon = attack::weapon::received(session.world, request);
        if !request.in_range(self.pose.pos, &body) || !request.valid(session.slot) {
            return Ok(None);
        }

        // The claimed contact binds both login handles to this region.
        // Pre-attack and cooldown events belong to the attacker, not the
        // receiver of the subsequent damage event. Secondary sweep victims
        // never re-fire either event.
        let mut keep_charge = false;
        if !request.swept()
            && let Some(provider) = session.controls.cloned()
        {
            let actor = hit.player;
            let event = PlayerControl::Attack {
                target: hit.entity,
                cooled: hit.cooled,
            };
            let reply = session
                .slot
                .on_owner(&session.world.live, move || provider(actor, event))?;
            session
                .slot
                .roster
                .entities()
                .plugin_messages(actor, reply.messages);
            if reply.cancelled {
                return Ok(None);
            }
            keep_charge = reply.keep_attack_charge;
        }
        let (friendly, teammate) = team_relation(session, hit.player, Some(&request.attacker));
        let allowed = allowed_by_team(session.level_time.rules().pvp, friendly, teammate);
        let before = self.life.state.health;
        let [x, _, z] = self.pose.pos;
        let grounded = self.pose.grounded;
        let hurt = allowed
            && (!request.swept() || !teammate)
            && hit.damage > 0.
            && match self.damage_result(
                session,
                weapon.damage_type(),
                hit.damage,
                Some(Impact::Player(request, &weapon)),
            )? {
                DamageResult::Hurt { fresh } => {
                    self.sync_player_hit(session, hit.damage, fresh);
                    true
                }
                _ => false,
            };
        if hurt {
            if !self.dead() && self.life.effects.level(Kind::FireResistance) == 0 {
                self.life.exposure.fire = crate::mobs::Mob::fire_aspect_ticks(
                    self.life.exposure.fire,
                    weapon.fire_aspect,
                );
            }
            let kills = session.world.sweep_mobs(&session.view, hit, body)?;
            for _ in 0..kills {
                session.time.score_mob_kill(&request.attacker);
            }
            session.refresh(self)?;
        }
        Ok(Some(world::HitOutcome {
            hurt,
            lost: (before - self.life.state.health).max(0.),
            center: [x, (body.min[1] + body.max[1]) * 0.5, z],
            grounded,
            bounds: body,
            keep_charge,
        }))
    }
}
