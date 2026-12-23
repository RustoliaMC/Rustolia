use super::*;
use crate::commands::view::Swing;
use crate::registry::CollisionBox;

// Spear AttackRange: minimum and maximum reach, hitbox margin.
const STAB_MIN_REACH: f64 = 2.;
const STAB_MAX_REACH: f64 = 4.5;
const STAB_MARGIN: f64 = 0.125;

/// Distance along the ray at which it enters the box, zero when
/// the origin is already inside. None when the ray misses it.
fn ray_entry(
    origin: [f64; 3],
    direction: [f64; 3],
    body: CollisionBox,
    margin: f64,
) -> Option<f64> {
    let (mut near, mut far) = (0f64, f64::INFINITY);
    for axis in 0..3 {
        let low = body.min[axis] - margin;
        let high = body.max[axis] + margin;
        if direction[axis].abs() < 1.0e-9 {
            if origin[axis] < low || origin[axis] > high {
                return None;
            }
            continue;
        }
        let (a, b) = (
            (low - origin[axis]) / direction[axis],
            (high - origin[axis]) / direction[axis],
        );
        near = near.max(a.min(b));
        far = far.min(a.max(b));
        if near > far {
            return None;
        }
    }
    Some(near)
}

pub(in crate::play::game) struct SpearTarget {
    pub id: i32,
    pub motion: [f64; 3],
    kind: SpearTargetKind,
    pub rider: Option<crate::commands::data::Candidate>,
}

impl SpearTarget {
    pub(in crate::play::game) fn living(&self) -> bool {
        !matches!(self.kind, SpearTargetKind::Interaction)
    }
}

enum SpearTargetKind {
    Mob(crate::mobs::Kind),
    Player,
    Interaction,
}

fn piercing_target(attacker: i32, attacker_root: i32, target: i32, target_root: i32) -> bool {
    attacker != target && attacker_root != target_root
}

fn interaction_body(display: &world::Display) -> Option<CollisionBox> {
    // Interaction's synchronized data carries its exact width and height.
    let mut data = display.metadata.as_ref();
    let (mut width, mut height) = (1., 1.);
    while let [index, rest @ ..] = data {
        data = rest;
        if *index == 255 {
            break;
        }
        match varint(&mut data, 5).ok()? {
            0 | 8 => data = data.get(1..)?,
            1 => {
                varint(&mut data, 5).ok()?;
            }
            3 => {
                let value = f64::from(f32::from_be_bytes(read(&mut data).ok()?));
                match index {
                    8 => width = value,
                    9 => height = value,
                    _ => {}
                }
            }
            6 => {
                if read::<1>(&mut data).ok()? == [1] {
                    let (_, consumed) =
                        crate::nbt::read_network_prefix(data, crate::nbt::Limits::uncompressed())
                            .ok()?;
                    data = data.get(consumed..)?;
                }
            }
            _ => return None,
        }
    }
    let [x, y, z] = display.pose.pos;
    let radius = width / 2.;
    Some(CollisionBox {
        min: [x - radius, y, z - radius],
        max: [x + radius, y + height, z + radius],
    })
}

impl Player {
    pub(in crate::play::game) fn held_swing(&self, offhand: bool) -> Swing {
        self.item_swing(offhand, true)
    }

    pub(in crate::play::game) fn item_swing(&self, offhand: bool, attack: bool) -> Swing {
        let slot = if offhand { 40 } else { self.selected };
        Swing {
            offhand,
            ..self.inventory[slot]
                .as_ref()
                .map_or(Swing::DEFAULT, |item| item_animation(item, attack))
        }
    }

    pub(in crate::play::game) fn swing_interaction(
        &mut self,
        session: &mut Session<'_>,
        offhand: bool,
        predicted: bool,
    ) -> io::Result<()> {
        let animation = session.interaction_swings.map_or_else(
            || self.item_swing(offhand, false),
            |swings| swings[usize::from(offhand)],
        );
        self.swing_animation(session, animation, predicted, true)
    }

    pub(in crate::play::game) fn punch(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let tick = session.slot.tick();
        let followed_attack = self.attack.since == Some(tick)
            && self
                .attack
                .last_swing
                .is_none_or(|(start, _)| start != tick);
        if session.controls.is_some()
            && self.client_load.ready()
            && self.mining.is_none()
            && !followed_attack
            && self.left_click_block_target(session).is_none()
            && session
                .control(PlayerControl::LeftClickAir {
                    offhand: false,
                    sneaking: self.motion.shift,
                    item: self.inventory[self.selected].clone(),
                })?
                .cancelled
        {
            return Ok(());
        }
        if !session.allow_player_action(PlayerAction::ArmSwing { offhand: false })? {
            return Ok(());
        }
        // handlePunch resets attack strength even if SwingState rejects the restart.
        self.attack.on_attack(tick);
        self.publish_attack_sample(session);
        self.apply_swing(session, self.held_swing(false), true, false)
    }

    pub(in crate::play::game) fn stab_swing(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let Some(item) = self.inventory[self.selected].as_ref() else {
            return Ok(());
        };
        if held_speed(&item.id).is_none() || !item.id.ends_with("_spear") {
            return Ok(());
        }
        if !session
            .registry
            .id("minecraft:item", &item.id)
            .and_then(|id| session.registry.item_metadata(id))
            .is_some_and(|meta| meta.enabled)
            || item
                .components()
                .get("!minecraft:piercing_weapon")
                .is_some()
        {
            return Ok(());
        }
        let components = item.components();
        let minimum = if components.get("!minecraft:minimum_attack_charge").is_some() {
            0.
        } else if let Some(crate::nbt::Tag::Float(bits)) =
            components.get("minecraft:minimum_attack_charge")
        {
            f32::from_bits(*bits)
        } else {
            1.
        };
        self.tick_attack(session)?;
        let tick = session.slot.tick();
        let speed = self.attack_speed();
        let legacy = session
            .world
            .combat_settings()
            .restore_old_attack_delay_mechanics;
        if let Some(charge) = AttackCharge::jab(speed, self.attack.elapsed(tick), legacy, minimum) {
            let animation = self.held_swing(false);
            let lunge = self
                .selected_spear()
                .map_or(0, |item| item.enchantment("lunge"));
            let targets = self.stab_targets(session);
            // PiercingWeapon.attack hits every entity before resetting strength.
            for target in targets {
                if self.dead() || self.waiting || self.selected_spear().is_none() {
                    break;
                }
                self.strike(session, target.id, Some(charge), None)?;
            }
            if !self.dead() && !self.waiting {
                self.attack.on_attack(tick);
                self.publish_attack_sample(session);
                if self.selected_spear().is_some() {
                    self.spear_lunge(session, lunge)?;
                }
                self.swing_animation(session, animation, true, false)?;
            }
        }
        Ok(())
    }

    fn selected_spear(&self) -> Option<&Item> {
        self.inventory[self.selected]
            .as_ref()
            .filter(|item| item.id.ends_with("_spear"))
    }

    /// Jab and charge share the same look ray and target eligibility.
    pub(in crate::play::game) fn stab_targets(&self, session: &Session<'_>) -> Vec<SpearTarget> {
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        let direction = crate::targeting::view_vector(self.pose.rotation);
        let from = std::array::from_fn(|i| eye[i] + direction[i] * STAB_MIN_REACH);
        let reach = if self.abilities.mode == GameMode::Creative {
            6.5
        } else {
            STAB_MAX_REACH
        };
        let groups = session.world.mob_snapshot(session.view.center);
        let mobs: std::collections::HashMap<_, _> = groups
            .iter()
            .flat_map(|group| group.iter())
            .map(|mob| (mob.id, mob))
            .collect();
        let boats = session.world.boat_snapshot(session.view.center);
        let mob_vehicle = |id| {
            let brain = &mobs.get(&id)?.brain;
            brain.mob_mount.or(brain.cart)
        };
        let root = |mut id| {
            // The owner rejects riding cycles. Bound the walk in case a
            // snapshot spans two revisions of the passenger graph.
            for _ in 0..32 {
                let Some(parent) = mob_vehicle(id) else { break };
                id = parent;
            }
            id
        };
        let attacker = session.slot.id;
        let attacker_root = root(
            self.ride
                .as_ref()
                .map_or(attacker, |ride| ride.vehicle_id()),
        );
        let block = |p| session.registry.block_id(&session.view.block(p)?);
        let clear = |start, end| {
            crate::targeting::clear_path(session.registry, start, end, block) == Some(true)
        };
        if !clear(eye, from) {
            return Vec::new();
        }
        let mut found = Vec::new();
        let mut consider = |body: CollisionBox, target| {
            let in_range = |margin| {
                ray_entry(from, direction, body, margin)
                    .filter(|&distance| distance <= reach - STAB_MIN_REACH)
            };
            if let Some(distance) = in_range(0.)
                && clear(
                    from,
                    std::array::from_fn(|i| from[i] + direction[i] * distance),
                )
            {
                found.push((distance, target));
                return;
            }
            if let Some(distance) = in_range(STAB_MARGIN) {
                let fringe = std::array::from_fn(|i| from[i] + direction[i] * distance);
                let towards = std::array::from_fn(|i| (body.min[i] + body.max[i]) / 2. - fringe[i]);
                // Canvas projects a margin-only hit onto the actual body.
                if let Some(clipped) = ray_entry(fringe, towards, body, 0.) {
                    let surface = std::array::from_fn(|i| fringe[i] + towards[i] * clipped);
                    if clear(from, fringe) && clear(fringe, surface) {
                        let distance = (0..3)
                            .map(|i| (surface[i] - from[i]).powi(2))
                            .sum::<f64>()
                            .sqrt();
                        found.push((distance, target));
                    }
                }
            }
        };
        for mob in groups.iter().flat_map(|group| group.iter()) {
            let target_root = root(mob.id);
            if mob.health <= 0.
                || mob.invulnerable
                || !piercing_target(attacker, attacker_root, mob.id, target_root)
            {
                continue;
            }
            let mut rider = None;
            if target_root != mob.id {
                crate::commands::data::Selector::Uuid(mob.uuid).consider(
                    &mut rider,
                    eye,
                    mob.pose.pos,
                    mob.id,
                    mob.uuid,
                    mob.kind.id(),
                    None,
                );
            }
            let motion = mobs
                .get(&target_root)
                .map(|mount| mount.pose.motion)
                .or_else(|| {
                    boats
                        .iter()
                        .find(|b| b.id == target_root)
                        .map(|mount| mount.pose.motion)
                })
                .unwrap_or(mob.pose.motion);
            consider(
                mob.body(mob.pose.pos),
                SpearTarget {
                    id: mob.id,
                    motion,
                    kind: SpearTargetKind::Mob(mob.kind),
                    rider,
                },
            );
        }
        let teams = session.time.teams();
        let team = teams.by_member(&session.slot.name);
        let bounds = CollisionBox {
            min: std::array::from_fn(|i| eye[i].min(eye[i] + direction[i] * reach) - STAB_MARGIN),
            max: std::array::from_fn(|i| eye[i].max(eye[i] + direction[i] * reach) + STAB_MARGIN),
        };
        if session.level_time.rules().pvp {
            let peers = session.slot.others();
            let world = Arc::downgrade(&session.world.live);
            for id in session.slot.spin_contacts(bounds) {
                let Some(peer) = peers.get(&id) else { continue };
                let Some((pose, _)) = peer.pose else { continue };
                if !std::sync::Weak::ptr_eq(&peer.live, &world)
                    || !life::players::allowed_by_team(
                        true,
                        team.map(|t| t.friendly_fire),
                        team.is_some_and(|t| t.players.contains(&peer.profile.name)),
                    )
                {
                    continue;
                }
                let mut vehicle = None;
                if peer.metadata.vehicle.is_some() {
                    vehicle = boats
                        .iter()
                        .find(|boat| boat.passengers().contains(&id))
                        .map(|b| b.id)
                        .or_else(|| {
                            mobs.values()
                                .find(|mob| {
                                    mob.brain
                                        .rider
                                        .upgrade()
                                        .is_some_and(|seat| seat.player == id)
                                })
                                .map(|mob| mob.id)
                        });
                }
                if !piercing_target(attacker, attacker_root, id, root(vehicle.unwrap_or(id))) {
                    continue;
                }
                consider(
                    peer.metadata.geometry().body(pose.pos),
                    SpearTarget {
                        id,
                        motion: peer.metadata.movement.map(f64::from_bits),
                        kind: SpearTargetKind::Player,
                        rider: None,
                    },
                );
            }
        }
        for display in session.world.displays(session.view.center.into()) {
            if display.kind.id() == "minecraft:interaction"
                && display.id != attacker
                && let Some(body) = interaction_body(&display)
            {
                consider(
                    body,
                    SpearTarget {
                        id: display.id,
                        motion: display.pose.motion,
                        kind: SpearTargetKind::Interaction,
                        rider: None,
                    },
                );
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|(_, target)| target).collect()
    }

    pub(in crate::play::game) fn charged_spear_hit(
        &mut self,
        session: &mut Session<'_>,
        target: &SpearTarget,
        mut hit: world::Hit,
        item: &Item,
    ) -> io::Result<Option<world::HitOutcome>> {
        match target.kind {
            SpearTargetKind::Player => {
                hit.damage += melee_enchantment_damage(session.registry, item, true, None);
                let weapon = Weapon {
                    cause: Some("spear"),
                    breach: item.enchantment("breach"),
                    fire_aspect: item.enchantment("fire_aspect"),
                    name: weapon::custom_name(item),
                    disable_blocking_seconds: 0.,
                };
                self.attack_peer(session, hit, weapon, None)
            }
            SpearTargetKind::Interaction => {
                session.world.click_interaction(
                    target.id,
                    session.slot.profile_id,
                    true,
                    session.level_time.game_time(),
                );
                Ok(None)
            }
            SpearTargetKind::Mob(species) => {
                hit.damage += melee_enchantment_damage(session.registry, item, false, Some(species));
                Ok(session
                    .world
                    .hit_mob_with_enchanted_weapon(
                        &session.view,
                        hit,
                        "minecraft:spear",
                        item.enchantment("breach"),
                        item.enchantment("fire_aspect"),
                        item.enchantment("bane_of_arthropods"),
                    )?
                    .map(|(outcome, kills)| {
                        for _ in 0..kills {
                            session.time.score_mob_kill(&session.slot.name);
                        }
                        outcome
                    }))
            }
        }
    }

    pub(in crate::play::game) fn swing_animation(
        &mut self,
        session: &mut Session<'_>,
        animation: Swing,
        predicted: bool,
        reset_attack: bool,
    ) -> io::Result<()> {
        if !session.allow_player_action(PlayerAction::ArmSwing {
            offhand: animation.offhand,
        })? {
            return Ok(());
        }
        self.apply_swing(session, animation, predicted, reset_attack)
    }

    pub(in crate::play::game) fn apply_swing(
        &mut self,
        session: &mut Session<'_>,
        animation: Swing,
        predicted: bool,
        reset_attack: bool,
    ) -> io::Result<()> {
        if let Some(data) = self.start_swing(session.slot, session.slot.tick(), animation, reset_attack) {
            if reset_attack {
                self.publish_attack_sample(session);
            }
            if !predicted {
                session.conn.send(Swing::PACKET_ID, &data)?;
            }
        }
        Ok(())
    }

    fn start_swing(
        &mut self,
        slot: &Slot,
        tick: i64,
        animation: Swing,
        reset_attack: bool,
    ) -> Option<Vec<u8>> {
        // SwingState allows another start on the same tick. The previous
        // swing stores its duration, even if the effects have changed since.
        if self.attack.last_swing.is_some_and(|(start, duration)| {
            (1..=i64::from(duration / 2)).contains(&tick.saturating_sub(start))
        }) {
            return None;
        }
        self.attack.last_swing = Some((tick, self.life.effects.swing_duration(animation.duration)));
        if reset_attack {
            self.attack.since = Some(tick);
        }

        let data = animation.body(slot.id);
        slot.swing_event(&data);
        Some(data)
    }
}

#[cfg(test)]
#[test]
fn plugin_swing_shares_one_animation_with_paired_observers_without_resetting_attack() -> io::Result<()> {
    use crate::play::roster::EntityUpdate;

    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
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
    let actor = login("Actor", 1)?;
    let viewer = login("Viewer", 2)?;
    let other = login("Other", 3)?;
    assert!(viewer.visibility.track(actor.id, actor.profile_id));
    let mut player = Player::default();
    player.attack.since = Some(2);
    let swing = Swing {
        offhand: true,
        animation: 2,
        duration: 13,
    };
    let own = player.start_swing(&actor, 10, swing, false).unwrap();
    assert_eq!(player.attack.last_swing, Some((10, 13)));
    assert_eq!(player.attack.since, Some(2));
    assert!(own.ends_with(&[1, 2, 13]));
    let event = viewer.notifications.try_recv().unwrap();
    assert_eq!(event.source, actor.id);
    let EntityUpdate::Packet(123, body, None) = event.update else {
        panic!("missing swing animation");
    };
    assert_eq!(body, own);
    assert!(player.start_swing(&actor, 16, Swing::DEFAULT, false).is_none());
    assert!(viewer.notifications.try_recv().is_err());
    assert!(other.notifications.try_recv().is_err());
    assert!(player.start_swing(&actor, 17, Swing::DEFAULT, false).is_some());
    drop((other, viewer, actor));
    executor.shutdown().unwrap();
    Ok(())
}

fn item_animation(item: &Item, attack: bool) -> Swing {
    use crate::nbt::Tag;

    let (component, removed) = if attack {
        ("minecraft:attack_animation", "!minecraft:attack_animation")
    } else {
        (
            "minecraft:interact_animation",
            "!minecraft:interact_animation",
        )
    };
    let components = item.components();
    if components.get(removed).is_some() {
        return Swing::DEFAULT;
    }
    // Older saved stacks may still have the component from before the
    // attack and interaction animations were split.
    let prototype;
    let fields = match components.get(component).or_else(|| {
        if attack {
            components.get("minecraft:swing_animation")
        } else {
            None
        }
    }) {
        Some(Tag::Compound(fields)) => fields,
        Some(_) => return Swing::DEFAULT,
        None => {
            let Some(fields) = crate::item_behaviors_inventory::ItemId::by_name(&item.id)
                .and_then(|id| id.item().component(component))
                .and_then(|value| crate::nbt::snbt::compound(value).ok())
            else {
                return Swing::DEFAULT;
            };
            prototype = fields;
            &prototype
        }
    };
    let animation = match fields.get("type") {
        Some(Tag::String(name)) if name == &"none" => 0,
        Some(Tag::String(name)) if name == &"stab" => 2,
        _ => Swing::DEFAULT.animation,
    };
    let duration = match fields.get("duration") {
        Some(Tag::Byte(value)) if *value >= 0 => i32::from(*value),
        Some(Tag::Short(value)) if *value >= 0 => i32::from(*value),
        Some(Tag::Int(value)) if *value >= 0 => *value,
        _ => Swing::DEFAULT.duration,
    };
    Swing {
        animation,
        duration,
        ..Swing::DEFAULT
    }
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn gameplay_arm_swing_veto_precedes_animation_and_charge() -> io::Result<()> {
    let settings = PlaySettings {
        player_action_events: Some(Arc::new({
            let attempts = std::sync::atomic::AtomicUsize::new(0);
            move |_, event| {
                let attempt = attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                assert_eq!(
                    event,
                    PlayerAction::ArmSwing {
                        offhand: attempt == 1
                    }
                );
                attempt >= 2
            }
        })),
        ..Default::default()
    };
    mining::tests::with_event_session(settings, |player, session, _| {
        player.punch(session)?;
        assert!(player.attack.last_swing.is_none() && player.attack.since.is_none());
        player.swing_interaction(session, true, true)?;
        assert!(player.attack.last_swing.is_none() && player.attack.since.is_none());
        player.swing_interaction(session, false, true)?;
        assert!(player.attack.last_swing.is_some() && player.attack.since.is_some());
        Ok(())
    })
}

#[cfg(test)]
mod spear_target_tests {
    use super::*;

    #[test]
    fn spear_excludes_self_root_vehicle_and_other_passengers() {
        assert!(!piercing_target(1, 1, 1, 1));
        assert!(!piercing_target(1, 4, 4, 4));
        assert!(!piercing_target(1, 4, 2, 4));
        assert!(piercing_target(1, 4, 2, 5));
        assert!(piercing_target(1, 1, 2, 2));
    }
}
