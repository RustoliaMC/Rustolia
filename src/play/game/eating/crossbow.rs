//! Live crossbows load from the player's current inventory and fire the
//! payload saved in the held stack on the next use.
use super::*;
use crate::auxiliary::EntityPose;
use crate::crafting::fireworks::{FIREWORKS, Fireworks, ROCKET};
use crate::item_behaviors_inventory::{CrossbowItem, charged};
use crate::physics::sin_cos_degrees;
use crate::random::RandomSource;
use crate::thrown::{Thrown, coating};

const ID: &str = "minecraft:crossbow";

pub(super) fn ammo_valid(session: &Session<'_>, item: &Item) -> bool {
    charged::accepts(&item.id)
        && crate::menu::metadata(session.registry, item).is_ok()
        && (item.id == ROCKET || coating::valid(item, session.world.brewing().map(Arc::as_ref)))
}

fn charge_duration(item: &Item) -> u32 {
    CrossbowItem::get_charge_duration(item.enchantment("quick_charge").min(3))
}

struct Charge {
    weapon: Item,
    debit: Option<usize>,
    play_end: bool,
}

impl Charge {
    fn apply(self, inventory: &mut crate::menu::Inventory, slot: usize) {
        inventory[slot] = Some(self.weapon);
        if let Some(source) = self.debit {
            let ammo = inventory[source].as_mut().unwrap();
            ammo.count -= 1;
            if ammo.count == 0 {
                inventory[source] = None;
            }
        }
    }
}

fn draw_charge(
    weapon: &Item,
    creative: bool,
    reply: ControlReply,
    select: impl FnOnce() -> io::Result<Option<bow::Ammunition>>,
) -> io::Result<Option<Charge>> {
    if reply.cancelled {
        return Ok(None);
    }
    let consume = match reply.life {
        Some(LifeChange::LoadCrossbow { consume }) => consume,
        None => true,
        _ => return Ok(None),
    };
    let Some(bow::Ammunition { source, projectile }) = select()? else {
        return Ok(None);
    };
    let debit = source.filter(|_| consume && !creative);
    let mut ammo = vec![(projectile.clone(), debit.is_none())];
    if weapon.enchantment("multishot") > 0 {
        ammo.extend([(projectile.clone(), true), (projectile, true)]);
    }
    Ok(Some(Charge {
        weapon: charged::write(weapon, &ammo)?,
        debit,
        play_end: consume,
    }))
}

struct CrossbowShot {
    item: Item,
    creative_only: bool,
    pose: EntityPose,
    pitch: f32,
}

impl Player {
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
        Ok(self
            .ready_projectile(session, slot)?
            .is_some()
            .then_some(Active::Crossbow { hand, elapsed: 0 }))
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

    fn load_crossbow(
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
        let weapon = weapon.clone();
        let reply = if session.controls.is_some() {
            self.life_event(
                session,
                PlayerControl::LoadCrossbow {
                    crossbow: weapon.clone(),
                    off_hand: slot == 40,
                },
            )?
        } else {
            ControlReply::default()
        };
        let creative = self.abilities.mode == GameMode::Creative;
        let cancelled = reply.cancelled;
        let Some(charge) =
            draw_charge(&weapon, creative, reply, || self.ready_projectile(session, slot))?
        else {
            if cancelled {
                self.force_held_slot(session, slot)?;
            }
            return Ok(false);
        };
        if crate::menu::metadata(session.registry, &charge.weapon).is_err() {
            return Ok(false);
        }
        let Charge { debit, play_end, .. } = charge;
        charge.apply(&mut self.inventory, slot);
        if let Some(source) = debit {
            self.send_slot(session.conn, session.registry, source)?;
        }
        self.send_slot(session.conn, session.registry, slot)?;
        self.sync_inventory_hand(session, slot, false)?;
        if play_end {
            let pitch = 1. / (self.random.next_float() * 0.5 + 1.) + 0.2;
            self.crossbow_sound(session, "minecraft:item.crossbow.loading_end", 1., pitch);
            session.flush_effects(true)?;
        }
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
        self.crossbow_volley(
            slot,
            cleared.clone(),
            ammo,
            session,
            |player, session, shot| player.launch_crossbow(session, hand, shot),
            |player, session, amount| {
                player.wear_and_break(session, slot, amount, meta.max_damage)?;
                Ok(())
            },
        )?;
        let fired = self.inventory[slot].clone().unwrap_or(cleared);
        self.advance_with_item(session, &fired, |item| {
            crate::triggers::TriggerEvent::ShotCrossbow { item }
        })?;
        self.stats.increment(session, statistics::USED, ID, 1);
        session.flush_effects(true)?;
        self.complete_item_action(session, slot, &weapon, None)?;
        self.sync_inventory_hand(session, slot, false)?;
        session.refresh(self)
    }

    fn crossbow_volley<C>(
        &mut self,
        slot: usize,
        cleared: Item,
        ammo: Vec<(Item, bool)>,
        context: &mut C,
        mut launch: impl FnMut(&mut Self, &mut C, CrossbowShot) -> io::Result<bool>,
        mut wear: impl FnMut(&mut Self, &mut C, u32) -> io::Result<()>,
    ) -> io::Result<()> {
        self.inventory[slot] = Some(cleared);
        let speed = if ammo.iter().any(|(item, _)| item.id == ROCKET) {
            CrossbowItem::FIREWORK_POWER
        } else {
            CrossbowItem::ARROW_POWER
        };
        let [yaw, pitch] = self.pose.rotation;
        let (sy, cy) = sin_cos_degrees(yaw);
        let (sp, cp) = sin_cos_degrees(pitch);
        let aim = [-sy * cp, -sp, cy * cp].map(f64::from);
        let up = [-sy * sp, cp, cy * sp].map(f64::from);
        let [x, y, z] = self.pose.pos;
        let eye = y + self.geometry().eye();
        let angles = charged::angles(ammo.len());
        for (index, ((item, intangible), &angle)) in ammo.into_iter().zip(angles).enumerate() {
            // Projectile.shoot rotates around local up and inherits no movement.
            let motion = CrossbowItem::shot_velocity(aim, up, angle, speed, 1., || {
                self.random.next_double()
            });
            let offset = if item.id == ROCKET { 0.15f32 } else { 0.1f32 };
            let pose = EntityPose {
                pos: [x, eye - f64::from(offset), z],
                motion,
                rotation: crate::thrown::rotation(motion),
                grounded: false,
            };
            let sample = if index == 0 {
                0.
            } else {
                self.random.next_float()
            };
            let cost = charged::wear(&item);
            let shot = CrossbowShot {
                item,
                creative_only: intangible || self.abilities.mode == GameMode::Creative,
                pose,
                pitch: CrossbowItem::shot_pitch(index, sample),
            };
            if !launch(self, context, shot)? {
                break;
            }
            // Apply the listener-adjusted damage before preparing another shot.
            wear(self, context, cost)?;
            if self.inventory[slot].is_none() {
                break;
            }
        }
        Ok(())
    }

    fn launch_crossbow(
        &mut self,
        session: &mut Session<'_>,
        hand: Hand,
        projectile: CrossbowShot,
    ) -> io::Result<bool> {
        let CrossbowShot {
            item,
            pose,
            pitch,
            creative_only,
        } = projectile;
        if pose.chunk() != session.view.center
            || pose.motion.iter().any(|v| !v.is_finite() || v.abs() > 16.)
        {
            return Ok(false);
        }
        let Some(id) = session.world.allocate_shot()? else {
            return Ok(false);
        };
        let weapon = self.inventory[self.hand_slot(hand)].as_ref().unwrap();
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
                weapon.clone(),
                creative_only,
                true,
                item.clone(),
            )?
        };
        self.crossbow_sound(session, "minecraft:item.crossbow.shoot", 1., pitch);
        if session.controls.is_some() {
            let event = if let crate::thrown::Kind::Firework { lifetime, .. } = shot.kind {
                PlayerControl::RocketLaunch {
                    id,
                    uuid: shot.uuid,
                    pose,
                    item,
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
                    projectile: item,
                    force: 1.,
                    consume: false,
                    creative_only,
                }
            };
            let result = self.life_event(session, event)?;
            if result.cancelled {
                return Ok(false);
            }
            match result.life {
                Some(LifeChange::Launch { edit, .. }) if shot.apply_launch(edit) => {}
                None => {}
                _ => return Ok(false),
            }
        }
        session
            .world
            .launch_shot(&session.view, shot, session.slot.profile_id)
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
    assert_eq!(charged::wear(&ammo[0].0), 3);
    assert_eq!(charged::write(&loaded, &[])?, crossbow);
    let arrow = Item::new("minecraft:spectral_arrow", 1)?;
    assert_eq!(charged::wear(&arrow), 1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::armor::wear::Wear;

    fn survival() -> Player {
        Player {
            abilities: PlayerAbilities::new(GameMode::Survival),
            selected: 6,
            ..Player::default()
        }
    }

    fn multishot() -> io::Result<Item> {
        let mut weapon = Item::new(ID, 1)?;
        weapon.set_exact_levels(
            crate::enchantments::ACTIVE,
            [("minecraft:multishot", crate::nbt::Tag::Int(1))]
                .into_iter()
                .collect(),
        );
        Ok(weapon)
    }

    #[test]
    fn storage_rockets_are_never_candidates_and_held_rockets_keep_components() -> io::Result<()> {
        let mut player = survival();
        let weapon = Item::new(ID, 1)?;
        player.inventory[40] = Some(weapon.clone());
        player.inventory[0] = Some(Item::new(ROCKET, 3)?);
        player.inventory[9] = Some(Item::new(ROCKET, 4)?);
        assert!(
            player
                .select_ammo(&weapon, |_| panic!("stored rocket"))?
                .is_none()
        );
        player.inventory[1] = Some(Item::new("spectral_arrow", 3)?);
        assert_eq!(
            player.select_ammo(&weapon, |_| Ok(true))?.unwrap().source,
            Some(1)
        );

        let mut rocket = Item::new(ROCKET, 2)?;
        rocket.set_custom_name(Some("Signal"))?;
        rocket.set_fireworks(&Fireworks {
            flight_duration: 3,
            ..Default::default()
        })?;
        player.inventory[6] = Some(rocket.clone());
        let charge = draw_charge(&weapon, false, ControlReply::default(), || {
            player.select_ammo(&weapon, |_| Ok(true))
        })?
        .unwrap();
        assert_eq!(charge.debit, Some(6));
        assert!(crate::menu::supported(&charge.weapon));
        charge.apply(&mut player.inventory, 40);
        rocket.count = 1;
        assert_eq!(player.inventory[6].as_ref(), Some(&rocket));
        assert_eq!(
            charged::read(player.inventory[40].as_ref().unwrap())?,
            [(rocket, false)]
        );
        assert_eq!(player.inventory[0], Some(Item::new(ROCKET, 3)?));
        assert_eq!(player.inventory[1], Some(Item::new("spectral_arrow", 3)?));
        Ok(())
    }

    #[test]
    fn held_ammo_precedes_storage_and_only_crossbows_offer_rockets() -> io::Result<()> {
        let mut player = survival();
        player.inventory[40] = Some(Item::new(ROCKET, 2)?);
        player.inventory[6] = Some(Item::new("tipped_arrow", 4)?);
        player.inventory[0] = Some(Item::new("arrow", 1)?);
        let crossbow = Item::new(ID, 1)?;
        let bow = Item::new("bow", 1)?;
        assert_eq!(
            player.select_ammo(&crossbow, |_| Ok(true))?.unwrap().source,
            Some(40)
        );
        let selected = player
            .select_ammo(&bow, |item| {
                assert_ne!(item.id, ROCKET);
                Ok(true)
            })?
            .unwrap();
        assert_eq!(selected.source, Some(6));
        Ok(())
    }

    #[test]
    fn bow_readiness_veto_advances_once_and_release_selects_again() -> io::Result<()> {
        let mut player = survival();
        let bow = Item::new("bow", 1)?;
        player.inventory[6] = Some(bow.clone());
        player.inventory[40] = Some(Item::new("spectral_arrow", 3)?);
        player.inventory[0] = Some(Item::new("arrow", 2)?);
        let mut seen = Vec::new();
        let first = player
            .select_ammo(&bow, |item| {
                seen.push(item.count);
                Ok(item.id == "minecraft:arrow")
            })?
            .unwrap();
        assert_eq!(seen, [3, 2]);
        assert_eq!(first.source, Some(0));
        assert_eq!(first.projectile, Item::new("arrow", 1)?);
        player.inventory[40] = Some(Item::new("tipped_arrow", 1)?);
        let release = player.select_ammo(&bow, |_| Ok(true))?.unwrap();
        assert_eq!(release.source, Some(40));
        assert_eq!(release.projectile, Item::new("tipped_arrow", 1)?);
        assert!(player.select_ammo(&bow, |_| Ok(false))?.is_none());
        player.abilities.mode = GameMode::Creative;
        let fallback = player.select_ammo(&bow, |_| Ok(false))?.unwrap();
        assert_eq!(fallback.source, None);
        assert_eq!(fallback.projectile, Item::new("arrow", 1)?);
        Ok(())
    }

    #[test]
    fn load_veto_precedes_final_ammo_selection() -> io::Result<()> {
        let weapon = multishot()?;
        let veto = ControlReply {
            cancelled: true,
            life: Some(LifeChange::LoadCrossbow { consume: true }),
            ..Default::default()
        };
        let result = draw_charge(&weapon, false, veto, || panic!("readiness after load veto"))?;
        assert!(result.is_none());
        assert!(charged::read(&weapon)?.is_empty());
        Ok(())
    }

    #[test]
    fn multishot_load_only_debits_an_approved_survival_draw() -> io::Result<()> {
        for (creative, consume) in [(false, true), (false, false), (true, true)] {
            let mut player = survival();
            if creative {
                player.abilities.mode = GameMode::Creative;
            }
            let weapon = multishot()?;
            player.inventory[6] = Some(weapon.clone());
            player.inventory[40] = Some(Item::new(ROCKET, 1)?);
            let mut arrow = Item::new("spectral_arrow", 1)?;
            arrow.set_custom_name(Some("Beacon"))?;
            player.inventory[9] = Some(arrow.clone());
            let reply = ControlReply {
                life: Some(LifeChange::LoadCrossbow { consume }),
                ..Default::default()
            };
            let charge = draw_charge(&weapon, creative, reply, || {
                player.select_ammo(&weapon, |item| Ok(item.id != ROCKET))
            })?
            .unwrap();
            assert_eq!(charge.play_end, consume);
            assert!(crate::menu::supported(&charge.weapon));
            charge.apply(&mut player.inventory, 6);
            let free = creative || !consume;
            assert_eq!(player.inventory[9], free.then(|| arrow.clone()));
            assert_eq!(player.inventory[40], Some(Item::new(ROCKET, 1)?));
            let loaded = player.inventory[6].as_ref().unwrap();
            assert_eq!(
                charged::read(loaded)?,
                [(arrow.clone(), free), (arrow.clone(), true), (arrow, true)]
            );
        }
        Ok(())
    }

    #[test]
    fn vertical_multishot_has_local_spread_and_indexed_sound_without_movement() -> io::Result<()> {
        let fire = |movement| -> io::Result<Vec<(EntityPose, f32)>> {
            let mut player = survival();
            player.pose.rotation = [0., -90.];
            player.pose.grounded = false;
            player.attack.moved([0.; 3], movement);
            let ammo = vec![(Item::new("arrow", 1)?, false); 3];
            let mut shots = Vec::new();
            player.crossbow_volley(
                6,
                multishot()?,
                ammo,
                &mut shots,
                |player, shots, shot| {
                    assert_eq!(player.pose.rotation, [0., -90.]);
                    shots.push((shot.pose, shot.pitch));
                    Ok(true)
                },
                |_, _, _| Ok(()),
            )?;
            Ok(shots)
        };
        let shots = fire([1.25, 0.5, -0.75])?;
        assert_eq!(shots, fire([0.; 3])?);
        assert_eq!(shots.len(), 3);
        assert!(shots[0].0.motion[0].abs() < 0.06);
        assert!(shots[1].0.motion[0] < -0.48);
        assert!(shots[2].0.motion[0] > 0.48);
        assert!(shots.iter().all(|(pose, _)| pose.motion[1] > 3.));
        assert_eq!(shots[0].1, 1.);
        assert!((1.06..1.19).contains(&shots[1].1));
        assert!((0.86..0.99).contains(&shots[2].1));
        Ok(())
    }

    #[test]
    fn one_remaining_durability_stops_multishot_after_one_launch() -> io::Result<()> {
        for (id, cost) in [("arrow", 1), (ROCKET, 3)] {
            let mut player = survival();
            let mut weapon = multishot()?;
            weapon.set_damage(464)?;
            let ammo = vec![(Item::new(id, 1)?, false); 3];
            player.inventory[6] = Some(charged::write(&weapon, &ammo)?);
            let mut launches = 0;
            player.crossbow_volley(
                6,
                weapon,
                ammo,
                &mut launches,
                |player, launches, _| {
                    assert!(charged::read(player.inventory[6].as_ref().unwrap())?.is_empty());
                    *launches += 1;
                    Ok(true)
                },
                |player, launches, amount| {
                    assert_eq!(*launches, 1);
                    assert_eq!(amount, cost);
                    let wear = Wear {
                        slot: 6,
                        amount,
                        max_damage: 465,
                        armor: false,
                    };
                    wear.apply(&mut player.inventory, &mut player.random, |_, _, _| Ok(None))?;
                    Ok(())
                },
            )?;
            assert_eq!(launches, 1);
            assert!(player.inventory[6].is_none());
        }
        Ok(())
    }

    #[test]
    fn cancelled_shot_keeps_prior_wear_and_never_restores_the_charge() -> io::Result<()> {
        for cancel_at in [0, 1] {
            let mut player = survival();
            let weapon = multishot()?;
            let ammo = vec![(Item::new("arrow", 1)?, false); 3];
            player.inventory[40] = Some(charged::write(&weapon, &ammo)?);
            let mut observed = Vec::new();
            player.crossbow_volley(
                40,
                weapon,
                ammo,
                &mut observed,
                |player, observed, _| {
                    let current = player.inventory[40].as_ref().unwrap();
                    assert!(charged::read(current)?.is_empty());
                    observed.push(current.damage());
                    Ok(current.damage() != cancel_at)
                },
                |player, _, amount| {
                    let current = player.inventory[40].as_mut().unwrap();
                    current.set_damage(current.damage() + amount)
                },
            )?;
            assert_eq!(observed, (0..=cancel_at).collect::<Vec<_>>());
            let current = player.inventory[40].as_ref().unwrap();
            assert_eq!(current.damage(), cancel_at);
            assert!(charged::read(current)?.is_empty());
        }
        Ok(())
    }
}
