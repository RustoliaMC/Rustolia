//! TridentItem.releaseUsing and LivingEntity.checkAutoSpinAttack. The
//! controlling client predicts the launch and sends its subsequent travel
//! through the ordinary checked movement path.
use super::*;

const SPIN_FLAG: u8 = 4;

pub(super) struct Spin {
    weapon: Option<Item>,
    damage: f32,
    remaining: i32,
}

impl Spin {
    fn start(mut weapon: Item, held: Option<&mut Item>) -> Self {
        weapon.mark_riptide_launch();
        if let Some(held) = held.filter(|held| **held == weapon) {
            *held = weapon.clone();
        }
        Self {
            weapon: Some(weapon),
            damage: 8.,
            remaining: 20,
        }
    }

    fn advance(&mut self) -> bool {
        self.remaining -= 1;
        self.remaining == 0
    }
}

fn impulse([yaw, pitch]: [f32; 2], level: u8) -> [f64; 3] {
    let (sy, cy) = crate::physics::sin_cos_degrees(yaw);
    let (sp, cp) = crate::physics::sin_cos_degrees(pitch);
    let direction = [-sy * cp, -sp, cy * cp];
    let strength = 1.5 + f32::from(level - 1) * 0.75;
    let scale = strength / direction.iter().map(|v| v * v).sum::<f32>().sqrt();
    direction.map(|v| f64::from(v * scale))
}

fn spin_player_contacts(session: &Session<'_>, bounds: CollisionBox) -> Vec<i32> {
    let contacts = session.slot.spin_contacts(bounds);
    if contacts.is_empty() || !session.level_time.rules().pvp {
        return Vec::new();
    }
    let peers = session.slot.others();
    let players = session.slot.roster.entities_for(session.slot.dimension());
    let teams = session.time.teams();
    let team = teams.by_member(&session.slot.name);
    let world = Arc::downgrade(&session.world.live);
    contacts
        .into_iter()
        .filter(|id| {
            let Some(peer) = peers.get(id) else {
                return false;
            };
            if !std::sync::Weak::ptr_eq(&peer.live, &world) {
                return false;
            }
            let name = &peer.profile.name;
            let (friendly, teammate) = players
                .plugin_team_relation(session.slot.id, name)
                .unwrap_or_else(|| {
                    (
                        team.map(|team| team.friendly_fire),
                        team.is_some_and(|team| team.players.contains(name)),
                    )
                });
            life::players::allowed_by_team(true, friendly, teammate)
        })
        .collect()
}

impl Player {
    pub(in crate::play::game) fn spinning(&self) -> bool {
        self.motion.spin.is_some()
    }

    pub(in crate::play::game) fn spin_weapon(&self) -> Option<(&Item, f32)> {
        let spin = self.motion.spin.as_ref()?;
        let weapon = self
            .spin_weapon_slot()
            .and_then(|slot| self.inventory[slot].as_ref());
        Some((weapon.or(spin.weapon.as_ref())?, spin.damage))
    }

    pub(in crate::play::game) fn spin_damage(&self) -> Option<f32> {
        self.motion.spin.as_ref().map(|spin| spin.damage)
    }

    pub(in crate::play::game) fn set_plugin_riptiding(&mut self, session: &mut Session<'_>, enabled: bool) -> io::Result<()> {
        self.life.flags = (self.life.flags & !SPIN_FLAG) | if enabled { SPIN_FLAG } else { 0 };
        self.resolve_stance(session)
    }

    pub(in crate::play::game) fn start_plugin_riptide(
        &mut self, session: &mut Session<'_>, duration: i32, damage: f32, weapon: Option<Item>,
    ) -> io::Result<()> {
        self.release_shoulders(session)?;
        self.motion.spin = Some(Spin { weapon, damage, remaining: duration });
        self.set_plugin_riptiding(session, true)
    }

    pub(in crate::play::game) fn spin_weapon_slot(&self) -> Option<usize> {
        let weapon = self.motion.spin.as_ref()?.weapon.as_ref()?;
        self.inventory.iter().position(|stack| {
            stack
                .as_ref()
                .is_some_and(|stack| stack.same_riptide_launch(weapon))
        })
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
        self.motion.spin = Some(Spin::start(item, self.inventory[slot].as_mut()));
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
            || self.dead()
            || self.waiting
        {
            return self.end_riptide(session);
        }
        if !self.spinning() {
            return Ok(());
        }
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
        if !self.gliding() {
            step.publish_slime_bounce(session, self.pose.pos)?;
        }
        let expired = self.motion.spin.as_mut().unwrap().advance();
        self.velocity = step.velocity;
        let bounds = self.geometry().body(self.pose.pos).swept(step.displacement);
        let contacts = spin_player_contacts(session, bounds);
        let hidden_mobs = session.slot.visibility.hidden_mobs();
        let mobs = session.world.mob_snapshot(session.view.center);
        let living = mobs
            .iter()
            .flat_map(|group| group.iter())
            .filter(|m| {
                m.health > 0.
                    && !hidden_mobs.contains(&m.uuid)
                    && bounds.intersects_entity(&m.body(m.pose.pos))
            })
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
            // The owner rechecks the swept contact and applies ordinary combat.
            self.attack_spin_contact(session, id, bounds)?;
            if !self.dead() && !self.waiting {
                let recoil = self.flight_motion().map(|v| -0.2 * v);
                self.set_flight_motion(recoil);
                session.tracked_motion(recoil, false)?;
            }
            return self.end_riptide(session);
        }
        if expired
            || step.horizontal && !session.world.spin_overlaps_nonliving(bounds, &hidden_mobs)
        {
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

#[test]
fn riptide_retains_its_weapon_and_damage_after_relocation_or_removal() -> io::Result<()> {
    let mut player = Player::default();
    let mut launch = Item::new("trident", 1)?;
    launch.set_number("minecraft:damage", 5)?;
    let mut levels = crate::nbt::Compound::new();
    levels.insert("minecraft:riptide", crate::nbt::Tag::Int(3));
    launch.set_levels("minecraft:enchantments", levels);
    player.inventory[40] = Some(launch.clone());
    player.motion.spin = Some(Spin::start(launch.clone(), player.inventory[40].as_mut()));

    player.inventory[1] = player.inventory[40].take();
    player.inventory[40] = Some(launch.clone());
    assert_eq!(player.spin_weapon_slot(), Some(1));
    let (weapon, damage) = player.spin_weapon().unwrap();
    assert_eq!((weapon, damage), (&launch, 8.));

    player.inventory[1]
        .as_mut()
        .unwrap()
        .set_number("minecraft:damage", 6)?;
    assert_ne!(player.spin_weapon().unwrap().0, &launch);
    player.inventory[1] = None;
    assert_eq!(player.spin_weapon_slot(), None);
    assert_eq!(player.spin_weapon(), Some((&launch, 8.)));
    assert!(player.spinning());
    let spin = player.motion.spin.as_mut().unwrap();
    for _ in 0..19 {
        assert!(!spin.advance());
    }
    assert!(spin.advance());
    Ok(())
}

#[test]
fn riptide_contacts_survive_disabled_tracking_and_respect_pvp_visibility_and_veto() -> io::Result<()>
{
    use crate::gamerules::{Rule, Value};
    use std::io::Cursor;

    let dir = tempfile::tempdir()?;
    let mut registry = crate::registry::heightmap_registry();
    registry.set_test_clocks();
    let registry = Arc::new(registry);
    use std::sync::atomic::{AtomicBool, Ordering};
    let (send, seen) = std::sync::mpsc::channel();
    let veto = Arc::new(AtomicBool::new(true));
    let event_veto = veto.clone();
    let mut settings = PlaySettings {
        controls: Some(Arc::new(move |_, action| {
            let mut reply = ControlReply::default();
            if let PlayerControl::SpinAttack { id, .. } = action {
                send.send(id).unwrap();
                reply.cancelled = event_veto.load(Ordering::Relaxed);
            }
            reply
        })),
        ..Default::default()
    };
    settings.visuals.dont_track_players_in_entity_tracking = true;
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    world.visuals = settings.visuals.clone();
    world.registry = Some(registry.clone());
    let clock = time::Time::start(dir.path(), &registry, &world, None)?;
    let roster = Roster::default();
    let reserve = |name: &str, n| -> io::Result<_> {
        Ok(roster
            .reserve(
                &world,
                &Profile {
                    name: name.into(),
                    id: [n; 16],
                    properties: Vec::new(),
                },
            )?
            .unwrap())
    };
    let attacker = reserve("Spinner", 20)?;
    let victim = reserve("Victim", 21)?;
    let other = reserve("Other", 22)?;
    let pose = Pose {
        pos: [40.5, 100., 40.5],
        ..Default::default()
    };
    let (view, _) = world.watch(pose.chunk())?;
    for slot in [&attacker, &victim, &other] {
        slot.move_to(pose.chunk())?;
        slot.stage(
            pose,
            Default::default(),
            GameMode::Survival,
            Default::default(),
        );
        let (send, receive) = std::sync::mpsc::channel();
        assert!(slot.entity_handle().execute(
            2,
            move |_| {
                let _ = send.send(());
            },
            None
        ));
        receive
            .recv_timeout(Duration::from_secs(5))
            .map_err(io::Error::other)?;
        slot.set_mob_active(true);
    }
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(
        &mut conn, &registry, &world, &attacker, &clock, &settings, view,
    );
    let mut player = Player {
        pose,
        waiting: false,
        abilities: PlayerAbilities::new(GameMode::Survival),
        ..Default::default()
    };
    player.client_load.confirm();
    // The standalone item registry contains stone. The live attack reads the
    // weapon saved on the spin, so the contact can be exercised with that item.
    player.motion.spin = Some(Spin::start(Item::new("stone", 1)?, None));
    let viewers = roster.entities_for(attacker.dimension());
    let bounds = player.geometry().body(pose.pos);

    assert!(
        world
            .visual_settings()
            .dont_track_players_in_entity_tracking
    );
    clock.edit_rules(
        &world,
        attacker.id,
        vec![(Rule::Pvp, Value::Bool(false))],
        false,
    )?;
    assert_eq!(attacker.spin_contacts(bounds), [victim.id, other.id]);
    assert!(spin_player_contacts(&session, bounds).is_empty());
    clock.edit_rules(
        &world,
        attacker.id,
        vec![(Rule::Pvp, Value::Bool(true))],
        false,
    )?;
    assert_eq!(
        spin_player_contacts(&session, bounds),
        [victim.id, other.id]
    );
    viewers.set_visibility_inverted(attacker.id, victim.id, true);
    assert_eq!(spin_player_contacts(&session, bounds), [other.id]);
    player.tick_riptide(&mut session, false)?;
    assert_eq!(seen.try_iter().collect::<Vec<_>>(), [other.id]);
    assert!(player.spinning());
    viewers.set_visibility_inverted(attacker.id, victim.id, false);
    player.tick_riptide(&mut session, false)?;
    assert_eq!(seen.try_iter().collect::<Vec<_>>(), [victim.id, other.id]);
    assert!(player.spinning());

    veto.store(false, Ordering::Relaxed);
    let victim_id = victim.id;
    std::thread::scope(|scope| -> io::Result<()> {
        let recipient = scope.spawn(move || -> io::Result<()> {
            let request = victim
                .incoming_hits
                .recv_timeout(Duration::from_secs(3))
                .map_err(io::Error::other)?;
            assert!(request.hit.damage > 0.);
            assert!(request.valid(&victim));
            assert!(request.in_range(pose.pos, &bounds));
            request.finish(None);
            Ok(())
        });
        player.tick_riptide(&mut session, false)?;
        recipient.join().unwrap()?;
        Ok(())
    })?;
    assert_eq!(seen.try_iter().collect::<Vec<_>>(), [victim_id]);
    assert!(!player.spinning());
    drop(session);
    drop((attacker, other));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn wall_ends_riptide_only_without_visible_nonliving_contact() -> io::Result<()> {
    use std::io::Cursor;

    let dir = tempfile::tempdir()?;
    let mut registry = crate::registry::heightmap_registry();
    registry.set_test_clocks();
    let registry = Arc::new(registry);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let clock = time::Time::start(dir.path(), &registry, &world, None)?;
    let roster = Roster::default();
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Spinner".into(),
                id: [20; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let pose = Pose {
        pos: [40.5, 100., 40.5],
        ..Default::default()
    };
    let (view, _) = world.watch(pose.chunk())?;
    assert!(world.set_block(&view, [41, 100, 40], BlockState::new("minecraft:stone"))?);
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &clock, &settings, view);
    let mut player = Player {
        pose,
        waiting: false,
        abilities: PlayerAbilities::new(GameMode::Survival),
        ..Default::default()
    };
    player.client_load.confirm();
    let launch = |player: &mut Player| -> io::Result<()> {
        player.motion.spin = Some(Spin::start(Item::new("stone", 1)?, None));
        player.velocity = [1., 0., 0.];
        Ok(())
    };

    launch(&mut player)?;
    assert!(
        player
            .flight_step(&session, player.velocity, false)?
            .unwrap()
            .horizontal
    );
    player.tick_riptide(&mut session, false)?;
    assert!(!player.spinning());

    world.drop_stacks(
        &session.view,
        None,
        crate::play::world::ground::Source::Mob(pose.pos),
        vec![Item::new("stone", 1)?],
    )?;
    launch(&mut player)?;
    player.tick_riptide(&mut session, false)?;
    assert!(player.spinning());
    assert_eq!(player.motion.spin.as_ref().unwrap().remaining, 19);

    let drops = world.drops(pose.chunk(), 0);
    let dropped = drops.items.values().next().unwrap().uuid();
    let viewers = roster.entities_for(slot.dimension());
    assert!(viewers.set_mob_visibility(slot.id, dropped, false));
    player.velocity = [1., 0., 0.];
    player.tick_riptide(&mut session, false)?;
    assert!(!player.spinning());

    assert!(viewers.set_mob_visibility(slot.id, dropped, true));
    launch(&mut player)?;
    player.motion.spin.as_mut().unwrap().remaining = 1;
    player.tick_riptide(&mut session, false)?;
    assert!(!player.spinning());
    drop(session);
    executor.shutdown().unwrap();
    Ok(())
}
