use super::*;
use crate::commands::view::Swing;

// Spear AttackRange: minimum and maximum reach, hitbox margin.
const STAB_MIN_REACH: f64 = 2.;
const STAB_MAX_REACH: f64 = 4.5;
const STAB_MARGIN: f64 = 0.125;

/// Distance along the ray at which it enters the inflated box, zero when
/// the origin is already inside. None when the ray misses it.
fn ray_entry(origin: [f64; 3], direction: [f64; 3], min: [f64; 3], max: [f64; 3]) -> Option<f64> {
    let (mut near, mut far) = (0f64, f64::INFINITY);
    for axis in 0..3 {
        let low = min[axis] - STAB_MARGIN;
        let high = max[axis] + STAB_MARGIN;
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
    pub rider: Option<crate::commands::data::Candidate>,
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
        self.apply_swing(session, self.held_swing(false), true, false)
    }

    pub(in crate::play::game) fn stab_swing(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let Some(item) = self.inventory[self.selected].as_ref() else {
            return Ok(());
        };
        let Some(modifier) = held_speed(&item.id).filter(|_| item.id.ends_with("_spear")) else {
            return Ok(());
        };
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
        let speed = self.command_value(
            crate::attributes::Key::AttackSpeed,
            self.life.effects.attack_speed().value(modifier),
        );
        let legacy = session
            .world
            .combat_settings()
            .restore_old_attack_delay_mechanics;
        if attack_scale(speed, self.attack.elapsed(tick), legacy, 5.) >= minimum {
            let lunge = self
                .selected_spear()
                .map_or(0, |item| item.enchantment("lunge"));
            let targets = self.stab_targets(session);
            self.swing_animation(session, self.held_swing(false), true, true)?;
            // PiercingWeapon.attack hits every entity along the look ray.
            for mob in targets {
                if self.dead() || self.waiting || self.selected_spear().is_none() {
                    break;
                }
                self.strike(session, mob.id, true)?;
            }
            if !self.dead() && !self.waiting && self.selected_spear().is_some() {
                self.spear_lunge(session, lunge)?;
            }
        }
        Ok(())
    }

    fn selected_spear(&self) -> Option<&Item> {
        self.inventory[self.selected]
            .as_ref()
            .filter(|item| item.id.ends_with("_spear"))
    }

    /// Living mobs whose margin-inflated bodies the look ray enters inside
    /// the spear's reach window, nearest first.
    pub(in crate::play::game) fn stab_targets(&self, session: &Session<'_>) -> Vec<SpearTarget> {
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        let direction = crate::targeting::view_vector(self.pose.rotation);
        let reach = if self.abilities.mode == GameMode::Creative {
            6.5
        } else {
            STAB_MAX_REACH
        };
        let groups = session.world.mob_snapshot(session.view.center);
        let mut found: Vec<_> = groups
            .iter()
            .flat_map(|group| group.iter())
            .filter(|mob| mob.health > 0.)
            .filter_map(|mob| {
                let body = mob.body(mob.pose.pos);
                let distance = ray_entry(eye, direction, body.min, body.max)?;
                if !(STAB_MIN_REACH..=reach).contains(&distance)
                    || self
                        .ride
                        .as_ref()
                        .is_some_and(|ride| ride.vehicle_id() == mob.id)
                {
                    return None;
                }
                let end = std::array::from_fn(|i| eye[i] + direction[i] * distance);
                if crate::targeting::clear_path(session.registry, eye, end, |p| {
                    session.registry.block_id(&session.view.block(p)?)
                }) != Some(true)
                {
                    return None;
                }
                let mut rider = None;
                if mob.brain.mob_mount.is_some() || mob.brain.cart.is_some() {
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
                // Jockeys have zero independent velocity during rideTick.
                let motion = mob
                    .brain
                    .mob_mount
                    .and_then(|id| groups.iter().flat_map(|g| g.iter()).find(|m| m.id == id))
                    .map_or(mob.pose.motion, |mount| mount.pose.motion);
                Some((
                    distance,
                    SpearTarget {
                        id: mob.id,
                        motion,
                        rider,
                    },
                ))
            })
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|(_, target)| target).collect()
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

    fn apply_swing(
        &mut self,
        session: &mut Session<'_>,
        animation: Swing,
        predicted: bool,
        reset_attack: bool,
    ) -> io::Result<()> {
        // SwingState allows another start on the same tick. The previous
        // swing stores its duration, even if the effects have changed since.
        let tick = session.slot.tick();
        if self.attack.last_swing.is_some_and(|(start, duration)| {
            (1..=i64::from(duration / 2)).contains(&tick.saturating_sub(start))
        }) {
            return Ok(());
        }
        self.attack.last_swing = Some((tick, self.life.effects.swing_duration(animation.duration)));
        if reset_attack {
            self.attack.since = Some(tick);
        }

        let data = animation.body(session.slot.id);
        session.slot.swing_event(&data);
        if !predicted {
            session.conn.send(Swing::PACKET_ID, &data)?;
        }
        Ok(())
    }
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
