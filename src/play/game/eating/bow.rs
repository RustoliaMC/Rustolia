//! BowItem and ProjectileWeaponItem. Re-select ammunition on release:
//! an inventory change during the draw can change the projectile.
use super::*;
use crate::auxiliary::EntityPose;
use crate::crafting::fireworks::ROCKET;
use crate::physics::sin_cos_degrees;
use crate::protocol::sound;
use crate::random::RandomSource;
use crate::thrown::{Thrown, coating};

fn strength(ticks: u32) -> f32 {
    let t = ticks as f32 / 20.;
    ((t * t + t * 2.) / 3.).min(1.)
}

pub(super) struct Ammunition {
    pub(super) source: Option<usize>,
    pub(super) projectile: Item,
}

impl Player {
    pub(super) fn select_ammo(
        &self,
        weapon: &Item,
        mut ready: impl FnMut(&Item) -> io::Result<bool>,
    ) -> io::Result<Option<Ammunition>> {
        // A vetoed main-hand stack must not get a second chance in storage.
        let storage = (0..36).filter(|&slot| slot != self.selected);
        for slot in [40, self.selected].into_iter().chain(storage) {
            let Some(item) = &self.inventory[slot] else {
                continue;
            };
            let held = slot == 40 || slot == self.selected;
            let rocket = held && weapon.id == "minecraft:crossbow" && item.id == ROCKET;
            if (rocket || coating::item_id(item).is_some()) && ready(item)? {
                let mut projectile = item.clone();
                projectile.count = 1;
                return Ok(Some(Ammunition {
                    source: Some(slot),
                    projectile,
                }));
            }
        }
        if self.abilities.mode == GameMode::Creative {
            return Ok(Some(Ammunition {
                source: None,
                projectile: Item::new("minecraft:arrow", 1)?,
            }));
        }
        Ok(None)
    }

    pub(super) fn ready_projectile(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
    ) -> io::Result<Option<Ammunition>> {
        if session.world.copied() && !session.world.in_place_java() {
            return Ok(None);
        }
        let Some(weapon) = &self.inventory[slot] else {
            return Ok(None);
        };
        let mut vetoed = false;
        let ammo = self.select_ammo(weapon, |item| {
            if !super::crossbow::ammo_valid(session, item) {
                return Ok(false);
            }
            if session.controls.is_none() {
                return Ok(true);
            }
            let reply = self.life_event(
                session,
                PlayerControl::ReadyArrow {
                    bow: weapon.clone(),
                    projectile: item.clone(),
                },
            )?;
            vetoed |= reply.cancelled;
            Ok(!reply.cancelled)
        })?;
        if vetoed && ammo.is_none() {
            self.force_held_slot(session, slot)?;
        }
        Ok(ammo)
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
        let Some(Ammunition { source, projectile }) = self.ready_projectile(session, slot)? else {
            return Ok(());
        };
        let Some(id) = session.world.allocate_shot()? else {
            return Ok(());
        };
        let sound = session
            .registry
            .id("minecraft:sound_event", "minecraft:entity.arrow.shoot")
            .ok_or_else(|| invalid("missing bow release sound"))?;
        let creative = self.abilities.mode == GameMode::Creative;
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
        let spent = source.filter(|_| consume).map(|index| {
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
                    creative_only: !consume,
                },
            )?;
            match response.life {
                _ if response.cancelled => false,
                Some(LifeChange::Launch { edit, .. }) => shot.apply_launch(edit),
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
