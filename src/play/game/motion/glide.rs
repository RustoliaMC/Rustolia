//! Player.tryToStartFallFlying and LivingEntity.travelFallFlying.
//! ServerGamePacketListenerImpl.tickPlayer restores the accepted player
//! position after doTick. Simulate velocity and impacts without applying
//! the movement a second time on top of the client's position packets.
use super::*;
use crate::effects::Kind;
use crate::random::RandomSource;

fn glider_durability(item: &Item, ordinal: usize, registry: &RegistrySnapshot) -> Option<u32> {
    let patch = item.components();
    if patch.get("!minecraft:glider").is_some() {
        return None;
    }
    let base = crate::item_behaviors_inventory::Items::by_name(&item.id);
    let glider = match patch.get("minecraft:glider") {
        Some(crate::nbt::Tag::Compound(unit)) => unit.is_empty(),
        Some(_) => false,
        None => base?.component("glider").is_some(),
    };
    if !glider || item.equippable(registry)?.slot != crate::armor::EQUIPMENT_SLOTS[ordinal] {
        return None;
    }
    let max = item.durability(base.map_or(0, |item| u32::from(item.max_damage)));
    if item.unbreakable() || max == 0 || patch.get("!minecraft:damage").is_some() {
        return Some(0);
    }
    (item.damage() < max - 1).then_some(max)
}

#[derive(Default)]
pub(super) struct Glide {
    pub(super) active: bool,
    ticks: u32,
    pub(super) step: Option<flight::Step>,
}

pub(super) fn travel(mut velocity: [f64; 3], rotation: [f32; 2], gravity: f64) -> [f64; 3] {
    let [x, _, z] = crate::targeting::view_vector(rotation);
    let pitch = rotation[1] * (std::f32::consts::PI / 180.);
    let horizontal = (x * x + z * z).sqrt();
    let speed = (velocity[0] * velocity[0] + velocity[2] * velocity[2]).sqrt();
    let lift = f64::from(pitch).cos().powi(2);
    velocity[1] += gravity * (-1. + lift * 0.75);
    if horizontal > 0. {
        if velocity[1] < 0. {
            let convert = velocity[1] * -0.1 * lift;
            velocity[0] += x * convert / horizontal;
            velocity[1] += convert;
            velocity[2] += z * convert / horizontal;
        }
        if pitch < 0. {
            let convert = speed * -f64::from(crate::terrain::trig::sin(pitch)) * 0.04;
            velocity[0] -= x * convert / horizontal;
            velocity[1] += convert * 3.2;
            velocity[2] -= z * convert / horizontal;
        }
        velocity[0] += (x / horizontal * speed - velocity[0]) * 0.1;
        velocity[2] += (z / horizontal * speed - velocity[2]) * 0.1;
    }
    [
        velocity[0] * f64::from(0.99f32),
        velocity[1] * f64::from(0.98f32),
        velocity[2] * f64::from(0.99f32),
    ]
}

// BlockTags.CAN_GLIDE_THROUGH contains every CLIMBABLE vine. Only the
// ladder/scaffolding and open-trapdoor-over-ladder paths stop gliding.
fn on_ladder(view: &View, [x, y, z]: [i32; 3]) -> bool {
    let Some(block) = view.block([x, y, z]) else {
        return false;
    };
    *block.name() == "minecraft:ladder"
        || *block.name() == "minecraft:scaffolding"
        || (block.name().to_string_lossy().ends_with("_trapdoor")
            && block.property("open").is_some_and(|v| *v == "true")
            && view.block([x, y - 1, z]).is_some_and(|below| {
                *below.name() == "minecraft:ladder"
                    && below.property("facing") == block.property("facing")
            }))
}

impl Player {
    pub(in crate::play::game) fn set_plugin_gliding(&mut self, session: &mut Session<'_>, enabled: bool) -> io::Result<()> {
        if enabled != self.gliding() {
            if enabled {
                self.restore_glide(self.velocity);
            } else {
                self.motion.glide = Glide::default();
            }
            self.resolve_stance(session)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn gliding(&self) -> bool {
        self.motion.glide.active
    }

    pub(in crate::play::game) fn glide_motion(&self) -> [f64; 3] {
        self.velocity
    }

    pub(in crate::play::game) fn restore_glide(&mut self, velocity: [f64; 3]) {
        self.velocity = velocity;
        self.motion.glide = Glide {
            active: true,
            ..Default::default()
        };
        self.motion.stance = Stance::FallFlying;
    }

    /// Keep server-simulated motion distinct from the last accepted
    /// position delta. A push adds to the flight that is already in progress.
    pub(in crate::play::game) fn flight_motion(&self) -> [f64; 3] {
        self.velocity
    }

    pub(in crate::play::game) fn set_flight_motion(&mut self, velocity: [f64; 3]) {
        self.velocity = velocity;
    }

    pub(in crate::play::game) fn publish_glide(&self, session: &Session<'_>) {
        if self.gliding()
            && !self.waiting
            && !self.dead()
            && self.motion.glide.ticks.is_multiple_of(2)
        {
            session.slot.publish_glide(
                session.view.center,
                self.glide_motion(),
                session.filter_velocity_packet,
            );
        }
    }

    fn gliders(&self, registry: &RegistrySnapshot) -> Vec<(usize, u32)> {
        if self.abilities.flying
            || self.pose.grounded
            || self.ride.is_some()
            || self.life.effects.level(Kind::Levitation) != 0
        {
            return Vec::new();
        }
        self.equipment_indices()
            .into_iter()
            .zip(self.equipped_stacks())
            .enumerate()
            .filter_map(|(ordinal, (slot, item))| {
                Some((slot, glider_durability(item?, ordinal, registry)?))
            })
            .collect()
    }

    pub(super) fn try_glide(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let start = !self.dead()
            && !self.gliding()
            && !self.gliders(session.registry).is_empty()
            && {
                let contact = hazards::Contact::at(session, self, false)?;
                !contact.water && !contact.lava
            };
        let veto = session
            .control(PlayerControl::ToggleGlide(start))?
            .cancelled;
        if start && !veto {
            self.restore_glide(self.velocity);
        } else if start || !veto {
            // Vanilla dirties the bit even for false -> false to correct
            // the client's predicted START_FALL_FLYING.
            self.motion.glide = Default::default();
            self.life.metadata.flags |= 0x80;
        } else {
            return Ok(());
        }
        self.resolve_stance(session)?;
        let next = self.metadata(&session.world.visual_settings());
        self.life
            .metadata
            .sync(session.conn, session.slot.id, next)?;
        session.refresh(self)
    }

    pub(in crate::play::game) fn tick_glide(
        &mut self,
        session: &mut Session<'_>,
        mc136249: bool,
    ) -> io::Result<()> {
        if !self.gliding() {
            return Ok(());
        }
        self.motion.glide.step = None;
        let velocity = self.glide_motion();
        if velocity[1] > -0.5 {
            self.life.state.fall_distance = self.life.state.fall_distance.min(1.);
        }
        let ticks = self.motion.glide.ticks.wrapping_add(1);
        let gliders = self.gliders(session.registry);
        if gliders.is_empty() {
            if !session
                .control(PlayerControl::ToggleGlide(false))?
                .cancelled
            {
                self.motion.glide = Default::default();
                return self.resolve_stance(session);
            }
        } else {
            if ticks.is_multiple_of(10) {
                session.world.player_game_event(
                    session.slot.id,
                    self.pose.pos,
                    "minecraft:elytra_glide",
                )?;
            }
            if ticks.is_multiple_of(20) {
                // Util.getRandom still draws with a single eligible slot.
                let index = self.random.next_bounded(gliders.len() as i32) as usize;
                let (slot, max) = gliders[index];
                self.wear_equipment(session, slot, 1, max)?;
            }
        }
        self.motion.glide.ticks = ticks;
        if self.ride.is_some() || self.abilities.flying {
            return Ok(());
        }
        if self.motion.liquid.is_none()
            && on_ladder(&session.view, self.pose.pos.map(|v| v.floor() as i32))
        {
            if !session
                .control(PlayerControl::ToggleGlide(false))?
                .cancelled
            {
                self.motion.glide = Default::default();
                self.resolve_stance(session)?;
            }
            return Ok(());
        }
        let Some(step) = self.flight_step(session, velocity, mc136249)? else {
            return Ok(());
        };
        step.publish_slime_bounce(session, self.pose.pos)?;
        self.motion.glide.step = Some(step);
        let next = step.velocity;
        self.velocity = next;
        // Fluid travel retains the glide flag but bypasses travelFallFlying
        // and its wall-damage calculation.
        if self.motion.liquid.is_none() && step.horizontal {
            let speed = |v: [f64; 3]| (v[0] * v[0] + v[2] * v[2]).sqrt();
            let damage = ((speed(velocity) - speed(next)) * 10. - 3.) as f32;
            if damage > 0. {
                let name = if damage as i32 > 4 {
                    "minecraft:entity.player.big_fall"
                } else {
                    "minecraft:entity.player.small_fall"
                };
                if let Some(id) = session.registry.id("minecraft:sound_event", name) {
                    session.world.effects.sound_at(
                        self.pose.pos,
                        id,
                        crate::protocol::sound::PLAYERS,
                        1.,
                        1.,
                        None,
                    );
                }
                self.hurt(session, "fly_into_wall", damage)?;
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn glide_keeps_the_server_impulse_across_takeoff_and_landing() -> io::Result<()> {
    mining::tests::with_event_session(Default::default(), |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        player.pose.pos = [40.5, 72., 40.5];
        player.pose.grounded = false;
        player.inventory[38] = Some(Item::new("minecraft:elytra", 1)?);
        player.attack.moved([40.5, 74., 40.5], player.pose.pos);
        let impulse = [0.2, 0.3, 0.];
        player.set_flight_motion(impulse);
        player.try_glide(session)?;
        assert!(player.gliding());
        assert_eq!(player.glide_motion(), impulse);
        let expected = travel(impulse, player.pose.rotation, 0.08);
        player.tick_impulse_velocity(session, false)?;
        player.tick_glide(session, false)?;
        assert_eq!(player.pose.pos, [40.5, 72., 40.5]);
        assert_eq!(player.velocity, expected);
        player.pose.grounded = true;
        player.tick_glide(session, false)?;
        assert!(!player.gliding());
        assert_eq!(player.flight_motion(), expected);
        Ok(())
    })
}

#[test]
fn glider_wear_candidates_follow_equipment_order_and_remaining_durability() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};
    let registry = crate::registry::component_test_registry();
    let glider = |slot: &str| -> io::Result<Item> {
        let mut item = Item::new("stone", 1)?;
        let mut fields = Compound::new();
        fields.insert("slot", Tag::String(slot.into()));
        fields.insert("swappable", Tag::Byte(0));
        item.insert_patch_component(Item::EQUIPPABLE, Tag::Compound(fields));
        item.insert_patch_component("minecraft:glider", Tag::Compound(Compound::new()));
        item.set_stack_size(1, 64, false);
        item.set_durability(7, 0)?;
        item.set_damage(5)?;
        Ok(item)
    };
    let mut player = Player::default();
    player.abilities = PlayerAbilities::new(GameMode::Survival);
    player.pose.grounded = false;
    player.selected = 4;
    player.inventory[4] = Some(glider("mainhand")?);
    player.inventory[40] = Some(glider("offhand")?);
    player.inventory[36] = Some(glider("head")?);
    player.inventory[39] = Some(glider("head")?);
    player.hidden_equipment[1] = Some(glider("saddle")?);
    assert_eq!(player.gliders(&registry), [(4, 7), (40, 7), (39, 7), (42, 7)]);
    let (slot, max_damage) = player.gliders(&registry)[2];
    let wear = crate::armor::wear::Wear {
        slot,
        amount: 1,
        max_damage,
        armor: false,
    };
    assert!(wear.apply(&mut player.inventory, &mut player.random, |_, _, _| Ok(None))?);
    assert_eq!(player.inventory[39].as_ref().unwrap().damage(), 6);
    assert_eq!(player.gliders(&registry), [(4, 7), (40, 7), (42, 7)]);
    player.inventory[39].as_mut().unwrap().set_unbreakable();
    assert_eq!(player.gliders(&registry)[2], (39, 0));
    player.pose.grounded = true;
    assert!(player.gliders(&registry).is_empty());
    Ok(())
}

#[test]
fn vanilla_glider_defaults_respect_component_removals() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};
    let registry = crate::registry::component_test_registry();
    let wings = Item::new("elytra", 1)?;
    assert_eq!(glider_durability(&wings, 4, &registry), Some(432));
    for key in ["!minecraft:glider", "!minecraft:equippable"] {
        let mut removed = wings.clone();
        removed.insert_patch_component(key, Tag::Compound(Compound::new()));
        assert_eq!(glider_durability(&removed, 4, &registry), None);
    }
    Ok(())
}

#[test]
fn lane_b_glide_emits_every_ten_ticks_and_wears_every_twenty() -> io::Result<()> {
    let (send, received) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        game_events: Some(Arc::new(move |event| {
            if event.name == "minecraft:elytra_glide" && !event.listener {
                let player = match event.source {
                    Some(crate::play::PlateEntity::Player(id)) => Some(id),
                    _ => None,
                };
                send.send((event.origin, player)).unwrap();
            }
            Some(event.radius)
        })),
        ..PlaySettings::default()
    };
    mining::tests::with_event_session(settings, |player, session, _| {
        let pos = [40.5, 72.0, 40.5];
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        player.pose.pos = pos;
        player.pose.grounded = false;
        player.inventory[38] = Some(Item::new("minecraft:elytra", 1)?);
        session.slot.move_to(CENTER)?;
        session.slot.stage(
            player.pose,
            Default::default(),
            GameMode::Survival,
            Default::default(),
        );
        session.slot.set_mob_active(true);
        player.restore_glide([0.; 3]);
        for tick in 1..=21 {
            player.tick_glide(session, false)?;
            assert_eq!(
                received.try_iter().collect::<Vec<_>>(),
                if tick % 10 == 0 {
                    vec![(pos, Some(session.slot.id))]
                } else {
                    vec![]
                }
            );
            assert_eq!(
                player.inventory[38].as_ref().unwrap().damage(),
                u32::from(tick >= 20)
            );
        }
        Ok(())
    })
}
