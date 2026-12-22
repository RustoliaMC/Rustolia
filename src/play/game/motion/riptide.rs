//! TridentItem.releaseUsing and LivingEntity.checkAutoSpinAttack. The
//! controlling client predicts the launch and sends its subsequent travel
//! through the ordinary checked movement path.
use super::*;

const SPIN_FLAG: u8 = 4;

#[derive(Clone, Copy)]
pub(super) struct Spin {
    slot: usize,
    remaining: u8,
}

fn impulse([yaw, pitch]: [f32; 2], level: u8) -> [f64; 3] {
    let (sy, cy) = crate::physics::sin_cos_degrees(yaw);
    let (sp, cp) = crate::physics::sin_cos_degrees(pitch);
    let direction = [-sy * cp, -sp, cy * cp];
    let strength = 1.5 + f32::from(level - 1) * 0.75;
    let scale = strength / direction.iter().map(|v| v * v).sum::<f32>().sqrt();
    direction.map(|v| f64::from(v * scale))
}

impl Player {
    pub(in crate::play::game) fn spinning(&self) -> bool {
        self.motion.spin.is_some()
    }

    pub(in crate::play::game) fn spin_slot(&self) -> Option<usize> {
        let slot = self.motion.spin.as_ref()?.slot;
        let stack = self.inventory[slot].as_ref()?;
        (stack.id == "minecraft:trident" && stack.enchantment("riptide") > 0).then_some(slot)
    }

    pub(in crate::play::game) fn start_riptide(
        &mut self,
        session: &mut Session<'_>,
        level: u8,
        slot: usize,
        item: Item,
    ) -> io::Result<()> {
        let velocity = impulse(self.pose.rotation, level);
        if session.controls.is_some()
            && self
                .life_event(
                    session,
                    PlayerControl::Riptide {
                        item: item.clone(),
                        velocity,
                    },
                )?
                .cancelled
        {
            // The event occurs after hurtWithoutBreaking. Keep the worn
            // item, but correct the client's predicted acceleration.
            return session.tracked_motion(self.flight_motion(), true);
        }
        self.complete_item_action(session, slot, &item, None)?;
        let sound = match level {
            1 => "minecraft:item.trident.riptide_1",
            2 => "minecraft:item.trident.riptide_2",
            _ => "minecraft:item.trident.riptide_3",
        };
        let sound = session
            .registry
            .id("minecraft:sound_event", sound)
            .ok_or_else(|| invalid("missing Riptide sound"))?;
        let prior = self.flight_motion();
        let velocity = std::array::from_fn(|i| prior[i] + velocity[i]);
        self.set_flight_motion(velocity);
        session.tracked_motion(velocity, false)?;
        // The lift precedes the player's next pose update, so it must
        // clear the original (often standing) bounding box.
        if self.pose.grounded {
            let body = self.geometry().body(self.pose.pos);
            let lift = [0., f64::from(1.1999999f32), 0.];
            let query = body.swept(lift);
            let shapes = flight::shapes(session, query)?;
            let dy = move_with_step(body, lift, &shapes, true, 0.6)[1];
            self.apply_riptide_lift(dy);
        }
        self.release_shoulders(session)?;
        self.motion.spin = Some(Spin {
            slot,
            remaining: 20,
        });
        // finish_use clears only the use bit and sends the resulting
        // flags to the user. The roster carries the same flags to peers.
        self.life.flags |= SPIN_FLAG;
        self.resolve_stance(session)?;
        session
            .world
            .effects
            .player_source_sound(self.pose.pos, sound, session.slot.id);
        session.flush_effects(true)
    }

    fn apply_riptide_lift(&mut self, dy: f64) {
        self.pose.pos[1] =
            (self.pose.pos[1] + dy).clamp(-ENTITY_VERTICAL_LIMIT, ENTITY_VERTICAL_LIMIT);
        self.pose.grounded = false;
    }

    pub(in crate::play::game) fn tick_riptide(
        &mut self,
        session: &mut Session<'_>,
        mc136249: bool,
    ) -> io::Result<()> {
        if self.ride.is_some()
            || self.life.sleeping.is_some()
            || self.abilities.mode == GameMode::Spectator
            || self.spin_slot().is_none()
        {
            return self.end_riptide(session);
        }
        let Some(mut spin) = self.motion.spin else {
            return Ok(());
        };
        // LivingEntity sweeps the pre- and post-travel boxes from this
        // tick. Reuse the step if an Elytra already integrated the impulse.
        let step = if self.gliding() {
            self.motion.glide.step
        } else {
            self.flight_step(session, self.velocity, mc136249)?
        };
        let Some(step) = step else {
            return self.end_riptide(session);
        };
        spin.remaining -= 1;
        self.velocity = step.velocity;
        self.motion.spin = Some(spin);
        let bounds = self.geometry().body(self.pose.pos).swept(step.displacement);
        let contacts = if session
            .world
            .visual_settings()
            .dont_track_players_in_entity_tracking
        {
            Vec::new()
        } else {
            session.slot.spin_contacts(bounds)
        };
        let mobs = session.world.mob_snapshot(session.view.center);
        let living = mobs
            .iter()
            .flat_map(|group| group.iter())
            .filter(|m| m.health > 0. && bounds.intersects_entity(&m.body(m.pose.pos)))
            .map(|m| {
                (
                    m.id,
                    Some(crate::play::HitMob {
                        uuid: m.uuid,
                        kind: m.kind.id(),
                        pose: m.pose,
                        health: m.health,
                    }),
                )
            });
        for (id, mob) in contacts.into_iter().map(|id| (id, None)).chain(living) {
            if session.controls.is_some()
                && self
                    .life_event(session, PlayerControl::SpinAttack { id, mob })?
                    .cancelled
            {
                continue;
            }
            // Reuse the ordinary owner-side reach, PvP, shield, armor,
            // wear and damage checks. A veto skips just this target.
            self.attack_entity(session, id)?;
            if !self.dead() && !self.waiting {
                let recoil = self.flight_motion().map(|v| -0.2 * v);
                self.set_flight_motion(recoil);
                session.tracked_motion(recoil, false)?;
            }
            return self.end_riptide(session);
        }
        if spin.remaining == 0 || step.horizontal {
            self.end_riptide(session)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn end_riptide(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        if self.motion.spin.take().is_none() {
            return Ok(());
        }
        self.life.flags &= !SPIN_FLAG;
        session.conn.send(
            101,
            &crate::consumption::flags_packet(session.slot.id, self.life.flags),
        )?;
        if !self.waiting && !self.dead() {
            self.resolve_stance(session)?;
            session.publish(self);
        } else if self.motion.stance == Stance::SpinAttack {
            self.motion.stance = Stance::Standing;
        }
        Ok(())
    }
}

#[test]
fn riptide_lifts_above_the_old_ceiling_and_respects_entity_bounds() {
    let mut player = Player::default();
    for (y, expected) in [(513., 514.125), (19_999_999.5, 20_000_000.)] {
        player.pose.pos[1] = y;
        player.pose.grounded = true;
        player.apply_riptide_lift(1.125);
        assert_eq!(player.pose.pos[1], expected);
        assert!(!player.pose.grounded);
    }
}
