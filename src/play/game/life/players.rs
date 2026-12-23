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
    pub(super) fn combat_ignite(
        &mut self,
        session: &mut Session<'_>,
        mut seconds: f32,
        event: PlayerControl,
    ) -> io::Result<()> {
        if session.controls.is_some() {
            let reply = self.life_event(session, event)?;
            if reply.cancelled {
                return Ok(());
            }
            if let Some(LifeChange::FireballCombust(duration)) = reply.life {
                seconds = duration;
            }
        }
        if seconds.is_finite() {
            self.ignite_player((seconds * 20.).floor() as i32);
        }
        Ok(())
    }

    pub(in crate::play::game) fn tick_player_hits(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        if !self.life.applying_plugin_attack {
            self.apply_plugin_living(session)?;
        }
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
        let (weapon, stab) = attack::weapon::received(session.world, request);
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
            && stab.is_none_or(|stab| stab.deals_damage)
            && hit.damage > 0.
            && matches!(
                self.damage_result(
                    session,
                    weapon.damage_type(),
                    hit.damage,
                    Some(Impact::Player(request, &weapon)),
                )?,
                DamageResult::Hurt { .. }
            );
        if let Some(stab) = stab {
            if !allowed {
                return Ok(None);
            }
            let dismount = stab.dismount && self.ride.is_some() && !self.dead();
            if !hurt && !stab.knockback && !dismount {
                return Ok(None);
            }
            // A successful damage hit already ran player_impact. A rejected
            // or non-damaging stab still applies its independent impulse.
            if !hurt && stab.knockback {
                let before = self.flight_motion();
                if !self.gameplay_impact(session, request.origin, Some(request), false)? {
                    let scale = 1. - f64::from(self.life.armor.knockback_resistance);
                    self.set_flight_motion(hit.spear_push(before, grounded, scale));
                }
                let motion = self.flight_motion();
                if before != motion {
                    session.tracked_motion(motion, true)?;
                }
            }
            if dismount {
                self.command_ride(session, None)?;
            }
        }
        if hurt {
            if !self.dead() && weapon.fire_aspect > 0 {
                let seconds = 4. * f32::from(weapon.fire_aspect);
                self.combat_ignite(
                    session,
                    seconds,
                    PlayerControl::FireAspectCombust {
                        attacker: hit.player,
                        seconds,
                    },
                )?;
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

#[test]
fn combat_combustion_scales_duration_and_clears_only_unlocked_freezing() -> io::Result<()> {
    use crate::play::game::{Connection, transport};
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = world::World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    let roster = Roster::default();
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Burning".into(),
                id: [8; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let settings = PlaySettings {
        controls: Some(Arc::new(|_, event| {
            let mut reply = ControlReply::default();
            if let PlayerControl::FireAspectCombust { seconds, .. } = event {
                reply.cancelled = seconds == 8.;
                reply.life = Some(LifeChange::FireballCombust(2.55));
            }
            reply
        })),
        ..Default::default()
    };
    let (view, _) = world.watch(CENTER)?;
    let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player::default();
    player.waiting = false;
    player.client_load.confirm();
    player.pose.pos = [40., 65., 40.];
    session.refresh(&player)?;
    player.attributes.set(crate::attributes::Key::Burning, 1.5);
    player.life.effects.give(
        Kind::FireResistance,
        crate::effects::Instance::visible(Kind::FireResistance, 200, 0).current(),
    )?;
    let combust = |seconds| PlayerControl::FireAspectCombust {
        attacker: 7,
        seconds,
    };
    player.life.exposure.frozen = 80;
    player.combat_ignite(&mut session, 8., combust(8.))?;
    assert_eq!(player.life.exposure.fire, 0);
    assert_eq!(player.life.exposure.frozen, 80);

    player.combat_ignite(&mut session, 4., combust(4.))?;
    assert_eq!(player.life.exposure.fire, 77);
    assert_eq!(player.life.exposure.frozen, 0);
    player.life.exposure.fire = 180;
    player.life.exposure.frozen = 90;
    player.life.exposure.freeze_locked = true;
    player.combat_ignite(&mut session, 4., combust(4.))?;
    assert_eq!(player.life.exposure.fire, 180);
    assert_eq!(player.life.exposure.frozen, 90);
    player.life.exposure.freeze_locked = false;
    player.combat_ignite(&mut session, 4., combust(4.))?;
    assert_eq!(player.life.exposure.fire, 180);
    assert_eq!(player.life.exposure.frozen, 0);
    executor.shutdown().unwrap();
    Ok(())
}
