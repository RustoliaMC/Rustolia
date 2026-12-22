//! Kinetic weapon conditions use blocks per second along the attack ray.
use super::*;
use crate::item_behaviors_inventory::ItemId;

pub(in crate::play::game) struct Charge {
    pub(super) hand: Hand,
    pub(super) charge_ticks: i32,
    id: String,
    delay: i32,
    duration: i32,
    multiplier: f64,
    min_relative: f64,
    knockback: (i32, f64),
    dismount: (i32, f64),
    recent: Vec<(i32, i32)>,
}

impl Charge {
    pub(super) fn start(hand: Hand, stack: &Item) -> Option<Box<Self>> {
        if !stack.id.starts_with("minecraft:")
            || stack.count != 1
            || stack
                .components()
                .get("!minecraft:kinetic_weapon")
                .is_some()
        {
            return None;
        }
        let prototype = ItemId::by_name(&stack.id)?.item();
        let data: serde_json::Value =
            serde_json::from_str(prototype.component("kinetic_weapon")?).ok()?;
        let duration = |key: &str| i32::try_from(data[key]["max_duration_ticks"].as_i64()?).ok();
        let condition = |key: &str| Some((duration(key)?, data[key]["min_speed"].as_f64()?));
        Some(Box::new(Self {
            hand,
            charge_ticks: 0,
            id: stack.id.clone(),
            delay: i32::try_from(data["delay_ticks"].as_i64()?).ok()?,
            duration: duration("damage_conditions")?,
            multiplier: data["damage_multiplier"].as_f64()?,
            min_relative: data["damage_conditions"]["min_relative_speed"].as_f64()?,
            knockback: condition("knockback_conditions")?,
            dismount: condition("dismount_conditions")?,
            recent: Vec::new(),
        }))
    }

    pub(super) fn matches(&self, item: &Item) -> bool {
        self.id == item.id
            && item.count == 1
            && item.components().get("!minecraft:kinetic_weapon").is_none()
    }

    fn available(&self, entity: i32) -> bool {
        !self
            .recent
            .iter()
            .any(|&(id, until)| id == entity && until > self.charge_ticks)
    }

    fn record_hit(&mut self, entity: i32) {
        self.recent.retain(|&(_, until)| until > self.charge_ticks);
        self.recent.push((entity, self.charge_ticks + 10));
    }

    fn active(&self) -> bool {
        (0..self.duration).contains(&(self.charge_ticks - self.delay))
    }

    fn impact(&self, base_damage: f32, speed: f64, target: f64) -> Option<(f32, bool, bool)> {
        let relative = speed - target;
        if !self.active() || !relative.is_finite() || relative < self.min_relative {
            return None;
        }
        let meets = |(duration, threshold): (i32, f64)| {
            self.charge_ticks - self.delay < duration && speed >= threshold
        };
        let damage = base_damage + (relative * self.multiplier).floor() as f32;
        Some((damage, meets(self.knockback), meets(self.dismount)))
    }
}

fn lunge(level: u8, food: i32, blocked: bool, rotation: [f32; 2]) -> Option<([f64; 3], f32)> {
    if blocked || level == 0 || food <= 6 {
        return None;
    }
    let level = level.min(3);
    let [x, _, z] = crate::targeting::view_vector(rotation);
    let power = 0.458 * f64::from(level);
    Some(([x * power, 0., z * power], 4. * f32::from(level)))
}

impl Player {
    pub(in crate::play::game) fn spear_lunge(
        &mut self,
        session: &mut Session<'_>,
        level: u8,
    ) -> io::Result<()> {
        let blocked = self.motion.swimming
            || self.abilities.flying
            || self.gliding()
            || self.ride.is_some()
            || self.abilities.mode == GameMode::Spectator;
        let food = if self.abilities.mode == GameMode::Creative {
            20
        } else {
            self.life.state.food
        };
        let Some((impulse, exhaustion)) = lunge(level, food, blocked, self.pose.rotation) else {
            return Ok(());
        };
        if hazards::Contact::at(session, self, false)?.water {
            return Ok(());
        }
        let Some(item) = self.inventory[self.selected].as_ref() else {
            return Ok(());
        };
        let limit = crate::menu::metadata(session.registry, item)?.max_damage;
        let movement = self.attack.known_movement();
        self.wear_equipment(session, self.selected, 1, limit)?;
        if self.vulnerable() {
            self.exhaust(session, "ATTACK", exhaustion)?;
        }
        session.tracked_motion(std::array::from_fn(|i| movement[i] + impulse[i]), true)?;
        let key = format!("minecraft:item.spear.lunge_{}", level.min(3));
        if let Some(sound) = session.registry.id("minecraft:sound_event", &key) {
            session.world.effects.sound_at(
                self.pose.pos,
                sound,
                crate::protocol::sound::PLAYERS,
                1.,
                1.,
                None,
            );
        }
        Ok(())
    }

    pub(super) fn tick_spear(
        &mut self,
        session: &mut Session<'_>,
        charge: &mut Charge,
    ) -> io::Result<UseTick> {
        charge.charge_ticks += 1;
        if charge.charge_ticks >= 72000 {
            return Ok(UseTick::Cancelled);
        }
        let using = UseTick::Using { emit: false };
        if !charge.active() {
            return Ok(using);
        }
        let direction = crate::targeting::view_vector(self.pose.rotation);
        let project =
            |motion: [f64; 3]| 20. * (0..3).map(|i| direction[i] * motion[i]).sum::<f64>();
        let mut movement = self.attack.known_movement();
        if let Some(ride) = &self.ride
            && let Some(mount) = session
                .world
                .mob_snapshot(session.view.center)
                .iter()
                .flat_map(|group| group.iter())
                .find(|mob| mob.id == ride.vehicle_id())
        {
            movement = mount.pose.motion;
        }
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        let slot = self.hand_slot(charge.hand);
        let base_damage = self.base_attack_damage();
        for target in self.stab_targets(session) {
            if !charge.available(target.id) {
                continue;
            }
            charge.record_hit(target.id);
            let Some((damage, push, dismount)) =
                charge.impact(base_damage, project(movement), project(target.motion))
            else {
                continue;
            };
            let Some(item) = self.inventory[slot].as_ref().filter(|i| charge.matches(i)) else {
                return Ok(UseTick::Cancelled);
            };
            let limit = crate::menu::metadata(session.registry, item)?.max_damage;
            let hit = world::Hit {
                entity: target.id,
                player: session.slot.id,
                uuid: session.slot.profile_id,
                eye,
                reach: if self.abilities.mode == GameMode::Creative {
                    6.75
                } else {
                    4.75
                },
                damage,
                knockback: if push {
                    [0.4 * direction[0], 0.4 * direction[2]]
                } else {
                    [0.; 2]
                },
                sweep: None,
                critical: false,
                cooled: 1.,
                disable_shield: false,
            };
            let item = item.clone();
            let Some(outcome) = self.charged_spear_hit(session, &target, hit, &item)? else {
                continue;
            };
            if !outcome.hurt {
                continue;
            }
            let sound = if charge.id == "minecraft:wooden_spear" {
                "minecraft:item.spear_wood.hit"
            } else {
                "minecraft:item.spear.hit"
            };
            if let Some(sound) = session.registry.id("minecraft:sound_event", sound) {
                session.world.effects.sound_at(
                    outcome.center,
                    sound,
                    crate::protocol::sound::PLAYERS,
                    1.,
                    1.,
                    None,
                );
            }
            if dismount && let Some(rider) = target.rider {
                session.world.command_ride_mob(rider, None)?;
            }
            self.wear_equipment(session, slot, 1, limit)?;
            if self.inventory[slot].is_none() {
                return Ok(UseTick::Cancelled);
            }
        }
        Ok(using)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diamond_charge_uses_the_attack_damage_base() -> io::Result<()> {
        use crate::attributes::Key;

        let mut player = Player::default();
        let spear = Item::new("minecraft:diamond_spear", 1)?;
        let mut charge = Charge::start(Hand::Main, &spear).unwrap();
        charge.charge_ticks = charge.delay;
        player.inventory[player.selected] = Some(spear);

        assert_eq!(
            charge.impact(player.base_attack_damage(), 10., 0.).unwrap().0,
            11.
        );
        player.attributes.set(Key::AttackDamage, 3.5);
        assert_eq!(
            charge.impact(player.base_attack_damage(), 10., 0.).unwrap().0,
            13.5
        );
        Ok(())
    }

    #[test]
    fn spear_jab_and_charge_offer_damage_to_an_eligible_player() -> io::Result<()> {
        mining::tests::with_event_session(PlaySettings::default(), |player, session, _| {
            use crate::gamerules::{Rule, Value};

            player.abilities = PlayerAbilities::new(GameMode::Survival);
            player.pose = Pose {
                pos: [40.5, 65., 40.5],
                grounded: true,
                ..Default::default()
            };
            session.refresh(player)?;
            session.slot.set_mob_active(true);
            let victim = session
                .slot
                .roster
                .reserve(
                    session.world,
                    &Profile {
                        name: "Target".into(),
                        id: [8; 16],
                        properties: Vec::new(),
                    },
                )?
                .unwrap();
            let target_id = victim.id;
            let pose = Pose {
                pos: [40.5, 65., 43.5],
                ..player.pose
            };
            let stage = |victim: &Slot, mode| -> io::Result<()> {
                victim.stage(pose, Default::default(), mode, Default::default());
                let (send, receive) = std::sync::mpsc::channel();
                assert!(victim.entity_handle().execute(
                    2,
                    move |_| {
                        let _ = send.send(());
                    },
                    None
                ));
                receive
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(io::Error::other)
            };
            stage(&victim, GameMode::Spectator)?;
            victim.set_mob_active(true);
            assert!(player.stab_targets(session).is_empty());
            stage(&victim, GameMode::Survival)?;
            assert_eq!(
                player
                    .stab_targets(session)
                    .iter()
                    .map(|hit| hit.id)
                    .collect::<Vec<_>>(),
                [target_id]
            );

            let wall = [40, 66, 42];
            assert!(session.world.set_block(
                &session.view,
                wall,
                BlockState::new("minecraft:stone")
            )?);
            assert!(player.stab_targets(session).is_empty());
            assert!(session.world.set_block(
                &session.view,
                wall,
                BlockState::new("minecraft:air")
            )?);

            let mut item = Item::new("minecraft:netherite_spear", 1)?;
            item.remove_use_component("!minecraft:minimum_attack_charge", true);
            item.set_enchantment("sharpness", 3, session.registry)?;
            item.set_enchantment("smite", 3, session.registry)?;
            player.inventory[0] = Some(item.clone());
            let ready_charge = || {
                let mut charge = Charge::start(Hand::Main, &item).unwrap();
                charge.charge_ticks = charge.delay - 1;
                charge
            };
            player.attack.moved([0.; 3], [0., 0., 1.]);
            let pvp = |session: &Session<'_>, enabled| {
                session.level_time.edit_rules(
                    session.world,
                    session.slot.id,
                    vec![(Rule::Pvp, Value::Bool(enabled))],
                    false,
                )
            };
            pvp(session, false)?;
            player.stab_swing(session)?;
            player.tick_spear(session, &mut ready_charge())?;
            assert!(victim.incoming_hits.try_recv().is_err());
            pvp(session, true)?;

            let world = session.world;
            std::thread::scope(|scope| -> io::Result<()> {
                let receiver = scope.spawn(move || {
                    for charge in [false, true] {
                        let request = victim
                            .incoming_hits
                            .recv_timeout(Duration::from_secs(3))
                            .unwrap();
                        assert_eq!(request.hit.entity, target_id);
                        if charge {
                            assert_eq!(request.hit.damage, 27.);
                        } else {
                            assert!(request.hit.damage > 0.);
                        }
                        assert_eq!(
                            attack::weapon::received(world, &request).damage_type(),
                            "spear"
                        );
                        assert!(request.valid(&victim));
                        request.finish(Some(world::HitOutcome {
                            hurt: true,
                            lost: 1.,
                            center: pose.pos,
                            bounds: crate::play::roster::Metadata::default()
                                .geometry()
                                .body(pose.pos),
                            keep_charge: false,
                            grounded: true,
                        }));
                    }
                });
                player.stab_swing(session)?;
                let mut charge = ready_charge();
                player.tick_spear(session, &mut charge)?;
                assert!(!charge.available(target_id));
                receiver.join().unwrap();
                Ok(())
            })
        })
    }

    #[test]
    fn tier_windows_and_relative_speed() {
        for (name, delay) in [
            ("wooden", 15),
            ("stone", 14),
            ("copper", 13),
            ("iron", 12),
            ("golden", 14),
            ("diamond", 10),
            ("netherite", 8),
        ] {
            let stack = Item::new(&format!("minecraft:{name}_spear"), 1).unwrap();
            let mut charge = Charge::start(Hand::Main, &stack).unwrap();
            charge.charge_ticks = delay - 1;
            assert!(charge.impact(1., 20., 0.).is_none());
            charge.charge_ticks += 1;
            assert!(charge.impact(1., 10., 6.).is_none());
            assert!(
                charge.impact(1., 10., -5.).unwrap().0 > charge.impact(1., 10., 0.).unwrap().0
            );
            assert!(!charge.impact(1., charge.dismount.1 - 0.01, 0.).unwrap().2);
            assert!(charge.impact(1., charge.dismount.1, 0.).unwrap().2);
            charge.record_hit(1);
            assert!(!charge.available(1));
            assert!(charge.available(2));
            charge.charge_ticks += 10;
            assert!(charge.available(1));
            charge.charge_ticks = delay + charge.duration;
            assert!(!charge.active());
        }
        assert!(Charge::start(Hand::Main, &Item::new("minecraft:trident", 1).unwrap()).is_none());
    }

    #[test]
    fn lunge_requires_food_and_clear_stance() {
        assert!(lunge(1, 6, false, [0.; 2]).is_none());
        assert!(lunge(1, 7, true, [0.; 2]).is_none());
        assert!(lunge(0, 7, false, [0.; 2]).is_none());
        let ([_, y, z], cost) = lunge(3, 7, false, [0.; 2]).unwrap();
        assert_eq!((y, cost), (0., 12.));
        assert!((z - 1.374).abs() < 1e-5);
    }
}
