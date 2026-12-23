//! Apply validated contacts on the receiving player's thread.
use super::*;
use crate::drops::wire;
use crate::properties::Difficulty;
use crate::protocol::sound;
use crate::random::RandomSource;

mod block;
mod bullets;
mod dragon;
pub(super) use dragon::DragonHit;

pub(super) fn scaled_damage(difficulty: Difficulty, base: f32) -> f32 {
    match difficulty {
        Difficulty::Peaceful => 0.,
        Difficulty::Easy => (base * 0.5 + 1.).min(base),
        Difficulty::Normal => base,
        Difficulty::Hard => base * 3. / 2.,
    }
}

#[cfg(test)]
fn velocity(
    random: &mut impl RandomSource,
    direction: [f64; 2],
    extra: [f64; 2],
    grounded: bool,
    resistance: f32,
) -> [f64; 3] {
    let power = f64::from(0.4f32) * (1. - f64::from(resistance));
    let initial = radial(random, [0.; 3], direction, grounded, power);
    extra_impulse(initial, extra, grounded, resistance, false)
}

fn radial(
    random: &mut impl RandomSource,
    initial: [f64; 3],
    [mut dx, mut dz]: [f64; 2],
    grounded: bool,
    power: f64,
) -> [f64; 3] {
    while dx * dx + dz * dz < f64::from(1.0e-5_f32) {
        dx = (random.next_double() - random.next_double()) * 0.01;
        dz = (random.next_double() - random.next_double()) * 0.01;
    }
    impulse(initial, [-dx, -dz], grounded, power)
}

// The secondary sweep uses an exact 0.4F strength. Other player attacks
// supply half-steps from the enchantment level and sprint modifier.
fn extra_impulse(
    initial: [f64; 3],
    [x, z]: [f64; 2],
    grounded: bool,
    resistance: f32,
    swept: bool,
) -> [f64; 3] {
    let scale = 1. - f64::from(resistance);
    let length = (x * x + z * z).sqrt();
    if length == 0. {
        return initial;
    }
    // Player.causeExtraKnockback is a second application, halving
    // the first impulse. Recover the half-step amount before normalizing
    // the attacker's table-rounded Mth.sin / Mth.cos direction.
    let power = if swept {
        f64::from(0.4_f32)
    } else {
        (length * 2.).round() * 0.5
    } * scale;
    impulse(initial, [x, z], grounded, power)
}

fn impulse(initial: [f64; 3], [x, z]: [f64; 2], grounded: bool, power: f64) -> [f64; 3] {
    let length = (x * x + z * z).sqrt();
    let lift = initial[1];
    let next = [
        initial[0] * 0.5 + x / length * power,
        if grounded {
            (lift * 0.5 + power).min(0.4)
        } else {
            lift
        },
        initial[2] * 0.5 + z / length * power,
    ];
    // Paper turns the requested change into an event delta and adds it
    // back, even in the absence of listeners.
    std::array::from_fn(|i| initial[i] + (next[i] - initial[i]))
}

fn hurt_animation(session: &mut Session<'_>, yaw: f32) -> io::Result<()> {
    let mut body = wire::header(session.slot.id);
    body.extend(yaw.to_be_bytes());
    session.slot.paired_event(43, &body);
    session.conn.send(43, &body)
}

impl Player {
    fn default_impact(&mut self, direction: [f64; 2]) -> [f64; 3] {
        let prior = self.flight_motion();
        let resistance = self.life.armor.knockback_resistance;
        radial(
            &mut self.random,
            prior,
            direction,
            self.pose.grounded,
            f64::from(0.4f32) * (1. - f64::from(resistance)),
        )
    }

    fn add_flight_push(&mut self, push: [f64; 3]) -> [f64; 3] {
        let old = self.flight_motion();
        let velocity = std::array::from_fn(|i| old[i] + push[i]);
        self.set_flight_motion(velocity);
        velocity
    }

    // Both projectile classes call knockback(0.4F) then set syncVelocity.
    // Combine same-tick contacts before the tracker sends the final velocity.
    fn tick_thrown_impacts(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let slot = session.slot;
        let mut tick = None;
        let mut motion = self.flight_motion();
        for hit in slot.thrown_impacts.try_iter().take(roster::THROWN_CAPACITY) {
            if self.waiting
                || self.dead()
                || !self.client_load.ready()
                || self.abilities.mode == GameMode::Spectator
                || !hit.touches(&self.geometry().body(self.pose.pos))
            {
                continue;
            }
            if tick.is_some_and(|previous| previous != hit.tick) {
                self.set_flight_motion(motion);
                session.tracked_motion(motion, true)?;
                motion = self.flight_motion();
            }
            tick = Some(hit.tick);
            let power = f64::from(0.4f32) * (1. - f64::from(self.life.armor.knockback_resistance));
            motion = radial(
                &mut self.random,
                motion,
                [
                    hit.point[0] - self.pose.pos[0],
                    hit.point[2] - self.pose.pos[2],
                ],
                self.pose.grounded,
                power,
            );
        }
        if tick.is_some() {
            self.set_flight_motion(motion);
            session.tracked_motion(motion, true)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn tick_mob_strikes(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        if session.slot.gameplay_overloaded() {
            let reason = "Gameplay event queue overloaded";
            let payload = crate::nbt::write_network(&crate::nbt::Tag::String(reason.into()))
                .map_err(io::Error::other)?;
            session.conn.send(32, &payload)?;
            session.conn.flush_packets()?;
            return Err(io::Error::new(io::ErrorKind::ConnectionAborted, reason));
        }
        self.flush_blasts(session)?;
        self.tick_mace_smash_push(session)?;
        for hit in session.slot.effects.firework_hits()? {
            if !self.waiting && self.vulnerable() {
                self.hurt_firework(
                    session,
                    &hit.source,
                    hit.damage,
                    hit.owner.as_ref().map(|p| (p.id, p.name.as_str())),
                )?;
            }
        }
        // Falling objects are not living attackers. Do not scale by difficulty.
        for hit in session.slot.effects.falling_hits()? {
            if !self.waiting && self.vulnerable() {
                let state = session
                    .registry
                    .block_state(hit.source.3)
                    .ok_or_else(|| invalid("unknown falling block state"))?;
                let cause = World::falling_damage_type(&state.name);
                self.hurt_from(
                    session,
                    cause.trim_start_matches("minecraft:"),
                    hit.damage,
                    Some(Impact::Falling(hit.source)),
                )?;
            }
        }
        self.tick_thrown_impacts(session)?;
        self.tick_dragon_contacts(session)?;
        if let Some(push) = session.slot.effects.cart_push()
            && !self.waiting
            && !self.dead()
        {
            // Entity.push sets needsSync only. The client predicts its own
            // contact, so publish velocity to observers without a self packet.
            session.tracked_motion(self.add_flight_push(push), false)?;
        }
        if let Some(push) = session.slot.effects.entity_push()
            && !self.waiting
            && !self.dead()
            && self.abilities.mode != GameMode::Spectator
        {
            session.tracked_motion(self.add_flight_push(push), false)?;
        }
        self.tick_ranged_contacts(session)?;
        let slot = session.slot;
        for (contact, hit) in slot
            .mob_strikes
            .try_iter()
            .take(roster::MOB_STRIKE_CAPACITY)
        {
            // Drain even during death and teleport. A packet processed since
            // the region tick may have changed the target's pose or mode.
            if hit.target != slot.id || self.waiting || !self.client_load.ready() {
                continue;
            }
            if let roster::MobContact::Nautilus(refresh) = contact {
                let kind = crate::effects::Kind::BreathOfTheNautilus;
                if !self.dead()
                    && self.ride.as_ref().is_some_and(|ride| {
                        ride.underwater_mount() && ride.vehicle_id() == hit.source
                    })
                    && (refresh || self.life.effects.get(kind).is_none())
                    && let Some(change) = self.allow_effect(
                        session,
                        kind,
                        Some(crate::effects::Details {
                            duration: 60,
                            amplifier: 0,
                            ambient: true,
                            visible: true,
                            icon: true,
                        }),
                        None,
                        false,
                        crate::play::EffectCause::Nautilus,
                    )?
                    && let Some(event) = change.apply(&mut self.life.effects)?
                {
                    self.effect_events(session, vec![event])?;
                }
                continue;
            }
            if let roster::MobContact::Dolphin = contact {
                if !self.dead()
                    && self.motion.swimming
                    && self.abilities.mode != GameMode::Spectator
                    && (0..3)
                        .map(|i| (self.pose.pos[i] - hit.pose.pos[i]).powi(2))
                        .sum::<f64>()
                        < 256.
                    && let Some(change) = self.allow_effect(
                        session,
                        crate::effects::Kind::DolphinsGrace,
                        Some(crate::effects::Details {
                            duration: 100,
                            amplifier: 0,
                            ambient: false,
                            visible: true,
                            icon: true,
                        }),
                        Some(hit.source),
                        false,
                        crate::play::EffectCause::Dolphin {
                            uuid: hit.uuid,
                            pose: hit.pose,
                            health: hit.health,
                        },
                    )?
                    && let Some(event) = change.apply(&mut self.life.effects)?
                {
                    self.effect_events(session, vec![event])?;
                }
                continue;
            }
            if let roster::MobContact::Axolotl(range) = contact {
                if !self.dead()
                    && self.abilities.mode != GameMode::Spectator
                    && range.intersects_entity(&self.geometry().body(self.pose.pos))
                {
                    self.axolotl_support(session, &hit)?;
                }
                continue;
            }
            if !self.vulnerable() {
                continue;
            }
            if let roster::MobContact::Spit(_, _, projectile) = contact {
                let amount = scaled_damage(session.difficulty.0, hit.damage);
                let bounds = self.geometry().body(self.pose.pos);
                if amount > 0.
                    && (0..3).all(|axis| {
                        let p = projectile.pos[axis];
                        p >= bounds.min[axis] - 3. && p <= bounds.max[axis] + 3.
                    })
                {
                    self.hurt_from(session, "spit", amount, Some(Impact::Mob(&hit, contact)))?;
                }
                continue;
            }
            if let roster::MobContact::Fangs(id, uuid, pose) = contact {
                // The fang, not the caster, defines the contact volume.
                if crate::mobs::fang_bounds(pose.pos)
                    .intersects_entity(&self.geometry().body(self.pose.pos))
                {
                    let source = Impact::Fangs(&hit, (id, uuid, pose));
                    if hit.source > 0 {
                        let amount = scaled_damage(session.difficulty.0, hit.damage);
                        if amount > 0. {
                            self.hurt_from(session, "indirect_magic", amount, Some(source))?;
                        }
                    } else {
                        self.hurt_from(session, "magic", hit.damage, Some(source))?;
                    }
                }
                continue;
            }
            if contact == roster::MobContact::ElderAppearance {
                self.elder_appearance(session, &hit)?;
                continue;
            }
            if matches!(contact, roster::MobContact::SonicBoom(_)) {
                // The beam checks the release cylinder, never melee reach
                // or line of sight. Drop late delivery after a transfer.
                let [x, y, z] = self.pose.pos;
                let [sx, sy, sz] = hit.pose.pos;
                let damage = scaled_damage(session.difficulty.0, hit.damage);
                if damage > 0. && (x - sx).powi(2) + (z - sz).powi(2) < 225. && (y - sy).abs() < 20.
                {
                    self.hurt_from(
                        session,
                        "sonic_boom",
                        damage,
                        Some(Impact::Mob(&hit, contact)),
                    )?;
                }
                continue;
            }
            if contact == roster::MobContact::RavagerRoar {
                // RAVAGER_ROARED applies the local player's strong push on
                // the client. The server adds only ordinary hurt knockback.
                let damage = scaled_damage(session.difficulty.0, hit.damage);
                if damage > 0.
                    && crate::mobs::roar_area(hit.pose.pos)
                        .intersects_entity(&self.geometry().body(self.pose.pos))
                {
                    self.hurt_from(
                        session,
                        "mob_attack",
                        damage,
                        Some(Impact::Mob(&hit, contact)),
                    )?;
                }
                continue;
            }
            if hit.kind == crate::mobs::Kind::Pufferfish {
                if !self.pickup_area().touches(&hit.puff_body()) {
                    continue;
                }
            } else if !hit.in_reach(&self.geometry().body(self.pose.pos)) {
                continue;
            }
            if contact == roster::MobContact::Thorns {
                let damage = scaled_damage(session.difficulty.0, 2.);
                if damage > 0.
                    && self.hurt_from(
                        session,
                        "thorns",
                        damage,
                        Some(Impact::Mob(&hit, contact)),
                    )?
                    && let Some(id) = session
                        .registry
                        .id("minecraft:sound_event", "minecraft:enchant.thorns.hit")
                {
                    session
                        .world
                        .effects
                        .sound_at(self.pose.pos, id, 7, 1., 1., None);
                }
                continue;
            }
            if hit.kind.guardian() {
                // The beam first deals armor-bypassing indirect magic. The
                // ordinary attack then competes with it in the same cooldown.
                let mut magic = if session.difficulty.0 == Difficulty::Hard {
                    3.
                } else {
                    1.
                };
                if hit.kind == crate::mobs::Kind::ElderGuardian {
                    magic += 2.;
                }
                let magic = scaled_damage(session.difficulty.0, magic);
                if magic > 0. {
                    self.hurt_from(
                        session,
                        "indirect_magic",
                        magic,
                        Some(Impact::Mob(&hit, contact)),
                    )?;
                }
            }
            let damage = scaled_damage(session.difficulty.0, hit.damage);
            if damage == 0. || self.dead() {
                continue;
            }
            let cause = if hit.kind == crate::mobs::Kind::Bee {
                "sting"
            } else if hit.kind == crate::mobs::Kind::Goat {
                "mob_attack_no_aggro"
            } else {
                "mob_attack"
            };
            let landed =
                self.hurt_from(session, cause, damage, Some(Impact::Mob(&hit, contact)))?;
            // The attack effect is proposed only when super.doHurtTarget succeeds.
            if landed {
                if hit.kind.cube_size().is_some() {
                    // Both cube species use SLIME_ATTACK, only on a real hit.
                    if let Some(id) = session
                        .registry
                        .id("minecraft:sound_event", "minecraft:entity.slime.attack")
                    {
                        let pitch =
                            (self.random.next_float() - self.random.next_float()) * 0.2 + 1.;
                        session
                            .world
                            .effects
                            .sound_at(hit.pose.pos, id, 5, 1., pitch, None);
                    }
                    continue;
                }
                let (effect, proposal) = match hit.kind {
                    crate::mobs::Kind::Pufferfish => {
                        // PUFFER_FISH_STING precedes the cancellable poison.
                        session.conn.send(39, &[9, 0, 0, 0, 0])?;
                        (
                            crate::effects::Kind::Poison,
                            crate::effects::Details {
                                duration: 60 * (hit.damage as i32 - 1),
                                amplifier: 0,
                                ambient: false,
                                visible: true,
                                icon: true,
                            },
                        )
                    }
                    crate::mobs::Kind::Bee => {
                        self.life.stinger_count = self.life.stinger_count.wrapping_add(1);
                        let duration = match session.difficulty.0 {
                            Difficulty::Normal => 200,
                            Difficulty::Hard => 360,
                            _ => 0,
                        };
                        if duration != 0 {
                            self.attack_effect(
                                session,
                                &hit,
                                crate::effects::Kind::Poison,
                                crate::effects::Details {
                                    duration,
                                    amplifier: 0,
                                    ambient: false,
                                    visible: true,
                                    icon: true,
                                },
                            )?;
                        }
                        // An effect veto does not restore the stinger.
                        session
                            .world
                            .bee_stung(&session.view, hit.source, hit.uuid)?;
                        continue;
                    }
                    _ => {
                        let difficulty = session.difficulty.0;
                        let effective = session.level_time.effective_difficulty(difficulty);
                        let Some(effect) = hit.melee_effect(difficulty, effective) else {
                            continue;
                        };
                        effect
                    }
                };
                self.attack_effect(session, &hit, effect, proposal)?;
            }
        }
        Ok(())
    }

    // Axolotl.onStopAttacking rewards the nearby player who dealt the
    // killing hit. Each effect has an independent Bukkit cancellation.
    fn axolotl_support(
        &mut self,
        session: &mut Session<'_>,
        source: &crate::mobs::Strike,
    ) -> io::Result<()> {
        use crate::effects::{Details, Kind};
        let cause = crate::play::EffectCause::Axolotl {
            uuid: source.uuid,
            pose: source.pose,
            health: source.health,
        };
        let old = self
            .life
            .effects
            .get(Kind::Regeneration)
            .map_or(0, |effect| effect.current().duration);
        if (0..=2399).contains(&old)
            && let Some(change) = self.allow_effect(
                session,
                Kind::Regeneration,
                Some(Details {
                    duration: (old + 100).min(2400),
                    amplifier: 0,
                    ambient: false,
                    visible: true,
                    icon: true,
                }),
                Some(source.source),
                false,
                cause,
            )?
            && let Some(event) = change.apply(&mut self.life.effects)?
        {
            self.effect_events(session, vec![event])?;
        }
        if let Some(change) =
            self.allow_effect(session, Kind::MiningFatigue, None, None, false, cause)?
            && let Some(event) = change.apply(&mut self.life.effects)?
        {
            self.effect_events(session, vec![event])?;
        }
        Ok(())
    }

    fn elder_appearance(
        &mut self,
        session: &mut Session<'_>,
        elder: &crate::mobs::Strike,
    ) -> io::Result<()> {
        let fatigue = crate::effects::Kind::MiningFatigue;
        if (0..3)
            .map(|i| (elder.pose.pos[i] - self.pose.pos[i]).powi(2))
            .sum::<f64>()
            >= 2500.
            || self.life.effects.get(fatigue).is_some_and(|effect| {
                let current = effect.current();
                current.amplifier >= 2 && !(0..1200).contains(&current.duration)
            })
        {
            return Ok(());
        }
        if session.controls.is_some()
            && self
                .life_event(
                    session,
                    PlayerControl::ElderGuardian {
                        id: elder.source,
                        mob: crate::play::HitMob {
                            uuid: elder.uuid,
                            kind: elder.kind.id(),
                            pose: elder.pose,
                            health: elder.health,
                        },
                    },
                )?
                .cancelled
        {
            return Ok(());
        }
        self.attack_effect(
            session,
            elder,
            fatigue,
            crate::effects::Details {
                duration: 6000,
                amplifier: 2,
                ambient: false,
                visible: true,
                icon: true,
            },
        )?;
        // Eligibility, including the appearance listener, controls the cue.
        // The subsequent potion event can independently reject the effect.
        let mut event = vec![10];
        event.extend(1f32.to_be_bytes());
        session.conn.send(39, &event)
    }

    fn attack_effect(
        &mut self,
        session: &mut Session<'_>,
        hit: &crate::mobs::Strike,
        effect: crate::effects::Kind,
        proposal: crate::effects::Details,
    ) -> io::Result<()> {
        let cause = crate::play::EffectCause::Attack {
            uuid: hit.uuid,
            kind: hit.kind.id(),
            pose: hit.pose,
            health: hit.health,
        };
        if let Some(change) = self.allow_effect(
            session,
            effect,
            Some(proposal),
            Some(hit.source),
            false,
            cause,
        )? && let Some(event) = change.apply(&mut self.life.effects)?
        {
            self.effect_events(session, vec![event])?;
        }
        Ok(())
    }

    // AbstractThrownPotion uses target minus potion position, so
    // dealDefaultKnockback receives the same radial vector as mob hits.
    pub(super) fn arrow_impact(
        &mut self,
        session: &mut Session<'_>,
        [vx, _, vz]: [f64; 3],
        punch: u8,
    ) -> io::Result<()> {
        let [x, y, z] = self.pose.pos;
        let mut push = [0.; 3];
        let horizontal = vx.hypot(vz);
        if punch > 0 && horizontal >= 1e-5 {
            let resistance = f64::from(self.life.armor.knockback_resistance);
            let scale = 0.6 * f64::from(punch) * (1. - resistance).max(0.) / horizontal;
            if scale > 0. {
                push = [vx * scale, 0.1, vz * scale];
            }
        }
        self.radial_push(session, [x - vx, y, z - vz], push)
    }

    // SonicBoom adds its push after a successful hurt, including a
    // stronger follow-up hit with no ordinary knockback or animation.
    pub(super) fn sonic_impact(
        &mut self,
        session: &mut Session<'_>,
        origin: [f64; 3],
        push: [f64; 3],
        animate: bool,
    ) -> io::Result<()> {
        let scale = 1. - f64::from(self.life.armor.knockback_resistance);
        let push = push.map(|v| v * scale);
        if animate {
            self.radial_push(session, origin, push)
        } else {
            session.tracked_motion(self.add_flight_push(push), false)
        }
    }

    // Mob.doHurtTarget applies Knockback after the regular hurt impulse.
    // Apply both before sending the final velocity. A partial damage hit
    // still applies the enchantment even when there is no new animation.
    pub(super) fn melee_impulse(
        &mut self,
        session: &mut Session<'_>,
        hit: &crate::mobs::Strike,
        animate: bool,
        strength: f64,
    ) -> io::Result<()> {
        let resistance = self.life.armor.knockback_resistance;
        let initial = if animate {
            let dx = hit.pose.pos[0] - self.pose.pos[0];
            let dz = hit.pose.pos[2] - self.pose.pos[2];
            let yaw = crate::mobs::aim_degrees(dz, dx) - self.pose.rotation[0];
            hurt_animation(session, yaw)?;
            self.default_impact([dx, dz])
        } else {
            self.flight_motion()
        };
        let (sin, cos) = crate::physics::sin_cos_degrees(hit.pose.rotation[0]);
        let motion = impulse(
            initial,
            [-f64::from(sin), f64::from(cos)],
            self.pose.grounded,
            strength * (1. - f64::from(resistance)),
        );
        self.set_flight_motion(motion);
        session.entity_event(
            wire::SET_ENTITY_MOTION,
            &wire::motion(session.slot.id, motion),
        )?;
        if animate {
            self.impact_sound(session);
        }
        if hit.kind == crate::mobs::Kind::Goat {
            return Ok(());
        }
        session
            .world
            .melee_recoil(&session.view, hit.source, hit.uuid)
    }

    pub(super) fn radial_impact(
        &mut self,
        session: &mut Session<'_>,
        origin: [f64; 3],
    ) -> io::Result<()> {
        self.radial_push(session, origin, [0.; 3])
    }

    pub(super) fn radial_push(
        &mut self,
        session: &mut Session<'_>,
        origin: [f64; 3],
        push: [f64; 3],
    ) -> io::Result<()> {
        let dx = origin[0] - self.pose.pos[0];
        let dz = origin[2] - self.pose.pos[2];
        let yaw = crate::mobs::aim_degrees(dz, dx) - self.pose.rotation[0];
        hurt_animation(session, yaw)?;
        let velocity = self.default_impact([dx, dz]);
        let velocity = std::array::from_fn(|axis| velocity[axis] + push[axis]);
        self.set_flight_motion(velocity);
        // ServerEntity.syncVelocity goes to self and observers even when
        // ordinary tracker velocity packets are filtered.
        session.entity_event(
            wire::SET_ENTITY_MOTION,
            &wire::motion(session.slot.id, velocity),
        )?;
        self.impact_sound(session);
        Ok(())
    }

    pub(super) fn player_impact(
        &mut self,
        session: &mut Session<'_>,
        request: &roster::combat::Request,
        animate: bool,
    ) -> io::Result<()> {
        let origin = request.origin;
        let grounded = self.pose.grounded;
        let resistance = self.life.armor.knockback_resistance;
        let swept = request.swept();
        // Only a fresh hurtServer hit calls markHurt. A stronger sweep
        // during cooldown still applies its yaw-directed second impulse.
        let initial = if animate {
            let dx = origin[0] - self.pose.pos[0];
            let dz = origin[2] - self.pose.pos[2];
            let motion = self.default_impact([dx, dz]);
            // ServerPlayer.indicateDamage uses the original source vector,
            // even if the impulse required a random fallback.
            let yaw = crate::mobs::aim_degrees_f64(dz, dx) - f64::from(self.pose.rotation[0]);
            hurt_animation(session, yaw as f32)?;
            self.impact_sound(session);
            motion
        } else {
            self.flight_motion()
        };
        let motion = extra_impulse(initial, request.hit.knockback, grounded, resistance, swept);
        // Player.causeExtraKnockback restores oldMovement after sending a
        // direct syncVelocity hit. Neither a sweep nor a cooldown hit does.
        if swept || !animate {
            self.set_flight_motion(motion);
        }
        if swept {
            return session.tracked_motion(motion, animate);
        }
        if animate {
            let packet = wire::motion(session.slot.id, motion);
            if session.flush_location_while_knockback {
                session.slot.knockback(
                    session.view.center,
                    motion,
                    session.filter_velocity_packet,
                    &packet,
                    true,
                );
            }
            session.conn.send(wire::SET_ENTITY_MOTION, &packet)?;
        }
        if session.flush_location_while_knockback {
            session.conn.flush_packets()?;
        }
        Ok(())
    }

    pub(super) fn impact_sound(&self, session: &Session<'_>) {
        let name = if self.dead() {
            "minecraft:entity.player.death"
        } else {
            "minecraft:entity.player.hurt"
        };
        if let Some(id) = session.registry.id("minecraft:sound_event", name) {
            session.world.effects.sound_at(
                self.pose.pos,
                id,
                sound::PLAYERS,
                1.,
                1.,
                Some(session.slot.id),
            );
        }
    }

    pub(super) fn zombie_ignite(&mut self, session: &Session<'_>) {
        let effective = session
            .level_time
            .effective_difficulty(session.difficulty.0);
        if let Some(ticks) =
            crate::mobs::Strike::zombie_ignition(effective, self.random.next_float())
        {
            self.life.exposure.fire = self.life.exposure.fire.max(self.ignite_ticks(ticks));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::LegacyRandomSource;

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn player_damage_sends_hurt_animation_to_self_and_paired_viewers() -> io::Result<()> {
        use crate::play::game::command::mailbox::harm::Hit;

        let dir = tempfile::tempdir()?;
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let settings = PlaySettings::default();
        let (world, executor) = World::open(dir.path(), settings.rate)?;
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let roster = Roster::default();
        let login = |name: &str, id| {
            roster
                .reserve(
                    &world,
                    &Profile {
                        name: name.into(),
                        id: [id; 16],
                        properties: Vec::new(),
                    },
                )
                .map(Option::unwrap)
        };
        let victim = login("Victim", 1)?;
        let viewer = login("Viewer", 2)?;
        let unpaired = login("Unpaired", 3)?;
        viewer.visibility.track(victim.id, victim.profile_id);
        let (view, _) = world.watch(world.spawn().chunk())?;
        let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
        let mut session = Session::new(
            &mut conn, &registry, &world, &victim, &time, &settings, view,
        );
        let mut player = Player {
            pose: world.spawn(),
            ..Default::default()
        };
        player.abilities.change_mode(GameMode::Survival, true);
        player.client_load.confirm();
        let [x, y, z] = player.pose.pos;
        assert!(player.command_damage(
            &mut session,
            &Hit {
                kind: "player_attack",
                amount: 1.,
                kill: false,
                direct: None,
                cause: None,
                at: Some([x + 2., y, z]),
            }
        )?);

        let event = viewer
            .notifications
            .try_iter()
            .find_map(|event| match event.update {
                roster::EntityUpdate::Packet(43, body, None) => Some((event.source, body)),
                _ => None,
            });
        let mut expected = wire::header(victim.id);
        expected.extend((0.0_f32 - player.pose.rotation[0]).to_be_bytes());
        assert_eq!(event, Some((victim.id, expected.clone())));
        assert!(
            !unpaired
                .notifications
                .try_iter()
                .any(|event| { matches!(event.update, roster::EntityUpdate::Packet(43, _, _)) })
        );
        let transport::Transport::Memory(bytes) = conn.into_inner() else {
            unreachable!()
        };
        let mut client = Connection::new(io::Cursor::new(bytes.into_inner()));
        while client.stream().position() < client.stream().get_ref().len() as u64 {
            let packet = client.receive()?;
            if packet.id == 43 {
                assert_eq!(packet.payload, expected);
                drop((victim, viewer, unpaired));
                executor.shutdown().unwrap();
                return Ok(());
            }
        }
        panic!("hurt player did not receive packet 43");
    }

    #[test]
    fn husk_hunger_truncates_before_scaling_and_handles_zero_duration() {
        use crate::effects::{ActiveEffects, Event, Kind::Hunger};

        let hit = crate::mobs::Strike {
            kind: crate::mobs::Kind::Husk,
            dimensions: [0.6, 1.95],
            damage: 3.,
            target: 1,
            source: 2,
            uuid: [1; 16],
            pose: Default::default(),
            health: 20.,
            burning: false,
            armed: false,
            trial_knockback: false,
            baby_zombie: false,
        };
        let husk_hunger = |effective| hit.melee_effect(Difficulty::Normal, effective).unwrap().1;

        let mut active = ActiveEffects::default();
        let zero = husk_hunger(0.75);
        assert_eq!(zero.duration, 0);
        assert!(active.give(Hunger, zero).is_err());
        assert_eq!(
            active.give_with_override(Hunger, zero, None).unwrap(),
            Some(Event::Added(Hunger))
        );
        assert_eq!(active.tick(1), [Event::Removed(Hunger)]);
        for (difficulty, ticks) in [(1.5, 140), (2.999, 280), (4.0, 560)] {
            assert_eq!(husk_hunger(difficulty).duration, ticks);
        }
        active.give(Hunger, husk_hunger(1.5)).unwrap();
        assert_eq!(
            active
                .give_with_override(Hunger, husk_hunger(2.25), Some(false))
                .unwrap(),
            None
        );
        assert_eq!(active.get(Hunger).unwrap().current().duration, 140);
        assert_eq!(active.tick(2), [Event::Hunger(0)]);
    }

    #[test]
    fn player_impact_halves_the_first_impulse_and_applies_resistance_twice() {
        let mut random = LegacyRandomSource::new(19);
        let hit = [-2., 0.];
        let base = f64::from(0.4f32);
        assert_eq!(
            velocity(&mut random, hit, [0.; 2], true, 0.),
            [base, 0.4, 0.]
        );
        assert_eq!(
            velocity(&mut random, hit, [0., 1.5], false, 0.),
            [base * 0.5, 0., 1.5]
        );
        let [x, y, z] = velocity(&mut random, hit, [0.3, 0.4], true, 0.5);
        assert!((x - (base * 0.25 + 0.15)).abs() < 1.0e-12);
        assert!((y - (base * 0.25 + 0.25)).abs() < 1.0e-12);
        assert_eq!(z, 0.2);
        assert_eq!(velocity(&mut random, hit, [0., 0.5], true, 1.), [0.; 3]);
        assert_eq!(random.next_int(), LegacyRandomSource::new(19).next_int());
    }

    #[test]
    fn player_impact_randomizes_only_the_coincident_impulse() {
        let mut random = LegacyRandomSource::new(12);
        let [x, y, z] = velocity(&mut random, [0.; 2], [0.; 2], true, 0.);
        assert!((x.hypot(z) - f64::from(0.4f32)).abs() < 1.0e-12);
        assert_eq!(y, 0.4);
        assert_ne!(random.next_int(), LegacyRandomSource::new(12).next_int());
    }
}

#[test]
fn consecutive_ordinary_impacts_use_previous_delta_and_preserve_airborne_y() {
    let mut player = Player::default();
    player.pose.grounded = false;
    player.set_flight_motion([0.6, -0.7, 0.2]);
    let first = player.default_impact([-1., 0.]);
    assert_eq!(first, [0.3 + f64::from(0.4f32), -0.7, 0.1]);
    player.set_flight_motion(first);
    player.pose.grounded = true;
    let next = player.default_impact([0., -1.]);
    assert_eq!(
        next,
        [
            first[0] / 2.,
            -0.35 + f64::from(0.4f32),
            0.1 + ((0.05 + f64::from(0.4f32)) - 0.1)
        ]
    );
}
