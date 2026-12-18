//! BowItem and ProjectileWeaponItem. Re-select ammunition on release:
//! an inventory change during the draw can change the projectile.
use super::*;
use crate::auxiliary::EntityPose;
use crate::physics::sin_cos_degrees;
use crate::protocol::sound;
use crate::random::RandomSource;
use crate::thrown::{Thrown, coating};

fn strength(ticks: u32) -> f32 {
    let t = ticks as f32 / 20.;
    ((t * t + t * 2.) / 3.).min(1.)
}

impl Player {
    fn bow_ammo(&self) -> Option<usize> {
        // ProjectileWeaponItem.getHeldProjectile prioritizes offhand, then main.
        [40, self.selected].into_iter().chain(0..36).find(|&slot| {
            self.inventory[slot]
                .as_ref()
                .and_then(coating::item_id)
                .is_some()
        })
    }

    pub(super) fn can_draw_bow(&self, session: &Session<'_>) -> bool {
        if session.world.copied() && !session.world.in_place_java() {
            return false;
        }
        let Some(index) = self.bow_ammo() else {
            return self.abilities.mode == GameMode::Creative;
        };
        // Avoid consuming an arrow whose effects or custom components the
        // active projectile codec could not restore after a checkpoint.
        self.inventory[index].as_ref().is_some_and(|arrow| {
            coating::valid(arrow, session.world.brewing().map(Arc::as_ref))
                && crate::menu::metadata(session.registry, arrow).is_ok()
        })
    }

    pub(super) fn projectile_pose(&mut self, speed: f32) -> EntityPose {
        let [yaw, pitch] = self.pose.rotation;
        let (sy, cy) = sin_cos_degrees(yaw);
        let (sp, cp) = sin_cos_degrees(pitch);
        let direction = [-sy * cp, -sp, cy * cp].map(f64::from);
        let length = direction.iter().map(|a| a * a).sum::<f64>().sqrt();
        let shot = direction
            .map(|v| (v / length + self.random.triangle(0., 0.0172275)) * f64::from(speed));
        let mut inherited = self.attack.known_movement();
        if self.pose.grounded {
            inherited[1] = 0.;
        }
        let [x, y, z] = self.pose.pos;
        EntityPose {
            pos: [x, y + self.geometry().eye() - f64::from(0.1f32), z],
            motion: std::array::from_fn(|i| shot[i] + inherited[i]),
            rotation: crate::thrown::rotation(shot),
            grounded: false,
        }
    }

    pub(super) fn release_bow(
        &mut self,
        session: &mut Session<'_>,
        hand: Hand,
        elapsed: u32,
    ) -> io::Result<()> {
        let slot = self.hand_slot(hand);
        let force = strength(elapsed);
        if force < 0.1
            || self.waiting
            || self.dead()
            || self.has_transient_items()
            || self.abilities.mode == GameMode::Spectator
            || !self.can_draw_bow(session)
        {
            return Ok(());
        }
        let Some(bow) = self.inventory[slot]
            .as_ref()
            .filter(|i| i.id == "minecraft:bow")
            .cloned()
        else {
            return Ok(());
        };
        let meta = crate::menu::metadata(session.registry, &bow)?;
        let Some(id) = session.world.allocate_shot()? else {
            return Ok(());
        };
        let sound = session
            .registry
            .id("minecraft:sound_event", "minecraft:entity.arrow.shoot")
            .ok_or_else(|| invalid("missing bow release sound"))?;
        let ammo = self.bow_ammo();
        let creative = self.abilities.mode == GameMode::Creative;
        let projectile = match ammo.and_then(|index| self.inventory[index].as_ref()) {
            Some(stack) => {
                let mut item = stack.clone();
                item.count = 1;
                item
            }
            None if creative => Item::new("minecraft:arrow", 1)?,
            None => return Ok(()),
        };
        // Enchantments.INFINITY's AMMO_USE predicate matches Items.ARROW
        // only. Creative and Infinity copies aren't collectible in survival.
        let consume =
            !creative && (projectile.id != "minecraft:arrow" || bow.enchantment("infinity") == 0);
        let pose = self.projectile_pose(force * 3.);
        if pose.chunk() != session.view.center
            || pose.motion.iter().any(|v| !v.is_finite() || v.abs() > 16.)
        {
            return self.force_held_slot(session, slot);
        }
        let mut shot = Thrown::bow(
            id,
            session.slot.id,
            pose,
            bow.clone(),
            !consume,
            force == 1.,
            projectile.clone(),
        )?;
        // ProjectileWeaponItem.draw splits the ammo before shooting. Both
        // launch callbacks see that inventory. Cancelling either callback
        // skips the projectile and bow wear, but the draw still happened.
        let spent = ammo.filter(|_| consume).map(|index| {
            let original = self.inventory[index].as_ref().unwrap().clone();
            if original.count == 1 {
                self.inventory[index] = None;
            } else {
                self.inventory[index].as_mut().unwrap().count -= 1;
            }
            (index, original)
        });
        let launch = if session.controls.is_some() {
            let response = self.life_event(
                session,
                PlayerControl::Bow {
                    id,
                    uuid: shot.uuid,
                    pose,
                    hand: u8::from(hand == Hand::Off),
                    bow: bow.clone(),
                    projectile,
                    force,
                    consume,
                },
            )?;
            match response.life {
                _ if response.cancelled => false,
                Some(LifeChange::Launch { motion, .. })
                    if motion.iter().all(|v| v.abs() <= 16.) =>
                {
                    shot.pose.motion = motion;
                    true
                }
                None => true,
                _ => false,
            }
        } else {
            true
        };
        if launch
            && !session
                .world
                .launch_shot(&session.view, shot, session.slot.profile_id)?
        {
            // The region stopped accepting this shot. Roll back a local
            // publication failure independently of listener cancellation.
            if let Some((index, original)) = spent {
                self.inventory[index] = Some(original);
            }
            return self.sync_contents(session);
        }
        if let Some((index, _)) = spent {
            self.send_slot(session.conn, session.registry, index)?;
        }
        self.stats
            .increment(session, statistics::USED, "minecraft:bow", 1);
        let worn = launch && self.wear_and_break(session, slot, 1, meta.max_damage)?;
        let pitch = 1. / (self.random.next_float() * 0.4 + 1.2) + force * 0.5;
        session
            .world
            .effects
            .sound_at(self.pose.pos, sound, sound::PLAYERS, 1., pitch, None);
        session.flush_effects(true)?;
        self.complete_item_action(session, slot, &bow, None)?;
        if worn {
            self.sync_inventory_hand(session, slot, false)?;
        }
        session.refresh(self)
    }
}
