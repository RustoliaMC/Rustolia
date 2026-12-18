//! Live crossbows load from the player's current inventory and fire the
//! payload saved in the held stack on the next use.
use super::*;
use crate::crafting::fireworks::{FIREWORKS, Fireworks, ROCKET};
use crate::item_behaviors_inventory::{CrossbowItem, charged};
use crate::random::RandomSource;
use crate::thrown::{Thrown, coating};

const ID: &str = "minecraft:crossbow";

fn ammo_valid(session: &Session<'_>, item: &Item) -> bool {
    charged::accepts(&item.id)
        && crate::menu::metadata(session.registry, item).is_ok()
        && (item.id == ROCKET || coating::valid(item, session.world.brewing().map(Arc::as_ref)))
}

fn charge_duration(item: &Item) -> u32 {
    CrossbowItem::get_charge_duration(item.enchantment("quick_charge").min(3))
}

impl Player {
    fn crossbow_ammo(&self, session: &Session<'_>) -> Option<usize> {
        std::iter::once(40).chain(0..36).find(|&slot| {
            self.inventory[slot]
                .as_ref()
                .is_some_and(|item| ammo_valid(session, item))
        })
    }

    pub(super) fn use_crossbow(
        &mut self,
        session: &mut Session<'_>,
        hand: Hand,
    ) -> io::Result<Option<Active>> {
        if self.waiting || (session.world.copied() && !session.world.in_place_java()) {
            return Ok(None);
        }
        let slot = self.hand_slot(hand);
        let item = self.inventory[slot].as_ref().unwrap();
        let Ok(ammo) = charged::read(item) else {
            return Ok(None);
        };
        if !ammo.is_empty() {
            self.fire_crossbow(session, hand, ammo)?;
            return Ok(None);
        }
        Ok(
            (self.crossbow_ammo(session).is_some() || self.abilities.mode == GameMode::Creative)
                .then_some(Active::Crossbow { hand, elapsed: 0 }),
        )
    }

    fn crossbow_sound(&self, session: &Session<'_>, name: &str, volume: f32, pitch: f32) {
        if let Some(sound) = session.registry.id("minecraft:sound_event", name) {
            session.world.effects.sound_at(
                self.pose.pos,
                sound,
                crate::protocol::sound::PLAYERS,
                volume,
                pitch,
                None,
            );
        }
    }

    pub(super) fn tick_crossbow(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        elapsed: &mut u32,
    ) -> io::Result<bool> {
        let item = self.inventory[slot].as_ref().unwrap();
        let duration = charge_duration(item);
        let quick = item.enchantment("quick_charge");
        *elapsed += 1;
        let sound = if *elapsed == duration.div_ceil(5) {
            Some(match quick {
                0 => "minecraft:item.crossbow.loading_start",
                1 => "minecraft:item.crossbow.quick_charge_1",
                2 => "minecraft:item.crossbow.quick_charge_2",
                _ => "minecraft:item.crossbow.quick_charge_3",
            })
        } else if quick == 0 && *elapsed == duration.div_ceil(2) {
            Some("minecraft:item.crossbow.loading_middle")
        } else {
            None
        };
        if let Some(sound) = sound {
            self.crossbow_sound(session, sound, 0.5, 1.);
            session.flush_effects(true)?;
        }
        self.load_crossbow(session, slot, *elapsed)
    }

    pub(super) fn load_crossbow(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        elapsed: u32,
    ) -> io::Result<bool> {
        let Some(weapon) = self.inventory[slot].as_ref().filter(|item| item.id == ID) else {
            return Ok(false);
        };
        if elapsed < charge_duration(weapon)
            || !charged::read(weapon).is_ok_and(|ammo| ammo.is_empty())
        {
            return Ok(false);
        }
        let source = self.crossbow_ammo(session);
        let creative = self.abilities.mode == GameMode::Creative;
        let mut projectile = match source {
            Some(index) => self.inventory[index].as_ref().unwrap().clone(),
            None if creative => Item::new("minecraft:arrow", 1)?,
            None => return Ok(false),
        };
        projectile.count = 1;
        let mut ammo = vec![(projectile.clone(), creative)];
        if weapon.enchantment("multishot") > 0 {
            ammo.extend([(projectile.clone(), true), (projectile, true)]);
        }
        let loaded = charged::write(weapon, &ammo)?;
        if crate::menu::metadata(session.registry, &loaded).is_err() {
            return Ok(false);
        }
        self.inventory[slot] = Some(loaded);
        if let Some(source) = source.filter(|_| !creative) {
            let ammo = self.inventory[source].as_mut().unwrap();
            ammo.count -= 1;
            if ammo.count == 0 {
                self.inventory[source] = None;
            }
            self.send_slot(session.conn, session.registry, source)?;
        }
        self.send_slot(session.conn, session.registry, slot)?;
        self.sync_inventory_hand(session, slot, false)?;
        let pitch = 1. / (self.random.next_float() * 0.5 + 1.) + 0.2;
        self.crossbow_sound(session, "minecraft:item.crossbow.loading_end", 1., pitch);
        session.flush_effects(true)?;
        session.refresh(self)?;
        Ok(true)
    }

    fn fire_crossbow(
        &mut self,
        session: &mut Session<'_>,
        hand: Hand,
        ammo: Vec<(Item, bool)>,
    ) -> io::Result<()> {
        let slot = self.hand_slot(hand);
        let weapon = self.inventory[slot].as_ref().unwrap().clone();
        if !ammo.iter().all(|(item, _)| ammo_valid(session, item)) {
            return self.force_held_slot(session, slot);
        }
        let cleared = charged::write(&weapon, &[])?;
        let meta = crate::menu::metadata(session.registry, &cleared)?;
        let speed = if ammo.iter().any(|(item, _)| item.id == ROCKET) {
            CrossbowItem::FIREWORK_POWER
        } else {
            CrossbowItem::ARROW_POWER
        };
        let mut shots = Vec::with_capacity(ammo.len());
        for ((item, intangible), angle) in ammo.iter().zip(charged::angles(ammo.len())) {
            let Some(id) = session.world.allocate_shot()? else {
                return Ok(());
            };
            let yaw = self.pose.rotation[0];
            self.pose.rotation[0] = yaw + angle;
            let pose = self.projectile_pose(speed);
            self.pose.rotation[0] = yaw;
            if pose.chunk() != session.view.center
                || pose.motion.iter().any(|v| !v.is_finite() || v.abs() > 16.)
            {
                return self.force_held_slot(session, slot);
            }
            let mut shot = if item.id == ROCKET {
                let duration = item
                    .components()
                    .get(FIREWORKS)
                    .and_then(Fireworks::parse)
                    .map_or(1, |fireworks| fireworks.flight_duration);
                let (uuid, _, lifetime) = Thrown::rocket_trajectory(pose.pos, duration)?;
                let mut shot =
                    Thrown::firework(id, uuid, session.slot.id, item.clone(), pose, lifetime)?;
                shot.shot_at_angle = true;
                shot
            } else {
                Thrown::bow(
                    id,
                    session.slot.id,
                    pose,
                    cleared.clone(),
                    *intangible || self.abilities.mode == GameMode::Creative,
                    true,
                    item.clone(),
                )?
            };
            if session.controls.is_some() {
                let event = if let crate::thrown::Kind::Firework { lifetime, .. } = shot.kind {
                    PlayerControl::RocketLaunch {
                        id,
                        uuid: shot.uuid,
                        pose,
                        item: item.clone(),
                        off_hand: hand == Hand::Off,
                        lifetime,
                    }
                } else {
                    PlayerControl::Bow {
                        id,
                        uuid: shot.uuid,
                        pose,
                        hand: u8::from(hand == Hand::Off),
                        bow: weapon.clone(),
                        projectile: item.clone(),
                        force: 1.,
                        consume: false,
                    }
                };
                let result = self.life_event(session, event)?;
                if result.cancelled {
                    continue;
                }
                match result.life {
                    Some(LifeChange::Launch { motion, .. })
                        if motion.iter().all(|v| v.is_finite() && v.abs() <= 16.) =>
                    {
                        shot.pose.motion = motion;
                    }
                    None => {}
                    _ => continue,
                }
            }
            shots.push(shot);
        }
        let mut launched = false;
        for shot in shots {
            if !session
                .world
                .launch_shot(&session.view, shot, session.slot.profile_id)?
            {
                break;
            }
            if !launched {
                self.inventory[slot] = Some(cleared.clone());
                launched = true;
            }
        }
        if !launched {
            return self.force_held_slot(session, slot);
        }
        // CrossbowItem.getDurabilityUse charges 3 per firework and 1 per arrow.
        self.wear_and_break(session, slot, charged::wear(&ammo), meta.max_damage)?;
        self.stats.increment(session, statistics::USED, ID, 1);
        self.crossbow_sound(session, "minecraft:item.crossbow.shoot", 1., 1.);
        session.flush_effects(true)?;
        self.complete_item_action(session, slot, &weapon, None)?;
        self.sync_inventory_hand(session, slot, false)?;
        session.refresh(self)
    }
}

#[test]
fn crossbow_load_preserves_ammo_payload_and_spread() -> io::Result<()> {
    let crossbow = Item::new(ID, 1)?;
    assert_eq!(charge_duration(&crossbow), 25);
    assert_eq!(CrossbowItem::get_charge_duration(3), 10);
    let rocket = Item::new(ROCKET, 1)?;
    let ammo = vec![
        (rocket.clone(), false),
        (rocket.clone(), true),
        (rocket, true),
    ];
    let loaded = charged::write(&crossbow, &ammo)?;
    assert_eq!(charged::read(&loaded)?, ammo);
    assert_eq!(charged::angles(ammo.len()), &[0., -10., 10.]);
    assert_eq!(charged::wear(&ammo), 9);
    assert_eq!(charged::write(&loaded, &[])?, crossbow);
    let arrow = Item::new("minecraft:spectral_arrow", 1)?;
    assert_eq!(charged::wear(&[(arrow.clone(), false)]), 1);
    assert_eq!(
        charged::wear(&[(arrow.clone(), false), (arrow.clone(), true), (arrow, true)]),
        3
    );
    Ok(())
}
