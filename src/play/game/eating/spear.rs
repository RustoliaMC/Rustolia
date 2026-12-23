//! Kinetic weapon conditions use blocks per second along the attack ray.
use super::*;
use crate::item_behaviors_inventory::ItemId;
use crate::item_components_crafting::component::{KineticWeapon, Stab};

pub(in crate::play::game) struct Charge {
    pub(super) hand: Hand,
    pub(super) charge_ticks: i32,
    id: String,
    weapon: KineticWeapon,
    recent: Vec<(i32, i64)>,
    living_contacts: std::collections::HashSet<i32>,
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
        let weapon = serde_json::from_str(prototype.component("kinetic_weapon")?).ok()?;
        Some(Box::new(Self {
            hand,
            charge_ticks: 0,
            id: stack.id.clone(),
            weapon,
            recent: Vec::new(),
            living_contacts: Default::default(),
        }))
    }

    pub(super) fn matches(&self, item: &Item) -> bool {
        self.id == item.id
            && item.count == 1
            && item.components().get("!minecraft:kinetic_weapon").is_none()
    }

    fn available(&self, entity: i32, now: i64) -> bool {
        !self
            .recent
            .iter()
            .any(|&(id, until)| id == entity && until > now)
    }

    // A change to the use timer must not rewind or skip contact cooldowns.
    fn contact(
        &mut self,
        entity: i32,
        now: i64,
        base_damage: f32,
        speed: f64,
        target: f64,
    ) -> Option<Stab> {
        if self.charge_ticks < self.weapon.delay_ticks || !self.available(entity, now) {
            return None;
        }
        self.recent.retain(|&(_, until)| until > now);
        let until = now.saturating_add(i64::from(self.weapon.contact_cooldown_ticks));
        self.recent.push((entity, until));
        self.impact(base_damage, speed, target)
    }

    fn impact(&self, base_damage: f32, speed: f64, target: f64) -> Option<Stab> {
        if !(speed - target).is_finite() {
            return None;
        }
        self.weapon
            .stab(self.charge_ticks, speed, target, true, f64::from(base_damage))
    }
}

impl world::Hit {
    pub(in crate::play) fn spear_push(
        &self,
        [x, y, z]: [f64; 3],
        grounded: bool,
        scale: f64,
    ) -> [f64; 3] {
        let [dx, dz] = self.knockback;
        let length = dx.hypot(dz);
        if scale <= 0. || length == 0. {
            return [x, y, z];
        }
        let power = f64::from(0.4_f32) * scale;
        [
            x * 0.5 + dx / length * power,
            if grounded { (y * 0.5 + power).min(0.4) } else { y },
            z * 0.5 + dz / length * power,
        ]
    }
}

fn lunge_effects(power: i32, rotation: [f32; 2]) -> ([f64; 3], f32, i32) {
    let [x, _, z] = crate::targeting::view_vector(rotation);
    let additional_levels = power.wrapping_sub(1);
    let impulse = f64::from(0.458_f32 + 0.458_f32 * additional_levels as f32);
    let exhaustion = 4. + 4. * additional_levels as f32;
    (
        [x * impulse, 0., z * impulse],
        exhaustion,
        additional_levels.clamp(0, 2) + 1,
    )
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
        if blocked || level == 0 || food <= 6 || hazards::Contact::at(session, self, false)?.water {
            return Ok(());
        }
        let Some(item) = self.inventory[self.selected].as_ref() else {
            return Ok(());
        };
        let mut power = i32::from(level);
        if let Some(handler) = session.world.paper_events.lunge.clone() {
            session.publish(self);
            let actor = session.slot.actor();
            let Some(replacement) = session
                .slot
                .on_owner(&session.world.live, move || handler(actor, power))?
            else {
                return Ok(());
            };
            power = replacement;
        }
        let (impulse, exhaustion, sound_level) = lunge_effects(power, self.pose.rotation);
        let limit = crate::menu::metadata(session.registry, item)?.max_damage;
        let movement = self.attack.known_movement();
        self.wear_equipment(session, self.selected, 1, limit)?;
        if self.vulnerable() {
            self.exhaust(session, "ENCHANTMENT_EFFECT", exhaustion)?;
        }
        session.tracked_motion(std::array::from_fn(|i| movement[i] + impulse[i]), true)?;
        self.attack.impulse.grant(10);
        let key = format!("minecraft:item.spear.lunge_{sound_level}");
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
        if charge.charge_ticks < charge.weapon.delay_ticks {
            return Ok(using);
        }
        let direction = crate::targeting::view_vector(self.pose.rotation);
        let project =
            |motion: [f64; 3]| 20. * (0..3).map(|i| direction[i] * motion[i]).sum::<f64>();
        let speed = project(self.attack.known_movement());
        let (sin, cos) = crate::physics::sin_cos_degrees(self.pose.rotation[0]);
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        let slot = self.hand_slot(charge.hand);
        let base_damage = self.base_attack_damage();
        let now = session.level_time.game_time();
        let mut result = using;
        let mut any_affected = false;
        for target in self.stab_targets(session) {
            if target.living() && charge.available(target.id, now) {
                charge.living_contacts.insert(target.id);
            }
            let Some(stab) = charge.contact(target.id, now, base_damage, speed, project(target.motion))
            else {
                continue;
            };
            let Some(item) = self.inventory[slot].as_ref().filter(|i| charge.matches(i)) else {
                result = UseTick::Cancelled;
                break;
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
                damage: if stab.deals_damage { stab.damage } else { 0. },
                knockback: if stab.knockback {
                    [-0.4 * f64::from(sin), 0.4 * f64::from(cos)]
                } else {
                    [0.; 2]
                },
                sweep: None,
                critical: false,
                cooled: 1.,
                disable_shield: false,
            };
            let item = item.clone();
            let affected = if session.slot.is_player(target.id) {
                self.charged_player_stab(session, hit, &item, stab)?
            } else {
                // Never enter the weapon damage path for a push-only stab.
                // It adds enchantment damage and fires the damage event.
                let hurt = if stab.deals_damage {
                    let mut damage = hit.clone();
                    damage.knockback = [0.; 2];
                    self.charged_spear_hit(session, &target, damage, &item)?
                        .filter(|outcome| outcome.hurt)
                        .map(|outcome| outcome.center)
                } else {
                    None
                };
                let rider = target.rider.filter(|_| stab.dismount);
                if stab.knockback || rider.is_some() {
                    session
                        .world
                        .spear_mob_effects(&session.view, hit, rider)?
                        .or(hurt)
                } else {
                    hurt
                }
            };
            let Some(center) = affected else { continue };
            any_affected = true;
            let sound = if charge.id == "minecraft:wooden_spear" {
                "minecraft:item.spear_wood.hit"
            } else {
                "minecraft:item.spear.hit"
            };
            if let Some(sound) = session.registry.id("minecraft:sound_event", sound) {
                session.world.effects.sound_at(
                    center,
                    sound,
                    crate::protocol::sound::PLAYERS,
                    1.,
                    1.,
                    None,
                );
            }
            self.wear_equipment(session, slot, 1, limit)?;
            if self.inventory[slot].is_none() {
                result = UseTick::Cancelled;
                break;
            }
        }
        if any_affected {
            self.advance_trigger(
                session,
                crate::triggers::TriggerEvent::SpearMobs {
                    count: charge.living_contacts.len() as i32,
                },
            )?;
        }
        Ok(result)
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
        charge.charge_ticks = charge.weapon.delay_ticks;
        player.inventory[player.selected] = Some(spear);

        assert_eq!(
            charge.impact(player.base_attack_damage(), 10., 0.).unwrap().damage,
            11.
        );
        player.attributes.set(Key::AttackDamage, 3.5);
        assert_eq!(
            charge.impact(player.base_attack_damage(), 10., 0.).unwrap().damage,
            13.5
        );
        Ok(())
    }

    #[test]
    fn spear_contacts_remember_misses_and_expire_at_the_component_cooldown() -> io::Result<()> {
        let item = Item::new("minecraft:diamond_spear", 1)?;
        let mut charge = Charge::start(Hand::Main, &item).unwrap();
        charge.weapon.contact_cooldown_ticks = 3;
        charge.charge_ticks = charge.weapon.delay_ticks - 1;
        assert!(charge.contact(1, 99, 1., 10., 0.).is_none());
        assert!(charge.available(1, 99));
        charge.charge_ticks += 1;
        assert!(charge.contact(1, 100, 1., 2., 2.).is_none());
        assert!(!charge.available(1, 100));
        assert!(charge.available(2, 100));
        charge.charge_ticks += 20;
        assert!(charge.contact(1, 102, 1., 10., 0.).is_none());
        charge.charge_ticks += 1;
        let stab = charge.contact(1, 103, 1., 10., 8.).unwrap();
        assert!(!stab.deals_damage && stab.knockback && stab.dismount);
        Ok(())
    }

    #[test]
    fn diamond_charge_tests_each_inclusive_window_independently() -> io::Result<()> {
        let item = Item::new("minecraft:diamond_spear", 1)?;
        let mut charge = Charge::start(Hand::Main, &item).unwrap();
        for (elapsed, knockback, dismount) in [
            (60, true, true),
            (61, true, false),
            (130, true, false),
            (131, false, false),
            (200, false, false),
        ] {
            charge.charge_ticks = charge.weapon.delay_ticks + elapsed;
            let stab = charge.impact(1., 10., 0.).unwrap();
            assert!(stab.deals_damage);
            assert_eq!((stab.knockback, stab.dismount), (knockback, dismount));
        }
        charge.weapon.damage_conditions = None;
        charge.weapon.knockback_conditions = None;
        charge.charge_ticks = charge.weapon.delay_ticks + 60;
        let stab = charge.impact(1., 10., 12.).unwrap();
        assert!(stab.dismount && !stab.deals_damage && !stab.knockback);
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
                charge.charge_ticks = charge.weapon.delay_ticks - 1;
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
                    for damage in [None, Some(27.), Some(0.)] {
                        let request = victim
                            .incoming_hits
                            .recv_timeout(Duration::from_secs(3))
                            .unwrap();
                        assert_eq!(request.hit.entity, target_id);
                        let (weapon, stab) = attack::weapon::received(world, &request);
                        if let Some(damage) = damage {
                            assert_eq!(request.hit.damage, damage);
                            let stab = stab.unwrap();
                            assert_eq!(stab.deals_damage, damage > 0.);
                            assert!(stab.knockback && stab.dismount);
                        } else {
                            assert!(stab.is_none());
                            assert!(request.hit.damage > 0.);
                        }
                        assert_eq!(weapon.damage_type(), "spear");
                        assert!(request.valid(&victim));
                        request.finish(Some(world::HitOutcome {
                            hurt: damage != Some(0.),
                            lost: if damage == Some(0.) { 0. } else { 1. },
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
                let now = session.level_time.game_time();
                let mut charge = ready_charge();
                player.tick_spear(session, &mut charge)?;
                assert!(!charge.available(target_id, now));
                let mut push = ready_charge();
                push.weapon.damage_conditions = None;
                player.tick_spear(session, &mut push)?;
                assert!(!push.available(target_id, now));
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
            assert!(!charge.impact(1., 10., 6.).unwrap().deals_damage);
            assert!(
                charge.impact(1., 10., -5.).unwrap().damage > charge.impact(1., 10., 0.).unwrap().damage
            );
            let threshold = f64::from(charge.weapon.dismount_conditions.unwrap().min_speed);
            assert!(!charge.impact(1., threshold - 0.01, 0.).unwrap().dismount);
            assert!(charge.impact(1., threshold, 0.).unwrap().dismount);
            charge.charge_ticks = charge.weapon.compute_damage_use_duration();
            assert!(charge.impact(1., 10., 0.).unwrap().deals_damage);
            charge.charge_ticks += 1;
            assert!(charge.impact(1., 10., 0.).is_none());
        }
        assert!(Charge::start(Hand::Main, &Item::new("minecraft:trident", 1).unwrap()).is_none());
    }

    #[test]
    fn spear_lunge_veto_and_replacement_apply_before_costs() -> io::Result<()> {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let settings = PlaySettings {
            paper_events: crate::play::PaperEvents {
                lunge: Some(Arc::new({
                    let calls = calls.clone();
                    move |_, power| {
                        let mut calls = calls.lock().unwrap();
                        calls.push(power);
                        (calls.len() == 2).then_some(5)
                    }
                })),
                ..Default::default()
            },
            ..Default::default()
        };
        containers::with_menu_session(&settings, |player, session| {
            player.abilities = PlayerAbilities::new(GameMode::Survival);
            player.inventory[0] = Some(Item::new("diamond_spear", 1)?);
            player.life.state.food = 6;
            player.spear_lunge(session, 2)?;
            assert!(calls.lock().unwrap().is_empty());
            player.life.state.food = 7;
            player.spear_lunge(session, 2)?;
            assert_eq!(player.inventory[0].as_ref().unwrap().damage(), 0);
            assert_eq!(player.life.state.exhaustion, 0.);
            player.spear_lunge(session, 2)?;
            assert_eq!(player.inventory[0].as_ref().unwrap().damage(), 1);
            assert_eq!(player.life.state.exhaustion, 20.);
            assert_eq!(*calls.lock().unwrap(), [2, 2]);
            let ([_, y, z], cost, sound) = lunge_effects(5, [0.; 2]);
            assert_eq!((y, cost, sound), (0., 20., 3));
            assert!((z - 2.29).abs() < 1e-5);
            Ok(())
        })
    }
}
